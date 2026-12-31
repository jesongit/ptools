//! Only Distributor-verified packages can enter the automatic install path.
//! Cached catalogue data is for display only. Downloads use a fresh snapshot.
use crate::{
    bundled,
    updater::{distributor, version},
};
use ptools_core::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
    time::Duration,
};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Package {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    pub version: String,
    pub min_host: String,
    #[serde(default)]
    pub max_host: Option<String>,
    pub platform: String,
    pub runtime: Runtime,
    pub file: String,
    pub size: u64,
    pub sha256: String,
    #[serde(default)]
    pub notes: String,
}
#[derive(Serialize, Deserialize)]
struct Catalog {
    schema: u32,
    plugins: Vec<Package>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Listing {
    pub packages: BTreeMap<String, Package>,
    pub incompatible: BTreeSet<String>,
}
const CACHE: &str = "plugin-catalog-v1.json";
impl Listing {
    pub fn cached(paths: &Paths) -> Self {
        read_json(&paths.root.join(CACHE)).unwrap_or_default()
    }
}
pub struct Online {
    pub listing: Listing,
    files: distributor::ReleaseFiles,
}

fn select(c: Catalog, host: &str) -> Result<Listing> {
    if c.schema != 1 || c.plugins.len() > 1024 {
        return Err("插件目录格式无效".into());
    }
    let mut listing = Listing::default();
    let mut versions = BTreeSet::new();
    for p in c.plugins {
        if p.platform != "windows-x64" {
            continue;
        }
        let v = version(&p.version)?;
        if !bundled::valid_id(&p.id)
            || p.name.trim().is_empty()
            || p.name.len() > 256
            || p.description.len() > 4096
            || p.file != format!("{}-{}.ptplugin", p.id, p.version)
            || p.version.starts_with('v')
            || !versions.insert((p.id.clone(), v))
            || p.size == 0
            || p.size > 128 * 1024 * 1024
            || p.sha256.len() != 64
            || !p.sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("插件目录包含无效或重复的发布项".into());
        }
        let compatible = version(host)? >= version(&p.min_host)?
            && p.max_host
                .as_ref()
                .map(|max| version(max))
                .transpose()?
                .is_none_or(|max| version(host).is_ok_and(|h| h <= max));
        if let Some(prev) = listing.packages.get(&p.id) {
            let was_ok = !listing.incompatible.contains(&p.id);
            if (was_ok && !compatible) || (was_ok == compatible && version(&prev.version)? >= v) {
                continue;
            }
        }
        if compatible {
            listing.incompatible.remove(&p.id);
        } else {
            listing.incompatible.insert(p.id.clone());
        }
        listing.packages.insert(p.id.clone(), p);
    }
    Ok(listing)
}

pub fn check(paths: &Paths, settings: &Settings) -> Result<Online> {
    let files = distributor::plugins(&paths.root, settings)?;
    let raw = files.object("plugins.json", None, 2 * 1024 * 1024)?;
    let c = serde_json::from_slice(&raw).map_err(|_| "插件目录解析失败")?;
    let listing = select(c, env!("CARGO_PKG_VERSION"))?;
    for p in listing.packages.values() {
        if !files.matches(&p.file, &p.sha256, p.size) {
            return Err(format!("{} 与分发文件索引不符", p.name));
        }
    }
    write_json(&paths.root.join(CACHE), &listing)?;
    Ok(Online { listing, files })
}

pub fn eligible(paths: &Paths, settings: &Settings, p: &Package, manual: bool) -> Result<bool> {
    let id = &p.id;
    if !manual && !bundled::expected(paths, id)? {
        return Ok(false);
    }
    let dest = paths.plugins.join(id);
    let old = bundled::receipt(paths, id)?;
    if dest.exists() && !bundled::managed(paths, id)? {
        return Ok(false);
    }
    if !manual && old.package == "local" {
        return Ok(false);
    }
    if !old.version.is_empty() {
        let v = version(&p.version)?;
        let previous = version(&old.version)?;
        if v < previous || (v == previous && bundled::healthy(&dest, id)) {
            return Ok(false);
        }
        if v == previous && old.package.len() == 64 && old.package != p.sha256 {
            return Err("同版本插件内容冲突".into());
        }
        if v > previous
            && !manual
            && (!settings.auto_update_check || settings.manual_plugin_updates.contains(id))
        {
            return Ok(false);
        }
    }
    if !manual
        && fs::read_to_string(paths.root.join(format!("plugin-failed-{id}")))
            .ok()
            .as_ref()
            == Some(&p.sha256)
    {
        return Ok(false);
    }
    Ok(true)
}

