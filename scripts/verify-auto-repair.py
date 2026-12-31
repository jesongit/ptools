"""Isolated native auto-repair fault acceptance against a local Release fixture.

Runs the final Windows EXE, real ZIP/SHA download, update helper and restart.
Only synthetic data and processes inside this report are changed. No system
network settings, daily data, startup entry or clipboard contents are changed.
"""
import argparse
import ctypes as c
from ctypes import wintypes as w
from datetime import datetime
import hashlib
import http.server
import json
import os
from pathlib import Path
import shutil
import subprocess
import threading
import time
from PIL import ImageGrab

parser = argparse.ArgumentParser()
parser.add_argument("distribution", type=Path)
parser.add_argument("--only-case",choices=["bare","local","uninstall","active","offline"],default="")
parser.add_argument("--timer",action="store_true")
args = parser.parse_args()
distribution = args.distribution.resolve()
package = distribution / "ptools"
root = Path(__file__).resolve().parent.parent
report = root / "artifacts" / ("auto-repair-" + datetime.now().strftime("%Y%m%d-%H%M%S"))
report.mkdir()
zip_file = next(distribution.glob("ptools-*-windows-x64.zip"))
version = zip_file.name.removeprefix("ptools-").removesuffix("-windows-x64.zip")
u = c.WinDLL("user32", use_last_error=True)
k = c.WinDLL("kernel32", use_last_error=True)
callback = c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
u.EnumWindows.argtypes = [callback, w.LPARAM]
u.GetDlgItem.argtypes = [w.HWND, c.c_int]
u.GetDlgItem.restype = w.HWND
u.GetWindowThreadProcessId.argtypes = [w.HWND, c.POINTER(w.DWORD)]
u.GetClassNameW.argtypes = [w.HWND, w.LPWSTR, c.c_int]
u.IsWindowVisible.argtypes = [w.HWND]
u.ShowWindow.argtypes = [w.HWND,c.c_int]
u.IsWindowEnabled.argtypes = [w.HWND]
u.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
u.SendMessageTimeoutW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM, w.UINT, w.UINT, c.POINTER(c.c_size_t)]
u.SendMessageTimeoutW.restype = c.c_size_t
u.SetWindowPos.argtypes = [w.HWND, w.HWND, c.c_int, c.c_int, c.c_int, c.c_int, w.UINT]
u.GetWindowRect.argtypes = [w.HWND, c.POINTER(w.RECT)]
u.GetDpiForWindow.argtypes = [w.HWND]
u.GetForegroundWindow.restype = w.HWND
u.SetForegroundWindow.argtypes = [w.HWND]
u.WindowFromPoint.argtypes = [w.POINT]
u.WindowFromPoint.restype = w.HWND
u.SetThreadDpiAwarenessContext.argtypes = [w.HANDLE]
u.SetThreadDpiAwarenessContext.restype = w.HANDLE
k.OpenProcess.argtypes = [w.DWORD, w.BOOL, w.DWORD]
k.OpenProcess.restype = w.HANDLE
k.QueryFullProcessImageNameW.argtypes = [w.HANDLE, w.DWORD, w.LPWSTR, c.POINTER(w.DWORD)]
k.CloseHandle.argtypes = [w.HANDLE]
old_dpi = u.SetThreadDpiAwarenessContext(c.c_void_p(-4))
previous = u.GetForegroundWindow()
result = {"status": "running", "version": version, "cases": [], "requests": [],
          "program_sha256": hashlib.sha256((package / "ptools.exe").read_bytes()).hexdigest(),
          "scope": "Real native program/helper; local simulated Release metadata; actual ZIP download/hash/extraction/restart; synthetic data"}
state = {"available": True, "delay": 0}
owned = []


def wait(fn, name, timeout=70):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        value = fn()
        if value:
            return value
        time.sleep(.1)
    raise AssertionError("Timeout: " + name)


def send(hwnd, msg, wp=0, lp=0):
    value = c.c_size_t()
    assert u.SendMessageTimeoutW(hwnd, msg, wp, lp, 2, 2000, c.byref(value)), (hwnd, hex(msg))
    return value.value


