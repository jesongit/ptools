use ptools_core::*;
use std::{collections::BTreeMap, fs, path::Path};

// Only release versions of first-party bundles participate in automatic upgrades.
// Unknown/custom versions are left to the user's plugin management flow.
fn release_version(value: &str) -> Option<[u64; 3]> {
    let parts = value
        .split('.')
        .map(str::parse::<u64>)
        .collect::<std::result::Result<Vec<_>, _>>()
        .ok()?;
    parts.try_into().ok()
}

pub const IDS: [&str; 2] = ["applications", "capture"];
fn marker(paths: &Paths, id: &str) -> std::path::PathBuf {
    paths.root.join(if id == "applications" {
        "initialized".into()
    } else {
        format!("initialized-{id}")
    })
}
pub fn removed(paths: &Paths, id: &str) -> std::path::PathBuf {
    paths.root.join(format!("removed-bundled-{id}"))
}
fn journal(paths: &Paths) -> Result<BTreeMap<String, bool>> {
    read_json(&paths.root.join("bundled-state.json"))
}
pub fn remember(paths: &Paths, id: &str, installed: bool) -> Result<()> {
    let mut state = journal(paths)?;
    if state.get(id) != Some(&installed) {
        state.insert(id.into(), installed);
        write_json(&paths.root.join("bundled-state.json"), &state)?;
    }
    Ok(())
}
pub fn expected(paths: &Paths, id: &str) -> Result<bool> {
    if removed(paths, id).exists() {
        return Ok(false);
    }
    if paths.plugins.join(id).exists() {
        return Ok(true);
    }
    Ok(journal(paths)?
        .get(id)
        .copied()
        .unwrap_or(IDS.contains(&id) && !marker(paths, id).exists()))
}
pub fn healthy(directory: &Path, id: &str) -> bool {
    load_plugin(directory).is_ok_and(|plugin| {
        plugin.manifest.id == id
            && plugin.manifest.executable.as_ref().is_none_or(|exe| {
                fs::metadata(directory.join(exe)).is_ok_and(|file| file.is_file() && file.len() > 0)
            })
    })
}
fn automatic_source(source: &Path, destination: &Path) -> bool {
    let Ok(incoming) = load_plugin_manifest(source) else {
        return false;
    };
    let Some(incoming) = release_version(&incoming.version) else {
        return false;
    };
    match load_plugin_manifest(destination) {
        Ok(current) => release_version(&current.version).is_some_and(|current| incoming >= current),
        Err(_) => true,
    }
}
#[cfg(test)]
pub fn installed_issues(exe_dir: &Path, paths: &Paths) -> Result<Vec<String>> {
    let mut issues = vec![];
    for id in IDS {
        let target = paths.plugins.join(id);
        if expected(paths, id)?
            && !healthy(&target, id)
            && automatic_source(&exe_dir.join("plugins").join(id), &target)
        {
            issues.push(format!("已安装插件 {id} 不完整"));
        }
    }
    Ok(issues)
}
pub fn install(source: &Path, paths: &Paths) -> Result<Manifest> {
    let manifest = install_plugin(source, &paths.plugins)?;
    write_json(
        &receipt_path(paths, &manifest.id),
        &Receipt {
            package: "local".into(),
            ..Receipt::default()
        },
    )?;
    if IDS.contains(&manifest.id.as_str()) {
        let tombstone = removed(paths, &manifest.id);
        if tombstone.exists() {
            fs::remove_file(tombstone).map_err(|e| e.to_string())?;
        }
        remember(paths, &manifest.id, true)?;
    }
    Ok(manifest)
}
pub fn uninstall(paths: &Paths, id: &str) -> Result<()> {
    if !valid_id(id) {
        return Err("无效的插件 ID".into());
    }
    recover(paths, id)?;
    let tombstone = removed(paths, id);
    let existed = tombstone.exists();
    fs::write(&tombstone, b"1").map_err(|e| e.to_string())?;
    if let Err(error) = uninstall_plugin(&paths.plugins, id) {
        if !existed {
            let _ = fs::remove_file(tombstone);
        }
        return Err(error);
    }
    write_json(&receipt_path(paths, id), &Receipt::default())?;
    remember(paths, id, false)
}

