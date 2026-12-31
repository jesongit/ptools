//! Owned update work only; never traverses data, unknown files or reparse points.
use super::*;
use std::{
    io,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    sync::Mutex,
};

static LOCK: Mutex<()> = Mutex::new(());

fn plain(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_attributes() & 0x400 == 0)
}

fn home(target: &Path) -> Result<PathBuf> {
    let path = target.join(".ptools");
    if !path.exists() {
        fs::create_dir(&path).map_err(|e| e.to_string())?;
    }
    if !plain(&path) || !path.is_dir() {
        return Err("更新目录 .ptools 不允许链接或普通文件".into());
    }
    Ok(path)
}

pub(super) fn create_work(target: &Path) -> Result<PathBuf> {
    let work = home(target)?.join(format!("update-{}-{}", now(), std::process::id()));
    fs::create_dir(&work)
        .map_err(|e| format!("程序目录不可写，请将 ptools 移到有写入权限的目录：{e}"))?;
    Ok(work)
}

pub(super) fn valid_work(work: &Path, target: &Path) -> bool {
    let Some(name) = work.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    plain(work)
        && ((work.parent() == Some(target) && name.starts_with(".ptools-update-"))
            || (work.parent() == Some(target.join(".ptools").as_path())
                && plain(&target.join(".ptools"))
                && (name.starts_with("update-") || name == "backup")))
}

fn tree(path: &Path, prefix: &str) -> bool {
    let Ok(entries) = fs::read_dir(path) else {
        return false;
    };
    entries.into_iter().all(|entry| {
        let Ok(entry) = entry else { return false };
        let name = entry.file_name().to_string_lossy().into_owned();
        let relative = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if !plain(&entry.path()) {
            return false;
        }
        if entry.path().is_dir() {
            matches!(
                relative.as_str(),
                "plugins" | "plugins/applications" | "plugins/capture"
            ) && tree(&entry.path(), &relative)
        } else {
            safe_file(&relative).is_ok()
        }
    })
}

fn contents(work: &Path) -> bool {
    let Ok(entries) = fs::read_dir(work) else {
        return false;
    };
    entries.into_iter().all(|entry| {
        let Ok(entry) = entry else { return false };
        if !plain(&entry.path()) {
            return false;
        }
        match entry.file_name().to_str() {
            Some("plan.json" | "update-helper.exe") => entry.path().is_file(),
            Some("old" | "new") => entry.path().is_dir() && tree(&entry.path(), ""),
            _ => false,
        }
    })
}

fn idle(work: &Path) -> bool {
    let helper = work.join("update-helper.exe");
    !helper.exists()
        || fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(helper)
            .is_ok()
}

fn candidate(work: &Path, target: &Path) -> Option<std::time::SystemTime> {
    if !valid_work(work, target) || !contents(work) || !idle(work) {
        return None;
    }
    let file = work.join("plan.json");
    let metadata = fs::metadata(&file).ok()?;
    if metadata.len() > 128 * 1024 {
        return None;
    }
    let plan: Plan = serde_json::from_slice(&fs::read(&file).ok()?).ok()?;
    if plan.target.canonicalize().ok()? != target
        || version(&plan.version).ok()? > version(env!("CARGO_PKG_VERSION")).ok()?
        || plan.files.is_empty()
        || plan.files.iter().any(|file| safe_file(file).is_err())
        || !fs::metadata(work.join("old/ptools.exe")).is_ok_and(|m| m.is_file() && m.len() > 0)
    {
        return None;
    }
    metadata.modified().ok()
}

// Called only after resolving/validating the exact target below. Recheck all
// descendants immediately before removal; unknown or linked content is retained.
fn discard(work: &Path, target: &Path) -> io::Result<()> {
    if !valid_work(work, target) || !contents(work) || !idle(work) {
        return Err(io::Error::other("更新目录归属不明或仍被占用，保留原目录"));
    }
    fs::remove_dir_all(work)
}

pub(super) struct Pending<'a> {
    path: &'a Path,
    keep: bool,
}
impl<'a> Pending<'a> {
    pub(super) fn new(path: &'a Path) -> Self {
        Self { path, keep: false }
    }
    pub(super) fn keep(&mut self) {
        self.keep = true;
    }
}
impl Drop for Pending<'_> {
    fn drop(&mut self) {
        if !self.keep
            && let Some(target) = self.path.parent().and_then(Path::parent)
        {
            let _ = discard(self.path, target);
        }
    }
}

