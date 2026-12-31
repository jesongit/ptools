//! Full-package updates. The installed directory stays stable, so shortcuts and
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
mod distributor;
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

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

fn version(text: &str) -> Result<[u64; 3]> {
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

// Parse origins with the same URI parser as the HTTP client. Credentials are
// never attached to a different origin, including an asset on another host.
fn origin(url: &str) -> Result<String> {
    let uri: ureq::http::Uri = url.parse().map_err(|_| "更新地址无效")?;
    let scheme = uri.scheme_str().ok_or("更新地址缺少协议")?;
    if !matches!(scheme, "http" | "https") {
        return Err("更新地址仅支持 HTTP / HTTPS".into());
    }
    let authority = uri.authority().ok_or("更新地址缺少主机")?.as_str();
    if authority.contains('@') {
        return Err("更新地址不能包含账号或密码".into());
    }
    Ok(format!("{scheme}://{}", authority.to_ascii_lowercase()))
}

/// Internal key of the preferred source. User-facing text uses [`source_label`], which
/// names the configured host, because the same Forgejo is reachable under several names.
pub const PRIMARY_SOURCE: &str = "主源";

/// Display name of a source: the configured API host for the primary source, so a
/// reverse-proxied Forgejo shows up as `git.posase.net` rather than a fixed word.
pub fn source_label(source: &str, api: &str) -> String {
    if source != PRIMARY_SOURCE {
        return source.to_owned();
    }
    origin(api)
        .ok()
        .and_then(|origin| origin.split_once("://").map(|(_, host)| host.to_owned()))
        .unwrap_or_else(|| source.to_owned())
}

/// Forgejo advertises asset links under its own configured `ROOT_URL`, which for this
/// instance is the LAN address (`http://192.168.31.10:13000/...`) even when the API was
/// reached through `https://git.posase.net`. The proxy serves the same paths under the
/// public origin, so pin every asset of the primary source to the API's origin and keep
/// only path and query. This also keeps downloads on the host the user configured.
fn pinned_asset(url: &str, api: &str) -> String {
    let (Ok(target), Ok(current), Ok(uri)) = (origin(api), origin(url), url.parse::<ureq::http::Uri>()) else {
        return url.to_owned();
    };
    if target == current {
        return url.to_owned();
    }
    let query = uri.query().map(|q| format!("?{q}")).unwrap_or_default();
    format!("{target}{}{}", uri.path(), query)
}

/// Hosts that are only reachable on the local network: bypass any system proxy for them.
/// Public hosts such as git.posase.net keep the user's proxy settings.
fn is_private_host(url: &str) -> bool {
    let Some(host) = origin(url)
        .ok()
        .and_then(|origin| origin.rsplit_once("://").map(|(_, host)| host.to_owned()))
    else {
        return false;
    };
    // `[::1]:8080` → `::1`; `git.posase.net:443` → `git.posase.net`.
    let host = match host.strip_prefix('[').and_then(|h| h.split_once(']')) {
        Some((ipv6, _port)) => ipv6.to_owned(),
        None => host.rsplit_once(':').map_or(host.clone(), |(h, _)| h.to_owned()),
    };
    if host.eq_ignore_ascii_case("localhost") || host.to_ascii_lowercase().ends_with(".local") {
        return true;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
            std::net::IpAddr::V6(v6) => {
                let first = v6.segments()[0];
                v6.is_loopback()
                    || v6.is_unspecified()
                    || first & 0xfe00 == 0xfc00 // fc00::/7 unique local
                    || first & 0xffc0 == 0xfe80 // fe80::/10 link local
            }
        };
    }
    false
}

fn parse_token(text: &str) -> Option<String> {
    let lines: Vec<_> = text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    let clean = |value: &str| -> Option<String> {
        let value = value.trim().trim_matches(['\'', '"']);
        (!value.is_empty() && value.bytes().all(|b| b.is_ascii_graphic())).then(|| value.to_owned())
    };
    for line in &lines {
        let line = line.strip_prefix("export ").unwrap_or(line).trim();
        if let Some((key, value)) = line.split_once(['=', ':', '：'])
            && matches!(
                key.trim().to_ascii_uppercase().replace('-', "_").as_str(),
                "PTOOLS_UPDATE_TOKEN" | "FORGEJO_TOKEN" | "GITEA_TOKEN" | "TOKEN" | "令牌"
            )
        {
            return clean(value);
        }
    }
    if lines.len() == 1 && !lines[0].contains(['=', ':', '：']) {
        clean(lines[0])
    } else {
        None
    }
}