pub struct Staged {
    pub package: Package,
    pub manual: bool,
    root: PathBuf,
}
impl Drop for Staged {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
impl Online {
    pub fn stage(&self, paths: &Paths, id: &str, manual: bool) -> Result<Staged> {
        let p = self.listing.packages.get(id).ok_or("插件未上架")?;
        if self.listing.incompatible.contains(id) {
            return Err("插件不兼容当前主程序".into());
        }
        let data = self.files.object(&p.file, Some(&p.sha256), p.size)?;
        stage(paths, p.clone(), manual, data)
    }
}
fn stage(paths: &Paths, p: Package, manual: bool, data: Vec<u8>) -> Result<Staged> {
    let root = paths.plugins.join(format!(
        ".download-{}-{}-{}",
        p.id,
        std::process::id(),
        now()
    ));
    fs::create_dir(&root).map_err(|e| e.to_string())?;
    let staged = Staged {
        package: p,
        manual,
        root,
    };
    let p = &staged.package;
    let archive = staged.root.join(&p.file);
    fs::write(&archive, data).map_err(|e| e.to_string())?;
    let m = install_plugin(&archive, &staged.root)?;
    if m.id != p.id
        || m.version != p.version
        || m.runtime != p.runtime
        || (p.id == "capture" && m.runtime != Runtime::Interactive)
        || (p.id == "applications" && m.runtime != Runtime::Executable)
    {
        return Err("插件包与发布清单不一致".into());
    }
    Ok(staged)
}
impl Staged {
    pub fn commit(self, paths: &Paths, settings: &Settings) -> Result<Option<IndexResponse>> {
        let p = &self.package;
        if !eligible(paths, settings, p, self.manual)? {
            return Err("已取消或安装状态已变化".into());
        }
        let id = &p.id;
        let stage = self.root.join(id);
        let failed = paths.root.join(format!("plugin-failed-{id}"));
        let mut index = None;
        let apply = (|| -> Result<()> {
            let plugin = load_plugin(&stage)?;
            if !settings.disabled_plugins.contains(id) {
                if p.runtime == Runtime::Interactive {
                    use std::os::windows::process::CommandExt;
                    let mut child = std::process::Command::new(
                        stage.join(plugin.manifest.executable.as_ref().ok_or("缺少入口")?),
                    )
                    .arg("--interactive")
                    .current_dir(&stage)
                    .creation_flags(0x08000000)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .map_err(|e| e.to_string())?;
                    let deadline = std::time::Instant::now() + Duration::from_secs(5);
                    loop {
                        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                            if !status.success() {
                                return Err("插件启动自检失败".into());
                            }
                            break;
                        }
                        if std::time::Instant::now() >= deadline {
                            let _ = child.kill();
                            let _ = child.wait();
                            return Err("插件启动自检超时".into());
                        }
                        std::thread::sleep(Duration::from_millis(40));
                    }
                }
                // Interactive/config entries come from the manifest. Executable
                // plugins only need one index request for validation and refresh.
                index = Some(run_index(&plugin, Duration::from_secs(30))?);
            }
            bundled::activate(paths, id, &stage, &p.sha256)
        })();
        if let Err(e) = apply {
            let _ = fs::write(failed, &p.sha256);
            return Err(e);
        }
        let _ = fs::remove_file(failed);
        let tombstone = bundled::removed(paths, id);
        if tombstone.exists() {
            fs::remove_file(tombstone).map_err(|e| e.to_string())?
        }
        bundled::remember(paths, id, true)?;
        Ok(index)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn item(ver: &str, min: &str) -> Package {
        Package {
            id: "extra".into(),
            name: "可选工具".into(),
            version: ver.into(),
            min_host: min.into(),
            max_host: None,
            platform: "windows-x64".into(),
            description: String::new(),
            keywords: vec![],
            file: format!("extra-{ver}.ptplugin"),
            runtime: Runtime::Config,
            sha256: "f".repeat(64),
            size: 12,
            notes: String::new(),
        }
    }
    #[test]
    fn newest_compatible_plugin_wins_even_when_host_unchanged() {
        let list = select(
            Catalog {
                schema: 1,
                plugins: vec![
                    item("3.0.0", "0.5.0"),
                    item("2.0.0", "0.4.0"),
                    item("1.0.0", "0.3.0"),
                ],
            },
            "0.4.0",
        )
        .unwrap();
        assert_eq!(list.packages["extra"].version, "2.0.0");
        assert!(list.incompatible.is_empty());
        assert!(
            select(
                Catalog {
                    schema: 1,
                    plugins: vec![item("2.0.0", "0.4.0"); 2]
                },
                "0.4.0"
            )
            .is_err()
        );
    }
    #[test]
    fn optional_install_then_uninstall_is_respected() {
        let root =
            std::env::temp_dir().join(format!("ptools-opt-{}-{}", std::process::id(), now()));
        let paths = Paths::resolve(&root, true, None).unwrap();
        let s = Settings::default();
        let p = item("1.0.0", "0.4.0");
        assert!(!eligible(&paths, &s, &p, false).unwrap());
        assert!(eligible(&paths, &s, &p, true).unwrap());
        use std::io::Write;
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        z.start_file("plugin.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(br#"{"id":"extra","name":"test","runtime":"config","schema_version":1,"version":"1.0.0","entries":[]}"#).unwrap();
        stage(&paths, p.clone(), true, z.finish().unwrap().into_inner())
            .unwrap()
            .commit(&paths, &s)
            .unwrap();
        assert!(!eligible(&paths, &s, &p, false).unwrap());
        assert!(eligible(&paths, &s, &item("2.0.0", "0.4.0"), false).unwrap());
        bundled::uninstall(&paths, "extra").unwrap();
        assert!(!eligible(&paths, &s, &p, false).unwrap());
        fs::remove_dir_all(root).unwrap();
    }
}
