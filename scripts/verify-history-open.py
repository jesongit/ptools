"""Native history open/responsiveness comparison using an isolated synthetic 4K dataset."""
from pathlib import Path
from PIL import Image
adapter=Path(__file__).with_name('verify-auto-repair.py')
prefix=adapter.read_text(encoding='utf-8').split('class Release(',1)[0]
exec(compile(prefix.replace('"auto-repair-"','"history-open-"'),str(adapter),'exec'))
fixture=report/'fixture';fixture.mkdir()
noise=Image.merge('RGB',tuple(Image.effect_noise((3840,2160),70) for _ in range(3))).convert('RGBA')
noise.save(fixture/'full.png',compress_level=1);noise.thumbnail((240,160));noise.save(fixture/'thumb.png')
result['fixture']={'records':89,'pixels':[3840,2160],'png_bytes':(fixture/'full.png').stat().st_size,'kind':'synthetic RGB noise; hardlinked identical PNGs; warm filesystem cache; no daily history read/copy'}
result['measurements']={};cap=None

def invoke(action,data):
    cap.stdin.write((json.dumps({'protocol_version':2,'operation':'invoke','action':action,'data_dir':str(data)})+'\n').encode());cap.stdin.flush()

try:
    for label,source in [('before',root/'dist/release-0.3.8/ptools'),('after',package)]:
        folder=report/label;folder.mkdir();owned.append(folder);exe=folder/'ptools-capture.exe';shutil.copy2(source/'plugins/capture/ptools-capture.exe',exe)
        data=folder/'private-data';images=data/'images';images.mkdir(parents=True);stamp=int(time.time());items=[]
        for i in range(89):
            ident=f'{stamp*1000+i}-{os.getpid()}';os.link(fixture/'full.png',images/(ident+'.png'));os.link(fixture/'thumb.png',images/(ident+'-thumb.png'))
            items.append({'id':ident,'created':stamp,'source':'synthetic','width':3840,'height':2160})
        (images/'index.json').write_text(json.dumps(items),encoding='utf-8')
        (data/'history-ocr.json').write_text(json.dumps({i['id']:'Synthetic fixture' for i in items}),encoding='utf-8')
        (data/'settings.json').write_text(json.dumps({'detect_ui':False}),encoding='utf-8')
        cap=subprocess.Popen([str(exe),'--interactive'],stdin=subprocess.PIPE,creationflags=0x08000000)
        cap.stdin.write((json.dumps({'protocol_version':2,'operation':'prepare','action':'capture','data_dir':str(data)})+'\n').encode());cap.stdin.flush();time.sleep(1)
        values=[]
        for attempt in range(3):
            started=time.perf_counter();invoke('history',data)
            hwnd=wait(lambda:next((h for h in windows(folder,'history') if u.IsWindowVisible(h) and u.GetDlgItem(h,701)),0),'history controls visible',timeout=15)
            visible=(time.perf_counter()-started)*1000
            send(hwnd,0,0,0) # Cross-process WM_NULL waits until initial UI work has completed.
            responsive=(time.perf_counter()-started)*1000
            preview_ready=None
            if label=='after':
                def ready():
                    send(hwnd,0x8000+26)
                    value=json.loads((data/'.history-diagnostics.json').read_text(encoding='utf-8'))
                    return value if value.get('preview_size') else None
                metrics=wait(ready,'background preview ready',timeout=12);preview_ready=(time.perf_counter()-started)*1000
                assert max(metrics['preview_size'])<=1280,metrics
            if attempt==0:result[label+'_frame']=shot(hwnd,label+'-history-96dpi.png',True)
            samples=[]
            for _ in range(10):
                begin=time.perf_counter();send(hwnd,0);samples.append((time.perf_counter()-begin)*1000);time.sleep(.015)
            values.append({'controls_visible_ms':round(visible,1),'initial_ui_responsive_ms':round(responsive,1),'preview_ready_ms':round(preview_ready,1) if preview_ready else None,'ping_max_ms':round(max(samples),1)})
            u.PostMessageW(hwnd,0x10,0,0);wait(lambda:not windows(folder,'history'),'history closed');time.sleep(.15)
        result['measurements'][label]={'sha256':hashlib.sha256(exe.read_bytes()).hexdigest(),'samples':values}
        cap.stdin.close();cap.wait(timeout=20);assert cap.returncode==0;cap=None;stop(folder)
    result['status']='passed';result['scope']='Final native builds; private synthetic 89-item 4K fixture; first usable UI and asynchronous preview measured separately; warm filesystem cache; hardware and actual daily-history acceptance not claimed'
    print(json.dumps(result['measurements']))
finally:
    if cap:
        try:cap.stdin.close();cap.wait(timeout=10)
        except Exception:pass
    for folder in owned:stop(folder)
    u.SetThreadDpiAwarenessContext(old_dpi)
    if previous:u.SetForegroundWindow(previous)
    (report/'result.json').write_text(json.dumps(result,ensure_ascii=False,indent=2),encoding='utf-8');print('Evidence:',report)