pub(super) fn cleanup(target: &Path) {
    let Ok(_lock) = LOCK.try_lock() else { return };
    let Ok(target) = target.canonicalize() else {
        return;
    };
    // A damaged install still needs its backups for recovery.
    let host = std::env::current_exe()
        .ok()
        .filter(|p| p.parent().and_then(|d| d.canonicalize().ok()).as_ref() == Some(&target))
        .unwrap_or_else(|| target.join("ptools.exe"));
    if !fs::metadata(host).is_ok_and(|m| m.is_file() && m.len() > 0) {
        return;
    }
    let Ok(root) = home(&target) else { return };
    let mut candidates = vec![];
    for parent in [&target, &root] {
        let Ok(entries) = fs::read_dir(parent) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(time) = candidate(&path, &target) {
                candidates.push((time, path));
            }
        }
    }
    candidates.sort();
    let Some((_, latest)) = candidates.pop() else {
        return;
    };
    let backup = root.join("backup");
    if latest != backup {
        if backup.exists()
            && (candidate(&backup, &target).is_none() || discard(&backup, &target).is_err())
        {
            return;
        }
        if fs::rename(&latest, &backup).is_err() {
            return;
        }
    }
    for (_, path) in candidates {
        if path != backup {
            let _ = discard(&path, &target);
        }
    }
    // Keep only the previous program and its plan, not the downloaded staging
    // tree or helper. The helper is closed before a candidate is accepted.
    if contents(&backup) && idle(&backup) {
        if backup.join("new").is_dir() {
            let _ = fs::remove_dir_all(backup.join("new"));
        }
        let _ = fs::remove_file(backup.join("update-helper.exe"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    static TESTS: Mutex<()> = Mutex::new(());
    fn fixture() -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "ptools-storage-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        for name in REQUIRED {
            let file = root.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, b"current").unwrap();
        }
        root.canonicalize().unwrap()
    }
    fn work(root: &Path, name: &str) -> PathBuf {
        let work = root.join(name);
        fs::create_dir_all(work.join("old")).unwrap();
        fs::write(work.join("old/ptools.exe"), b"previous").unwrap();
        fs::write(work.join("update-helper.exe"), b"fixture").unwrap();
        let plan = Plan {
            parent: 0,
            executable: String::new(),
            digest: String::new(),
            target: root.into(),
            data: root.join("data"),
            files: vec!["ptools.exe".into()],
            version: env!("CARGO_PKG_VERSION").into(),
            repair: false,
        };
        fs::write(work.join("plan.json"), serde_json::to_vec(&plan).unwrap()).unwrap();
        work
    }
    #[test]
    fn consolidates_owned_legacy_and_nested_work_but_preserves_unknown_data() {
        let _serial = TESTS.lock().unwrap();
        let root = fixture();
        fs::remove_dir_all(root.join("plugins")).unwrap();
        let first = work(&root, ".ptools-update-1-1");
        std::thread::sleep(Duration::from_millis(20));
        let newest = work(&root, ".ptools/update-2-1");
        let unknown = work(&root, ".ptools-update-unknown");
        fs::write(unknown.join("personal.txt"), b"keep").unwrap();
        fs::create_dir(root.join("data")).unwrap();
        fs::write(root.join("data/history"), b"keep").unwrap();
        cleanup(&root);
        assert!(!first.exists() && !newest.exists());
        assert_eq!(
            fs::read(root.join(".ptools/backup/old/ptools.exe")).unwrap(),
            b"previous"
        );
        assert!(!root.join(".ptools/backup/update-helper.exe").exists());
        assert_eq!(fs::read(unknown.join("personal.txt")).unwrap(), b"keep");
        assert_eq!(fs::read(root.join("data/history")).unwrap(), b"keep");
        assert!(root.starts_with(std::env::temp_dir().canonicalize().unwrap()));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn locked_helper_is_untouched_and_pending_failure_is_cleaned() {
        let _serial = TESTS.lock().unwrap();
        let root = fixture();
        let active = work(&root, ".ptools-update-active");
        let held = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(active.join("update-helper.exe"))
            .unwrap();
        cleanup(&root);
        assert!(active.join("old/ptools.exe").exists());
        drop(held);
        let pending = create_work(&root).unwrap();
        {
            let _guard = Pending::new(&pending);
            fs::create_dir(pending.join("new")).unwrap();
        }
        assert!(!pending.exists());
        cleanup(&root);
        assert!(!active.exists());
        assert!(root.starts_with(std::env::temp_dir().canonicalize().unwrap()));
        fs::remove_dir_all(root).unwrap();
    }
}