// The receipt binds an installed directory to files we have actually installed.
// Absence of a receipt never gives a numeric version authority over a local plugin.
#[derive(Clone, Default, Debug, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct Receipt {
    pub version: String,
    pub manifest: String,
    pub binary: String,
    pub package: String,
}
fn receipt_path(paths: &Paths, id: &str) -> std::path::PathBuf {
    paths.root.join(format!("plugin-install-{id}.json"))
}
pub fn receipt(paths: &Paths, id: &str) -> Result<Receipt> {
    read_json(&receipt_path(paths, id))
}
fn digest(path: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    std::io::copy(
        &mut fs::File::open(path).map_err(|e| e.to_string())?,
        &mut h,
    )
    .map_err(|e| e.to_string())?;
    Ok(format!("{:x}", h.finalize()))
}
fn identify(dir: &Path, id: &str, package: &str) -> Result<Receipt> {
    let p = load_plugin(dir)?;
    if p.manifest.id != id {
        return Err("插件身份不匹配".into());
    }
    Ok(Receipt {
        version: p.manifest.version,
        manifest: digest(&dir.join("plugin.json"))?,
        binary: match p.manifest.executable {
            Some(name) => digest(&dir.join(name))?,
            None => String::new(),
        },
        package: package.to_string(),
    })
}
pub fn managed(paths: &Paths, id: &str) -> Result<bool> {
    let dir = paths.plugins.join(id);
    let old = receipt(paths, id)?;
    if old.version.is_empty() {
        return Ok(false);
    }
    if !dir.exists() {
        return Ok(true);
    }
    if let Ok(actual) = identify(&dir, id, &old.package) {
        return Ok(old == actual);
    }
    // One component may need repair; do not replace a different local manifest.
    if let Ok(m) = load_plugin_manifest(&dir) {
        return Ok(m.id == id && digest(&dir.join("plugin.json"))? == old.manifest);
    }
    Ok(!old.binary.is_empty()
        && fs::read_dir(dir)
            .map_err(|e| e.to_string())?
            .flatten()
            .any(|e| {
                e.file_type().is_ok_and(|t| t.is_file())
                    && e.path().extension().is_some_and(|s| s == "exe")
                    && digest(&e.path()).ok().as_ref() == Some(&old.binary)
            }))
}

fn legacy_recover(paths: &Paths, id: &str) -> Result<()> {
    let dest = paths.plugins.join(id);
    if dest.exists() || removed(paths, id).exists() {
        return Ok(());
    }
    let prefix = format!(".bundled-backup-{id}");
    let backups: Vec<_> = fs::read_dir(&paths.plugins)
        .map_err(|e| e.to_string())?
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let Some(suffix) = name.to_str().and_then(|s| s.strip_prefix(&prefix)) else {
                return false;
            };
            let valid = suffix.is_empty()
                || suffix
                    .strip_prefix('-')
                    .and_then(|s| s.split_once('-'))
                    .is_some_and(|(pid, time)| {
                        pid.parse::<u32>().is_ok() && time.parse::<u64>().is_ok()
                    });
            valid && healthy(&entry.path(), id)
        })
        .collect();
    match backups.as_slice() {
        [] => Ok(()),
        [only] => fs::rename(only.path(), dest).map_err(|e| e.to_string()),
        _ => Err(format!("{id} 有多份未完成的旧备份，已保留待核对")),
    }
}

