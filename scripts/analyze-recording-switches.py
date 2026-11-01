"""Check actual desktop video for partial palettes during native tool switches."""
import json
import subprocess
import sys
from pathlib import Path
import numpy as np

root = Path(sys.argv[1]).resolve()
context = root / "results.json"
if context.exists():
    result = json.loads(context.read_text(encoding="utf-8-sig"))
    state = result.get("gif_export_state", result.get("final"))
else:
    context = root / "data/.recording-diagnostics.json"
    state = json.loads(context.read_text(encoding="utf-8-sig"))
video = root / "tool-switches.mp4"
probe = json.loads(subprocess.check_output(["ffprobe", "-v", "error", "-show_streams", "-of", "json", str(video)]))["streams"][0]
w, h = probe["width"], probe["height"]
frames = np.frombuffer(subprocess.check_output(["ffmpeg", "-v", "error", "-i", str(video), "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]), dtype=np.uint8).reshape(-1, h, w, 3)
scale = state["dpi"] / 96
unit = lambda n: round(n * scale)
roi_x, roi_y = state["rail"][0] - unit(4), state["preview"][1]
controls = {c["id"]: c for c in state["controls"]}
origin_x = controls[300]["bounds"][0] - state["rail"][0] - unit(6)
origin_y = controls[300]["bounds"][1] - state["rail"][1] - unit(6)
x = state["side"][0] + unit(30) - roi_x
strip = frames[:, :, x-unit(3):x+unit(3)].astype(np.int16)
colors = np.array([[255,59,48],[255,149,0],[255,204,0],[52,199,89],[0,113,227],[175,82,222]], dtype=np.int16)
counts = np.stack([np.all(np.abs(strip-c) <= 20, axis=3).sum(axis=(1,2)) for c in colors], axis=1)
# HDR desktop duplication can remap RGB values. Count the separated saturated
# swatches instead of assuming SDR RGB values; retain RGB counts for diagnosis.
high=strip.max(axis=3)
low=strip.min(axis=3)
rows=(((high-low)>60)&(high>120)&(low<180)).sum(axis=2)>=max(1,strip.shape[2]//2)
swatch_counts=[]
swatch_heights=[]
for row in rows:
    edges=np.diff(np.r_[False,row,False].astype(np.int8))
    lengths=np.where(edges==-1)[0]-np.where(edges==1)[0]
    swatch_counts.append(int((lengths>=unit(6)).sum()))
    swatch_heights.append(lengths[lengths>=unit(6)].tolist())
scores = []
focus_scores = []
ids = [300,301,302,303,304,305]
for tool in ids:
    b = controls[tool]["bounds"]
    l,t,r,bottom = [b[0]-origin_x-roi_x+unit(7),b[1]-origin_y-roi_y+unit(7),b[2]-origin_x-roi_x-unit(7),b[3]-origin_y-roi_y-unit(7)]
    cell=frames[:,max(0,t):min(h,bottom),max(0,l):min(w,r)]
    ink=(cell[:,:,:,0]<100)&(cell[:,:,:,1]>60)&(cell[:,:,:,2]>160)&(cell[:,:,:,2]>cell[:,:,:,0]+60)
    scores.append(ink.sum(axis=(1,2)))
    l,t,r,bottom=b[0]-origin_x-roi_x,b[1]-origin_y-roi_y,b[2]-origin_x-roi_x,b[3]-origin_y-roi_y
    box=frames[:,max(0,t):min(h,bottom),max(0,l):min(w,r)].astype(np.int16)
    border=(box[:,:,:,0]<100)&(box[:,:,:,1]>60)&(box[:,:,:,2]>160)&(box[:,:,:,2]>box[:,:,:,0]+60)
    focus_scores.append(border.sum(axis=(1,2)))
scores=np.stack(scores,axis=1)
active=np.array(ids)[scores.argmax(axis=1)]
active[scores.max(axis=1)<5]=0
# During native mouse-down/up, a focus outline can precede selected icon ink.
# Accept that explicit focus cue; a blank toolbar has neither cue and still fails.
focus_scores=np.stack(focus_scores,axis=1)
focus_only=(active==0)&(focus_scores.max(axis=1)>=10)
active[focus_only]=np.array(ids)[focus_scores[focus_only].argmax(axis=1)]
seen=set(active.tolist())
if not {301,302,303,304,305}.issubset(seen):
    raise AssertionError(f"Native tool sequence is missing from the captured monitor: {seen}")
bad=[]
for i,tool in enumerate(active):
    expected = 6 if tool in (301,302,303,304) else 0
    visible=swatch_counts[i]
    if not tool or visible!=expected or (expected==6 and min(swatch_heights[i],default=0)<unit(18)):
        bad.append({"frame":i,"tool":int(tool),"full_colors":visible,"pixels":counts[i].tolist(),"heights":swatch_heights[i]})
report={"passed":not bad,"frames":len(frames),"dpi":state["dpi"],"minimum_swatch_height":unit(6),"minimum_complete_swatch_height":unit(18),"bad_frames":bad,"unidentified_frames":int((active==0).sum()),"minimum_selected_icon_pixels":5,"focus_only_frames":int(focus_only.sum()),"least_selected_icon_pixels":int(scores.max(axis=1).min()),"scope":"Actual desktop video, selected tool icon and six separated palette swatches in the fixed property column; does not prove every pixel or other windows flicker-free"}
(root/"switch-analysis.json").write_text(json.dumps(report,indent=2),encoding="utf-8")
print(json.dumps({k:v for k,v in report.items() if k!="bad_frames"},ensure_ascii=False))
if bad:
    print(json.dumps(bad[:5]))
    raise SystemExit(1)
