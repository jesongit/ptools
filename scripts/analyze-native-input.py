"""Check a fixed text prefix in the recorded native input window."""
import json
import subprocess
import sys
from pathlib import Path

import numpy as np

root = Path(sys.argv[1])
meta = json.loads((root / "results.json").read_text(encoding="utf-8-sig"))
video = root / meta["dynamic_input"]["recording"]
stream = json.loads(subprocess.check_output([
    "ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries",
    "stream=width,height", "-of", "json", str(video)]))["streams"][0]
width, height = stream["width"], stream["height"]
x, y, roi_width, roi_height = meta["dynamic_input"]["roi"]
decoder = subprocess.Popen(["ffmpeg", "-v", "error", "-i", str(video),
                            "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"], stdout=subprocess.PIPE)
counts = []
while True:
    frame = decoder.stdout.read(width * height * 3)
    if not frame:
        break
    assert len(frame) == width * height * 3, "Truncated decoded frame"
    pixels = np.frombuffer(frame, dtype=np.uint8).reshape(height, width, 3)
    counts.append(int((pixels[y:y+roi_height, x:x+roi_width].max(axis=2) < 110).sum()))
assert decoder.wait() == 0 and len(counts) >= 100, "Insufficient decoded native frames"
result = dict(status="passed" if min(counts) >= 50 else "failed", frames=len(counts),
              roi=[x, y, roi_width, roi_height], minimum_dark_pixels=min(counts),
              maximum_dark_pixels=max(counts), limit="Fixed prefix ROI only; not a whole-window flicker claim")
(root / "input-analysis.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
print(json.dumps(result))
assert result["status"] == "passed"