// All paths are derived from a validated ID. A transaction never supplies paths.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Swap {
    next: Receipt,
    existed: bool,
}
fn recover(paths: &Paths, id: &str) -> Result<()> {
    let record = paths.root.join(format!("plugin-swap-{id}.json"));
    if !record.exists() {
        return Ok(());
    }
    let tx: Swap = read_json(&record)?;
    let dest = paths.plugins.join(id);
    let backup = paths.plugins.join(format!(".previous-{id}"));
    let committed = receipt(paths, id)? == tx.next
        && identify(&dest, id, &tx.next.package).is_ok_and(|x| x == tx.next);
    if committed {
        if backup.exists() {
            fs::remove_dir_all(backup).map_err(|e| e.to_string())?;
        }
    } else if backup.exists() || !tx.existed {
        if dest.exists() {
            if identify(&dest, id, &tx.next.package)? != tx.next {
                return Err(format!("{id} 切换期间目标已变化，保留备份"));
            }
            fs::remove_dir_all(&dest).map_err(|e| e.to_string())?;
        }
        if tx.existed {
            fs::rename(backup, dest).map_err(|e| e.to_string())?;
        }
    }
    fs::remove_file(record).map_err(|e| e.to_string())
}
pub fn activate(paths: &Paths, id: &str, dir: &Path, package: &str) -> Result<()> {
    let next = identify(dir, id, package)?;
    recover(paths, id)?;
    let dest = paths.plugins.join(id);
    let backup = paths.plugins.join(format!(".previous-{id}"));
    if backup.exists() {
        return Err(format!("{id} 备份目录被占用"));
    }
    let record = paths.root.join(format!("plugin-swap-{id}.json"));
    let tx = Swap {
        existed: dest.exists(),
        next,
    };
    write_json(&record, &tx)?;
    let result = (|| -> Result<()> {
        if tx.existed {
            fs::rename(&dest, &backup).map_err(|e| format!("{id} 暂时无法切换：{e}"))?;
        }
        fs::rename(dir, &dest).map_err(|e| e.to_string())?;
        if identify(&dest, id, package)? != tx.next {
            return Err("插件落盘校验失败".into());
        }
        write_json(&receipt_path(paths, id), &tx.next)
    })();
    recover(paths, id)?;
    result
}
fn upgrade(source: &Path, paths: &Paths, id: &str) -> Result<()> {
    let staging = paths.plugins.join(format!(
        ".bundled-stage-{id}-{}-{}",
        std::process::id(),
        now()
    ));
    fs::create_dir(&staging).map_err(|e| e.to_string())?;
    let result = (|| {
        let m = install_plugin(source, &staging)?;
        if m.id != id {
            return Err("插件 ID 不匹配".into());
        }
        activate(paths, id, &staging.join(id), "offline")
    })();
    let _ = fs::remove_dir_all(staging);
    result
}
pub fn sync(exe_dir: &Path, paths: &Paths) -> Result<()> {
    retire_uninstaller(paths)?;
    let mut errors = Vec::new();
    for entry in fs::read_dir(&paths.root)
        .map_err(|e| e.to_string())?
        .flatten()
    {
        let name = entry.file_name();
        if let Some(id) = name
            .to_str()
            .and_then(|s| s.strip_prefix("plugin-swap-"))
            .and_then(|s| s.strip_suffix(".json"))
            && !IDS.contains(&id)
            && valid_id(id)
            && let Err(e) = recover(paths, id)
        {
            errors.push(e);
        }
    }
    for id in IDS {
        if let Err(error) = sync_one(exe_dir, paths, id) {
            errors.push(format!("{id}：{error}"))
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("；"))
    }
}
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}
fn sync_one(exe_dir: &Path, paths: &Paths, id: &str) -> Result<()> {
    recover(paths, id)?;
    legacy_recover(paths, id)?;
    let dest = paths.plugins.join(id);
    if !dest.exists() && marker(paths, id).exists() && !journal(paths)?.contains_key(id) {
        fs::write(removed(paths, id), b"1").map_err(|e| e.to_string())?;
        remember(paths, id, false)?;
    }
    if !expected(paths, id)? {
        return Ok(());
    }
    if dest.exists()
        && receipt(paths, id)?.package.is_empty()
        && let Ok(old) = identify(&dest, id, "legacy")
        && include_str!("legacy-plugins.txt").lines().any(|line| {
            line.split_whitespace()
                .skip(1)
                .eq([id, old.manifest.as_str(), old.binary.as_str()])
        })
    {
        write_json(&receipt_path(paths, id), &old)?;
    }
    let source = exe_dir.join("plugins").join(id);
    if !source.exists() {
        return Ok(());
    }
    let incoming = load_plugin(&source)?.manifest;
    if incoming.id != id {
        return Err("随包插件 ID 不匹配".into());
    }
    let old = receipt(paths, id)?;
    if dest.exists() && old.version.is_empty() {
        // Legacy copies with the exact offline files may be adopted, never
        // guess provenance from a matching ID or semantic version alone.
        if old.package != "local"
            && identify(&dest, id, "offline").ok() == Some(identify(&source, id, "offline")?)
        {
            write_json(&receipt_path(paths, id), &identify(&source, id, "offline")?)?;
        }
    } else if (old.package.is_empty() || old.package == "offline")
        && (old.version.is_empty() || managed(paths, id)?)
        && (old.version.is_empty()
            || release_version(&incoming.version) > release_version(&old.version)
            || (incoming.version == old.version && !healthy(&dest, id)))
        && automatic_source(&source, &dest)
    {
        upgrade(&source, paths, id)?;
    }
    if dest.exists() {
        remember(paths, id, true)?;
        if !marker(paths, id).exists() {
            fs::write(marker(paths, id), b"1").map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn retire_uninstaller(paths: &Paths) -> Result<()> {
    let directory = paths.plugins.join("uninstaller");
    if !directory.exists() {
        return Ok(());
    }
    let Ok(manifest) = load_plugin_manifest(&directory) else {
        return Ok(());
    };
    let legacy = manifest.id == "uninstaller"
        && manifest.runtime == Runtime::Interactive
        && manifest.executable.as_deref() == Some("ptools-uninstaller.exe")
        && release_version(&manifest.version).is_some_and(|version| version <= [0, 1, 1]);
    if legacy {
        // Clear cached actions before deletion, so failures can retry on next startup.
        let mut cache: Cache = read_json(&paths.cache())?;
        if cache.plugins.remove("uninstaller").is_some() {
            write_json(&paths.cache(), &cache)?;
        }
        // Manifest loading validates the logical directory and rejects reparse points.
        // Keep user data and preferences; remove only the retired first-party program.
        fs::remove_dir_all(&directory).map_err(|error| format!("无法移除旧卸载插件：{error}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> (std::path::PathBuf, Paths) {
        let root = std::env::temp_dir().join(format!(
            "ptools-bundled-{}-{}-{name}",
            std::process::id(),
            now()
        ));
        let paths = Paths::resolve(&root, false, Some(root.join("data"))).unwrap();
        (root, paths)
    }
    fn bundle(root: &Path, version: &str, payload: &[u8]) {
        let directory = root.join("plugins/capture");
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("plugin.json"), serde_json::to_vec(&serde_json::json!({
            "schema_version":2, "id":"capture", "name":"截图", "version":version,
            "runtime":"interactive", "executable":"tool.exe", "actions":[{"id":"open","title":"截图"}]
        })).unwrap()).unwrap();
        fs::write(directory.join("tool.exe"), payload).unwrap();
    }

    #[test]
    fn upgrades_old_install_preserving_data_and_disabled_state() {
        let (root, paths) = fixture("upgrade");
        bundle(&root, "0.1.0", b"old tool");
        sync(&root, &paths).unwrap();
        let data = paths.root.join("plugin-data/capture");
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("settings.json"), b"user preferences").unwrap();
        fs::write(data.join("history.json"), b"user history").unwrap();
        let mut settings = Settings::default();
        settings.disabled_plugins.insert("capture".into());
        settings.usage.insert(
            "capture:open".into(),
            Usage {
                count: 7,
                last_used: 12,
            },
        );
        write_json(&paths.settings(), &settings).unwrap();
        let before = fs::read(paths.settings()).unwrap();
        bundle(&root, "0.1.1", b"new themed tool");
        sync(&root, &paths).unwrap();
        assert_eq!(
            fs::read(paths.plugins.join("capture/tool.exe")).unwrap(),
            b"new themed tool"
        );
        assert_eq!(fs::read(paths.settings()).unwrap(), before);
        assert_eq!(
            fs::read(data.join("settings.json")).unwrap(),
            b"user preferences"
        );
        assert_eq!(
            fs::read(data.join("history.json")).unwrap(),
            b"user history"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn retires_only_legacy_uninstaller_and_preserves_user_data_and_preferences() {
        let (root, paths) = fixture("retired-uninstaller");
        let directory = paths.plugins.join("uninstaller");
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("plugin.json"), serde_json::to_vec(&serde_json::json!({
            "schema_version":2, "id":"uninstaller", "name":"软件卸载", "version":"0.1.1",
            "runtime":"interactive", "executable":"ptools-uninstaller.exe", "actions":[{"id":"open", "title":"软件卸载"}]
        })).unwrap()).unwrap();
        fs::write(directory.join("ptools-uninstaller.exe"), b"legacy tool").unwrap();
        let data = paths.root.join("plugin-data/uninstaller");
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("history.json"), b"retained legacy data").unwrap();
        let mut settings = Settings::default();
        settings.disabled_plugins.insert("uninstaller".into());
        write_json(&paths.settings(), &settings).unwrap();
        let before = fs::read(paths.settings()).unwrap();
        let mut cache = Cache::default();
        cache.plugins.insert(
            "uninstaller".into(),
            vec![Entry {
                id: "open".into(),
                title: "软件卸载".into(),
                subtitle: String::new(),
                keywords: vec![],
                target: Target::Plugin {
                    action: "open".into(),
                },
            }],
        );
        write_json(&paths.cache(), &cache).unwrap();
        // A failed cache update must leave the plugin identifiable for a retry.
        let cache_before = fs::read(paths.cache()).unwrap();
        let blocked_backup = paths.cache().with_extension("json.bak");
        fs::create_dir(&blocked_backup).unwrap();
        assert!(sync(&root, &paths).is_err());
        assert!(directory.exists());
        assert_eq!(fs::read(paths.cache()).unwrap(), cache_before);
        fs::remove_dir(blocked_backup).unwrap();
        // Retirement also works if the old executable was already removed.
        fs::remove_file(directory.join("ptools-uninstaller.exe")).unwrap();
        sync(&root, &paths).unwrap();
        assert!(!directory.exists());
        assert!(
            !read_json::<Cache>(&paths.cache())
                .unwrap()
                .plugins
                .contains_key("uninstaller")
        );
        assert_eq!(fs::read(paths.settings()).unwrap(), before);
        assert_eq!(
            fs::read(data.join("history.json")).unwrap(),
            b"retained legacy data"
        );
        // A user-supplied plugin with the same ID is not the retired native program.
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("plugin.json"), serde_json::to_vec(&serde_json::json!({
            "schema_version":1, "id":"uninstaller", "name":"自定义卸载入口", "version":"0.1.1",
            "runtime":"config", "entries":[{"id":"open", "title":"我的工具", "target":{"kind":"url", "url":"https://example.com"}}]
        })).unwrap()).unwrap();
        sync(&root, &paths).unwrap();
        assert!(directory.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn repairs_partial_and_missing_expected_plugin_without_touching_data() {
        let (root, paths) = fixture("repair-missing");
        bundle(&root, "0.3.4", b"official");
        sync(&root, &paths).unwrap();
        let private = paths.root.join("plugin-data/capture");
        fs::create_dir_all(&private).unwrap();
        fs::write(private.join("history.json"), b"preserve history").unwrap();
        let mut settings = Settings::default();
        settings.disabled_plugins.insert("capture".into());
        write_json(&paths.settings(), &settings).unwrap();
        let before = fs::read(paths.settings()).unwrap();
        fs::remove_file(paths.plugins.join("capture/tool.exe")).unwrap();
        assert_eq!(installed_issues(&root, &paths).unwrap().len(), 1);
        sync(&root, &paths).unwrap();
        assert_eq!(
            fs::read(paths.plugins.join("capture/tool.exe")).unwrap(),
            b"official"
        );
        fs::remove_dir_all(paths.plugins.join("capture")).unwrap();
        sync(&root, &paths).unwrap();
        assert!(healthy(&paths.plugins.join("capture"), "capture"));
        fs::write(paths.plugins.join("capture/plugin.json"), b"broken json").unwrap();
        sync(&root, &paths).unwrap();
        assert!(healthy(&paths.plugins.join("capture"), "capture"));
        assert_eq!(
            fs::read(private.join("history.json")).unwrap(),
            b"preserve history"
        );
        assert_eq!(fs::read(paths.settings()).unwrap(), before);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn legacy_uninstall_is_conservative_and_explicit_reinstall_clears_optout() {
        let (root, paths) = fixture("legacy-optout");
        bundle(&root, "0.3.4", b"official");
        fs::write(marker(&paths, "capture"), b"1").unwrap();
        sync(&root, &paths).unwrap();
        assert!(!paths.plugins.join("capture").exists());
        assert!(removed(&paths, "capture").exists());
        install(&root.join("plugins/capture"), &paths).unwrap();
        assert!(!removed(&paths, "capture").exists());
        uninstall(&paths, "capture").unwrap();
        fs::remove_file(paths.root.join("bundled-state.json")).unwrap();
        let bak = paths.root.join("bundled-state.json.bak");
        if bak.exists() {
            fs::remove_file(bak).unwrap();
        }
        sync(&root, &paths).unwrap();
        assert!(!paths.plugins.join("capture").exists());
        assert!(!expected(&paths, "capture").unwrap());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn broken_newer_or_custom_plugins_are_not_overwritten() {
        let (root, paths) = fixture("custom-repair");
        bundle(&root, "0.3.4", b"official");
        sync(&root, &paths).unwrap();
        for version in ["99.0.0", "custom"] {
            let file = paths.plugins.join("capture/plugin.json");
            let mut manifest: serde_json::Value =
                serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
            manifest["version"] = version.into();
            fs::write(&file, serde_json::to_vec(&manifest).unwrap()).unwrap();
            let exe = paths.plugins.join("capture/tool.exe");
            if exe.exists() {
                fs::remove_file(&exe).unwrap();
            }
            sync(&root, &paths).unwrap();
            assert!(!exe.exists());
            assert!(installed_issues(&root, &paths).unwrap().is_empty());
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn never_reinstalls_removed_plugin_or_downgrades_newer_plugin() {
        let (root, paths) = fixture("removed");
        bundle(&root, "0.1.0", b"old");
        sync(&root, &paths).unwrap();
        uninstall(&paths, "capture").unwrap();
        bundle(&root, "0.1.1", b"new");
        sync(&root, &paths).unwrap();
        assert!(!paths.plugins.join("capture").exists());
        bundle(&root, "0.2.0", b"newer installed");
        install_plugin(&root.join("plugins/capture"), &paths.plugins).unwrap();
        bundle(&root, "0.1.1", b"older bundle");
        sync(&root, &paths).unwrap();
        assert_eq!(
            fs::read(paths.plugins.join("capture/tool.exe")).unwrap(),
            b"newer installed"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn invalid_upgrade_keeps_old_plugin_and_interrupted_swap_recovers() {
        let (root, paths) = fixture("recovery");
        bundle(&root, "0.1.0", b"old");
        sync(&root, &paths).unwrap();
        bundle(&root, "0.1.1", b"new");
        fs::remove_file(root.join("plugins/capture/tool.exe")).unwrap();
        assert!(sync(&root, &paths).is_err());
        assert_eq!(
            fs::read(paths.plugins.join("capture/tool.exe")).unwrap(),
            b"old"
        );
        bundle(&root, "0.1.0", b"old bundle");
        fs::rename(
            paths.plugins.join("capture"),
            paths.plugins.join(".bundled-backup-capture"),
        )
        .unwrap();
        sync(&root, &paths).unwrap();
        assert_eq!(
            fs::read(paths.plugins.join("capture/tool.exe")).unwrap(),
            b"old"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn restores_real_backup_name_before_consulting_offline_bundle() {
        for present in [true, false] {
            let (root, paths) = fixture("swap-suffix");
            bundle(&root, "0.1.0", b"original");
            sync(&root, &paths).unwrap();
            fs::rename(
                paths.plugins.join("capture"),
                paths.plugins.join(".bundled-backup-capture-123-1798761600"),
            )
            .unwrap();
            if present {
                bundle(&root, "0.1.0", b"replacement");
            } else {
                fs::remove_dir_all(root.join("plugins")).unwrap();
            }
            sync(&root, &paths).unwrap();
            assert_eq!(
                fs::read(paths.plugins.join("capture/tool.exe")).unwrap(),
                b"original"
            );
            fs::remove_dir_all(root).unwrap();
        }
    }
    #[test]
    fn empty_executable_never_replaces_good_install() {
        let (root, paths) = fixture("empty-exe");
        bundle(&root, "0.1.0", b"working");
        sync(&root, &paths).unwrap();
        bundle(&root, "0.1.1", b"");
        let _ = sync(&root, &paths);
        assert_eq!(
            fs::read(paths.plugins.join("capture/tool.exe")).unwrap(),
            b"working"
        );
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn damaged_first_bundle_does_not_block_second() {
        let (root, paths) = fixture("bad-first");
        bundle(&root, "0.1.0", b"working");
        fs::create_dir_all(root.join("plugins/applications")).unwrap();
        assert!(sync(&root, &paths).is_err());
        assert!(healthy(&paths.plugins.join("capture"), "capture"));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn local_numeric_build_keeps_ownership() {
        let (root, paths) = fixture("local-numeric");
        bundle(&root, "0.1.0", b"local");
        install(&root.join("plugins/capture"), &paths).unwrap();
        bundle(&root, "0.1.1", b"official");
        sync(&root, &paths).unwrap();
        assert_eq!(
            fs::read(paths.plugins.join("capture/tool.exe")).unwrap(),
            b"local"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn transaction_recovers_before_and_after_receipt_commit() {
        for committed in [false, true] {
            let (root, paths) = fixture("receipt-recovery");
            bundle(&root, "0.1.0", b"working");
            sync(&root, &paths).unwrap();
            let target = paths.plugins.join("capture");
            let backup = paths.plugins.join(".previous-capture");
            fs::rename(&target, &backup).unwrap();
            bundle(&root, "0.2.0", b"new");
            fs::rename(root.join("plugins/capture"), &target).unwrap();
            let tx = Swap {
                existed: true,
                next: identify(&target, "capture", "fixture").unwrap(),
            };
            let record = paths.root.join("plugin-swap-capture.json");
            write_json(&record, &tx).unwrap();
            if committed {
                write_json(&receipt_path(&paths, "capture"), &tx.next).unwrap()
            }
            sync(&root, &paths).unwrap();
            sync(&root, &paths).unwrap();
            assert!(!backup.exists() && !record.exists());
            assert_eq!(
                fs::read_to_string(target.join("tool.exe")).unwrap(),
                if committed { "new" } else { "working" }
            );
            fs::remove_dir_all(root).unwrap();
        }
    }
    #[test]
    fn two_legacy_backups_are_preserved() {
        let (root, paths) = fixture("multiple-backups");
        for pid in [101, 202] {
            bundle(&root, "0.1.0", b"old");
            fs::rename(
                root.join("plugins/capture"),
                paths
                    .plugins
                    .join(format!(".bundled-backup-capture-{pid}-123")),
            )
            .unwrap();
        }
        assert!(sync(&root, &paths).is_err());
        assert!(!paths.plugins.join("capture").exists());
        assert_eq!(fs::read_dir(&paths.plugins).unwrap().count(), 2);
        fs::remove_dir_all(root).unwrap();
    }
}