def text(hwnd):
    buffer = c.create_unicode_buffer(4096)
    send(hwnd, 0xD, len(buffer), c.addressof(buffer))
    return buffer.value


def pid_of(hwnd):
    pid = w.DWORD()
    u.GetWindowThreadProcessId(hwnd, c.byref(pid))
    return pid.value


def image_of(pid):
    handle = k.OpenProcess(0x1000, False, pid)
    if not handle:
        return ""
    try:
        buffer = c.create_unicode_buffer(4096)
        size = w.DWORD(len(buffer))
        return buffer.value.lower() if not k.QueryFullProcessImageNameW(handle, 0, buffer, c.byref(size)) else buffer.value.lower()
    finally:
        k.CloseHandle(handle)


def windows(folder, kind="host"):
    found = []
    @callback
    def visit(hwnd, _):
        name = c.create_unicode_buffer(256)
        u.GetClassNameW(hwnd, name, len(name))
        relevant = (kind == "host" and bool(u.GetDlgItem(hwnd, 201)) and bool(u.GetDlgItem(hwnd, 202))) or (kind == "history" and name.value == "ptools.capture.view") or (kind == "dialog" and name.value == "#32770")
        if relevant and image_of(pid_of(hwnd)).startswith(str(folder).lower() + "\\"):
            found.append(hwnd)
        return True
    u.EnumWindows(visit, 0)
    return found


def query(hwnd, value):
    send(hwnd, 0x8001)
    buffer = c.create_unicode_buffer(value)
    send(u.GetDlgItem(hwnd, 201), 0xC, 0, c.addressof(buffer))
    time.sleep(.15)


def rows(hwnd):
    box = u.GetDlgItem(hwnd, 202)
    values = []
    for index in range(send(box, 0x18B)):
        buffer = c.create_unicode_buffer(4096)
        send(box, 0x189, index, c.addressof(buffer))
        values.append(buffer.value)
    return values


def execute(hwnd, match):
    index = wait(lambda: next((i + 1 for i, title in enumerate(rows(hwnd)) if match(title)), 0), "native result") - 1
    send(u.GetDlgItem(hwnd, 202), 0x186, index)
    u.PostMessageW(hwnd, 0x8004, 13, 0)


