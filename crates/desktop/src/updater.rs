//! Signed single-executable updates. The installed directory stays stable, so shortcuts and
//! autostart keep working. Only release-owned files are replaced; data is separate.
use ptools_core::{Paths, Result, Settings, load_plugin, now};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
pub(crate) mod distributor;
mod storage;

pub fn cleanup(target: &Path) {
    storage::cleanup(target);
}

const MAX_PACKAGE: u64 = 128 * 1024 * 1024;
const MAX_EXPANDED: u64 = 512 * 1024 * 1024;
pub(super) const REQUIRED: &[&str] = &[
    "ptools.exe",
    "plugins/applications/plugin.json",
    "plugins/applications/ptools-applications.exe",
    "plugins/capture/plugin.json",
    "plugins/capture/ptools-capture.exe",
];

#[derive(Clone, Debug, Serialize)]
pub struct Candidate {
    pub version: String,
    pub source: String,
    pub api: String,
    pub package: String,
    pub checksum: String,
    pub filename: String,
    #[serde(skip)]
    mirrors: Option<distributor::Download>,
}

#[derive(Debug, Serialize)]
pub struct Check {
    pub update: Option<Candidate>,
    pub message: String,
}

pub(crate) fn version(text: &str) -> Result<[u64; 3]> {
    let value = text.strip_prefix('v').unwrap_or(text);
    let numbers = value
        .split('.')
        .map(|part| {
            if part.is_empty() || !part.bytes().all(|c| c.is_ascii_digit()) {
                return Err("版本必须为正式的 x.y.z".to_string());
            }
            part.parse::<u64>().map_err(|_| "版本号过大".to_string())
        })
        .collect::<Result<Vec<_>>>()?;
    numbers
        .try_into()
        .map_err(|_| "版本必须为正式的 x.y.z".into())
}

fn fetch_direct(url: &str, limit: u64, timeout: u64) -> Result<Vec<u8>> {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(timeout)))
        .timeout_connect(Some(Duration::from_secs(5)))
        .max_redirects(0)
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .new_agent();
    let mut response = agent
        .get(url)
        .header("User-Agent", "ptools-updater")
        .call()
        .map_err(|_| "无法连接分发节点".to_string())?;
    if response.status().as_u16() != 200 {
        return Err("分发节点未返回完整内容".into());
    }
    let mut bytes = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "更新下载中断，请重试")?;
    if bytes.len() as u64 > limit {
        return Err("更新文件超过大小限制".into());
    }
    Ok(bytes)
}

pub fn source_summary(settings: &Settings) -> String {
    if distributor::enabled(settings) {
        "Distributor · 签名分发节点".into()
    } else {
        "原自定义更新源已暂停，点击切换至官方分发".into()
    }
}
pub fn check(settings: &Settings, paths: &Paths, repair: bool) -> Result<Check> {
    if !distributor::enabled(settings) {
        return Err(source_summary(settings));
    }
    distributor::check(&paths.root, env!("CARGO_PKG_VERSION"), repair)
}
fn verify_checksum(bytes: &[u8], sums: &[u8], filename: &str) -> Result<()> {
    let text = std::str::from_utf8(sums).map_err(|_| "校验文件格式错误")?;
    let mut expected = None;
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        if let (Some(hash), Some(name), None) = (fields.next(), fields.next(), fields.next())
            && name.trim_start_matches('*') == filename
        {
            if expected.is_some()
                || hash.len() != 64
                || !hash.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err("校验文件内容错误".into());
            }
            expected = Some(hash.to_ascii_lowercase());
        }
    }
    let expected = expected.ok_or("校验文件未包含所需文件")?;
    if format!("{:x}", Sha256::digest(bytes)) != expected {
        return Err("软件包 SHA256 校验失败，请重试".into());
    }
    Ok(())
}

// An explicit file list protects portable data, user files, and the update helper
// itself. New release-owned files must be added here deliberately.
fn owned(name: &str) -> bool {
    REQUIRED.contains(&name)
        || matches!(
            name,
            "README.md"
                | "LICENSE"
                | "THIRD_PARTY_NOTICES.txt"
                | "plugin-development.md"
                | "native-tools.md"
                | "windows-launcher.md"
                | "quick-input.md"
                | "ui-style-guide.md"
                | "verification.md"
                | "updating.md"
                | "plugins/applications/THIRD_PARTY_NOTICES.txt"
                | "plugins/capture/THIRD_PARTY_NOTICES.txt"
        )
}

