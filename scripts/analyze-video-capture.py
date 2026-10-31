"""Compare video and HTML reference gray bars in native capture exports.

Run after verify-video-capture.ps1 with its report directory. No screen access.
"""
import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image


def measure(path):
    image = np.asarray(Image.open(path).convert("RGB"))
    green = ((image[:, :, 0] < 60) & (image[:, :, 1] > 180)
             & (image[:, :, 2] > 60) & (image[:, :, 2] < 170))
    rows = np.flatnonzero(green.sum(axis=1) > image.shape[1] * .35)
    groups = []
    for row in rows:
        if not groups or row > groups[-1][-1] + 1:
            groups.append([int(row)])
        else:
            groups[-1].append(int(row))
    if len(groups) != 4:
        raise ValueError(f"{path.name}: expected two complete green reference frames, got {len(groups)} edges")
    columns = np.flatnonzero(green[groups[0][0]])
    left, right = int(columns[0]), int(columns[-1])
    samples = []
    for top, bottom in ((0, 1), (2, 3)):
        y = (groups[top][-1] + groups[bottom][0]) // 2
        sample = []
        for index in range(8):
            x = int(left + (index + .5) * (right - left) / 8)
            sample.append(np.median(image[y-3:y+4, x-3:x+4], axis=(0, 1)).astype(int).tolist())
        samples.append(sample)
    error = np.abs(np.array(samples[0]) - np.array(samples[1]))
    return dict(file=path.name, video=samples[0], html=samples[1],
                max_channel_error=int(error.max()), mean_channel_error=float(error.mean()))


root = Path(sys.argv[1])
results = []
for path in sorted(root.glob("*-export.png")):
    exported = measure(path)
    if "candidate" in path.name:
        assert exported["max_channel_error"] <= 8, exported
        # Check the frozen selection on screen as well as the copied image.
        frozen = measure(path.with_name(path.name.replace("-export", "-frozen")))
        assert frozen["max_channel_error"] <= 8, frozen
        exported["frozen_max_channel_error"] = frozen["max_channel_error"]
    results.append(exported)
assert sum("candidate" in r["file"] for r in results) == 2, "Both physical monitors must be exercised"
(root / "pixel-analysis.json").write_text(json.dumps(dict(status="passed", results=results), indent=2), encoding="utf-8")
for result in results:
    print(result["file"], "max error", result["max_channel_error"], "mean error", round(result["mean_channel_error"], 2))
