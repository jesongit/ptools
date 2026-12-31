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

pub(crate) fn enabled(settings: &Settings) -> bool {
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
pub(super) struct File {
    path: String,
    pub(super) sha256: String,
    size: u64,
}
#[derive(Clone, Debug)]
pub(super) struct Download {
    nodes: Vec<&'static str>,
    pub(super) package: File,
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
    #[cfg(test)]
    let test_key = TEST_ORIGIN.get().map(|x| x.key);
    #[cfg(not(test))]
    let test_key: Option<[u8; 32]> = None;
    let raw = if let Some(k) = test_key {
        k.to_vec()
    } else {
        STANDARD.decode(KEY).map_err(|_| INVALID)?
    };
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
#[cfg(test)]
fn remember(root: &Path, next: &Seen) -> Result<()> {
    pin(root, HOST, next)
}
fn pin(root: &Path, project: &str, next: &Seen) -> Result<()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock().map_err(|_| INVALID)?;
    let host = root.join("distributor-v2.json");
    let plugins = root.join("distributor-plugins-v2.json");
    let (path, other) = if project == HOST {
        (host, plugins)
    } else {
        (plugins, host)
    };
    let peer: Seen = ptools_core::read_json(&other)?;
    if next.catalog < peer.catalog
        || next.catalog == peer.catalog && next.catalog_hash != peer.catalog_hash
    {
        return Err("分发目录修订回退或冲突".into());
    }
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
    #[cfg(test)]
    if let Some(origin) = TEST_ORIGIN.get() {
        origin.calls.lock().unwrap().push(url.to_string());
        if url.starts_with(NODES[0].1)
            && url.contains("/v2/objects/")
            && origin
                .fail_primary
                .load(std::sync::atomic::Ordering::Relaxed)
        {
            return Err("offline".into());
        }
        if let Some(bytes) = origin.files.get(url) {
            return Ok(bytes.clone());
        }
        let (_, path) = url
            .strip_prefix("https://")
            .and_then(|s| s.split_once('/'))
            .ok_or(INVALID)?;
        return origin
            .files
            .get(path)
            .filter(|b| b.len() as u64 <= limit)
            .cloned()
            .ok_or(INVALID.into());
    }
    fetch_direct(url, limit, seconds)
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
fn ready(bytes: &[u8], id: &str, r: &Reference) -> bool {
    json::<Ready>(bytes).is_ok_and(|p| {
        p.protocol == 2
            && p.node == id
            && &p.reference == r
            && p.groups.iter().any(|g| g == "default")
    })
}
const HOST: &str = "ptools";
pub(crate) const PLUGINS: &str = "ptools-plugins";
struct Snapshot {
    origin: &'static str,
    doc: Catalog,
    digest: String,
}
fn snapshot() -> Result<std::sync::Arc<Snapshot>> {
    use std::sync::{Arc, Mutex};
    use std::time::Instant;
    static SHARED: Mutex<Option<(Instant, Arc<Snapshot>)>> = Mutex::new(None);
    let mut slot = SHARED.lock().map_err(|_| INVALID)?;
    if let Some((at, s)) = slot.as_ref()
        && at.elapsed() < Duration::from_secs(20)
    {
        return Ok(s.clone());
    }
    let (origin, doc, digest) = catalog()?;
    let snap = Arc::new(Snapshot {
        origin,
        doc,
        digest,
    });
    *slot = Some((Instant::now(), snap.clone()));
    Ok(snap)
}
fn reference<'a>(root: &Path, snap: &'a Snapshot, id: &str) -> Result<&'a Reference> {
    let project = one(snap.doc.projects.iter().filter(|p| p.id == id))?;
    let r = project.latest.as_ref().ok_or(INVALID)?;
    if !project.enabled
        || r.project != id
        || r.revision == 0
        || r.path != format!("projects/{id}/releases/{}.json", r.revision)
        || !valid_hash(&r.sha256)
    {
        return Err(INVALID.into());
    }
    let seen = Seen {
        catalog: snap.doc.revision,
        catalog_hash: snap.digest.clone(),
        project: r.revision,
        project_hash: r.sha256.clone(),
    };
    pin(root, id, &seen)?;
    Ok(r)
}

