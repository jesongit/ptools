"""Isolated native hotkey editing, clear/reset/conflict/cancel and dual-DPI frames."""
from pathlib import Path
adapter=Path(__file__).with_name("verify-auto-repair.py")
prefix=adapter.read_text(encoding="utf-8").split("class Release(",1)[0]
exec(compile(prefix.replace('"auto-repair-"','"hotkey-settings-"'),str(adapter),"exec"))
u.RegisterHotKey.argtypes=[w.HWND,c.c_int,w.UINT,w.UINT];u.UnregisterHotKey.argtypes=[w.HWND,c.c_int]
def choose(hwnd,title):
    i=wait(lambda:next((i+1 for i,t in enumerate(rows(hwnd)) if t==title),0),title)-1
    box=u.GetDlgItem(hwnd,202);send(box,0x186,i);send(hwnd,0x111,202|(1<<16),box);time.sleep(.1)
def click(hwnd,ident):
    u.SetForegroundWindow(hwnd);time.sleep(.05);u.PostMessageW(hwnd,0x111,ident,u.GetDlgItem(hwnd,ident))
def start(label,source):
    folder=report/label;shutil.copytree(source,folder);owned.append(folder);data=folder/"private-data";data.mkdir()
    actions=json.loads((source/"plugins/capture/plugin.json").read_text(encoding="utf-8"))["actions"]
    (data/"settings.json").write_text(json.dumps({"hotkey":"Ctrl+Alt+Shift+Space","disabled_plugins":(["capture"] if label=="before" else []),"auto_update_check":False,"plugin_hotkeys":{"capture:"+a["id"]:"" for a in actions}}),encoding="utf-8")
    p=subprocess.run([str(folder/"ptools.exe"),"--data-dir",str(data),"--doctor"],capture_output=True,timeout=35);assert p.returncode==0
    path=data/"plugins/capture/plugin.json";manifest=json.loads(path.read_text(encoding="utf-8"))
    for a in manifest["actions"]:
        if a["id"]=="record":a["hotkey"]=default
    path.write_text(json.dumps(manifest),encoding="utf-8")
    process=subprocess.Popen([str(folder/"ptools.exe"),"--hidden","--data-dir",str(data)])
    hwnd=wait(lambda:next(iter(windows(folder)),0),"native host");query(hwnd,"设置");execute(hwnd,lambda t:t=="设置")
    execute(hwnd,lambda t:t=="截图与贴图 · 快捷键");choose(hwnd,"录屏")
    return folder,data,hwnd
def read(data):return json.loads((data/"settings.json").read_text(encoding="utf-8"))
def captured(hwnd,key):
    wait(lambda:"取消修改" in text(u.GetDlgItem(hwnd,410)),"native key capture active")
    u.PostMessageW(hwnd,0x8000+45,ord(key),7)

