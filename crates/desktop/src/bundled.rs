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

const IDS: [&str; 2] = ["applications", "capture"];
fn marker(paths: &Paths, id: &str) -> std::path::PathBuf {
    paths.root.join(if id == "applications" {
        "initialized".into()
    } else {
        format!("initialized-{id}")
    })
}
fn removed(paths: &Paths, id: &str) -> std::path::PathBuf {
    paths.root.join(format!("removed-bundled-{id}"))
}
fn journal(paths: &Paths) -> Result<BTreeMap<String, bool>> {
    read_json(&paths.root.join("bundled-state.json"))
}
fn remember(paths: &Paths, id: &str, installed: bool) -> Result<()> {
    let mut state = journal(paths)?;
    if state.get(id) != Some(&installed) {
        state.insert(id.into(), installed);
        write_json(&paths.root.join("bundled-state.json"), &state)?;
    }
    Ok(())
}
pub fn expected(paths: &Paths, id: &str) -> Result<bool> {
    if paths.plugins.join(id).exists() {
        return Ok(true);
    }
    if removed(paths, id).exists() {
        return Ok(false);
    }
    Ok(journal(paths)?
        .get(id)
        .copied()
        .unwrap_or(!marker(paths, id).exists()))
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
    if !IDS.contains(&id) {
        return uninstall_plugin(&paths.plugins, id);
    }
    let tombstone = removed(paths, id);
    let existed = tombstone.exists();
    fs::write(&tombstone, b"1").map_err(|e| e.to_string())?;
    if let Err(error) = uninstall_plugin(&paths.plugins, id) {
        if !existed {
            let _ = fs::remove_file(tombstone);
        }
        return Err(error);
    }
    remember(paths, id, false)
}

fn upgrade(source: &Path, paths: &Paths, id: &str) -> Result<()> {
    let destination = paths.plugins.join(id);
    let backup = paths.plugins.join(format!(
        ".bundled-backup-{id}-{}-{}",
        std::process::id(),
        now()
    ));
    let staging = paths.plugins.join(format!(
        ".bundled-stage-{id}-{}-{}",
        std::process::id(),
        now()
    ));
    // Fully copy and validate before touching the installed plugin.
    let result = (|| {
        install_plugin(source, &staging)?;
        let existed = destination.exists();
        if existed {
            fs::rename(&destination, &backup)
                .map_err(|e| format!("无法更新 {id}，请关闭正在运行的工具后重试：{e}"))?;
        }
        if let Err(error) = fs::rename(staging.join(id), &destination) {
            if existed {
                fs::rename(&backup, &destination)
                    .map_err(|e| format!("{id} 更新失败：{error}；恢复失败：{e}"))?;
            }
            return Err(format!("{id} 更新失败，已恢复原插件：{error}"));
        }
        // A leftover backup is harmless and is cleaned on the next startup.
        let _ = fs::remove_dir_all(&backup);
        Ok(())
    })();
    let _ = fs::remove_dir_all(&staging);
    result
}

/// Call only when no host instance is using this data directory. Configuration,
/// cache and plugin-data are separate from the replaceable plugin programs.
pub fn sync(exe_dir: &Path, paths: &Paths) -> Result<()> {
    retire_uninstaller(paths)?;
    for id in IDS {
        // Migrate missing legacy installs conservatively: absence after initialization
        // may have been an intentional uninstall. New installs track expected presence.
        if !paths.plugins.join(id).exists()
            && marker(paths, id).exists()
            && !journal(paths)?.contains_key(id)
        {
            fs::write(removed(paths, id), b"1").map_err(|e| e.to_string())?;
            remember(paths, id, false)?;
        }
        let source = exe_dir.join("plugins").join(id);
        if !source.exists() {
            continue;
        }
        let bundled = load_plugin(&source)?;
        if bundled.manifest.id != id {
            return Err(format!("随包插件 {id} 的清单 ID 不匹配"));
        }
        let destination = paths.plugins.join(id);
        let backup = paths.plugins.join(format!(".bundled-backup-{id}"));
        if backup.exists() {
            if !destination.exists() && !removed(paths, id).exists() && healthy(&backup, id) {
                fs::rename(&backup, &destination).map_err(|e| e.to_string())?;
            } else if healthy(&destination, id) {
                fs::remove_dir_all(&backup).map_err(|e| e.to_string())?;
            }
        }
        let marker = paths.root.join(if id == "applications" {
            "initialized".to_owned()
        } else {
            format!("initialized-{id}")
        });
        if destination.exists() {
            let broken = !healthy(&destination, id);
            if broken && automatic_source(&source, &destination) {
                upgrade(&source, paths, id)?;
            } else if let Ok(installed) = load_plugin(&destination)
                && let (Some(incoming), Some(current)) = (
                    release_version(&bundled.manifest.version),
                    release_version(&installed.manifest.version),
                )
                && incoming > current
            {
                upgrade(&source, paths, id)?;
            }
            if healthy(&destination, id) && removed(paths, id).exists() {
                fs::remove_file(removed(paths, id)).map_err(|e| e.to_string())?;
            }
            remember(paths, id, true)?;
        } else if expected(paths, id)? {
            upgrade(&source, paths, id)?;
            remember(paths, id, true)?;
        }
        if !marker.exists() {
            fs::write(marker, b"1").map_err(|e| e.to_string())?;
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
}
