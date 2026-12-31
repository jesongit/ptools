"""Native updater check with per-process transport fault injection; never installs.

Block api.github.com CONNECT, tunnel gh.pid.im without decrypting TLS. This does
not alter system proxy, DNS, firewall, daily configuration or running processes.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import select
import socket
import socketserver
import subprocess
import threading
from datetime import datetime

parser = argparse.ArgumentParser()
parser.add_argument("executable", type=Path)
args = parser.parse_args()
exe = args.executable.resolve()
if not subprocess.check_output([str(exe), "--help"], timeout=10).startswith(b"ptools 0.3."):
    raise SystemExit("Legacy 0.3.x test only. Use verify-distribution.ps1 for Distributor.")
root = Path(__file__).resolve().parent.parent
report = root / "artifacts" / ("update-proxy-" + datetime.now().strftime("%Y%m%d-%H%M%S"))
data = report / "data"
data.mkdir(parents=True)
(data / "settings.json").write_text(json.dumps({
    "update_lan_api": "http://127.0.0.1:1/unreachable",
    "update_github_api": "https://api.github.com/repos/jesongit/ptools/releases/latest",
    "auto_update_check": False,
}), encoding="utf-8")
credentials = report / "empty-credentials.txt"
credentials.write_text("", encoding="utf-8")
events = []


class Tunnel(socketserver.BaseRequestHandler):
    def handle(self):
        self.request.settimeout(10)
        headers = bytearray()
        while b"\r\n\r\n" not in headers and len(headers) < 16384:
            part = self.request.recv(4096)
            if not part:
                return
            headers.extend(part)
        first = bytes(headers).split(b"\r\n", 1)[0].decode("ascii")
        method, target, _ = first.split(" ", 2)
        if method != "CONNECT" or target != "gh.pid.im:443":
            events.append({"target": target, "result": "blocked"})
            self.request.sendall(b"HTTP/1.1 502 Injected direct outage\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            return
        events.append({"target": target, "result": "tunnel"})
        with socket.create_connection(("gh.pid.im", 443), timeout=10) as remote:
            self.request.sendall(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            while True:
                ready, _, _ = select.select([self.request, remote], [], [], 20)
                if not ready:
                    return
                for source in ready:
                    chunk = source.recv(65536)
                    if not chunk:
                        return
                    destination = remote if source is self.request else self.request
                    destination.sendall(chunk)


class Server(socketserver.ThreadingTCPServer):
    daemon_threads = True


result = {"status": "running", "executable": str(exe),
          "sha256": hashlib.sha256(exe.read_bytes()).hexdigest(),
          "data": str(data), "events": events,
          "scope": "Actual native executable; injected direct API outage; real HTTPS relay checksum fetch; no install"}
try:
    with Server(("127.0.0.1", 0), Tunnel) as server:
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        env = os.environ.copy()
        for key in ("HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "http_proxy", "https_proxy", "all_proxy"):
            env[key] = f"http://127.0.0.1:{server.server_address[1]}"
        for key in ("NO_PROXY", "no_proxy", "PTOOLS_UPDATE_TOKEN"):
            env.pop(key, None)
        env["PTOOLS_UPDATE_TOKEN_FILE"] = str(credentials)
        try:
            process = subprocess.run([str(exe), "--data-dir", str(data), "--check-update"],
                                     env=env, capture_output=True, timeout=65,
                                     creationflags=subprocess.CREATE_NO_WINDOW)
        finally:
            server.shutdown()
            worker.join(timeout=5)
    result["exit_code"] = process.returncode
    result["stdout"] = process.stdout.decode("utf-8", errors="replace")
    result["stderr"] = process.stderr.decode("utf-8", errors="replace")
    assert process.returncode == 0, result
    response = json.loads(result["stdout"])
    assert "GitHub代理" in response["message"], response
    assert any(e == {"target": "api.github.com:443", "result": "blocked"} for e in events), events
    assert any(e == {"target": "gh.pid.im:443", "result": "tunnel"} for e in events), events
    # The public release may catch up later; the updater's version parser decides
    # availability. This fixture never invokes --update or launches an installer.
    result["status"] = "passed"
    print(json.dumps({"status": "passed", "response": response, "events": events}, ensure_ascii=True))
except Exception as error:
    result["status"] = "failed"
    result["error"] = str(error)
    raise
finally:
    (report / "result.json").write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
    print("Evidence:", report)
