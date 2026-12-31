//! Plugin catalog and background workers. Only the window thread commits state.
use super::*;
use crate::{
    bundled,
    extensions::{self, Listing, Online, Staged},
    updater::distributor,
};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Center {
    listing: Listing,
    online: Option<Arc<Online>>,
    loading: bool,
    message: String,
    jobs: BTreeMap<String, String>,
    pending: Vec<Staged>,
    cancelled: BTreeSet<String>,
    serial: u64,
    tokens: BTreeMap<String, u64>,
    last_probe: u64,
    failures: BTreeSet<String>,
    retry_at: u64,
}
use std::collections::BTreeSet;
impl Center {
    pub(super) fn load(paths: &Paths) -> Self {
        Self {
            listing: Listing::cached(paths),
            ..Self::default()
        }
    }
}
pub(super) enum Change {
    Catalog(Result<Online>),
    Download(String, u64, Result<Staged>),
    Applied(String, Result<Option<IndexResponse>>),
}
pub(super) unsafe fn preparing(s: *mut State) -> bool {
    !(*s).paths.plugins.join("applications").exists()
        && ((*s).center.loading || (*s).center.jobs.contains_key("applications"))
}
pub(super) unsafe fn view(s: *mut State) -> serde_json::Value {
    if !matches!((*s).page, Page::Plugins) {
        return json!(null);
    }
    let c = &(*s).center;
    let paths = &(*s).paths;
    let mut installed = BTreeMap::new();
    let mut owned = Vec::new();
    for (id, ver) in discover_plugins(&paths.plugins)
        .0
        .into_iter()
        .map(|p| (p.manifest.id, p.manifest.version))
    {
        if bundled::receipt(paths, &id).is_ok_and(|r| !r.version.is_empty()) {
            owned.push(id.clone())
        }
        installed.insert(id, ver);
    }
    let missing: Vec<_> = bundled::IDS
        .into_iter()
        .filter(|id| !installed.contains_key(*id) && bundled::expected(paths, id).unwrap_or(false))
        .collect();
    json!({"listing":c.listing,"installed":installed,"owned":owned,"missing":missing,
        "manual":(*s).settings.manual_plugin_updates,"automatic":(*s).settings.auto_update_check,"jobs":c.jobs,"failures":c.failures,
        "message":c.message,"loading":c.loading,"online":c.online.is_some(),"private":!distributor::enabled(&(*s).settings)})
}
pub(super) unsafe fn check(hwnd: HWND, manual: bool) {
    let s = state(hwnd);
    let paths = (*s).paths.clone();
    let settings = (*s).settings.clone();
    let c = &mut (*s).center;
    if c.loading || !c.pending.is_empty() || c.jobs.keys().any(|k| !c.failures.contains(k)) {
        return;
    }
    if !distributor::enabled(&settings) {
        c.message = "自定义源已暂停，点击检查更新切换至官方源".into();
        return;
    }
    if !manual && !settings.auto_update_check && !needs_repair(&paths) {
        c.retry_at = 0;
        return;
    }
    c.loading = true;
    c.last_probe = now();
    c.retry_at = 0;
    c.message = "正在获取官方插件目录…".into();
    let tx = (*s).tx.clone();
    let window = hwnd as usize;
    std::thread::spawn(move || {
        let result = extensions::check(&paths, &settings);
        let _ = tx.send(Event::Center(Change::Catalog(result)));
        PostMessageW(window as HWND, WM_WORK, 0, 0);
    });
    push_state(hwnd);
}
fn needs_repair(paths: &Paths) -> bool {
    bundled::IDS.iter().any(|id| {
        bundled::expected(paths, id).unwrap_or(false)
            && !bundled::healthy(&paths.plugins.join(id), id)
    })
}
unsafe fn download(hwnd: HWND, id: &str, manual: bool) {
    let s = state(hwnd);
    let c = &mut (*s).center;
    if c.loading
        || (!manual && c.cancelled.contains(id))
        || c.jobs.contains_key(id) && !c.failures.contains(id)
    {
        return;
    }
    let Some(online) = c.online.clone() else {
        check(hwnd, true);
        return;
    };
    let Some(p) = online.listing.packages.get(id) else {
        return;
    };
    if online.listing.incompatible.contains(id) {
        return;
    }
    let paths = (*s).paths.clone();
    match extensions::eligible(&paths, &(*s).settings, p, manual) {
        Ok(true) => {}
        Ok(false) => {
            if manual {
                c.message = "已安装当前版本或属于本地插件，保留原安装".into()
            }
            return;
        }
        Err(error) => {
            c.message = error;
            return;
        }
    }
    c.failures.remove(id);
    c.cancelled.remove(id);
    c.serial += 1;
    let token = c.serial;
    c.tokens.insert(id.into(), token);
    c.jobs.insert(id.into(), "正在下载…".into());
    let tx = (*s).tx.clone();
    let window = hwnd as usize;
    let id = id.to_string();
    std::thread::spawn(move || {
        let result = online.stage(&paths, &id, manual);
        let _ = tx.send(Event::Center(Change::Download(id, token, result)));
        PostMessageW(window as HWND, WM_WORK, 0, 0);
    });
}
pub(super) unsafe fn cancel(s: *mut State, id: &str) {
    let c = &mut (*s).center;
    c.cancelled.insert(id.into());
    c.tokens.remove(id);
    c.pending.retain(|x| x.package.id != id);
    c.jobs.remove(id);
    c.failures.remove(id);
}