try:
    free=[]
    for key in "987654321QWERTY":
        if u.RegisterHotKey(None,916,7,ord(key)):
            u.UnregisterHotKey(None,916);free.append(key)
        if len(free)==3:break
    assert len(free)==3
    default="Ctrl+Alt+Shift+"+free[0];replacement="Ctrl+Alt+Shift+"+free[1]
    folder,data,hwnd=start("before",root/"dist/release-0.3.8/ptools")
    result["before_frames"]=[shot(hwnd,"before-168dpi.png"),shot(hwnd,"before-96dpi.png",True)];stop(folder)
    folder,data,hwnd=start("after",package)
    assert "修改快捷键" in text(u.GetDlgItem(hwnd,410)) and "恢复默认" in text(u.GetDlgItem(hwnd,411))
    result["after_frames"]=[shot(hwnd,"hotkeys-unbound-168dpi.png"),shot(hwnd,"hotkeys-unbound-96dpi.png",True)]
    # Clicking the rendered binding card enters the same native edit flow.
    r=w.RECT();u.GetClientRect(hwnd,c.byref(r));dpi=u.GetDpiForWindow(hwnd);x=int(r.right*.72);y=210*dpi//96
    send(hwnd,0x202,0,x|(y<<16));captured(hwnd,free[1])
    wait(lambda:read(data)["plugin_hotkeys"].get("capture:record")==replacement,"changed binding persisted")
    assert "清除" in text(u.GetDlgItem(hwnd,411)) and "恢复默认" in text(u.GetDlgItem(hwnd,412))
    result["after_frames"].append(shot(hwnd,"hotkeys-bound-96dpi.png",True))
    click(hwnd,410);wait(lambda:"取消修改" in text(u.GetDlgItem(hwnd,410)),"capture awaiting a key")
    result["after_frames"].append(shot(hwnd,"hotkeys-changing-96dpi.png",True))
    u.PostMessageW(hwnd,0x8000+45,27,0);wait(lambda:"修改快捷键" in text(u.GetDlgItem(hwnd,410)),"Escape cancelled")
    assert read(data)["plugin_hotkeys"]["capture:record"]==replacement
    click(hwnd,411);wait(lambda:read(data)["plugin_hotkeys"]["capture:record"]=="","clear binding")
    click(hwnd,411);wait(lambda:"capture:record" not in read(data)["plugin_hotkeys"],"restore manifest default removed override")
    # Hold a distinct OS registration to prove conflict rollback, without using daily shortcuts.
    assert u.RegisterHotKey(None,917,7,ord(free[2]))
    try:
        click(hwnd,410);captured(hwnd,free[2])
        time.sleep(.2)
        handles=windows(folder,"dialog")
        result["conflict_probe"]={"foreground":u.GetForegroundWindow(),"host":hwnd,"recording_caption":text(u.GetDlgItem(hwnd,410)),"dialogs":[{"handle":h,"visible":u.IsWindowVisible(h),"title":text(h),"body":text(u.GetDlgItem(h,65535)),"buttons":{str(i):u.GetDlgItem(h,i) for i in (1,2,6,7)}} for h in handles],"binding":read(data)["plugin_hotkeys"].get("capture:record")}
        dialog=wait(lambda:next((h for h in windows(folder,"dialog") if u.IsWindowVisible(h) and (u.GetDlgItem(h,1) or u.GetDlgItem(h,2))),0),"native conflict message",timeout=8)
        assert "占用" in text(u.GetDlgItem(dialog,65535))
        close_id=1 if u.GetDlgItem(dialog,1) else 2
        u.PostMessageW(dialog,0x111,close_id,u.GetDlgItem(dialog,close_id))
        wait(lambda:not windows(folder,"dialog"),"conflict message closed",timeout=8)
        wait(lambda:"修改快捷键" in text(u.GetDlgItem(hwnd,410)),"conflict closed")
        assert "capture:record" not in read(data)["plugin_hotkeys"]
    finally:u.UnregisterHotKey(None,917)
    result["after_frames"].append(shot(hwnd,"hotkeys-default-168dpi.png"))
    edit=u.GetDlgItem(hwnd,201);value=c.create_unicode_buffer("录屏");send(edit,0xC,0,c.addressof(value))
    wait(lambda:rows(hwnd)==["录屏"],"filter by function name")
    value=c.create_unicode_buffer(default);send(edit,0xC,0,c.addressof(value))
    result["filter_probe"]={"typed":text(edit),"rows":rows(hwnd),"expected":default}
    wait(lambda:rows(hwnd)==["录屏"],"filter by key combination",timeout=5)
    value=c.create_unicode_buffer("");send(edit,0xC,0,c.addressof(value));wait(lambda:len(rows(hwnd))==9,"clear filter")
    # Canvas-only shortcuts are configurable but never registered as global hotkeys.
    for vk in (0xBC,0xBE):
        assert u.RegisterHotKey(None,918,0x4000,vk), "canvas punctuation unexpectedly registered globally"
        u.UnregisterHotKey(None,918)
    choose(hwnd,"回溯上一张截图")
    result["after_frames"].extend([shot(hwnd,"local-default-168dpi.png"),shot(hwnd,"local-default-96dpi.png",True)])
    choose(hwnd,"前进下一张截图");click(hwnd,411)
    wait(lambda:read(data)["plugin_hotkeys"].get("capture:replay_next")=="","local next cleared")
    choose(hwnd,"回溯上一张截图");click(hwnd,410)
    wait(lambda:"取消修改" in text(u.GetDlgItem(hwnd,410)),"local capture started")
    u.PostMessageW(hwnd,0x8000+45,0xBE,0)
    wait(lambda:read(data)["plugin_hotkeys"].get("capture:replay_previous")==".","bare period assigned")
    choose(hwnd,"前进下一张截图");click(hwnd,410)
    wait(lambda:"取消修改" in text(u.GetDlgItem(hwnd,410)),"local next capture")
    u.PostMessageW(hwnd,0x8000+45,0xBC,0)
    wait(lambda:read(data)["plugin_hotkeys"].get("capture:replay_next")==",","bare comma assigned")
    local_file=data/"plugin-data/capture/shortcuts.json"
    keys=json.loads(local_file.read_text(encoding="utf-8"));assert keys=={"previous":".","next":","},keys
    (report/"customized-shortcuts.json").write_text(json.dumps(keys),encoding="utf-8")
    result["customized_shortcuts"]=keys
    result["after_frames"].append(shot(hwnd,"local-customized-96dpi.png",True))
    # Escape leaves the previous value untouched.
    click(hwnd,410);wait(lambda:"取消修改" in text(u.GetDlgItem(hwnd,410)),"local cancel")
    u.PostMessageW(hwnd,0x8000+45,27,0);wait(lambda:"修改快捷键" in text(u.GetDlgItem(hwnd,410)),"local Escape")
    assert read(data)["plugin_hotkeys"]["capture:replay_next"]==","
    # Clear both, then restore defaults independently without colliding with the swapped keys.
    click(hwnd,411);wait(lambda:read(data)["plugin_hotkeys"]["capture:replay_next"]=="","clear local next")
    choose(hwnd,"回溯上一张截图");click(hwnd,411)
    wait(lambda:read(data)["plugin_hotkeys"]["capture:replay_previous"]=="","clear local previous")
    click(hwnd,411);wait(lambda:"capture:replay_previous" not in read(data)["plugin_hotkeys"],"restore local previous")
    choose(hwnd,"前进下一张截图");click(hwnd,411)
    wait(lambda:"capture:replay_next" not in read(data)["plugin_hotkeys"],"restore local next")
    assert json.loads(local_file.read_text(encoding="utf-8"))=={"previous":",","next":"."}
    result["local_global_registration_probe"]="Both bare punctuation keys remained available for OS registration while enabled host and capture worker were running"
    # The user's F1 regression: injected OS input traverses the real low-level hook.
    assert u.RegisterHotKey(None,918,0x4000,0x70), "F1 is already occupied in this environment"
    u.UnregisterHotKey(None,918)
    choose(hwnd,"截图");click(hwnd,410)
    wait(lambda:"取消修改" in text(u.GetDlgItem(hwnd,410)),"F1 recording hook ready")
    u.keybd_event(0x70,0,0,0);u.keybd_event(0x70,0,2,0)
    wait(lambda:read(data)["plugin_hotkeys"].get("capture:capture")=="F1","F1 recorded through low-level hook")
    result["after_frames"].append(shot(hwnd,"global-f1-96dpi.png",True))
    u.keybd_event(0x70,0,0,0);u.keybd_event(0x70,0,2,0)
    canvas=wait(lambda:next((h for h in windows(folder,"history") if u.IsWindowVisible(h) and not u.GetDlgItem(h,701)),0),"real F1 global hotkey opened capture")
    send(canvas,0x100,27,0)
    wait(lambda:not windows(folder,"history"),"F1 test capture closed")
    u.ShowWindow(hwnd,5);u.SetForegroundWindow(hwnd);time.sleep(.1)
    choose(hwnd,"截图");click(hwnd,411)
    wait(lambda:read(data)["plugin_hotkeys"].get("capture:capture")=="","test F1 registration released")
    result["f1_input_scope"]="Injected Windows key events -> real WH_KEYBOARD_LL recorder -> saved F1 -> actual global F1 WM_HOTKEY -> capture overlay; no physical hardware key claim"
    # Native title hit test and actual OS drag, leaving edit/button hit regions intact.
    u.ScreenToClient.argtypes=[w.HWND,c.POINTER(w.POINT)]
    u.ClientToScreen.argtypes=[w.HWND,c.POINTER(w.POINT)]
    u.SetCursorPos.argtypes=[c.c_int,c.c_int]
    before=w.RECT();u.GetWindowRect(hwnd,c.byref(before));dpi=u.GetDpiForWindow(hwnd)
    point=w.POINT((before.right-before.left)//2,8*dpi//96);u.ClientToScreen(hwnd,c.byref(point))
    packed=(point.x&65535)|((point.y&65535)<<16)
    assert send(hwnd,0x84,0,packed)==2,"empty header is not a drag region"
    child=u.GetDlgItem(hwnd,201);r=w.RECT();u.GetWindowRect(child,c.byref(r));cp=w.POINT((r.left+r.right)//2,(r.top+r.bottom)//2)
    assert send(hwnd,0x84,0,(cp.x&65535)|((cp.y&65535)<<16))!=2,"text input became a drag region"
    old_pointer=w.POINT();u.GetCursorPos(c.byref(old_pointer))
    try:
        u.SetForegroundWindow(hwnd);u.SetCursorPos(point.x,point.y);time.sleep(.05);u.mouse_event(2,0,0,0,0);time.sleep(.08)
        for step in range(1,7):u.SetCursorPos(point.x+step*8,point.y+step*4);time.sleep(.025)
        u.mouse_event(4,0,0,0,0);time.sleep(.12)
    finally:u.mouse_event(4,0,0,0,0);u.SetCursorPos(old_pointer.x,old_pointer.y)
    after=w.RECT();u.GetWindowRect(hwnd,c.byref(after))
    assert abs(after.left-before.left)>=30 and abs(after.top-before.top)>=12, [before.left,before.top,after.left,after.top]
    result["native_drag"]={"before":[before.left,before.top,before.right,before.bottom],"after":[after.left,after.top,after.right,after.bottom],"dpi":dpi,"input_hit_test_preserved":True}
    result.update(status="passed",scope="Real native UI/hook and OS registration; injected F1 traverses real hook and triggers capture; other captured messages simulated; private enabled plugin; native header drag; click/edit/clear/default/cancel/conflict; two physical screens; daily run untouched")
    print(json.dumps({"status":"passed","default":default,"replacement":replacement}))
finally:
    for folder in owned:stop(folder)
    u.SetThreadDpiAwarenessContext(old_dpi)
    if previous:u.SetForegroundWindow(previous)
    (report/"result.json").write_text(json.dumps(result,ensure_ascii=False,indent=2),encoding="utf-8")
    print("Evidence:",report)
