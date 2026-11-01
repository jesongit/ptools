"""Real capture/replay using a synthetic desktop; no clipboard writes or daily data."""
from pathlib import Path
from PIL import Image
adapter = Path(__file__).with_name("verify-auto-repair.py")
prefix = adapter.read_text(encoding="utf-8").split("class Release(", 1)[0]
exec(compile(prefix.replace('"auto-repair-"', '"history-replay-"'), str(adapter), "exec"))
g = c.WinDLL("gdi32")
proc_type = c.WINFUNCTYPE(c.c_ssize_t, w.HWND, w.UINT, w.WPARAM, w.LPARAM)
class WC(c.Structure):
    _fields_=[("style",w.UINT),("proc",proc_type),("cls",c.c_int),("wnd",c.c_int),("instance",w.HINSTANCE),("icon",w.HICON),("cursor",w.HANDLE),("brush",w.HBRUSH),("menu",w.LPCWSTR),("name",w.LPCWSTR)]
class PAINT(c.Structure):
    _fields_=[("dc",w.HDC),("erase",w.BOOL),("rect",w.RECT),("restore",w.BOOL),("update",w.BOOL),("reserved",c.c_byte*32)]
u.DefWindowProcW.argtypes=[w.HWND,w.UINT,w.WPARAM,w.LPARAM];u.DefWindowProcW.restype=c.c_ssize_t
u.CreateWindowExW.argtypes=[w.DWORD,w.LPCWSTR,w.LPCWSTR,w.DWORD,c.c_int,c.c_int,c.c_int,c.c_int,w.HWND,w.HMENU,w.HINSTANCE,c.c_void_p];u.CreateWindowExW.restype=w.HWND
u.BeginPaint.argtypes=[w.HWND,c.POINTER(PAINT)];u.BeginPaint.restype=w.HDC
u.EndPaint.argtypes=[w.HWND,c.POINTER(PAINT)];u.FillRect.argtypes=[w.HDC,c.POINTER(w.RECT),w.HBRUSH]
u.InvalidateRect.argtypes=[w.HWND,c.c_void_p,w.BOOL];u.UpdateWindow.argtypes=[w.HWND];u.DestroyWindow.argtypes=[w.HWND]
g.CreateSolidBrush.argtypes=[w.DWORD];g.CreateSolidBrush.restype=w.HBRUSH;g.DeleteObject.argtypes=[w.HANDLE]
u.GetDC.argtypes=[w.HWND];u.GetDC.restype=w.HDC;u.ReleaseDC.argtypes=[w.HWND,w.HDC]
g.GetPixel.argtypes=[w.HDC,c.c_int,c.c_int];g.GetPixel.restype=w.DWORD
u.RegisterClassW.argtypes=[c.POINTER(WC)]
scene=0x2020B0
@proc_type
def paint(hwnd,msg,wp,lp):
    if msg==0xF:
        ps=PAINT();dc=u.BeginPaint(hwnd,c.byref(ps));r=w.RECT();u.GetClientRect(hwnd,c.byref(r))
        brush=g.CreateSolidBrush(scene);u.FillRect(dc,c.byref(r),brush);g.DeleteObject(brush)
        brush=g.CreateSolidBrush(0xFFFFFF);r=w.RECT(900,320,1040,380);u.FillRect(dc,c.byref(r),brush);g.DeleteObject(brush)
        u.EndPaint(hwnd,c.byref(ps));return 0
    return u.DefWindowProcW(hwnd,msg,wp,lp)

def move(hwnd,a,b):
    pack=lambda p:(p[0]&65535)|((p[1]&65535)<<16)
    send(hwnd,0x201,1,pack(a));send(hwnd,0x200,1,pack(b));send(hwnd,0x202,0,pack(b));time.sleep(.15)
def command(hwnd,ident):send(hwnd,0x111,ident,0)
def source_pixel():
    dc=u.GetDC(None)
    try:
        value=g.GetPixel(dc,vx+1400,vy+600);return (value&255,(value>>8)&255,(value>>16)&255)
    finally:u.ReleaseDC(None,dc)
def red():
    p=source_pixel();return p[0]>p[1]*2
def green():
    p=source_pixel();return p[1]>p[0]*2
def choose_history(hwnd,index):
    box=u.GetDlgItem(hwnd,1);send(box,0x185,0,-1);send(box,0x185,1,index);send(box,0x19E,index,0);send(hwnd,0x111,1|(1<<16),box);time.sleep(.15)
def all_views(folder):return [h for h in windows(folder,"history") if u.IsWindowVisible(h)]
def overlay(folder):return next((h for h in all_views(folder) if not u.GetDlgItem(h,701)),0)
def close_pins(folder):
    for h in all_views(folder):
        if not u.GetDlgItem(h,701):u.PostMessageW(h,0x10,0,0)
    wait(lambda:not overlay(folder),"pin closed")
