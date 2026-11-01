"""Explicitly fault one replaceable bundle-source file in the daily run install.

Never alters installed plugins or user data. Requires --apply-fault. Automatic
same-version repair must use the published Release; copying a build is not used.
The original source file is archived and restored only if this acceptance fails.
"""
import argparse
from datetime import datetime
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import time

parser = argparse.ArgumentParser()
parser.add_argument("--apply-fault", action="store_true")
parser.add_argument("--version", required=True)
args = parser.parse_args()
assert args.apply_fault, "Pass --apply-fault to explicitly exercise daily repair"
root = Path(__file__).resolve().parent.parent
run = root / "run"
data = run / "data"
source = run / "plugins/capture/ptools-capture.exe"
expected = root / f"dist/release-{args.version}/ptools/plugins/capture/ptools-capture.exe"
report = root / "artifacts" / ("running-repair-" + datetime.now().strftime("%Y%m%d-%H%M%S"))
report.mkdir()


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def processes():
    command = "@(Get-CimInstance Win32_Process | Where-Object Name -like 'ptools*' | Select-Object ProcessId,ParentProcessId,ExecutablePath,CommandLine) | ConvertTo-Json -Compress"
    response = subprocess.run(["pwsh", "-NoProfile", "-Command", command], capture_output=True, timeout=15)
    assert response.returncode == 0
    result = json.loads(response.stdout.decode("utf-8-sig"))
    return result if isinstance(result, list) else [result]


def host(items):
    matches = [p for p in items if str(p.get("ExecutablePath", "")).lower() == str(run / "ptools.exe").lower()]
    assert len(matches) == 1, matches
    return matches[0]


def protected():
    files = [p for p in (data / "plugin-data").rglob("*") if p.is_file() and not any(x.startswith(".") for x in p.relative_to(data).parts)]
    files += [p for p in (data / "plugins").rglob("*") if p.is_file()]
    files += [p for p in data.glob("removed-bundled-*") if p.is_file()]
    files += [p for p in [data / "settings.json", data / "settings.json.bak", data / "bundled-state.json", data / "bundled-state.json.bak", run / "portable.flag"] if p.exists()]
    return {str(p.relative_to(root)): sha(p) for p in files}


initial = processes()
original = host(initial)
before = protected()
backup = report / "source-before.exe"
result = {"status": "running", "version": args.version, "old_pid": original["ProcessId"],
          "source_file": str(source), "scope": "Delete one daily bundle-source executable; preserve installed plugins and all user data; real published same-version update"}
faulted = False
try:
    assert source.resolve().parent == (run / "plugins/capture").resolve()
    assert source.resolve().is_relative_to(run.resolve())
    assert not (os.lstat(source).st_file_attributes & 0x400), "Refuse reparse target"
    assert sha(source) == sha(expected), "Source does not match published build"
    shutil.copy2(source, backup)
    (report / "protected-before.json").write_text(json.dumps(before, indent=2), encoding="utf-8")
    source.unlink()
    faulted = True
    started = time.monotonic()
    end = started + 150
    while time.monotonic() < end:
        if source.is_file() and sha(source) == sha(expected):
            current = processes()
            matches = [p for p in current if str(p.get("ExecutablePath", "")).lower() == str(run / "ptools.exe").lower()]
            if len(matches) == 1 and matches[0]["ProcessId"] != original["ProcessId"]:
                break
        time.sleep(.4)
    else:
        raise AssertionError("Automatic daily same-version repair did not finish in 150 seconds")
    time.sleep(1)
    current = processes()
    assert len(current) == 2, current
    new_host = host(current)
    children = [p for p in current if p["ParentProcessId"] == new_host["ProcessId"] and str(p.get("ExecutablePath", "")).lower() == str(data / "plugins/capture/ptools-capture.exe").lower()]
    assert len(children) == 1, current
    after = protected()
    changed = [name for name, digest in before.items() if after.get(name) != digest]
    assert not changed, changed
    log = (data / "last-update.txt").read_text(encoding="utf-8")
    assert log == "已修复到 " + args.version, log
    result.update(status="passed", new_pid=new_host["ProcessId"], processes=current,
                  elapsed_seconds=round(time.monotonic() - started, 3),
                  protected_files=len(before), changed=changed, source_sha256=sha(source),
                  program_sha256=sha(run / "ptools.exe"), log=log)
    print(json.dumps({k: result[k] for k in ("status", "old_pid", "new_pid", "elapsed_seconds", "protected_files", "changed", "log")}, ensure_ascii=True))
except Exception as error:
    result["status"] = "failed"
    result["error"] = str(error)
    if faulted and not source.exists():
        # Failure recovery of the archived original is not counted as acceptance.
        assert source.parent.resolve().is_relative_to(run.resolve())
        shutil.copy2(backup, source)
        result["archived_source_restored_after_failure"] = True
    raise
finally:
    (report / "result.json").write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")
    print("Evidence:", report)