fn safe_file(name: &str) -> Result<&Path> {
    let path = Path::new(name);
    if !owned(name)
        || name.contains(['\\', ':'])
        || !path.components().all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(format!("软件包含有不允许的路径：{name}"));
    }
    Ok(path)
}

/// Exercise the actual updater's package policy without updating an installation.
pub fn verify_package(archive: &Path, stage: &Path) -> Result<()> {
    fs::create_dir(stage).map_err(|e| format!("无法创建独立校验目录：{e}"))?;
    let result = fs::read(archive)
        .map_err(|e| e.to_string())
        .and_then(|bytes| extract(bytes, stage));
    let cleanup = fs::remove_dir_all(stage).map_err(|e| e.to_string());
    result?;
    cleanup
}

fn extract(bytes: Vec<u8>, stage: &Path) -> Result<Vec<String>> {
    let mut archive =
        zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|_| "更新软件包不是有效 ZIP")?;
    if archive.len() > 100 {
        return Err("更新包文件过多".into());
    }
    let mut files = Vec::new();
    let mut total = 0u64;
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).map_err(|e| e.to_string())?;
        let name = file.name().to_owned();
        if file.is_dir() {
            if !matches!(
                name.as_str(),
                "plugins/" | "plugins/applications/" | "plugins/capture/"
            ) {
                return Err("更新包包含未知目录".into());
            }
            continue;
        }
        let relative = safe_file(&name)?;
        if file
            .unix_mode()
            .is_some_and(|mode| mode & 0o170000 == 0o120000)
        {
            return Err("更新包不能包含符号链接".into());
        }
        if files.iter().any(|n: &String| n.eq_ignore_ascii_case(&name)) {
            return Err("更新包包含重复路径".into());
        }
        total = total.checked_add(file.size()).ok_or("更新包过大")?;
        if total > MAX_EXPANDED {
            return Err("更新包解压后过大".into());
        }
        let destination = stage.join(relative);
        fs::create_dir_all(destination.parent().unwrap()).map_err(|e| e.to_string())?;
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&destination)
            .map_err(|e| e.to_string())?;
        let copied = std::io::copy(&mut file.by_ref().take(MAX_EXPANDED + 1), &mut output)
            .map_err(|e| e.to_string())?;
        if copied != file.size() {
            return Err("更新包文件大小不符".into());
        }
        output.sync_all().map_err(|e| e.to_string())?;
        files.push(name);
    }
    for required in REQUIRED {
        if !files.iter().any(|file| file == required) {
            return Err(format!("更新包缺少 {required}"));
        }
        if !fs::metadata(stage.join(required)).is_ok_and(|file| file.len() > 0) {
            return Err(format!("更新包必需文件为空：{required}"));
        }
    }
    for id in ["applications", "capture"] {
        let plugin = load_plugin(&stage.join("plugins").join(id))?;
        if plugin.manifest.id != id {
            return Err("更新插件 ID 不匹配".into());
        }
    }
    Ok(files)
}

#[derive(Serialize, Deserialize)]
struct Plan {
    parent: u32,
    #[serde(default)]
    executable: String,
    #[serde(default)]
    digest: String,
    target: PathBuf,
    data: PathBuf,
    files: Vec<String>,
    version: String,
    #[serde(default)]
    repair: bool,
}

pub struct Prepared {
    helper: PathBuf,
    plan: PathBuf,
}

impl Prepared {
    pub fn launch(self) -> Result<()> {
        use std::os::windows::process::CommandExt;
        Command::new(&self.helper)
            .arg("--apply-update")
            .arg(&self.plan)
            .creation_flags(0x08000000)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("无法启动更新助手：{e}"))?;
        Ok(())
    }
}