fn update_token() -> Option<String> {
    // Unit-test HTTP fixtures must never read or transmit the user's real token.
    if cfg!(test) {
        return None;
    }
    if let Ok(value) = std::env::var("PTOOLS_UPDATE_TOKEN")
        && !value.trim().is_empty()
    {
        return Some(value.trim().to_owned());
    }
    let file = std::env::var_os("PTOOLS_UPDATE_TOKEN_FILE")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join(".ssh/.env"))
        })?;
    // Read credential data only; never execute or import a dotenv file as code.
    if fs::metadata(&file).ok()?.len() > 65536 {
        return None;
    }
    parse_token(&fs::read_to_string(file).ok()?)
}

fn fetch_direct(url: &str, api: &str, source: &str, limit: u64, timeout: u64) -> Result<Vec<u8>> {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    let destination = origin(url)?;
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(timeout)))
        .timeout_connect(Some(Duration::from_secs(5)))
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        );
    // LAN-only hosts stay direct even when the parent shell has a proxy; public hosts
    // (git.posase.net, GitHub) keep the user's proxy configuration.
    let config = if is_private_host(url) {
        config.proxy(None)
    } else {
        config
    };
    let config = if source == distributor::SOURCE {
        config.max_redirects(0)
    } else {
        config
    };
    let agent = config.build().new_agent();
    let mut request = agent
        .get(url)
        .header("User-Agent", "ptools-updater")
        .header("Accept", "application/octet-stream, application/json");
    // Credentials only ever travel to the configured primary origin, and only for the
    // primary source; ureq drops Authorization on cross-origin redirects.
    if source == PRIMARY_SOURCE
        && destination == origin(api)?
        && let Some(token) = update_token()
    {
        request = request.header("Authorization", format!("token {token}"));
    }
    // ureq's default redirect policy strips Authorization on cross-origin hops.
    let mut response = request.call().map_err(|e| match e {
        ureq::Error::StatusCode(401 | 403) if source == PRIMARY_SOURCE => {
            "更新源需要授权，请配置 PTOOLS_UPDATE_TOKEN".into()
        }
        ureq::Error::StatusCode(401 | 403) => "GitHub 访问受限，请稍后重试".into(),
        ureq::Error::StatusCode(404) => "更新源尚未发布正式 Release".into(),
        ureq::Error::StatusCode(code) => format!("更新源返回 HTTP {code}"),
        _ => "无法连接更新源，请检查网络后重试".into(),
    })?;
    if source == distributor::SOURCE && response.status().as_u16() != 200 {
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

const GITHUB_PROXY: &str = "https://gh.pid.im/";
const PROXY_SOURCE: &str = "GitHub代理";

fn github_repository(api: &str) -> Option<String> {
    if origin(api).ok()?.as_str() != "https://api.github.com" {
        return None;
    }
    let uri: ureq::http::Uri = api.parse().ok()?;
    if uri.query().is_some() {
        return None;
    }
    let parts: Vec<_> = uri.path().split('/').collect();
    if parts.len() != 6 || parts[1] != "repos" || parts[4] != "releases" || parts[5] != "latest" {
        return None;
    }
    if !parts[2..4].iter().all(|part| {
        !part.is_empty()
            && !matches!(*part, "." | "..")
            && part
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
    }) {
        return None;
    }
    Some(format!("https://github.com/{}/{}", parts[2], parts[3]))
}
fn proxy_asset(url: &str) -> Option<String> {
    if origin(url).ok()?.as_str() != "https://github.com" {
        return None;
    }
    let uri: ureq::http::Uri = url.parse().ok()?;
    if uri.query().is_some() {
        return None;
    }

    let parts: Vec<_> = uri.path().split('/').collect();
    if parts.len() < 7
        || parts[3] != "releases"
        || !(parts[4] == "download" || (parts[4] == "latest" && parts[5] == "download"))
    {
        return None;
    }
    Some(format!("{GITHUB_PROXY}{url}"))
}
fn fetch_with_proxy(
    url: &str,
    source: &str,
    mut read: impl FnMut(&str) -> Result<Vec<u8>>,
) -> Result<Vec<u8>> {
    if source == PROXY_SOURCE {
        return read(&proxy_asset(url).ok_or("代理仅支持 GitHub Release 附件")?);
    }
    match read(url) {
        Ok(bytes) => Ok(bytes),
        Err(direct) if source == "GitHub" => {
            if let Some(proxy) = proxy_asset(url) {
                read(&proxy).map_err(|error| format!("GitHub 直连：{direct}；代理：{error}"))
            } else {
                Err(direct)
            }
        }
        Err(error) => Err(error),
    }
}
fn fetch(url: &str, api: &str, source: &str, limit: u64, timeout: u64) -> Result<Vec<u8>> {
    fetch_with_proxy(url, source, |url| {
        fetch_direct(url, api, source, limit, timeout)
    })
}
// The relay accepts github.com assets, not api.github.com. Discover the latest
// published release through its checksum asset, then pin both downloads to vX.Y.Z.
fn select_proxy(sums: &[u8], current: &str, repo: &str, api: &str) -> Result<Check> {
    select_proxy_mode(sums, current, repo, api, false)
}
fn select_proxy_mode(
    sums: &[u8],
    current: &str,
    repo: &str,
    api: &str,
    repair: bool,
) -> Result<Check> {
    let text = std::str::from_utf8(sums).map_err(|_| "代理校验清单格式错误")?;
    let mut found = None;
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let fields: Vec<_> = line.split_whitespace().collect();
        if fields.len() != 2 {
            return Err("代理校验清单内容错误".into());
        }
        let name = fields[1].trim_start_matches('*');
        if let Some(value) = name
            .strip_prefix("ptools-")
            .and_then(|name| name.strip_suffix("-windows-x64.zip"))
        {
            if found.is_some()
                || fields[0].len() != 64
                || !fields[0].bytes().all(|b| b.is_ascii_hexdigit())
            {
                return Err("代理完整包条目无效或重复".into());
            }
            let incoming = version(value)?;
            let canonical = format!("{}.{}.{}", incoming[0], incoming[1], incoming[2]);
            if canonical != value {
                return Err("代理版本号格式错误".into());
            }
            found = Some((incoming, canonical, name.to_owned()));
        }
    }
    let (incoming, v, filename) = found.ok_or("代理校验清单缺少完整软件包")?;
    if incoming < version(current)? || (incoming == version(current)? && !repair) {
        return Ok(Check {
            update: None,
            message: format!("未发现更高版本 · {PROXY_SOURCE}"),
        });
    }
    let base = format!("{repo}/releases/download/v{v}");
    Ok(Check {
        update: Some(Candidate {
            version: v.clone(),
            source: PROXY_SOURCE.into(),
            api: api.into(),
            package: format!("{base}/{filename}"),
            checksum: format!("{base}/SHA256SUMS.txt"),
            filename,
            mirrors: None,
        }),
        message: format!("发现 {v} · {PROXY_SOURCE}"),
    })
}
#[cfg(test)]
fn check_github_with(
    api: &str,
    current: &str,
    get: impl FnMut(&str, &str) -> Result<Vec<u8>>,
) -> Result<Check> {
    check_github_with_mode(api, current, false, get)
}
fn check_github_with_mode(
    api: &str,
    current: &str,
    repair: bool,
    mut get: impl FnMut(&str, &str) -> Result<Vec<u8>>,
) -> Result<Check> {
    match get(api, "GitHub").and_then(|bytes| {
        if repair {
            select_mode(&bytes, current, api, "GitHub", true)
        } else {
            select(&bytes, current, api, "GitHub")
        }
    }) {
        Ok(result) => Ok(result),
        Err(direct) => {
            let Some(repo) = github_repository(api) else {
                return Err(direct);
            };
            let url = format!("{repo}/releases/latest/download/SHA256SUMS.txt");
            let mut result = get(&url, PROXY_SOURCE)
                .and_then(|sums| {
                    if repair {
                        select_proxy_mode(&sums, current, &repo, api, true)
                    } else {
                        select_proxy(&sums, current, &repo, api)
                    }
                })
                .map_err(|error| format!("直连：{direct}；代理：{error}"))?;
            result
                .message
                .push_str(&format!("；GitHub 直连不可用：{direct}"));
            Ok(result)
        }
    }
}
fn check_github(api: &str, current: &str) -> Result<Check> {
    check_github_mode(api, current, false)
}
fn check_github_mode(api: &str, current: &str, repair: bool) -> Result<Check> {
    check_github_with_mode(api, current, repair, |url, source| {
        fetch(
            url,
            api,
            source,
            if source == PROXY_SOURCE {
                65536
            } else {
                2 * 1024 * 1024
            },
            15,
        )
    })
}
fn download_candidate(c: &Candidate) -> Result<Vec<u8>> {
    let sums = fetch(&c.checksum, &c.api, &c.source, 65536, 20)?;
    let bytes = fetch(&c.package, &c.api, &c.source, MAX_PACKAGE, 180)?;
    verify_checksum(&bytes, &sums, &c.filename)?;
    Ok(bytes)
}