def invoke(action):
    cap.stdin.write((json.dumps({"protocol_version":2,"operation":"invoke","action":action,"data_dir":str(data)})+"\n").encode());cap.stdin.flush()
def index():return json.loads((data/"images/index.json").read_text(encoding="utf-8"))
def saved(count):
    wait(lambda:(data/"images/index.json").exists() and len(index())==count,"history commit")
    item=index()[0];path=data/"images"/(item["id"]+"-capture.json")
    wait(path.exists,"background replay commit")
    return item,json.loads(path.read_text(encoding="utf-8"))

fixture=0;cap=None
try:
    vx,vy=u.GetSystemMetrics(76),u.GetSystemMetrics(77);vw,vh=u.GetSystemMetrics(78),u.GetSystemMetrics(79)
    wc=WC();wc.proc=paint;wc.name="ptools.replay.synthetic";assert u.RegisterClassW(c.byref(wc))
    fixture=u.CreateWindowExW(0x88,wc.name,"Synthetic replay fixture",0x90000000,vx,vy,vw,vh,None,None,None,None)
    assert fixture;u.UpdateWindow(fixture);time.sleep(.2)
    folder=report/"native";folder.mkdir();owned.append(folder)
    exe=folder/"ptools-capture.exe";shutil.copy2(package/"plugins/capture/ptools-capture.exe",exe)
    data=folder/"private-data";data.mkdir()
    keys=json.loads(Path(os.environ["PTOOLS_REPLAY_TEST_SHORTCUTS"]).read_text(encoding="utf-8")) if os.environ.get("PTOOLS_REPLAY_TEST_SHORTCUTS") else {"previous":",","next":"."}
    (data/"shortcuts.json").write_text(json.dumps(keys),encoding="utf-8")
    previous_key=0xBC if keys["previous"]=="," else 0xBE
    next_key=0xBC if keys["next"]=="," else 0xBE
    result["configured_shortcuts"]=keys
    (data/"settings.json").write_text(json.dumps({"history_days":7,"detect_ui":False,"annotation_color":0,"annotation_stroke":3}),encoding="utf-8")
    cap=subprocess.Popen([str(exe),"--interactive"],stdin=subprocess.PIPE,creationflags=0x08000000)
    cap.stdin.write((json.dumps({"protocol_version":2,"operation":"prepare","action":"capture","data_dir":str(data)})+"\n").encode());cap.stdin.flush();time.sleep(.2)
    started=time.monotonic();invoke("capture");canvas=wait(lambda:overlay(folder),"first frozen capture")
    command(canvas,0);move(canvas,(300,280),(500,400));command(canvas,3);move(canvas,(320,300),(460,370))
    command(canvas,10);a,sa=saved(1);close_pins(folder)
    raw=Image.open(data/"images"/(a["id"]+"-screen.png"));assert raw.size==(vw,vh)
    assert raw.getpixel((960,350))[:3]==(255,255,255)
    assert len(sa["marks"])==1 and sa["selection"]==[300,280,500,400]
    assert a["width"]==200 and a["height"]==120
    result["first_capture_to_snapshot_ms"]=round((time.monotonic()-started)*1000,1)
    result["full_screen_png_bytes"]=(data/"images"/(a["id"]+"-screen.png")).stat().st_size
    scene=0xF5F5F5;u.InvalidateRect(fixture,None,0);u.UpdateWindow(fixture)
    before=report/"before";before.mkdir();owned.append(before)
    shutil.copy2(root/"dist/release-0.3.8/ptools/plugins/capture/ptools-capture.exe",before/"ptools-capture.exe")
    olddata=before/"private-data";(olddata/"images").mkdir(parents=True)
    for suffix in (".png","-thumb.png"):shutil.copy2(data/"images"/(a["id"]+suffix),olddata/"images"/(a["id"]+suffix))
    (olddata/"images/index.json").write_text(json.dumps([a]),encoding="utf-8")
    subprocess.Popen([str(before/"ptools-capture.exe"),"--action","history","--data-dir",str(olddata)])
    oldwindow=wait(lambda:next((h for h in all_views(before) if u.GetDlgItem(h,701) and u.GetDlgItem(h,1) and u.GetDlgItem(h,703)),0),"before native history ready")
    result["before_frames"]=[shot(oldwindow,"before-history-168dpi.png"),shot(oldwindow,"before-history-96dpi.png",True)];stop(before)
    scene=0x20B020;u.InvalidateRect(fixture,None,0);u.UpdateWindow(fixture);time.sleep(.15)
    invoke("capture");canvas=wait(lambda:overlay(folder),"new live capture")
    command(canvas,0);move(canvas,(800,600),(1100,800));wait(green,"green live frame")
    probe=time.monotonic();source_pixel();result["desktop_pixel_probe_ms"]=round((time.monotonic()-probe)*1000,1)
    started=time.monotonic();send(canvas,0x100,previous_key,0);result["recall_handler_ms"]=round((time.monotonic()-started)*1000,1);wait(red,"comma restores red screen")
    result["recall_ms"]=round((time.monotonic()-started)*1000,1)
    rectangle=w.RECT();u.GetWindowRect(canvas,c.byref(rectangle))
    assert u.IsWindowVisible(canvas) and pid_of(u.WindowFromPoint(w.POINT(1000,1000)))==cap.pid
    ImageGrab.grab(bbox=(rectangle.left,rectangle.top,rectangle.right,rectangle.bottom),all_screens=True).save(report/"replay-fullscreen.png")
    command(canvas,21);send(canvas,0x100,next_key,0);wait(green,"period returns to unfinished live frame")
    command(canvas,10);b,sb=saved(2);assert sb["selection"]==[800,600,1100,800] and not sb["marks"];close_pins(folder)
    # A plain old record remains usable but cannot pretend to contain a desktop.
    legacy={"id":"123456789-1","created":int(time.time()),"source":"旧图片","width":8,"height":8}
    for suffix in (".png","-thumb.png"):Image.new("RGBA",(8,8),(80,80,80,255)).save(data/"images"/(legacy["id"]+suffix))
    items=index()+[legacy];(data/"images/index.json").write_text(json.dumps(items),encoding="utf-8")
    scene=0xF5F5F5;u.InvalidateRect(fixture,None,0);u.UpdateWindow(fixture)
    invoke("history");history=wait(lambda:next((h for h in all_views(folder) if u.GetDlgItem(h,701) and u.GetDlgItem(h,1) and u.GetDlgItem(h,710)),0),"history library")
    ordered=sorted(items,key=lambda item:(item["created"],item["id"]),reverse=True)
    choose_history(history,next(i for i,item in enumerate(ordered) if item["id"]==legacy["id"]));assert not u.IsWindowEnabled(u.GetDlgItem(history,710))
    result["frames"]=[shot(history,"history-legacy-96dpi.png",True)]
    choose_history(history,next(i for i,item in enumerate(ordered) if item["id"]==a["id"]));wait(lambda:u.IsWindowEnabled(u.GetDlgItem(history,710)),"replay action enabled")
    saved_style=data/"images"/(a["id"]+"-capture.json")
    style=json.loads(saved_style.read_text(encoding="utf-8"));style["color"]=0x112233;style["stroke"]=5;saved_style.write_text(json.dumps(style),encoding="utf-8")
    result["frames"] += [shot(history,"history-replay-168dpi.png"),shot(history,"history-replay-96dpi.png",True)]
    command(history,710);canvas=wait(lambda:overlay(folder),"history restores editable capture");wait(red,"history button restores old pixels")
    command(canvas,6);move(canvas,(350,340),(350,340));edit=wait(lambda:u.GetDlgItem(canvas,230),"native text editor")
    send(edit,0x102,ord("，"),0);send(edit,0x102,ord("。"),0);assert "，。" in text(edit)
    assert red(),"typing punctuation navigated history"
    command(canvas,0);command(canvas,21);command(canvas,21);move(canvas,(500,340),(1100,340))
    command(canvas,10);expanded,se=saved(4)
    assert not se["marks"] and se["selection"][2]>=1098,se
    assert se["color"]==0x112233 and se["stroke"]==5,"saved annotation style was replaced by current defaults"
    output=Image.open(data/"images"/(expanded["id"]+".png"))
    assert output.getpixel((960-se["selection"][0],350-se["selection"][1]))[:3]==(255,255,255),"omitted area was not recovered"
    assert json.loads((data/"images"/(a["id"]+"-capture.json")).read_text(encoding="utf-8"))["marks"],"original record was overwritten"
    result.update(status="passed",scope="Final native executable; self-painted desktop across physical screens; real capture/PNG/editable annotations/replay/expanded crop/history UI; private data; no clipboard writes",screen=[vx,vy,vw,vh],capture_sha256=hashlib.sha256(exe.read_bytes()).hexdigest())
    print(json.dumps({k:result[k] for k in ("status","screen","recall_ms","full_screen_png_bytes")},ensure_ascii=True))
finally:
    if cap:
        cap.stdin.close()
        try:cap.wait(timeout=10)
        except subprocess.TimeoutExpired:pass
    for folder in owned:stop(folder)
    if fixture:u.DestroyWindow(fixture)
    u.SetThreadDpiAwarenessContext(old_dpi)
    if previous:u.SetForegroundWindow(previous)
    (report/"result.json").write_text(json.dumps(result,ensure_ascii=False,indent=2),encoding="utf-8")
    print("Evidence:",report)