pub fn prepare(candidate: &Candidate, paths: &Paths, settings: &Settings) -> Result<Prepared> {
    prepare_mode(candidate, paths, settings, false)
}
pub fn prepare_repair(
    candidate: &Candidate,
    paths: &Paths,
    settings: &Settings,
) -> Result<Prepared> {
    prepare_mode(candidate, paths, settings, true)
}
fn prepare_mode(
    candidate: &Candidate,
    paths: &Paths,
    settings: &Settings,
    repair: bool,
) -> Result<Prepared> {
    if !allowed_version(&candidate.version, env!("CARGO_PKG_VERSION"), repair)? {
        return Err("不能降级或重复更新；同版本仅用于修复".into());
    }
    if !distributor::enabled(settings) {
        return Err(source_summary(settings));
    }
    let bytes = candidate
        .mirrors
        .as_ref()
        .ok_or("缺少签名下载记录")?
        .download()?;
    let chosen = candidate;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let target = exe
        .parent()
        .ok_or("程序目录不存在")?
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let work = storage::create_work(&target)?;
    let mut work_guard = storage::Pending::new(&work);
    let stage = work.join("new");
    fs::create_dir(&stage).map_err(|e| e.to_string())?;
    let files = vec![String::from("ptools.exe")];
    fs::write(stage.join("ptools.exe"), bytes).map_err(|e| e.to_string())?;
    let executable = exe
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("无效程序文件名")?;
    validate_target(&target, "ptools.exe", executable)?;
    // Check executable identity/version before asking the host to exit. --help
    // neither initializes plugins nor touches the user's real data directory.
    let mut child = hidden_command(&stage.join("ptools.exe"))
        .arg("--help")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("新版程序验证超时，已取消更新".into());
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    let mut output = Vec::new();
    child
        .stdout
        .take()
        .ok_or("无法读取版本")?
        .take(65536)
        .read_to_end(&mut output)
        .map_err(|e| e.to_string())?;
    if !status.success()
        || !String::from_utf8_lossy(&output).starts_with(&format!("ptools {} —", chosen.version))
    {
        return Err("更新程序的版本与 Release 不符".into());
    }
    let plan = work.join("plan.json");
    fs::write(
        &plan,
        serde_json::to_vec(&Plan {
            parent: std::process::id(),
            executable: executable.to_owned(),
            digest: chosen
                .mirrors
                .as_ref()
                .ok_or("缺少分发文件")?
                .package
                .sha256
                .clone(),
            target,
            data: paths.root.clone(),
            files,
            version: chosen.version.clone(),
            repair,
        })
        .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let helper = work.join("update-helper.exe");
    fs::copy(exe, &helper).map_err(|e| e.to_string())?;
    work_guard.keep();
    Ok(Prepared { helper, plan })
}

fn allowed_version(incoming: &str, current: &str, repair: bool) -> Result<bool> {
    let incoming = version(incoming)?;
    let current = version(current)?;
    Ok(incoming > current || (repair && incoming == current))
}

fn hidden_command(exe: &Path) -> Command {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new(exe);
    command.creation_flags(0x08000000).stdin(Stdio::null());
    command
}

fn validate_target(target: &Path, name: &str, actual: &str) -> Result<()> {
    safe_file(name)?;
    let relative = Path::new(actual);
    if actual != name
        && (name != "ptools.exe"
            || !actual.to_ascii_lowercase().ends_with(".exe")
            || actual.contains(['/', '\\', ':'])
            || relative.components().count() != 1)
    {
        return Err("主程序文件名无效".into());
    }
    let mut path = target.to_owned();
    for part in relative.components() {
        path.push(part.as_os_str());
        match fs::symlink_metadata(&path) {
            Ok(metadata) => {
                use std::os::windows::fs::MetadataExt;
                if metadata.file_attributes() & 0x400 != 0 {
                    return Err("不能通过链接路径更新程序".into());
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(())
}

fn actual_name<'a>(plan: &'a Plan, name: &'a str) -> &'a str {
    if name == "ptools.exe" && !plan.executable.is_empty() {
        &plan.executable
    } else {
        name
    }
}

fn replace(plan: &Plan, work: &Path) -> Result<()> {
    let backup = work.join("old");
    fs::create_dir_all(&backup).map_err(|e| e.to_string())?;
    let mut changed: Vec<(&str, bool)> = Vec::new();
    let result: Result<()> = (|| {
        for name in &plan.files {
            validate_target(&plan.target, name, actual_name(plan, name))?;
            let target = plan.target.join(actual_name(plan, name));
            let old = backup.join(name);
            fs::create_dir_all(target.parent().unwrap()).map_err(|e| e.to_string())?;
            fs::create_dir_all(old.parent().unwrap()).map_err(|e| e.to_string())?;
            let existed = target.exists();
            if existed {
                fs::rename(&target, &old)
                    .map_err(|e| format!("无法替换 {name}，请关闭占用它的程序：{e}"))?;
            }
            changed.push((name, existed));
            fs::rename(work.join("new").join(name), &target).map_err(|e| e.to_string())?;
        }
        Ok(())
    })();
    if let Err(error) = result {
        let mut restore_errors = Vec::new();
        for (name, existed) in changed.into_iter().rev() {
            let target = plan.target.join(actual_name(plan, name));
            if target.exists()
                && let Err(e) = fs::remove_file(&target)
            {
                restore_errors.push(e.to_string());
                continue;
            }
            if existed && let Err(e) = fs::rename(backup.join(name), target) {
                restore_errors.push(e.to_string());
            }
        }
        return Err(if restore_errors.is_empty() {
            format!("{error}；已恢复旧版本")
        } else {
            format!(
                "{error}；部分文件恢复失败，备份位于 {}：{}",
                backup.display(),
                restore_errors.join("；")
            )
        });
    }
    Ok(())
}

pub fn confirm_startup(paths: &Paths) {
    let mut args = std::env::args();
    if args.any(|a| a == "--confirm-update")
        && let Some(token) = args.next()
        && token.len() <= 40
        && token.bytes().all(|b| b.is_ascii_digit() || b == b'-')
    {
        let _ = fs::write(
            paths.root.join(format!(".startup-{token}")),
            format!("{} {}", env!("CARGO_PKG_VERSION"), std::process::id()),
        );
    }
}

pub fn apply(path: &Path) -> Result<()> {
    let work = path
        .parent()
        .ok_or("更新计划路径无效")?
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let plan: Plan = serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let mut restart_old = false;
    let result: Result<()> = (|| {
        if !storage::valid_work(&work, &plan.target) {
            return Err("更新工作目录不匹配".into());
        }
        if !allowed_version(&plan.version, env!("CARGO_PKG_VERSION"), plan.repair)? {
            return Err("不能降级更新".into());
        }
        if plan.files != ["ptools.exe"] {
            return Err("单文件更新计划无效".into());
        }
        validate_target(&plan.target, "ptools.exe", &plan.executable)?;
        let file = work.join("new/ptools.exe");
        if format!(
            "{:x}",
            Sha256::digest(fs::read(file).map_err(|e| e.to_string())?)
        ) != plan.digest
        {
            return Err("暂存主程序校验失败".into());
        }
        unsafe {
            use windows_sys::Win32::{
                Foundation::CloseHandle,
                System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
            };
            let parent = OpenProcess(PROCESS_SYNCHRONIZE, 0, plan.parent);
            if !parent.is_null() {
                let result = WaitForSingleObject(parent, 60_000);
                CloseHandle(parent);
                if result != 0 {
                    return Err("旧程序尚未退出，取消更新".into());
                }
            }
        }
        let executable = plan.target.join(&plan.executable);
        // Only replace a copy of this updater's original host. An unrelated
        // ptools.exe in the same directory is not an update target.
        let helper = std::env::current_exe().map_err(|e| e.to_string())?;
        if fs::read(&executable).map_err(|e| e.to_string())?
            != fs::read(helper).map_err(|e| e.to_string())?
        {
            return Err("主程序已变化，取消替换".into());
        }
        restart_old = true;
        replace(&plan, &work)?;
        let token = format!("{}-{}", std::process::id(), now());
        let ack = plan.data.join(format!(".startup-{token}"));
        let started = (|| -> Result<()> {
            let mut child = hidden_command(&executable)
                .arg("--hidden")
                .arg("--data-dir")
                .arg(&plan.data)
                .arg("--confirm-update")
                .arg(&token)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| e.to_string())?;
            let deadline = std::time::Instant::now() + Duration::from_secs(45);
            loop {
                if child.try_wait().map_err(|e| e.to_string())?.is_some() {
                    return Err("新版主程序提前退出".into());
                }
                if fs::read_to_string(&ack)
                    .is_ok_and(|x| x == format!("{} {}", plan.version, child.id()))
                {
                    return Ok(());
                }
                if std::time::Instant::now() >= deadline {
                    child.kill().map_err(|e| e.to_string())?;
                    let _ = child.wait();
                    return Err("新版主程序未完成初始化".into());
                }
                std::thread::sleep(Duration::from_millis(100))
            }
        })();
        let _ = fs::remove_file(ack);
        if let Err(error) = started {
            restart_old = false;
            fs::rename(&executable, work.join("new/ptools.exe"))
                .map_err(|e| format!("{error}，无法回退：{e}"))?;
            fs::rename(work.join("old/ptools.exe"), &executable)
                .map_err(|e| format!("{error}，备份位于 {}：{e}", work.display()))?;
            restart_old = true;
            return Err(format!("{error}，已恢复旧版"));
        }
        Ok(())
    })();
    let report = match &result {
        Ok(()) => format!(
            "已{}到 {}",
            if plan.repair { "修复" } else { "更新" },
            plan.version
        ),
        Err(e) => e.clone(),
    };
    let _ = fs::write(plan.data.join("last-update.txt"), &report);
    if plan.repair {
        let _ = fs::write(plan.data.join("last-repair.txt"), &report);
    }
    if let Err(error) = &result {
        crate::ui::error_box(error);
        if !restart_old {
            return result;
        }
        // Restart the restored executable on replacement failure.
        let _ = hidden_command(&plan.target.join(actual_name(&plan, "ptools.exe")))
            .arg("--hidden")
            .arg("--data-dir")
            .arg(&plan.data)
            .spawn();
    }
    // The restarted host consolidates completed work after this helper exits.
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn checksum_rejects_corruption_missing_and_duplicate_entries() {
        let good = format!("{:x}  app.zip\n", Sha256::digest(b"package"));
        assert!(verify_checksum(b"package", good.as_bytes(), "app.zip").is_ok());
        assert!(verify_checksum(b"changed", good.as_bytes(), "app.zip").is_err());
        assert!(verify_checksum(b"package", good.as_bytes(), "other.zip").is_err());
        assert!(
            verify_checksum(b"package", format!("{good}{good}").as_bytes(), "app.zip").is_err()
        );
    }

    #[test]
    fn archive_cannot_write_data_paths_or_escape_staging() {
        for name in [
            "../ptools.exe",
            "data/settings.json",
            "portable.flag",
            "C:/ptools.exe",
            "plugins/../ptools.exe",
            "plugins\\capture\\plugin.json",
        ] {
            assert!(safe_file(name).is_err());
        }
        assert!(safe_file("ptools.exe").is_ok());
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        writer
            .start_file("../escaped.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"bad").unwrap();
        let archive = writer.finish().unwrap().into_inner();
        assert!(extract(archive, Path::new("not-created")).is_err());
    }

    #[test]
    fn package_with_empty_required_file_is_rejected_before_replacement() {
        let stage = std::env::temp_dir().join(format!(
            "ptools-empty-package-{}-{}",
            std::process::id(),
            now()
        ));
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for name in REQUIRED {
            writer
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            if *name != "plugins/capture/ptools-capture.exe" {
                writer.write_all(b"nonempty").unwrap();
            }
        }
        let bytes = writer.finish().unwrap().into_inner();
        assert!(extract(bytes, &stage).unwrap_err().contains("必需文件为空"));
        assert!(stage.starts_with(std::env::temp_dir()));
        fs::remove_dir_all(stage).unwrap();
    }

    #[test]
    fn failed_replace_restores_files_and_preserves_user_data() {
        let root = std::env::temp_dir().join(format!(
            "ptools-update-test-{}-{}",
            std::process::id(),
            now()
        ));
        let work = root.join(".ptools-update-test");
        fs::create_dir_all(work.join("new")).unwrap();
        fs::create_dir_all(root.join("data")).unwrap();
        fs::write(root.join("data/settings.json"), b"preserve").unwrap();
        fs::write(root.join("ptools.exe"), b"old").unwrap();
        fs::write(work.join("new/ptools.exe"), b"new").unwrap();
        fs::write(root.join("README.md"), b"old readme").unwrap();
        let plan = Plan {
            parent: 0,
            executable: String::new(),
            digest: String::new(),
            target: root.clone(),
            data: root.join("data"),
            files: vec!["ptools.exe".into(), "README.md".into()],
            version: "0.1.10".into(),
            repair: false,
        };
        assert!(replace(&plan, &work).unwrap_err().contains("已恢复旧版本"));
        assert_eq!(fs::read(root.join("ptools.exe")).unwrap(), b"old");
        assert_eq!(fs::read(root.join("README.md")).unwrap(), b"old readme");
        assert_eq!(
            fs::read(root.join("data/settings.json")).unwrap(),
            b"preserve"
        );
        // The exact absolute fixture path was created in this test's temp root.
        assert!(
            root.starts_with(std::env::temp_dir())
                && root
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("ptools-update-test-")
        );
        fs::remove_dir_all(root).unwrap();
    }
}