fn select(bytes: &[u8], current: &str, api: &str, source: &str) -> Result<Check> {
    select_mode(bytes, current, api, source, false)
}
fn select_mode(
    bytes: &[u8],
    current: &str,
    api: &str,
    source: &str,
    repair: bool,
) -> Result<Check> {
    let release: Release =
        serde_json::from_slice(bytes).map_err(|_| "更新源没有返回有效的 Release 信息")?;
    if release.draft || release.prerelease {
        return Err("更新源没有正式版本".into());
    }
    let incoming = version(&release.tag_name)?;
    let current = version(current)?;
    let label = source_label(source, api);
    if incoming < current || (incoming == current && !repair) {
        return Ok(Check {
            update: None,
            message: format!("未发现更高版本 · {label}"),
        });
    }
    let v = format!("{}.{}.{}", incoming[0], incoming[1], incoming[2]);
    let filename = format!("ptools-{v}-windows-x64.zip");
    let asset = |name: &str| -> Result<String> {
        let matches: Vec<_> = release.assets.iter().filter(|a| a.name == name).collect();
        if matches.len() != 1 {
            return Err(format!("Release 缺少或重复附件 {name}，需要上传完整软件包"));
        }
        origin(&matches[0].browser_download_url)?;
        Ok(if source == PRIMARY_SOURCE {
            pinned_asset(&matches[0].browser_download_url, api)
        } else {
            matches[0].browser_download_url.clone()
        })
    };
    Ok(Check {
        update: Some(Candidate {
            version: v.clone(),
            source: source.into(),
            api: api.into(),
            package: asset(&filename)?,
            checksum: asset("SHA256SUMS.txt")?,
            filename,
            mirrors: None,
        }),
        message: format!("发现 {v} · {label}"),
    })
}