def shot(hwnd, name, secondary=False):
    x, y = (4040, 775) if secondary else (200, 1100)
    u.SetWindowPos(hwnd, c.c_void_p(-1), x, y, 0, 0, 0x41)
    u.SetForegroundWindow(hwnd)
    time.sleep(.25)
    assert u.IsWindowVisible(hwnd), "Hidden target"
    rect = w.RECT()
    assert u.GetWindowRect(hwnd, c.byref(rect))
    center = u.WindowFromPoint(w.POINT((rect.left + rect.right) // 2, (rect.top + rect.bottom) // 2))
    assert pid_of(center) == pid_of(hwnd), "Covered target"
    pixels = ImageGrab.grab(bbox=(rect.left, rect.top, rect.right, rect.bottom), all_screens=True)
    assert sum(pixels.convert("L").histogram()[:120]) > 150, "Empty frame"
    pixels.save(report / name)
    return {"file": name, "dpi": u.GetDpiForWindow(hwnd), "bounds": [rect.left, rect.top, rect.right, rect.bottom], "pid": pid_of(hwnd)}


def stop(folder):
    assert folder.resolve().is_relative_to(report.resolve())
    env = os.environ.copy()
    env["PTOOLS_TEST_ROOT"] = str(folder) + "\\"
    # Process ownership is checked against this newly-created case directory.
    command = "$prefix=$env:PTOOLS_TEST_ROOT;Get-CimInstance Win32_Process | Where-Object {$_.ExecutablePath -and $_.ExecutablePath.StartsWith($prefix,[StringComparison]::OrdinalIgnoreCase)} | ForEach-Object {Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue}"
    subprocess.run(["pwsh", "-NoProfile", "-Command", command], env=env, capture_output=True, timeout=15)


class Release(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        assert not self.headers.get("Authorization"), "Fixture must not receive user credentials"
        result["requests"].append(self.path)
        if not state["available"]:
            self.send_error(503)
            return
        base = f"http://127.0.0.1:{self.server.server_port}"
        if self.path in ("/latest", "/github"):
            body = json.dumps({"tag_name": "v" + version, "assets": [{"name": name, "browser_download_url": base + "/" + name} for name in (zip_file.name, "SHA256SUMS.txt")]}).encode()
        elif self.path == "/SHA256SUMS.txt":
            body = f"{hashlib.sha256(zip_file.read_bytes()).hexdigest()}  {zip_file.name}\n".encode()
        elif self.path == "/" + zip_file.name:
            time.sleep(state["delay"])
            body = zip_file.read_bytes()
        else:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *_):
        pass


if not version.startswith("0.3."):
    raise SystemExit("Legacy 0.3.x test only. Use verify-renamed-update.ps1 for single-file repair.")
server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Release)
server.daemon_threads = True
thread = threading.Thread(target=server.serve_forever, daemon=True)
thread.start()


def case(name, bare=False, enabled=False):
    folder = report / name
    folder.mkdir()
    if bare:
        shutil.copy2(package / "ptools.exe", folder / "ptools.exe")
    else:
        shutil.copytree(package, folder, dirs_exist_ok=True)
    (folder / "portable.flag").write_bytes(b"")
    data = folder / "private-data"
    data.mkdir()
    base = f"http://127.0.0.1:{server.server_port}"
    hotkeys = {"capture:" + action["id"]: "" for action in json.loads((package / "plugins/capture/plugin.json").read_text(encoding="utf-8"))["actions"]}
    (data / "settings.json").write_text(json.dumps({"hotkey": "Ctrl+Alt+Shift+F11", "disabled_plugins": [] if enabled else ["capture"], "auto_update_check": False, "plugin_hotkeys": hotkeys, "update_lan_api": base + "/latest", "update_github_api": base + "/github"}), encoding="utf-8")
    private = data / "plugin-data/capture"
    private.mkdir(parents=True)
    (private / "user-history-sentinel.bin").write_bytes(b"user history: never replace")
    (private / "user-config-sentinel.bin").write_bytes(b"user plugin preferences")
    env = os.environ.copy()
    env.pop("PTOOLS_UPDATE_TOKEN", None)
    credentials = folder / "empty-credentials.txt"
    credentials.write_text("", encoding="utf-8")
    env["PTOOLS_UPDATE_TOKEN_FILE"] = str(credentials)
    owned.append(folder)
    return folder, data, env


def start(folder, data, env):
    process = subprocess.Popen([str(folder / "ptools.exe"), "--data-dir", str(data), "--show"], env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, creationflags=subprocess.CREATE_NO_WINDOW)
    hwnd = wait(lambda: next(iter(windows(folder)), 0), "native startup")
    return process, hwnd


def doctor(folder, data, env):
    process = subprocess.run([str(folder / "ptools.exe"), "--data-dir", str(data), "--doctor"], env=env, capture_output=True, timeout=15, creationflags=subprocess.CREATE_NO_WINDOW)
    assert process.returncode == 0, process.stderr
    return json.loads(process.stdout.decode("utf-8-sig"))


def preserved(data, settings):
    assert (data / "settings.json").read_bytes() == settings
    assert (data / "plugin-data/capture/user-history-sentinel.bin").read_bytes() == b"user history: never replace"
    assert (data / "plugin-data/capture/user-config-sentinel.bin").read_bytes() == b"user plugin preferences"


def restarted(folder, old_pid):
    return wait(lambda: next((h for h in windows(folder) if pid_of(h) != old_pid and (folder / "plugins/capture/ptools-capture.exe").is_file()), 0), "same-version repair restart")


try:
    if not args.only_case or args.only_case=="bare":
        folder, data, env = case("bare-exe", bare=True)
        saved = (data / "settings.json").read_bytes()
        state["delay"] = 8
        process, hwnd = start(folder, data, env)
        query(hwnd, "更新")
        wait(lambda: any("修复" in name for name in rows(hwnd)), "repair state")
        assert not u.IsWindowEnabled(u.GetDlgItem(hwnd,410)) and "修复" in text(u.GetDlgItem(hwnd,410))
        frame = shot(hwnd, "repair-progress-168dpi.png")
        query(hwnd, "=1+2")
        wait(lambda: text(u.GetDlgItem(hwnd, 205)).strip() == "3", "input remains responsive during download")
        new = restarted(folder, process.pid)
        state["delay"] = 0
        assert (data / "plugins/capture/ptools-capture.exe").exists()
        assert "已修复到 " + version in (data / "last-update.txt").read_text(encoding="utf-8")
        wait(lambda: (folder / ".ptools/backup/old/ptools.exe").exists(), "completed update consolidated after helper exit")
        assert not list(folder.glob(".ptools-update-*"))
        assert [path.name for path in (folder / ".ptools").iterdir()] == ["backup"]
        result["update_storage"] = "single .ptools/backup; real helper exited; staging removed"
        preserved(data, saved)
        result["cases"].append({"name": "bare EXE bootstrap / same version / responsive input", "passed": True, "frame": frame, "old_pid": process.pid, "new_pid": pid_of(new)})
        print("PASS:",result["cases"][-1]["name"],flush=True)
        stop(folder)

    if not args.only_case or args.only_case=="local":
        folder, data, env = case("local-damage")
        doctor(folder, data, env)
        saved = (data / "settings.json").read_bytes()
        for fault in ("exe", "directory", "manifest"):
            target = data / "plugins/capture"
            if fault == "exe":
                (target / "ptools-capture.exe").unlink()
            elif fault == "directory":
                assert target.resolve().is_relative_to(folder.resolve())
                shutil.rmtree(target)
            else:
                (target / "plugin.json").write_bytes(b"broken manifest")
            count = len(result["requests"])
            process, hwnd = start(folder, data, env)
            assert hashlib.sha256((target / "ptools-capture.exe").read_bytes()).digest() == hashlib.sha256((folder / "plugins/capture/ptools-capture.exe").read_bytes()).digest()
            assert len(result["requests"]) == count, "Healthy local source should not download"
            preserved(data, saved)
            stop(folder)
        result["cases"].append({"name": "local missing EXE / whole directory / malformed manifest", "passed": True})

    if not args.only_case or args.only_case=="uninstall":
        folder, data, env = case("user-uninstall")
        doctor(folder, data, env)
        process, hwnd = start(folder, data, env)
        query(hwnd, "插件")
        execute(hwnd, lambda name: name == "插件管理")
        wait(lambda: any("截图" in title for title in rows(hwnd)), "plugin management")
        index = next(i for i, name in enumerate(rows(hwnd)) if "截图" in name)
        send(u.GetDlgItem(hwnd, 202), 0x186, index)
        send(hwnd, 0x111, (1 << 16) | 202)
        button = wait(lambda: next((u.GetDlgItem(hwnd, i) for i in range(410, 418) if "卸载插件" in text(u.GetDlgItem(hwnd, i))), 0), "uninstall action")
        wait(lambda:u.IsWindowEnabled(button),"uninstall enabled")
        u.PostMessageW(button, 0xF5, 0, 0)
        dialog = wait(lambda: next((h for h in windows(folder,"dialog") if u.IsWindowVisible(h) and u.GetDlgItem(h,6)),0), "uninstall confirmation with Yes button")
        u.SetForegroundWindow(dialog)
        u.PostMessageW(dialog, 0x111, 6, u.GetDlgItem(dialog,6))
        wait(lambda: (data / "removed-bundled-capture").exists() and not (data / "plugins/capture").exists(), "explicit opt-out")
        time.sleep(.5)
        saved = (data / "settings.json").read_bytes()
        (folder / "plugins/capture/ptools-capture.exe").unlink()
        restarted(folder, process.pid)
        assert not (data / "plugins/capture").exists()
        assert (data / "removed-bundled-capture").exists()
        preserved(data, saved)
        result["cases"].append({"name": "GUI explicit uninstall survives full same-version repair", "passed": True})
        print("PASS:",result["cases"][-1]["name"],flush=True)
        stop(folder)

    if not args.only_case or args.only_case=="active":
        folder, data, env = case("active-tool", enabled=True)
        doctor(folder, data, env)
        process, hwnd = start(folder, data, env)
        query(hwnd, "图片历史")
        execute(hwnd, lambda title: "图片历史" in title)
        history = wait(lambda: next((h for h in windows(folder, "history") if u.IsWindowVisible(h)), 0), "owned tool window")
        # Keep the real tool window open, but off-screen and not focused so the
        # test does not capture unrelated keyboard input during the timer wait.
        u.SetWindowPos(history,None,-30000,-30000,0,0,0x15)
        if previous:u.SetForegroundWindow(previous)
        saved = (data / "settings.json").read_bytes()
        result["active_probe"]={"host_pid":process.pid,"history_pid":pid_of(history),"history_hwnd":history,"history_image":image_of(pid_of(history))}
        (folder / "plugins/capture/ptools-capture.exe").unlink()
        if args.only_case=="active" and not args.timer:
            query(hwnd,"更新");execute(hwnd,lambda title:"更新" in title or "修复" in title)
        wait(lambda: (data / "last-repair.txt").exists() and "修复包已校验" in (data / "last-repair.txt").read_text(encoding="utf-8"), "verified pending repair processed by UI")
        time.sleep(4)
        result["active_probe"].update(after_host_exit=process.poll(),after_history_visible=u.IsWindowVisible(history),after_history_pid=pid_of(history),source_restored=(folder / "plugins/capture/ptools-capture.exe").exists())
        assert process.poll() is None and u.IsWindowVisible(history) and not (folder / "plugins/capture/ptools-capture.exe").exists(), "Repair interrupted an active tool"
        u.ShowWindow(history,0)
        time.sleep(3)
        assert process.poll() is None and not (folder / "plugins/capture/ptools-capture.exe").exists(), "Repair interrupted a hidden but open tool"
        result["active_probe"]["hidden_window_waited"]=True
        u.PostMessageW(history, 0x10, 0, 0)
        restarted(folder, process.pid)
        preserved(data, saved)
        result["cases"].append({"name": "prepared repair waits for open owned tool to close (off-screen fixture)", "passed": True})
        stop(folder)

    if not args.only_case or args.only_case=="offline":
        state["available"] = False
        folder, data, env = case("offline-retry", bare=True)
        saved = (data / "settings.json").read_bytes()
        process, hwnd = start(folder, data, env)
        wait(lambda: (data / "last-repair.txt").exists(), "offline repair error")
        query(hwnd, "更新")
        wait(lambda:u.IsWindowEnabled(u.GetDlgItem(hwnd,410)),"repair retry enabled")
        assert "重试修复" in text(u.GetDlgItem(hwnd,410))
        frame = shot(hwnd, "repair-error-96dpi.png", secondary=True)
        count = len(result["requests"])
        time.sleep(3)
        assert len(result["requests"]) == count and process.poll() is None, "Offline retry storm or unwanted restart"
        state["available"] = True
        execute(hwnd, lambda title: "修复" in title)
        restarted(folder, process.pid)
        preserved(data, saved)
        result["cases"].append({"name": "offline keeps UI / backoff / manual retry restores same version", "passed": True, "frame": frame})
        stop(folder)
    result["status"] = "passed"
    print(json.dumps({"status": result["status"], "cases": result["cases"]}, ensure_ascii=True))
except Exception as error:
    result["status"] = "failed"
    result["error"] = str(error)
    raise
finally:
    for folder in owned:
        stop(folder)
    server.shutdown()
    thread.join(timeout=5)
    u.SetThreadDpiAwarenessContext(old_dpi)
    if previous:
        u.SetForegroundWindow(previous)
    (report / "result.json").write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
    print("Evidence:", report)
