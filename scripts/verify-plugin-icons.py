"""Native icon resources and plugin-list acceptance; only artifacts data changes."""
from pathlib import Path
import struct
import zipfile

# Reuse the bounded Win32 adapter, not its HTTP fixture or repair test body.
adapter = Path(__file__).with_name("verify-auto-repair.py")
prefix = adapter.read_text(encoding="utf-8").split("class Release(", 1)[0]
exec(compile(prefix.replace('"auto-repair-"', '"plugin-icons-"'), str(adapter), "exec"))

k.LoadLibraryExW.argtypes = [w.LPCWSTR, w.HANDLE, w.DWORD]
k.LoadLibraryExW.restype = w.HANDLE
k.FindResourceW.argtypes = [w.HANDLE, c.c_void_p, c.c_void_p]
k.FindResourceW.restype = w.HANDLE
k.SizeofResource.argtypes = [w.HANDLE, w.HANDLE]
k.LoadResource.argtypes = [w.HANDLE, w.HANDLE]
k.LoadResource.restype = w.HANDLE
k.LockResource.argtypes = [w.HANDLE]
k.LockResource.restype = c.c_void_p
k.FreeLibrary.argtypes = [w.HANDLE]


def icons(exe):
    module = k.LoadLibraryExW(str(exe), None, 0x22)
    assert module, exe
    def resource(kind, ident):
        entry = k.FindResourceW(module, ident, kind)
        assert entry, (exe, kind, ident)
        return c.string_at(k.LockResource(k.LoadResource(module, entry)), k.SizeofResource(module, entry))
    try:
        group = resource(14, 1)
        count = struct.unpack_from("<H", group, 4)[0]
        return [hashlib.sha256(resource(3, struct.unpack_from("<H", group, 6 + i * 14 + 12)[0])).hexdigest() for i in range(count)]
    finally:
        k.FreeLibrary(module)


def start(folder, data):
    # Exercise extended local paths as returned by Windows current_exe too.
    process = subprocess.Popen([str(folder / "ptools.exe"), "--hidden", "--data-dir", "\\\\?\\" + str(data)])
    owned.append(folder)
    hwnd = wait(lambda: next(iter(windows(folder)), 0), "isolated native host")
    return process, hwnd


def choose(hwnd, title):
    index = wait(lambda: next((i + 1 for i, value in enumerate(rows(hwnd)) if value == title), 0), title) - 1
    box = u.GetDlgItem(hwnd, 202)
    send(box, 0x186, index)
    send(hwnd, 0x111, 202 | (1 << 16), box)
    time.sleep(.15)


def settings(data):
    hotkeys = {"capture:" + action["id"]: "" for action in json.loads((package / "plugins/capture/plugin.json").read_text(encoding="utf-8"))["actions"]}
    (data / "settings.json").write_text(json.dumps({"hotkey": "Ctrl+Alt+Shift+F11", "disabled_plugins": ["capture"], "auto_update_check": False, "plugin_hotkeys": hotkeys, "update_lan_api": "http://127.0.0.1:9/latest", "update_github_api": "http://127.0.0.1:9/latest"}), encoding="utf-8")


def doctor(folder, data):
    process = subprocess.run([str(folder / "ptools.exe"), "--data-dir", str(data), "--doctor"], capture_output=True, timeout=40)
    assert process.returncode == 0, process.stderr
    value = json.loads(process.stdout)
    assert not value["errors"], value["errors"]
    return value