fn check_source(api: &str, source: &str, current: &str, repair: bool) -> Result<Check> {
    let bytes = fetch(api, api, source, 2 * 1024 * 1024, 15)?;
    if repair {
        select_mode(&bytes, current, api, source, true)
    } else {
        select(&bytes, current, api, source)
    }
}

pub fn source_summary(settings: &Settings) -> String {
    if distributor::enabled(settings) {
        "分发节点优先，Forgejo 和 GitHub 备用".into()
    } else {
        format!("{} 优先，GitHub 备用", source_label(PRIMARY_SOURCE, &settings.update_lan_api))
    }
}

pub fn check(settings: &Settings, paths: &Paths, repair: bool) -> Result<Check> {
    let current = env!("CARGO_PKG_VERSION");
    if distributor::enabled(settings) {
        match distributor::check(&paths.root, current, repair) {
            Ok(check) => return Ok(check),
            Err(reason) => {
                let mut check = check_mode(settings, current, repair)
                    .map_err(|err| format!("分发：{reason}；{err}"))?;
                check.message.push_str(&format!("；分发不可用：{reason}"));
                return Ok(check);
            }
        }
    }
    check_mode(settings, current, repair)
}
fn check_mode(settings: &Settings, current: &str, repair: bool) -> Result<Check> {
    let primary = source_label(PRIMARY_SOURCE, &settings.update_lan_api);
    match check_source(&settings.update_lan_api, PRIMARY_SOURCE, current, repair) {
        Ok(result) if !repair || result.update.is_some() => Ok(result),
        lan => {
            let detail = match lan {
                Ok(_) => format!("{primary} 没有可修复的同版本或更高版本"),
                Err(error) => error,
            };
            let github = if repair {
                check_github_mode(&settings.update_github_api, current, true)
            } else {
                check_github(&settings.update_github_api, current)
            };
            match github {
                Ok(mut result) => {
                    result
                        .message
                        .push_str(&format!("；{primary} 不可用：{detail}"));
                    Ok(result)
                }
                Err(error) => Err(format!("{primary}：{detail}；GitHub：{error}")),
            }
        }
    }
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
    let expected = expected.ok_or("校验文件未包含完整软件包")?;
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
    let mut chosen = candidate.clone();
    let primary = source_label(PRIMARY_SOURCE, &settings.update_lan_api);
    let bytes = match &candidate.mirrors {
        Some(mirrors) => mirrors.download(candidate, settings)?,
        None => match download_candidate(&chosen) {
            Ok(bytes) => bytes,
            Err(error) if chosen.source == PRIMARY_SOURCE => {
                let fallback = check_github_mode(
                    &settings.update_github_api,
                    env!("CARGO_PKG_VERSION"),
                    repair,
                )?
                .update
                .ok_or_else(|| format!("{primary} 下载失败：{error}；GitHub 没有可用新版"))?;
                if version(&fallback.version)? < version(&chosen.version)? {
                    return Err(format!("{primary} 下载失败：{error}；GitHub 版本低于待更新版本"));
                }
                chosen = fallback;
                download_candidate(&chosen)?
            }
            Err(error) => return Err(error),
        },
    };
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
    let files = extract(bytes, &stage)?;
    for name in &files {
        validate_target(&target, name)?;
    }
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
            target,
            data: paths.root.clone(),
            files,
            version: chosen.version,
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

fn validate_target(target: &Path, name: &str) -> Result<()> {
    let relative = safe_file(name)?;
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

fn replace(plan: &Plan, work: &Path) -> Result<()> {
    let backup = work.join("old");
    fs::create_dir_all(&backup).map_err(|e| e.to_string())?;
    let mut changed: Vec<(&str, bool)> = Vec::new();
    let result: Result<()> = (|| {
        for name in &plan.files {
            validate_target(&plan.target, name)?;
            let target = plan.target.join(name);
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
            let target = plan.target.join(name);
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

pub fn apply(path: &Path) -> Result<()> {
    let work = path
        .parent()
        .ok_or("更新计划路径无效")?
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let plan: Plan = serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let result: Result<()> = (|| {
        if !storage::valid_work(&work, &plan.target) {
            return Err("更新工作目录不匹配".into());
        }
        if !allowed_version(&plan.version, env!("CARGO_PKG_VERSION"), plan.repair)? {
            return Err("不能降级更新".into());
        }
        for name in &plan.files {
            safe_file(name)?;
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
        replace(&plan, &work)?;
        hidden_command(&plan.target.join("ptools.exe"))
            .arg("--hidden")
            .arg("--data-dir")
            .arg(&plan.data)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("更新完成，但重新启动失败：{e}"))?;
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
        // Restart the restored executable on replacement failure.
        let _ = hidden_command(&plan.target.join("ptools.exe"))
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
    use serde_json::json;
    use std::io::Write;

    #[test]
    fn reads_token_file_formats_without_executing_or_importing_other_secrets() {
        for input in [
            "fixture-token",
            "token:fixture-token",
            "FORGEJO-TOKEN:fixture-token",
            "TOKEN：fixture-token",
            "PTOOLS_UPDATE_TOKEN=fixture-token",
            "export FORGEJO_TOKEN='fixture-token'",
            "\u{feff}# comment\r\nGITEA_TOKEN=\"fixture-token\"\r\n",
        ] {
            assert_eq!(parse_token(input).as_deref(), Some("fixture-token"));
        }
        for input in [
            "",
            "# comment",
            "OTHER_SECRET=do-not-use",
            "TOKEN=contains whitespace",
            "Write-Host secret",
            "TOKEN=",
            "OTHER_SECRET=one\nANOTHER_SECRET=two",
        ] {
            assert!(parse_token(input).is_none());
        }
    }

    fn release(v: &str, names: &[&str]) -> Vec<u8> {
        serde_json::to_vec(&json!({"tag_name":v,"assets":names.iter().map(|n|
            json!({"name":n,"browser_download_url":format!("https://example.com/{n}")})).collect::<Vec<_>>()})).unwrap()
    }

    #[test]
    fn reverse_proxied_forgejo_assets_are_pinned_to_the_public_api_origin() {
        // Real shape served by git.posase.net: the API is public, but Forgejo's ROOT_URL
        // makes every asset link point at the LAN address, which outsiders cannot reach.
        let body = serde_json::to_vec(&json!({
            "tag_name": "v0.3.16",
            "assets": [
                {"name": "ptools-0.3.16-windows-x64.zip",
                 "browser_download_url": "http://192.168.31.10:13000/posase/ptools/releases/download/v0.3.16/ptools-0.3.16-windows-x64.zip"},
                {"name": "SHA256SUMS.txt",
                 "browser_download_url": "http://192.168.31.10:13000/posase/ptools/releases/download/v0.3.16/SHA256SUMS.txt?cache=1"}
            ]
        }))
        .unwrap();
        let api = "https://git.posase.net/api/v1/repos/posase/ptools/releases/latest";
        let candidate = select(&body, "0.3.15", api, PRIMARY_SOURCE)
            .unwrap()
            .update
            .unwrap();
        assert_eq!(
            candidate.package,
            "https://git.posase.net/posase/ptools/releases/download/v0.3.16/ptools-0.3.16-windows-x64.zip"
        );
        assert_eq!(
            candidate.checksum,
            "https://git.posase.net/posase/ptools/releases/download/v0.3.16/SHA256SUMS.txt?cache=1"
        );
        assert_eq!(candidate.source, PRIMARY_SOURCE);
        // GitHub assets keep their own host (github.com != api.github.com) and are never rewritten.
        let github = select(&release("v0.1.10", &["ptools-0.1.10-windows-x64.zip", "SHA256SUMS.txt"]), "0.1.9", "https://api.github.com/repos/o/r/releases/latest", "GitHub")
            .unwrap()
            .update
            .unwrap();
        assert_eq!(github.package, "https://example.com/ptools-0.1.10-windows-x64.zip");
        // Same origin: untouched, including path and query.
        assert_eq!(
            pinned_asset("https://git.posase.net/x/y.zip?v=1", "https://git.posase.net/api"),
            "https://git.posase.net/x/y.zip?v=1"
        );
        // A URL that fails to parse is left as-is and rejected later by origin().
        assert_eq!(pinned_asset("not a url", api), "not a url");
    }

    #[test]
    fn proxy_is_bypassed_only_for_private_hosts_and_labels_name_the_host() {
        for url in [
            "http://192.168.31.10:13000/x",
            "http://10.0.0.5/x",
            "http://172.16.3.4:8080/x",
            "http://127.0.0.1:9/latest",
            "http://localhost/x",
            "http://ptools.local/x",
            "http://169.254.1.1/x",
            "http://[::1]/x",
            "http://[::1]:8080/x",
            "http://[fc00::1]/x",
            "http://[fe80::1]:443/x",
        ] {
            assert!(is_private_host(url), "{url}");
        }
        for url in [
            "https://git.posase.net/api/v1/x",
            "https://api.github.com/x",
            "http://8.8.8.8/x",
            "http://172.32.0.1/x",
            "http://[2001:db8::1]/x",
        ] {
            assert!(!is_private_host(url), "{url}");
        }
        assert_eq!(source_label(PRIMARY_SOURCE, "https://git.posase.net/api/v1/repos/posase/ptools/releases/latest"), "git.posase.net");
        assert_eq!(source_label(PRIMARY_SOURCE, "http://192.168.31.10:13000/api"), "192.168.31.10:13000");
        assert_eq!(source_label("GitHub", "https://api.github.com/x"), "GitHub");
    }

    #[test]
    fn release_requires_newer_stable_version_and_complete_assets() {
        for v in ["v0.1.0", "v0.1.9"] {
            assert!(
                select(&release(v, &[]), "0.1.9", "https://example.com", PRIMARY_SOURCE)
                    .unwrap()
                    .update
                    .is_none()
            );
        }
        assert!(
            select(
                &release(
                    "v0.1.10",
                    &["ptools-0.1.10-windows-x64.zip", "SHA256SUMS.txt"]
                ),
                "0.1.9",
                "https://example.com",
                PRIMARY_SOURCE
            )
            .unwrap()
            .update
            .is_some()
        );
        for v in ["v0.1.10-beta.1", "0.2", "x.1.2"] {
            assert!(version(v).is_err());
        }
        assert!(
            select(
                &release("v0.1.10", &["source.zip"]),
                "0.1.9",
                "https://example.com",
                PRIMARY_SOURCE
            )
            .is_err()
        );
    }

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

    const PUBLIC_API: &str = "https://api.github.com/repos/jesongit/ptools/releases/latest";
    fn proxy_sums(v: &str) -> Vec<u8> {
        format!("{}  ptools-{v}-windows-x64.zip\n", "a".repeat(64)).into_bytes()
    }
    #[test]
    fn github_failure_discovers_proxy_and_pins_package_version() {
        let mut requests = vec![];
        let result = check_github_with(PUBLIC_API, "0.3.4", |url, source| {
            requests.push((url.to_owned(), source.to_owned()));
            if source == "GitHub" {
                Err("simulated connection refused".into())
            } else {
                Ok(proxy_sums("0.3.5"))
            }
        })
        .unwrap();
        let c = result.update.unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests[1].0,
            "https://github.com/jesongit/ptools/releases/latest/download/SHA256SUMS.txt"
        );
        assert_eq!(c.source, PROXY_SOURCE);
        assert!(
            c.package
                .ends_with("/releases/download/v0.3.5/ptools-0.3.5-windows-x64.zip")
        );
        assert!(
            c.checksum
                .ends_with("/releases/download/v0.3.5/SHA256SUMS.txt")
        );
        for current in ["0.3.5", "0.3.6"] {
            assert!(
                select_proxy(
                    &proxy_sums("0.3.5"),
                    current,
                    "https://github.com/jesongit/ptools",
                    PUBLIC_API
                )
                .unwrap()
                .update
                .is_none()
            );
        }
    }
    #[test]
    fn valid_github_result_and_custom_sources_do_not_use_proxy() {
        let mut calls = 0;
        let result = check_github_with(PUBLIC_API, "0.3.5", |_, source| {
            calls += 1;
            assert_eq!(source, "GitHub");
            Ok(release("v0.3.5", &[]))
        })
        .unwrap();
        assert!(result.update.is_none());
        assert_eq!(calls, 1);
        for api in [
            "http://127.0.0.1:1/latest",
            "https://api.github.com.evil.test/repos/jesongit/ptools/releases/latest",
            "https://api.github.com/repos/jesongit/ptools/releases/latest?token=private",
        ] {
            let mut calls = 0;
            assert!(
                check_github_with(api, "0.3.4", |_, _| {
                    calls += 1;
                    Err("offline".into())
                })
                .is_err()
            );
            assert_eq!(calls, 1);
        }
    }
    #[test]
    fn proxy_transport_is_bounded_and_never_routes_lan_or_other_hosts() {
        let url = "https://github.com/jesongit/ptools/releases/download/v0.3.5/SHA256SUMS.txt";
        let mut seen = vec![];
        let bytes = fetch_with_proxy(url, "GitHub", |url| {
            seen.push(url.to_owned());
            if url.starts_with(GITHUB_PROXY) {
                Ok(b"proxy bytes".to_vec())
            } else {
                Err("offline".into())
            }
        })
        .unwrap();
        assert_eq!(bytes, b"proxy bytes");
        assert_eq!(seen, vec![url.to_owned(), format!("{GITHUB_PROXY}{url}")]);
        for (url, source) in [
            (url, PRIMARY_SOURCE),
            ("https://example.com/package", "GitHub"),
            (
                "https://github.com/jesongit/ptools/releases/download/v0.3.5/file?token=private",
                "GitHub",
            ),
            (
                "https://github.com.evil.test/owner/repo/releases/download/v1/file",
                "GitHub",
            ),
        ] {
            let mut calls = 0;
            assert!(
                fetch_with_proxy(url, source, |_| {
                    calls += 1;
                    Err("offline".into())
                })
                .is_err()
            );
            assert_eq!(calls, 1);
        }
        let mut calls = 0;
        assert!(
            fetch_with_proxy(url, "GitHub", |_| {
                calls += 1;
                Err("offline".into())
            })
            .is_err()
        );
        assert_eq!(calls, 2);
        let mut seen = vec![];
        fetch_with_proxy(url, PROXY_SOURCE, |url| {
            seen.push(url.to_owned());
            Ok(vec![])
        })
        .unwrap();
        assert_eq!(seen, vec![format!("{GITHUB_PROXY}{url}")]);
    }
    #[test]
    fn proxy_rejects_ambiguous_nonformal_or_invalid_checksum_indexes() {
        let good = proxy_sums("0.3.5");
        let mut duplicate = good.clone();
        duplicate.extend_from_slice(&proxy_sums("0.3.6"));
        for bad in [
            b"<html>error</html>".to_vec(),
            b"bad  ptools-0.3.5-windows-x64.zip".to_vec(),
            proxy_sums("0.3.5-beta"),
            proxy_sums("00.3.5"),
            duplicate,
        ] {
            assert!(
                select_proxy(
                    &bad,
                    "0.3.4",
                    "https://github.com/jesongit/ptools",
                    PUBLIC_API
                )
                .is_err()
            );
        }
        let c = select_proxy(
            &good,
            "0.3.4",
            "https://github.com/jesongit/ptools",
            PUBLIC_API,
        )
        .unwrap()
        .update
        .unwrap();
        assert!(verify_checksum(b"tampered payload", &good, &c.filename).is_err());
    }
    #[test]
    #[ignore = "Live public gh.pid.im download with injected direct-API failure; never installs"]
    fn live_proxy_download_and_checksum() {
        let result = check_github_with(PUBLIC_API, "0.0.0", |url, source| {
            if source == "GitHub" {
                Err("injected direct API outage".into())
            } else {
                fetch(url, PUBLIC_API, source, 65536, 30)
            }
        })
        .unwrap();
        let c = result.update.unwrap();
        assert_eq!(c.source, PROXY_SOURCE);
        let bytes = download_candidate(&c).unwrap();
        assert!(bytes.starts_with(b"PK"));
        println!(
            "LIVE_PROXY version={} bytes={} sha256={:x} package={}",
            c.version,
            bytes.len(),
            Sha256::digest(&bytes),
            c.package
        );
        assert!(
            check_github_with(PUBLIC_API, env!("CARGO_PKG_VERSION"), |url, source| {
                if source == "GitHub" {
                    Err("injected direct API outage".into())
                } else {
                    fetch(url, PUBLIC_API, source, 65536, 30)
                }
            })
            .unwrap()
            .update
            .is_none()
        );
    }

    #[test]
    fn same_version_is_only_accepted_for_repair_and_never_downgrades() {
        let bytes = release(
            "v0.3.6",
            &["ptools-0.3.6-windows-x64.zip", "SHA256SUMS.txt"],
        );
        assert!(
            select(&bytes, "0.3.6", "https://example.com", PRIMARY_SOURCE)
                .unwrap()
                .update
                .is_none()
        );
        assert!(
            select_mode(&bytes, "0.3.6", "https://example.com", PRIMARY_SOURCE, true)
                .unwrap()
                .update
                .is_some()
        );
        assert!(
            select_mode(&bytes, "0.3.7", "https://example.com", PRIMARY_SOURCE, true)
                .unwrap()
                .update
                .is_none()
        );
        assert!(
            select_proxy_mode(
                &proxy_sums("0.3.6"),
                "0.3.6",
                "https://github.com/jesongit/ptools",
                PUBLIC_API,
                true
            )
            .unwrap()
            .update
            .is_some()
        );
        assert!(allowed_version("0.3.6", "0.3.6", true).unwrap());
        assert!(!allowed_version("0.3.6", "0.3.6", false).unwrap());
        assert!(!allowed_version("0.3.5", "0.3.6", true).unwrap());
        let legacy = serde_json::json!({"parent":1,"target":"fixture","data":"data","files":[],"version":"0.3.7"});
        let plan: Plan = serde_json::from_value(legacy).unwrap();
        assert!(!plan.repair);
    }

    #[test]
    fn offline_lan_falls_back_and_valid_lan_takes_priority() {
        use std::net::TcpListener;
        fn server(status: &str, body: Vec<u8>) -> (String, std::thread::JoinHandle<()>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/latest", listener.local_addr().unwrap());
            let status = status.to_owned();
            let handle = std::thread::spawn(move || {
                listener.set_nonblocking(true).unwrap();
                let deadline = std::time::Instant::now() + Duration::from_secs(5);
                loop {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            stream
                                .set_read_timeout(Some(Duration::from_secs(2)))
                                .unwrap();
                            let mut request = [0; 4096];
                            let _ = stream.read(&mut request);
                            write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
                            stream.write_all(&body).unwrap();
                            break;
                        }
                        Err(e)
                            if e.kind() == std::io::ErrorKind::WouldBlock
                                && std::time::Instant::now() < deadline =>
                        {
                            std::thread::sleep(Duration::from_millis(10))
                        }
                        Err(e) => panic!("fixture did not receive a request: {e}"),
                    }
                }
            });
            (url, handle)
        }
        let (lan, lan_thread) = server("401 Unauthorized", b"unauthorized".to_vec());
        let (github, github_thread) = server(
            "200 OK",
            release(
                "v0.1.10",
                &["ptools-0.1.10-windows-x64.zip", "SHA256SUMS.txt"],
            ),
        );
        let primary_label = source_label(PRIMARY_SOURCE, &lan);
        let settings = Settings {
            update_lan_api: lan,
            update_github_api: github,
            ..Default::default()
        };
        let result = check_mode(&settings, "0.1.9", false).unwrap();
        assert_eq!(result.update.unwrap().source, "GitHub");
        assert!(result.message.contains("不可用"));
        // The message names the configured primary host, not a fixed word.
        assert!(result.message.contains(&primary_label));
        lan_thread.join().unwrap();
        github_thread.join().unwrap();
        let (lan, lan_thread) = server(
            "200 OK",
            release(
                "v0.1.10",
                &["ptools-0.1.10-windows-x64.zip", "SHA256SUMS.txt"],
            ),
        );
        let settings = Settings {
            update_lan_api: lan,
            update_github_api: "http://127.0.0.1:1/unreachable".into(),
            ..Default::default()
        };
        assert_eq!(
            check_mode(&settings, "0.1.9", false).unwrap().update.unwrap().source,
            PRIMARY_SOURCE
        );
        lan_thread.join().unwrap();
        assert!(
            check_mode(
                &Settings {
                    update_lan_api: "http://127.0.0.1:1/".into(),
                    update_github_api: "http://127.0.0.1:1/".into(),
                    ..Default::default()
                },
                "0.1.9", false
            )
            .is_err()
        );
    }
}