pub(super) unsafe fn request(hwnd: HWND, msg: &serde_json::Value) {
    let s = state(hwnd);
    if !matches!((*s).page, Page::Plugins) {
        return;
    }
    let op = msg["op"].as_str().unwrap_or("");
    let id = msg["id"].as_str().unwrap_or("");
    if op == "manage" {
        (*s).input.reset();
        rebuild(hwnd);
        if let Some(index) = (*s)
            .rows
            .iter()
            .position(|r| matches!(&r.action, Action::Detail(value) if value == id))
        {
            (*s).selected = index;
        }
    } else if op == "check" {
        if !distributor::enabled(&(*s).settings) {
            act(hwnd, Action::Update)
        } else {
            check(hwnd, true)
        }
    } else if bundled::valid_id(id) && !(*s).busy {
        match op {
            "install" => download(hwnd, id, true),
            "auto" => {
                if !(*s).settings.manual_plugin_updates.remove(id) {
                    (*s).settings.manual_plugin_updates.insert(id.to_owned());
                }
                if !save_settings(hwnd) {
                    if !(*s).settings.manual_plugin_updates.remove(id) {
                        (*s).settings.manual_plugin_updates.insert(id.to_owned());
                    }
                }
            }
            "cancel" => {
                cancel(s, id);
                if !(*s).paths.plugins.join(id).exists() {
                    if let Err(e) = std::fs::write(bundled::removed(&(*s).paths, id), b"1") {
                        (*s).center.message = e.to_string()
                    }
                }
            }
            _ => {}
        }
    }
    push_state(hwnd)
}
pub(super) unsafe fn tick(hwnd: HWND) {
    let s = state(hwnd);
    if (*s).center.retry_at > 0 && now() >= (*s).center.retry_at {
        check(hwnd, false)
    }
    if now().saturating_sub((*s).center.last_probe) >= 300 {
        (*s).center.last_probe = now();
        if needs_repair(&(*s).paths) {
            check(hwnd, false)
        }
    }
    if (*s).busy
        || (*s).dialog
        || (*s).command_running
        || (*s).recording.is_some()
        || (*s).center.pending.is_empty()
        || (*s).sessions.has_open_windows()
        || (*s).history.ocr_pending.is_some()
    {
        return;
    }
    let staged = (*s).center.pending.remove(0);
    let id = staged.package.id.clone();
    if (*s).center.cancelled.contains(&id) {
        return;
    }
    if !(*s).sessions.release_idle(&id) {
        (*s).center.pending.push(staged);
        return;
    }
    (*s).center.jobs.insert(id.clone(), "正在校验安装…".into());
    (*s).sessions.switching = Some(id.clone());
    (*s).busy = true;
    let paths = (*s).paths.clone();
    let settings = (*s).settings.clone();
    let tx = (*s).tx.clone();
    let window = hwnd as usize;
    std::thread::spawn(move || {
        let result = staged.commit(&paths, &settings);
        let _ = tx.send(Event::Center(Change::Applied(id, result)));
        PostMessageW(window as HWND, WM_WORK, 0, 0);
    });
    push_state(hwnd)
}