#[derive(Clone, Debug)]
pub(crate) struct ReleaseFiles {
    project: &'static str,
    nodes: Vec<&'static str>,
    files: std::collections::BTreeMap<String, File>,
}
impl ReleaseFiles {
    fn file(&self, name: &str, limit: u64) -> Result<File> {
        let f = self
            .files
            .get(name)
            .ok_or_else(|| format!("分发清单缺少 {name}"))?;
        if f.size == 0 || f.size > limit || !valid_hash(&f.sha256) {
            return Err(INVALID.into());
        }
        Ok(f.clone())
    }
    pub(crate) fn object(&self, name: &str, digest: Option<&str>, limit: u64) -> Result<Vec<u8>> {
        let file = self.file(name, limit)?;
        if digest.is_some_and(|d| d != file.sha256) {
            return Err(INVALID.into());
        }
        for node in &self.nodes {
            if let Ok(bytes) = read(&file.url(node, self.project), file.size, 90)
                && file.verify(&bytes).is_ok()
            {
                return Ok(bytes);
            }
        }
        Err(format!("{name} 文件未就绪或校验失败"))
    }
    pub(crate) fn matches(&self, name: &str, digest: &str, size: u64) -> bool {
        self.file(name, MAX_PACKAGE)
            .is_ok_and(|f| f.sha256 == digest && f.size == size)
    }
}

fn release_files(snap: &Snapshot, project: &'static str, r: &Reference) -> Result<ReleaseFiles> {
    let mut origins = vec![snap.origin];
    for url in ["https://cdn.pid.im", NODES[0].1, NODES[1].1] {
        if !origins.contains(&url) {
            origins.push(url)
        }
    }
    let doc = origins
        .iter()
        .find_map(|origin| {
            let bytes = metadata(&format!("{origin}/api/v2/{}", r.path)).ok()?;
            let (doc, h) = signed::<ReleaseDoc>(&bytes).ok()?;
            (h == r.sha256).then_some(doc)
        })
        .ok_or(INVALID)?;
    if doc.protocol != 2
        || doc.kind != "release"
        || doc.project != project
        || doc.revision != r.revision
        || doc.version != r.version
    {
        return Err(INVALID.into());
    }
    let group = one(doc.groups.into_iter().filter(|g| g.id == "default"))?;
    if group.indexes.is_empty() || group.indexes.len() > 64 {
        return Err(INVALID.into());
    }
    let mut files = std::collections::BTreeMap::new();
    let mut total = 0;
    for idx in group.indexes {
        if !valid_hash(&idx.sha256) || idx.size > META {
            return Err(INVALID.into());
        }
        total += idx.size;
        if total > 8 * META {
            return Err(INVALID.into());
        }
        let bytes = origins
            .iter()
            .find_map(|origin| {
                let bytes = metadata(&format!(
                    "{origin}/api/v2/projects/{project}/index/{}.json",
                    idx.sha256
                ))
                .ok()?;
                (bytes.len() as u64 == idx.size && hash(&bytes) == idx.sha256).then_some(bytes)
            })
            .ok_or(INVALID)?;
        for f in json::<Vec<File>>(&bytes)? {
            if !hash(f.path.as_bytes()).starts_with(&idx.prefix)
                || files.insert(f.path.clone(), f).is_some()
            {
                return Err(INVALID.into());
            }
        }
    }
    let nodes: Vec<_> = NODES
        .into_iter()
        .filter_map(|(id, url)| {
            let bound = snap.doc.nodes.iter().any(|n| {
                n.enabled
                    && n.id == id
                    && n.endpoints.dual.as_deref() == Some(url)
                    && n.projects.iter().any(|p| p == project)
            });
            if !bound {
                return None;
            }
            let bytes = read(&format!("{url}/v2/ready/{project}.json"), 65536, 5).ok()?;
            ready(&bytes, id, r).then_some(url)
        })
        .collect();
    if nodes.is_empty() {
        return Err("分发节点尚未就绪".into());
    }
    Ok(ReleaseFiles {
        project,
        nodes,
        files,
    })
}
pub(crate) fn plugins(root: &Path, settings: &Settings) -> Result<ReleaseFiles> {
    if !enabled(settings) {
        return Err(source_summary(settings));
    }
    let snap = snapshot()?;
    let r = reference(root, &snap, PLUGINS)?;
    release_files(&snap, PLUGINS, r)
}
pub(super) fn check(root: &Path, current: &str, repair: bool) -> Result<Check> {
    let snap = snapshot()?;
    let r = reference(root, &snap, HOST)?;
    let [a, b, c] = version(&r.version)?;
    let v = format!("{a}.{b}.{c}");
    if r.version != format!("v{v}") {
        return Err(INVALID.into());
    }
    if !allowed_version(&v, current, repair)? {
        return Ok(Check {
            update: None,
            message: format!("未发现更高版本 · {SOURCE} v{v}"),
        });
    }
    let files = release_files(&snap, HOST, r)?;
    let filename = String::from("ptools.exe");
    let package = files.file(&filename, MAX_PACKAGE)?;
    let sums = files.file("SHA256SUMS.txt", 65536)?;
    let node = files.nodes[0];
    let source = node.trim_start_matches("https://").to_string();
    Ok(Check {
        message: format!("发现 {v} · {source}"),
        update: Some(Candidate {
            version: v,
            source,
            api: format!("{}/api/v2/catalog.json", snap.origin),
            package: package.url(node, HOST),
            checksum: sums.url(node, HOST),
            filename,
            mirrors: Some(Download {
                nodes: files.nodes,
                package,
                sums,
            }),
        }),
    })
}
impl File {
    fn url(&self, node: &str, project: &str) -> String {
        format!(
            "{node}/v2/objects/{project}/sha256/{}/{}",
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
            let sums = get(&self.sums.url(node, HOST), self.sums.size, 10).ok()?;
            self.sums.verify(&sums).ok()?;
            let bytes = get(&self.package.url(node, HOST), self.package.size, 90).ok()?;
            self.package.verify(&bytes).ok()?;
            verify_checksum(&bytes, &sums, &self.package.path).ok()?;
            Some(bytes)
        })
    }
    pub(super) fn download(&self) -> Result<Vec<u8>> {
        self.try_nodes(read)
            .ok_or_else(|| "分发节点未提供校验通过的主程序".into())
    }
}

