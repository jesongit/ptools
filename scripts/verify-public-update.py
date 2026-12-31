"""End-to-end proof that the updater downloads through the public Forgejo.

An isolated copy of the package has one REQUIRED file removed. The host's own repair
path (TIMER_REPAIR -> check_repair -> prepare_repair) must fetch the same-version full
package via the configured primary source and restore the file. A local CONNECT proxy
is injected only into this child process; it tunnels everything and records targets and
relayed bytes, so a multi-megabyte transfer through `git.posase.net:443` is direct
evidence the asset came from the public origin, not from the LAN address Forgejo
advertises in `browser_download_url`.

Never touches the daily run/ instance, system proxy, DNS or firewall.
"""
import hashlib
import json
import os
import select
import shutil
import socket
import socketserver
import subprocess
import sys
import threading
import time
from datetime import datetime
from pathlib import Path

root = Path(__file__).resolve().parent.parent
package = Path(sys.argv[1]).resolve()
if not subprocess.check_output([str(package / "ptools.exe"), "--help"], timeout=10).startswith(b"ptools 0.3."):
    raise SystemExit("Legacy 0.3.x test only. Use verify-distribution.ps1 for Distributor.")
report = root / "artifacts" / ("public-update-" + datetime.now().strftime("%Y%m%d-%H%M%S"))
app = report / "app"
data = report / "data"
data.mkdir(parents=True)
shutil.copytree(package, app)
exe = app / "ptools.exe"
victim = app / "plugins" / "capture" / "ptools-capture.exe"
expected = hashlib.sha256(victim.read_bytes()).hexdigest()
victim.unlink()

(data / "settings.json").write_text(json.dumps({
    "hotkey": "Ctrl+Alt+Shift+Space",
    "auto_update_check": False,
    "update_lan_api": "https://git.posase.net/api/v1/repos/posase/ptools/releases/latest",
    "update_github_api": "http://127.0.0.1:1/unreachable",
}), encoding="utf-8")
(data / "empty-credentials.txt").write_text("", encoding="utf-8")

events = []


class Tunnel(socketserver.BaseRequestHandler):
    def handle(self):
        self.request.settimeout(20)
        headers = bytearray()
        while b"\r\n\r\n" not in headers and len(headers) < 16384:
            part = self.request.recv(4096)
            if not part:
                return
            headers.extend(part)
        first = bytes(headers).split(b"\r\n", 1)[0].decode("ascii")
        method, target, _ = first.split(" ", 2)
        if method != "CONNECT":
            events.append({"target": target, "result": "blocked-non-connect"})
            self.request.sendall(b"HTTP/1.1 502\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            return
        host, port = target.rsplit(":", 1)
        relayed = 0
        try:
            # This host advertises AAAA records that are black-holed from the test machine;
            # sequential create_connection would stall on them past the client's 5 s connect
            # timeout. Prefer IPv4 for the upstream leg (the client side is unaffected).
            try:
                addr4 = socket.getaddrinfo(host, int(port), socket.AF_INET, socket.SOCK_STREAM)[0][4]
                remote = socket.create_connection(addr4, timeout=15)
            except OSError:
                remote = socket.create_connection((host, int(port)), timeout=15)
            with remote:
                self.request.sendall(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                while True:
                    ready, _, _ = select.select([self.request, remote], [], [], 30)
                    if not ready:
                        break
                    for source in ready:
                        chunk = source.recv(65536)
                        if not chunk:
                            raise StopIteration
                        relayed += len(chunk)
                        (remote if source is self.request else self.request).sendall(chunk)
        except (OSError, StopIteration):
            pass
        finally:
            events.append({"target": target, "result": "tunnel", "bytes": relayed})


class Server(socketserver.ThreadingTCPServer):
    daemon_threads = True
    allow_reuse_address = True


result = {"status": "running", "executable": str(exe), "report": str(report), "events": events,
          "scope": "Isolated package copy with a removed REQUIRED file; real host repair path; "
                   "injected per-process CONNECT proxy records every tunneled target and byte count; "
                   "daily run/ instance, system proxy and network untouched"}
procs = []
try:
    with Server(("127.0.0.1", 0), Tunnel) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        env = os.environ.copy()
        for key in ("HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"):
            env[key] = f"http://127.0.0.1:{server.server_address[1]}"
        env["PTOOLS_UPDATE_TOKEN_FILE"] = str(data / "empty-credentials.txt")
        env.pop("PTOOLS_UPDATE_TOKEN", None)
        env.pop("FORGEJO_TOKEN", None)
        p = subprocess.Popen([str(exe), "--hidden", "--data-dir", str(data)], env=env,
                             creationflags=0x08000000, cwd=str(app))
        procs.append(p)
        deadline = time.time() + 150
        restored = False
        while time.time() < deadline:
            if victim.exists() and victim.stat().st_size > 0 and hashlib.sha256(victim.read_bytes()).hexdigest() == expected:
                restored = True
                break
            time.sleep(1)
        time.sleep(3)
        # Whatever the host spawned afterwards (the relaunched GUI) also inherited the proxy env.
        out = subprocess.run(["powershell", "-NoProfile", "-Command",
                              f"Get-CimInstance Win32_Process -Filter \"Name='ptools.exe'\" | Where-Object {{ $_.ExecutablePath -eq '{str(exe)}' }} | Select-Object -ExpandProperty ProcessId"],
                             capture_output=True, text=True)
        pids = [int(x) for x in out.stdout.split()]
        result["restored"] = restored
        result["restored_sha256_matches"] = restored
        result["repair_attempt"] = json.loads((data / "repair-attempt.json").read_text(encoding="utf-8")) if (data / "repair-attempt.json").exists() else None
        result["last_update"] = (data / "last-update.txt").read_text(encoding="utf-8").strip() if (data / "last-update.txt").exists() else None
        result["backup_dir"] = (app / ".ptools" / "backup").exists()
        result["running_pids_after"] = pids
        tunnels = [e for e in events if e["result"] == "tunnel"]
        result["git_posase_net"] = [e for e in tunnels if e["target"].startswith("git.posase.net")]
        result["lan_targets"] = [e for e in tunnels if e["target"].startswith("192.168.")]
        result["other_targets"] = [e for e in tunnels if not e["target"].startswith(("git.posase.net", "192.168."))]
        big = max((e["bytes"] for e in result["git_posase_net"]), default=0)
        result["status"] = "passed" if restored and big > 3_000_000 and not result["lan_targets"] else "failed"
        (report / "result.json").write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
        print(json.dumps({k: v for k, v in result.items() if k != "events"}, ensure_ascii=False, indent=2))
        print("Evidence:", report)
finally:
    for q in procs:
        if q.poll() is None:
            q.kill()
    # The relaunch creates a new process with the same executable; stop only isolated copies.
    subprocess.run(["powershell", "-NoProfile", "-Command",
                    f"Get-CimInstance Win32_Process -Filter \"Name='ptools.exe' OR Name='ptools-capture.exe'\" | Where-Object {{ $_.ExecutablePath -like '{str(app)}*' -or $_.ExecutablePath -like '{str(data)}*' }} | ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }}"],
                   capture_output=True)
