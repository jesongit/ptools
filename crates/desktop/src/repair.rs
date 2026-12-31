//! Startup repair reuses the authenticated single-file updater; plugin data is
//! never part of a replacement. A recent identical attempt prevents restart loops.
use ptools_core::{Paths, Result, Settings, now, read_json, write_json};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

pub const RETRY_SECONDS: u64 = 300;
#[derive(Default, Serialize, Deserialize)]
struct Attempt {
    version: String,
    issues: Vec<String>,
    at: u64,
}
pub fn issues(_exe_dir: &Path, _paths: &Paths) -> Result<Vec<String>> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(
        if fs::metadata(&exe).is_ok_and(|m| m.is_file() && m.len() > 0) {
            vec![]
        } else {
            vec!["主程序缺失或为空".to_string()]
        },
    )
}
pub fn recent(paths: &Paths, issues: &[String]) -> bool {
    read_json::<Attempt>(&paths.root.join("repair-attempt.json")).is_ok_and(|attempt| {
        attempt.version == env!("CARGO_PKG_VERSION")
            && attempt.issues == issues
            && now().saturating_sub(attempt.at) < RETRY_SECONDS
    })
}
pub fn mark_attempt(paths: &Paths, issues: Vec<String>) -> Result<()> {
    write_json(
        &paths.root.join("repair-attempt.json"),
        &Attempt {
            version: env!("CARGO_PKG_VERSION").into(),
            issues,
            at: now(),
        },
    )
}
pub fn prepare(paths: &Paths, settings: &Settings) -> Result<crate::updater::Prepared> {
    let check = crate::updater::check(settings, paths, true)?;
    let candidate = check
        .update
        .ok_or("分发平台没有同版本或更高版本的主程序，稍后自动重试")?;
    crate::updater::prepare_repair(&candidate, paths, settings)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_same_issue_is_cooled_down_but_expired_or_changed_issue_can_retry() {
        let root = std::env::temp_dir().join(format!(
            "ptools-repair-cooldown-{}-{}",
            std::process::id(),
            now()
        ));
        let paths = Paths::resolve(&root, true, None).unwrap();
        let issues = vec!["missing capture".into()];
        assert!(!recent(&paths, &issues));
        mark_attempt(&paths, issues.clone()).unwrap();
        assert!(recent(&paths, &issues));
        assert!(!recent(&paths, &["different".into()]));
        write_json(
            &paths.root.join("repair-attempt.json"),
            &Attempt {
                version: env!("CARGO_PKG_VERSION").into(),
                issues: issues.clone(),
                at: 0,
            },
        )
        .unwrap();
        assert!(!recent(&paths, &issues));
        assert!(root.starts_with(std::env::temp_dir()));
        fs::remove_dir_all(root).unwrap();
    }
}