#[cfg(test)]
struct Fixture {
    key: [u8; 32],
    fail_primary: std::sync::atomic::AtomicBool,
    files: std::collections::HashMap<String, Vec<u8>>,
    calls: std::sync::Mutex<Vec<String>>,
}
#[cfg(test)]
static TEST_ORIGIN: std::sync::OnceLock<Fixture> = std::sync::OnceLock::new();
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "separate test process with an in-memory distributor"]
    fn isolated_signed_plugin_flow() {
        use crate::{bundled, extensions};
        use ed25519_dalek::{Signer, SigningKey};
        use serde_json::json;
        let dir = PathBuf::from(
            std::env::var_os("PTOOLS_TEST_CATALOG").expect("use scripts/verify-distribution.ps1"),
        );
        let key = SigningKey::from_bytes(&[19u8; 32]);
        let public = key.verifying_key().to_bytes();
        let envelope = |bytes: &[u8]| {
            serde_json::to_vec(&json!({
                "key_id":&hash(&public)[..16],"payload":STANDARD.encode(bytes),
                "signature":STANDARD.encode(key.sign(bytes).to_bytes())
            }))
            .unwrap()
        };
        let mut files = std::collections::HashMap::new();
        let mut records = Vec::new();
        let file = fs::read(dir.join("plugins.json")).unwrap();
        let catalog: serde_json::Value = json(&file).unwrap();
        let mut names = vec!["plugins.json"];
        for p in catalog["plugins"].as_array().unwrap() {
            let name = p["file"].as_str().unwrap();
            assert!(Path::new(name).components().count() == 1 && name.ends_with(".ptplugin"));
            names.push(name);
        }
        for name in names {
            let bytes = fs::read(dir.join(name)).unwrap();
            let h = hash(&bytes);
            records.push(json!({"path":name,"sha256":h,"size":bytes.len()}));
            files.insert(
                format!("v2/objects/{PLUGINS}/sha256/{}/{h}", &h[..2]),
                bytes,
            );
        }
        let index = serde_json::to_vec(&records).unwrap();
        let h = hash(&index);
        let release = serde_json::to_vec(
            &json!({"protocol":2,"kind":"release","revision":8,"project":PLUGINS,"version":"v1.0.0",
            "groups":[{"id":"default","indexes":[{"prefix":"","sha256":h,"size":index.len()}]}]}),
        )
        .unwrap();
        files.insert(format!("api/v2/projects/{PLUGINS}/index/{h}.json"), index);
        let path = format!("projects/{PLUGINS}/releases/8.json");
        files.insert(format!("api/v2/{path}"), envelope(&release));
        let mut r = json!({"project":PLUGINS,"version":"v1.0.0","revision":8,"sha256":hash(&release),"path":path});
        let host = env!("CARGO_PKG_VERSION");
        let doc = json!({"protocol":2,"kind":"catalog","revision":44,
            "projects":[{"id":PLUGINS,"enabled":true,"latest":r},
            {"id":HOST,"enabled":true,"latest":{"project":HOST,"version":format!("v{host}"),"revision":11,"path":"projects/ptools/releases/11.json","sha256":hash(b"host")}}],
            "nodes":NODES.map(|(id,url)|json!({"id":id,"enabled":true,"projects":[PLUGINS],"endpoints":{"dual":url}}))});
        files.insert(
            "api/v2/catalog.json".into(),
            envelope(&serde_json::to_vec(&doc).unwrap()),
        );
        r["protocol"] = json!(2);
        r["groups"] = json!(["default"]);
        for (id, url) in NODES {
            r["node"] = json!(id);
            files.insert(
                format!("{url}/v2/ready/{PLUGINS}.json"),
                serde_json::to_vec(&r).unwrap(),
            );
        }
        assert!(
            TEST_ORIGIN
                .set(Fixture {
                    key: public,
                    fail_primary: Default::default(),
                    files,
                    calls: Default::default()
                })
                .is_ok()
        );
        let root =
            std::env::temp_dir().join(format!("ptools-signed-{}-{}", std::process::id(), now()));
        let paths = Paths::resolve(&root, true, None).unwrap();
        let settings = Settings::default();
        assert!(check(&paths.root, host, false).unwrap().update.is_none());
        let online = extensions::check(&paths, &settings).unwrap();
        for id in bundled::IDS {
            let p = &online.listing.packages[id];
            assert!(extensions::eligible(&paths, &settings, p, false).unwrap());
            let staged = online.stage(&paths, id, false).unwrap();
            staged.commit(&paths, &settings).unwrap();
            assert!(bundled::healthy(&paths.plugins.join(id), id));
            assert!(!extensions::eligible(&paths, &settings, p, false).unwrap());
        }
        bundled::uninstall(&paths, "capture").unwrap();
        assert!(
            !extensions::eligible(
                &paths,
                &settings,
                &online.listing.packages["capture"],
                false
            )
            .unwrap()
        );
        let origin = TEST_ORIGIN.get().unwrap();
        let calls = origin.calls.lock().unwrap();
        assert_eq!(
            calls
                .iter()
                .filter(|url| url.contains("/v2/objects/"))
                .count(),
            3
        );
        assert!(
            calls
                .iter()
                .all(|url| !url.contains("github") && !url.contains("git.posase.net"))
        );
        drop(calls);
        if let Some(old) = std::env::var_os("PTOOLS_MIGRATE_FROM") {
            let old = PathBuf::from(old);
            let paths = Paths::resolve(&root.join("upgrade"), true, None).unwrap();
            for id in bundled::IDS {
                ptools_core::install_plugin(&old.join(id), &paths.plugins).unwrap();
            }
            bundled::sync(&root, &paths).unwrap();
            let apps = bundled::receipt(&paths, "applications").unwrap();
            assert_eq!(apps.package, "legacy");
            assert_eq!(
                bundled::receipt(&paths, "capture").unwrap().package,
                "legacy"
            );
            origin.calls.lock().unwrap().clear();
            origin
                .fail_primary
                .store(true, std::sync::atomic::Ordering::Relaxed);
            assert!(check(&paths.root, host, false).unwrap().update.is_none());
            let online = extensions::check(&paths, &settings).unwrap();
            for id in bundled::IDS {
                let p = &online.listing.packages[id];
                let needed = extensions::eligible(&paths, &settings, p, false).unwrap();
                assert_eq!(needed, id == "capture");
                if needed {
                    let mut manual = settings.clone();
                    manual.manual_plugin_updates.insert(id.into());
                    assert!(!extensions::eligible(&paths, &manual, p, false).unwrap());
                    online
                        .stage(&paths, id, false)
                        .unwrap()
                        .commit(&paths, &settings)
                        .unwrap();
                }
            }
            assert_eq!(bundled::receipt(&paths, "applications").unwrap(), apps);
            assert!(bundled::managed(&paths, "applications").unwrap());
            let p = &online.listing.packages["capture"];
            assert_eq!(
                bundled::receipt(&paths, "capture").unwrap().version,
                p.version
            );
            let calls = origin.calls.lock().unwrap();
            for (_, url) in NODES {
                let objects: Vec<_> = calls
                    .iter()
                    .filter(|u| u.starts_with(url) && u.contains("/v2/objects/"))
                    .collect();
                assert_eq!(objects.len(), 2);
                assert!(objects[1].ends_with(&p.sha256));
            }
            eprintln!(
                "Verified independent capture upgrade via second node, unchanged host and applications"
            );
        }
        fs::remove_dir_all(root).unwrap();
    }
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
        assert_eq!(dl.nodes.len(), NODES.len());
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