try:
    reference = icons(package / "ptools.exe")
    ico = (root / "assets/ptools.ico").read_bytes()
    asset = []
    for i in range(struct.unpack_from("<H", ico, 4)[0]):
        size, offset = struct.unpack_from("<II", ico, 6 + i * 16 + 8)
        asset.append(hashlib.sha256(ico[offset:offset + size]).hexdigest())
    assert reference == asset and len(asset) == 10
    result["resources"] = {"frames": len(asset), "image_hashes": reference, "checked": []}
    for ident in ("applications", "capture"):
        exe = package / "plugins" / ident / f"ptools-{ident}.exe"
        assert icons(exe) == reference
        archive = next(distribution.glob(ident + "-*.ptplugin"))
        target = report / ("standalone-" + ident)
        with zipfile.ZipFile(archive) as z:
            z.extractall(target)
        assert icons(target / exe.name) == reference
        result["resources"]["checked"].append({"plugin": ident, "package": archive.name, "program_sha256": hashlib.sha256(exe.read_bytes()).hexdigest()})

    before = report / "before"
    shutil.copytree(root / "dist/release-0.3.6/ptools", before)
    data = before / "private-data"
    data.mkdir()
    settings(data)
    doctor(before, data)
    fallback = data / "plugins/icon-fallback"
    fallback.mkdir()
    (fallback / "plugin.json").write_text(json.dumps({"schema_version": 1, "id": "icon-fallback", "name": "静态插件示例", "version": "1.0.0", "runtime": "config", "entries": []}), encoding="utf-8")
    process, hwnd = start(before, data)
    query(hwnd, "插件")
    execute(hwnd, lambda title: title == "插件管理")
    choose(hwnd, "截图与贴图")
    result["before_frames"] = [shot(hwnd, "before-168dpi.png"), shot(hwnd, "before-96dpi.png", True)]
    stop(before)

    after = report / "after"
    shutil.copytree(package, after)
    current = after / "private-data"
    shutil.copytree(data, current)
    saved = (current / "settings.json").read_bytes()
    state = doctor(after, current)
    assert (current / "settings.json").read_bytes() == saved
    result["plugins"] = {p["id"]: p["version"] for p in state["plugins"]}
    assert result["plugins"]["applications"] == "0.1.7" and result["plugins"]["capture"] == "0.3.5"
    for ident in ("applications", "capture"):
        assert icons(current / "plugins" / ident / f"ptools-{ident}.exe") == reference
    for index in (1, 2):
        legacy = after / f".ptools-update-{index}-123"
        (legacy / "old").mkdir(parents=True)
        shutil.copy2(before / "ptools.exe", legacy / "old/ptools.exe")
        shutil.copy2(before / "ptools.exe", legacy / "update-helper.exe")
        (legacy / "plan.json").write_text(json.dumps({"parent": 0, "target": str(after), "data": str(current), "files": ["ptools.exe"], "version": "0.3.6"}), encoding="utf-8")
        time.sleep(.02)
    process, hwnd = start(after, current)
    wait(lambda: (after / ".ptools/backup/old/ptools.exe").exists() and not list(after.glob(".ptools-update-*")), "legacy updates consolidated into one .ptools backup")
    assert not (after / ".ptools/backup/update-helper.exe").exists()
    result["legacy_cleanup"] = "two owned legacy workspaces consolidated; one backup; installed plugins/settings retained"
    query(hwnd, "插件")
    execute(hwnd, lambda title: title == "插件管理")
    choose(hwnd, "截图与贴图")
    time.sleep(1)
    result["after_frames"] = [shot(hwnd, "plugins-disabled-168dpi.png"), shot(hwnd, "plugins-disabled-96dpi.png", True)]
    u.PostMessageW(hwnd, 0x111, 411, u.GetDlgItem(hwnd, 411))
    wait(lambda: "停用插件" in text(u.GetDlgItem(hwnd, 411)), "plugin enabled")
    result["after_frames"].append(shot(hwnd, "plugins-enabled-96dpi.png", True))
    wait(lambda: u.IsWindowEnabled(u.GetDlgItem(hwnd, 411)), "refresh finished before next toggle")
    choose(hwnd, "截图与贴图")
    u.PostMessageW(hwnd, 0x111, 411, u.GetDlgItem(hwnd, 411))
    time.sleep(6)  # Existing graceful plugin shutdown is bounded at five seconds.
    wait(lambda: "启用插件" in text(u.GetDlgItem(hwnd, 411)), "plugin disabled again")
    execute(hwnd, lambda title: title == "截图与贴图")
    wait(lambda: "截图" in rows(hwnd), "plugin shortcut management")
    u.PostMessageW(hwnd, 0x8004, 27, 0)
    wait(lambda: "安装本地插件" in rows(hwnd), "return to plugin management")
    choose(hwnd, "静态插件示例")
    result["after_frames"].append(shot(hwnd, "plugins-fallback-96dpi.png", True))
    query(hwnd, "设备管理器")
    wait(lambda: any("设备管理器" in value for value in rows(hwnd)), "neighbor application search")
    time.sleep(.5)
    result["after_frames"].append(shot(hwnd, "search-96dpi.png", True))
    result.update(status="passed", scope="Real native builds on two physical screens; extracted complete/standalone packages; old installed plugins upgraded in synthetic data; daily run untouched")
    print(json.dumps({"status": result["status"], "plugins": result["plugins"], "frames": len(reference)}))
finally:
    for folder in owned:
        stop(folder)
    u.SetThreadDpiAwarenessContext(old_dpi)
    if previous:
        u.SetForegroundWindow(previous)
    (report / "result.json").write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
    print("Evidence:", report)