pub(super) unsafe fn event(hwnd: HWND, change: Change) {
    let s = state(hwnd);
    let c = &mut (*s).center;
    match change {
        Change::Catalog(result) => {
            c.loading = false;
            match result {
                Ok(online) => {
                    c.message = "已连接官方插件库".into();
                    c.listing = online.listing.clone();
                    c.online = Some(Arc::new(online));
                    let ids: Vec<_> = c.listing.packages.keys().cloned().collect();
                    for id in ids {
                        download(hwnd, &id, false)
                    }
                }
                Err(e) => {
                    c.online = None;
                    c.message = if c.listing.packages.is_empty() {
                        "暂时无法连接插件库，已安装的插件仍可使用".into()
                    } else {
                        "当前离线，正在显示上次的目录".into()
                    };
                    c.retry_at = now() + 300;
                    let _ = std::fs::write((*s).paths.root.join("last-plugin-check.txt"), e);
                }
            }
        }
        Change::Download(id, token, result) => {
            if c.tokens.get(&id) != Some(&token) {
                return;
            }
            c.tokens.remove(&id);
            if c.cancelled.contains(&id) {
                return;
            }
            match result {
                Ok(staged) => {
                    c.jobs.insert(id, "等待空闲安装".into());
                    c.pending.push(staged);
                }
                Err(e) => {
                    c.failures.insert(id.clone());
                    c.jobs.insert(id, e);
                    c.retry_at = now() + 300;
                }
            }
        }
        Change::Applied(id, result) => {
            (*s).sessions.switching = None;
            (*s).busy = false;
            match result {
                Ok(index) => {
                    c.jobs.remove(&id);
                    c.message = "安装完成".into();
                    refresh_index(hwnd, id, index);
                }
                Err(e) => {
                    c.failures.insert(id.clone());
                    c.jobs.insert(id.clone(), e);
                    sync_hotkeys_for(hwnd, Some(&id));
                }
            }
        }
    }
    tick(hwnd);
    if matches!((*s).page, Page::Plugins) {
        rebuild(hwnd)
    } else {
        push_state(hwnd)
    }
}
pub(super) unsafe fn refresh_one(hwnd: HWND, id: String) {
    refresh_index(hwnd, id, None);
}
unsafe fn refresh_index(hwnd: HWND, id: String, validated: Option<IndexResponse>) {
    let s = state(hwnd);
    if (*s).busy {
        return;
    }
    (*s).busy = true;
    let paths = (*s).paths.clone();
    let disabled = (*s).settings.disabled_plugins.contains(&id);
    let mut cache = (*s).cache.clone();
    let tx = (*s).tx.clone();
    let window = hwnd as usize;
    std::thread::spawn(move || {
        let mut errors = Vec::new();
        if disabled {
            cache.plugins.remove(&id);
        } else {
            let result = validated.map_or_else(
                || {
                    load_plugin(&paths.plugins.join(&id))
                        .and_then(|p| run_index(&p, std::time::Duration::from_secs(30)))
                },
                Ok,
            );
            match result {
                Ok(r) => {
                    cache.plugins.insert(id.clone(), r.entries);
                    errors.extend(r.warnings);
                }
                Err(e) => {
                    errors.push(e);
                }
            }
        }
        cache.updated_at = now();
        if let Err(e) = write_json(&paths.cache(), &cache) {
            errors.push(e);
        }
        let _ = tx.send(Event::Refreshed(cache, errors, Some(id)));
        PostMessageW(window as HWND, WM_WORK, 0, 0);
    });
    push_state(hwnd)
}
