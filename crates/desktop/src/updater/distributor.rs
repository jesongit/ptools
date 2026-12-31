//! Distributor v2. Only signed metadata can select object hashes. A ready
//! pointer is a scheduling hint, never an authority for URLs or file contents.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::de::DeserializeOwned;

pub(super) const SOURCE: &str = "分发节点";
const KEY: &str = "1F/dBB/QXKyfeOp6SrMnNMTTJ6qXBg2L6SdBTkp8OmQ=";
const NODES: [(&str, &str); 2] = [
    ("main-server", "https://cdn.posase.net"),
    ("xdata", "https://r2.pid.im"),
];
const META: u64 = 2 * 1024 * 1024;
const INVALID: &str = "分发清单校验失败";

pub(super) fn enabled(settings: &Settings) -> bool {
    settings.update_lan_api == ptools_core::PRIMARY_UPDATE_API
        && settings.update_github_api == Settings::default().update_github_api
}

#[derive(Deserialize)]
struct Envelope {
    key_id: String,
    payload: String,
    signature: String,
}
#[derive(Deserialize)]
struct Catalog {
    protocol: u8,
    kind: String,
    revision: u64,
    projects: Vec<Project>,
    nodes: Vec<Node>,
}
#[derive(Deserialize)]
struct Project {
    id: String,
    enabled: bool,
    latest: Option<Reference>,
}
#[derive(Clone, Debug, Deserialize, PartialEq)]
struct Reference {
    project: String,
    version: String,
    revision: u64,
    path: String,
    sha256: String,
}
#[derive(Deserialize)]
struct Node {
    id: String,
    enabled: bool,
    projects: Vec<String>,
    endpoints: Endpoints,
}
#[derive(Deserialize)]
struct Endpoints {
    dual: Option<String>,
}
#[derive(Deserialize)]
struct Ready {
    protocol: u8,
    node: String,
    #[serde(flatten)]
    reference: Reference,
    groups: Vec<String>,
}
#[derive(Deserialize)]
struct ReleaseDoc {
    protocol: u8,
    kind: String,
    project: String,
    version: String,
    revision: u64,
    groups: Vec<Group>,
}
#[derive(Deserialize)]
struct Group {
    id: String,
    indexes: Vec<Index>,
}
#[derive(Deserialize)]
struct Index {
    prefix: String,
    sha256: String,
    size: u64,
}
#[derive(Clone, Debug, Deserialize)]
struct File {
    path: String,
    sha256: String,
    size: u64,
}
#[derive(Clone, Debug)]
pub(super) struct Download {
    nodes: Vec<&'static str>,
    package: File,
    sums: File,
}
#[derive(Default, Serialize, Deserialize, PartialEq, Debug)]
struct Seen {
    catalog: u64,
    catalog_hash: String,
    project: u64,
    project_hash: String,
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn valid_hash(h: &str) -> bool {
    h.len() == 64
        && h.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn json<T: DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|_| INVALID.into())
}
fn signed<T: DeserializeOwned>(bytes: &[u8]) -> Result<(T, String)> {
    let e: Envelope = json(bytes)?;
    let raw = STANDARD.decode(KEY).map_err(|_| INVALID)?;
    if e.key_id != hash(&raw)[..16] {
        return Err(INVALID.into());
    }
    let key =
        VerifyingKey::from_bytes(&raw.try_into().map_err(|_| INVALID)?).map_err(|_| INVALID)?;
    let payload = STANDARD.decode(e.payload).map_err(|_| INVALID)?;
    let signature = STANDARD.decode(e.signature).map_err(|_| INVALID)?;
    key.verify_strict(
        &payload,
        &Signature::from_slice(&signature).map_err(|_| INVALID)?,
    )
    .map_err(|_| INVALID)?;
    Ok((json(&payload)?, hash(&payload)))
}
fn remember(root: &Path, next: &Seen) -> Result<()> {
    let path = root.join("distributor-v2.json");
    let old: Seen = ptools_core::read_json(&path)?;
    if next.catalog < old.catalog
        || next.project < old.project
        || next.catalog == old.catalog && next.catalog_hash != old.catalog_hash
        || next.project == old.project && next.project_hash != old.project_hash
    {
        return Err("分发修订回退或内容冲突".into());
    }
    if old != *next {
        ptools_core::write_json(&path, next)?;
    }
    Ok(())
}
fn read(url: &str, limit: u64, seconds: u64) -> Result<Vec<u8>> {
    fetch_direct(url, url, SOURCE, limit, seconds)
}
fn metadata(path: &str) -> Result<Vec<u8>> {
    read(path, META, 6)
}
fn catalog() -> Result<(&'static str, Catalog, String)> {
    // A node can lag behind Pages during propagation. Compare signed revisions.
    let mut valid = std::thread::scope(|scope| {
        let jobs = ["https://cdn.pid.im", NODES[0].1, NODES[1].1].map(|root| {
            scope.spawn(move || {
                let (doc, digest) =
                    signed::<Catalog>(&metadata(&format!("{root}/api/v2/catalog.json")).ok()?)
                        .ok()?;
                (doc.protocol == 2 && doc.kind == "catalog" && doc.revision > 0)
                    .then_some((root, doc, digest))
            })
        });
        jobs.into_iter()
            .filter_map(|job| job.join().ok().flatten())
            .collect::<Vec<_>>()
    });
    valid.sort_by_key(|(_, doc, _)| doc.revision);
    let best = valid.pop().ok_or("没有可用的签名目录")?;
    if valid
        .iter()
        .any(|(_, doc, h)| doc.revision == best.1.revision && h != &best.2)
    {
        return Err(INVALID.into());
    }
    Ok(best)
}
fn one<T>(mut matching: impl Iterator<Item = T>) -> Result<T> {
    let value = matching.next().ok_or(INVALID)?;
    if matching.next().is_some() {
        return Err(INVALID.into());
    }
    Ok(value)
}
fn files(root: &str, reference: &Reference, filename: &str) -> Result<(File, File)> {
    let api = format!("{root}/api/v2");
    let (doc, h) = signed::<ReleaseDoc>(&metadata(&format!("{api}/{}", reference.path))?)?;
    if h != reference.sha256
        || doc.protocol != 2
        || doc.kind != "release"
        || doc.project != "ptools"
        || doc.revision != reference.revision
        || doc.version != reference.version
    {
        return Err(INVALID.into());
    }
    let group = one(doc.groups.into_iter().filter(|g| g.id == "default"))?;
    let mut entries = Vec::new();
    let names = [filename, "SHA256SUMS.txt"];
    let targets = names.map(|name| hash(name.as_bytes()));
    let mut loaded = Vec::new();
    for target in targets {
        let idx = one(group
            .indexes
            .iter()
            .filter(|idx| target.starts_with(&idx.prefix)))?;
        if loaded.contains(&idx.prefix) {
            continue;
        }
        loaded.push(idx.prefix.clone());
        if !valid_hash(&idx.sha256) || idx.size > META {
            return Err(INVALID.into());
        }
        let bytes = metadata(&format!("{api}/projects/ptools/index/{}.json", idx.sha256))?;
        if bytes.len() as u64 != idx.size || hash(&bytes) != idx.sha256 {
            return Err(INVALID.into());
        }
        entries.extend(json::<Vec<File>>(&bytes)?.into_iter().filter(|f| {
            names.contains(&f.path.as_str()) && hash(f.path.as_bytes()).starts_with(&idx.prefix)
        }));
    }
    let find = |name: &str, limit| -> Result<File> {
        let file = one(entries.iter().filter(|f| f.path == name))?;
        if !valid_hash(&file.sha256) || file.size == 0 || file.size > limit {
            return Err(INVALID.into());
        }
        Ok(file.clone())
    };
    Ok((find(filename, MAX_PACKAGE)?, find("SHA256SUMS.txt", 65536)?))
}
fn ready(bytes: &[u8], id: &str, r: &Reference) -> bool {
    json::<Ready>(bytes).is_ok_and(|p| {
        p.protocol == 2
            && p.node == id
            && &p.reference == r
            && p.groups.iter().any(|g| g == "default")
    })
}
pub(super) fn check(root: &Path, current: &str, repair: bool) -> Result<Check> {
    let (origin, catalog, catalog_hash) = catalog()?;
    let project = one(catalog.projects.iter().filter(|p| p.id == "ptools"))?;
    let r = project.latest.as_ref().ok_or(INVALID)?;
    let [a, b, c] = version(&r.version)?;
    let v = format!("{a}.{b}.{c}");
    if !project.enabled
        || r.project != "ptools"
        || r.revision == 0
        || r.version != format!("v{v}")
        || r.path != format!("projects/ptools/releases/{}.json", r.revision)
        || !valid_hash(&r.sha256)
    {
        return Err(INVALID.into());
    }
    let seen = Seen {
        catalog: catalog.revision,
        catalog_hash,
        project: r.revision,
        project_hash: r.sha256.clone(),
    };
    if version(&v)? < version(current)? {
        return Err("分发版本落后".into());
    }
    if !allowed_version(&v, current, repair)? {
        remember(root, &seen)?;
        return Ok(Check {
            update: None,
            message: format!("未发现更高版本 · {SOURCE} v{v}"),
        });
    }
    let filename = format!("ptools-{v}-windows-x64.zip");
    let (package, sums) = files(origin, r, &filename)?;
    let nodes = NODES
        .into_iter()
        .filter_map(|(id, url)| {
            let bound = catalog.nodes.iter().any(|n| {
                n.enabled
                    && n.id == id
                    && n.endpoints.dual.as_deref() == Some(url)
                    && n.projects.iter().any(|p| p == "ptools")
            });
            if !bound {
                return None;
            }
            let bytes = read(&format!("{url}/v2/ready/ptools.json"), 65536, 5).ok()?;
            ready(&bytes, id, r).then_some(url)
        })
        .collect::<Vec<_>>();
    let node = *nodes.first().ok_or("分发节点尚未就绪")?;
    remember(root, &seen)?;
    let source = node.trim_start_matches("https://").to_string();
    Ok(Check {
        message: format!("发现 {v} · {source}"),
        update: Some(Candidate {
            version: v,
            source,
            api: format!("{origin}/api/v2/catalog.json"),
            package: package.url(node),
            checksum: sums.url(node),
            filename,
            mirrors: Some(Download {
                nodes,
                package,
                sums,
            }),
        }),
    })
}
impl File {
    fn url(&self, node: &str) -> String {
        format!(
            "{node}/v2/objects/ptools/sha256/{}/{}",
            &self.sha256[..2],
            self.sha256
        )
    }
    fn verify(&self, bytes: &[u8]) -> Result<()> {
        if bytes.len() as u64 != self.size || hash(bytes) != self.sha256 {
            return Err(INVALID.into());
        }
        Ok(())
    }
}
impl Download {
    fn try_nodes(&self, get: impl Fn(&str, u64, u64) -> Result<Vec<u8>>) -> Option<Vec<u8>> {
        self.nodes.iter().find_map(|node| {
            let sums = get(&self.sums.url(node), self.sums.size, 10).ok()?;
            self.sums.verify(&sums).ok()?;
            let bytes = get(&self.package.url(node), self.package.size, 90).ok()?;
            self.package.verify(&bytes).ok()?;
            verify_checksum(&bytes, &sums, &self.package.path).ok()?;
            Some(bytes)
        })
    }
    pub(super) fn download(&self, candidate: &Candidate, settings: &Settings) -> Result<Vec<u8>> {
        if let Some(bytes) = self.try_nodes(read) {
            return Ok(bytes);
        }
        // Keep the exact version and signed digest even on the legacy fallback.
        for source in [PRIMARY_SOURCE, "GitHub"] {
            let check = if source == PRIMARY_SOURCE {
                check_source(&settings.update_lan_api, source, &candidate.version, true)
            } else {
                check_github_mode(&settings.update_github_api, &candidate.version, true)
            };
            if let Ok(Check {
                update: Some(other),
                ..
            }) = check
                && other.version == candidate.version
                && let Ok(bytes) = download_candidate(&other)
                && self.package.verify(&bytes).is_ok()
            {
                return Ok(bytes);
            }
        }
        Err("分发节点与备用源均未提供校验通过的完整包".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_release_apis_stay_private() {
        let mut settings = Settings::default();
        assert!(enabled(&settings));
        settings.update_lan_api = "https://example.org/latest".into();
        assert!(!enabled(&settings));
        settings.update_lan_api = ptools_core::PRIMARY_UPDATE_API.into();
        settings.update_github_api = "https://example.org/github".into();
        assert!(!enabled(&settings));
    }

    #[test]
    fn pin_catalog_and_project_revisions() {
        let root = std::env::temp_dir().join(format!(
            "ptools-distributor-{}-{}",
            std::process::id(),
            now()
        ));
        fs::create_dir(&root).unwrap();
        let mut next = Seen {
            catalog: 3,
            catalog_hash: hash(b"c"),
            project: 2,
            project_hash: hash(b"p"),
        };
        remember(&root, &next).unwrap();
        remember(&root, &next).unwrap();
        next.catalog = 2;
        assert!(remember(&root, &next).is_err());
        next.catalog = 4;
        next.project = 1;
        assert!(remember(&root, &next).is_err());
        next.project = 2;
        next.project_hash = hash(b"other");
        assert!(remember(&root, &next).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn stale_or_unbound_ready_pointer_is_not_accepted() {
        let body=serde_json::to_vec(&serde_json::json!({"protocol":2,"node":"main-server","project":"ptools","version":"v0.3.22","revision":1,"sha256":hash(b"manifest"),"path":"projects/ptools/releases/1.json","groups":["default"]})).unwrap();
        let mut r: Reference = json(&body).unwrap();
        assert!(ready(&body, "main-server", &r));
        assert!(!ready(&body, "xdata", &r));
        r.revision += 1;
        assert!(!ready(&body, "main-server", &r));
    }

    #[test]
    fn corrupt_object_retries_next_node_and_checks_both_hashes() {
        let pkg = b"archive".to_vec();
        let package = File {
            path: "test.zip".into(),
            size: pkg.len() as u64,
            sha256: hash(&pkg),
        };
        let list = format!("{}  test.zip\n", package.sha256).into_bytes();
        let sums = File {
            path: "SHA256SUMS.txt".into(),
            size: list.len() as u64,
            sha256: hash(&list),
        };
        let dl = Download {
            nodes: vec![NODES[0].1, NODES[1].1],
            package,
            sums,
        };
        let bytes = dl
            .try_nodes(|url, _, _| {
                if url.ends_with(&dl.sums.sha256) {
                    return Ok(list.clone());
                }
                if url.starts_with(NODES[0].1) {
                    return Ok(b"corrupt".to_vec());
                }
                Ok(pkg.clone())
            })
            .unwrap();
        assert_eq!(bytes, pkg);
        assert!(dl.try_nodes(|_, _, _| Ok(b"bad".to_vec())).is_none());
        assert!(dl.try_nodes(|_, _, _| Err("offline".into())).is_none());
    }

    #[test]
    fn unsigned_metadata_is_rejected() {
        let fake = serde_json::json!({"payload":STANDARD.encode(b"{}"),"key_id":&hash(&STANDARD.decode(KEY).unwrap())[..16],"signature":STANDARD.encode([0;64])});
        assert!(signed::<serde_json::Value>(&serde_json::to_vec(&fake).unwrap()).is_err());
    }

    #[test]
    #[ignore = "uses the public ptools release and both production nodes"]
    fn live_signed_download() {
        let root =
            std::env::temp_dir().join(format!("ptools-live-{}-{}", std::process::id(), now()));
        fs::create_dir(&root).unwrap();
        let c = check(&root, "0.0.0", false).unwrap().update.unwrap();
        let dl = c.mirrors.unwrap();
        for node in &dl.nodes {
            let bytes = dl
                .try_nodes(|url, size, timeout| {
                    if !url.starts_with(node) {
                        return Err("skip other mirror".into());
                    }
                    read(url, size, timeout)
                })
                .unwrap();
            eprintln!(
                "Verified {node} {} {} bytes {}",
                c.version,
                bytes.len(),
                hash(&bytes)
            );
        }
        assert!(check(&root, &c.version, false).unwrap().update.is_none());
        assert!(check(&root, &c.version, true).unwrap().update.is_some());
        fs::remove_dir_all(root).unwrap();
    }
}
