# ptools 插件协议

插件是一个目录，根部包含 `plugin.json`。打包时将目录内容压缩为 ZIP，可使用 `.ptplugin` 扩展名。安装后无需重新编译本体。插件目录名称由清单 ID 决定。

## 配置插件

```json
{
  "schema_version": 1,
  "id": "my-shortcuts",
  "name": "我的快捷入口",
  "version": "0.1.0",
  "runtime": "config",
  "entries": [
    {
      "id": "example",
      "title": "示例网站",
      "keywords": ["example"],
      "target": { "kind": "url", "url": "https://example.com" }
    }
  ]
}
```

`target` 支持 `path`（绝对路径）、`url`（http/https）、`app`（Windows AppsFolder 标识），以及 ptools 0.1.2 新增的 `system`（内置 Windows 入口 ID）：

```json
{"kind":"path","path":"C:\\Windows\\System32\\notepad.exe"}
{"kind":"system","id":"device-manager"}
```

本体执行的是独立的启动目标，不拼接 shell 命令。v1 不支持自定义命令参数和实时查询回调。

`system` 仅接受 `crates/core/src/system.rs` 的固定目录 ID，未知 ID 会被拒绝。系统文件通过 Windows API 定位系统目录；设置与文件夹使用目录内固定的 `ms-settings:` / `shell:` 目标，不能在插件清单中传入任意协议或命令。原有目标和索引协议保持兼容；使用 `system` 目标的插件需要 ptools 0.1.2 或以上，因此更新应用启动插件时应使用新版完整包。

## EXE 插件

```json
{
  "schema_version": 1,
  "id": "applications",
  "name": "应用启动",
  "version": "0.1.0",
  "runtime": "executable",
  "executable": "ptools-applications.exe"
}
```

入口是插件目录内的 `.exe`，可用 Rust、C/C++ 或其他能交付 Windows 程序的语言实现。不得依赖主程序的当前工作目录；执行时工作目录设为插件目录。

本体写入 UTF-8 JSON 到 stdin，追加换行并关闭 stdin：

```json
{"protocol_version":1,"operation":"index"}
```

插件返回一个 UTF-8 JSON 对象到 stdout，随后退出，状态码必须为 0：

```json
{
  "protocol_version": 1,
  "entries": [
    {
      "id": "notepad",
      "title": "记事本",
      "subtitle": "Windows 应用",
      "keywords": ["notepad"],
      "target": {"kind":"path","path":"C:\\Windows\\System32\\notepad.exe"}
    }
  ],
  "warnings": []
}
```

条目 ID 在插件内唯一，跨刷新尽量稳定。stdout 不能输出日志；需要向用户报告的部分失败请写入 `warnings`。

## 生命周期与边界

本体每次启动、手动刷新、安装或启用插件时索引。EXE 超时 30 秒将被结束；输出限制 8 MB，每个插件最多 20000 条。失败保留此插件之前的索引并记录警告。插件退出后不需要常驻，日常搜索由本体完成。v1 插件不得创建常驻子进程，宿主通过 Windows Job Object 管理插件进程树，在任务结束或宿主退出时回收。

禁用插件后不执行、不展示入口。卸载会清除插件目录、索引与使用记录。重新安装需要先卸载；第一版不做原位更新和市场。

安装包解压大小上限 128 MB，最多 4096 项，拒绝路径穿越、符号链接。原生插件拥有当前用户的系统权限，清单不构成权限沙箱。WebView、脚本运行时和 WASM 属于未来可添加的运行类型，尚未实现。

## v2 交互插件

配置与索引插件的 v1 协议保持兼容。需要窗口操作的插件声明 `schema_version: 2`、`runtime: "interactive"` 和动作列表：

```json
{
  "schema_version": 2,
  "id": "example-tool",
  "name": "示例工具",
  "version": "0.1.0",
  "runtime": "interactive",
  "executable": "tool.exe",
  "actions": [
    {"id":"open","title":"打开工具","keywords":["tool"],"hotkey":"Ctrl+Shift+T"}
  ]
}
```

动作直接作为搜索入口，刷新索引不执行程序。动作 ID 必须唯一，最多 64 字符，使用英文字母、数字、短横线或下划线。宿主只允许调用已声明动作。

首次调用使用 `tool.exe --interactive` 启动，将 UTF-8 JSON 加换行写到 stdin，保持管道打开：

```json
{"protocol_version":2,"operation":"invoke","action":"open","data_dir":"C:\\Users\\user\\AppData\\Roaming\\ptools\\plugin-data\\example-tool"}
```

随包截图插件例外支持宿主内部的 `operation: "prepare"`：仅允许已声明的 `capture` 动作，不允许 `region`。该调用在子进程预热设备，空闲不抓帧；准备后的截图进程在最后一个窗口关闭后保持待命。普通插件及独立命令行调用不受影响。`stdin` 关闭、停用、卸载及宿主退出继续回收截图进程。`WM_APP+23` 仅在验收工具显式请求时向插件数据目录写入 `.capture-diagnostics.json`，记录预热耗时、缓存和会话/帧计数，不含图像或周期写盘。

同一插件的后续动作写入相同进程。没有 stdout 返回值要求；工具应处理多个调用，在全部窗口关闭后主动退出。stdin 关闭表示宿主退出。宿主通过 Job Object 管理进程树，在停用、卸载或退出时回收。数据目录为绝对路径，独立于插件可执行文件目录；卸载程序文件后保留个人数据。

`hotkey` 是可选默认值。宿主设置 `plugin_hotkeys` 中以 `插件ID:动作ID` 覆盖，可设空字符串取消注册。热键支持 F1–F24 单键，或 Ctrl、Alt、Shift、Win 与一个功能键、字母、数字或 Space；F12 为系统保留键，不用于全局注册。注册失败保留搜索入口。截图内回溯键在配套宿主的截图插件快捷键页单独设置，不作为插件 actions，也不全局注册。

随包截图插件的 `quick` 动作支持可选 `region: [x, y, width, height]`，使用虚拟桌面的物理像素坐标，X / Y 可为负数。Win + 左键拖动完成后宿主将区域随调用传入，插件直接截取、复制并贴图；没有 `region` 时打开框选界面。此字段不会附加到其他插件的普通动作。宿主只在安装并启用声明了 `quick` 的截图插件时注册手势；旧清单不会启用手势。


## 本体开发与验证

以下内容面向开发者，命令在源码仓库根目录运行。ptools 使用 Rust / Win32，随包提供应用启动与截图贴图插件，无需 WebView、Node 或常驻脚本引擎。普通用户可直接下载完整包，使用方法见软件首页 README。

### 构建

需要 Windows x64 和 Rust stable 工具链（GNU 或 MSVC，及对应链接器）。

```powershell
.\scripts\build.ps1
```

输出：`dist/ptools/ptools.exe`、便携分发 ZIP，以及 `applications`、`capture` 两个可单独安装的 `.ptplugin` 插件包。

程序、窗口和托盘图标使用 `assets/ptools.ico`。修改 `assets/ptools.svg` 后运行 `./scripts/generate-icon.ps1`，从矢量源重新生成 `assets/ptools.png` 与多尺寸 ICO，再构建即可。当前脚本支持 SVG 的 circle、path 和 title 元素。

```powershell
.\dist\ptools\ptools.exe --help
.\dist\ptools\ptools.exe --data-dir D:\temp\ptools-test --refresh-index
.\dist\ptools\ptools.exe --data-dir D:\temp\ptools-test --search wx
.\dist\ptools\ptools.exe --data-dir D:\temp\ptools-test --doctor
```

CLI 操作已运行实例的数据时，请先退出该实例；GUI 内管理不需要退出。`--search`、`--plugins`、`--doctor` 为只读查询。插件协议见本文前面的说明。

### 界面

采用浅色蓝色原生界面：启动器左侧展示搜索、计算或命令结果，右侧提供详情与操作。截图、贴图、图片历史和设置共享主题。所有现有工具保留；工具组右键展开，属性按需显示。当前确认基准为 0.2.6，后续界面开发的参考顺序、共享实现、逐屏核对与验收要求统一见 [界面风格规范](ui-style-guide.md)；历史改版说明仅作追溯。

### 结构

- `crates/ui`：共享颜色令牌、原生控件主题和绘制辅助。
- `crates/core`：清单、索引、搜索、安装、插件进程协议。
- `crates/desktop`：Win32 原生窗口、托盘、快捷键、设置、实时计算和命令执行。
- `crates/applications`：独立应用发现与 Windows 快开插件，刷新后退出。
- `crates/tools`：截图、贴图、录屏、离线 OCR 等原生工具。
- `plugins`：两个随包插件的清单。

Windows 10/11 x64 为目标平台；实际验收环境与资源占用记录在源码的 `docs/verification.md`（分发包中的 `verification.md`）。

### 验证

验证脚本需要 PowerShell 7，会创建隔离的数据目录和测试插件，不修改默认的用户设置。

```powershell
./scripts/verify.ps1
./scripts/check-package.ps1
./scripts/verify-tools.ps1
pwsh -STA -File ./scripts/verify-gesture.ps1
pwsh -STA -File ./scripts/verify-system-launcher.ps1
pwsh -STA -File ./scripts/verify-quick-input.ps1 -VerifyClipboard
pwsh -STA -File ./scripts/verify-capture-selection.ps1
pwsh -STA -File ./scripts/verify-capture-editing.ps1
pwsh -STA -File ./scripts/verify-capture-clipboard.ps1
pwsh -STA -File ./scripts/verify-capture-groups.ps1
pwsh -STA -File ./scripts/verify-long-capture.ps1
```

默认界面回归向测试窗口投递 `WM_HOTKEY`，同时单独检查系统热键注册与释放。可在普通桌面前台运行 `./scripts/verify.ps1 -RealKeyboard` 使用真实 `SendInput`；前台游戏、权限差异或输入钩子可能影响按键注入。普通快捷键使用系统 `RegisterHotKey`；Win 拖动截图由宿主的鼠标钩子识别，手势期间临时监听 Win / Esc。手势验收使用隔离窗口和数据目录，结束后恢复剪贴板、鼠标位置和前台窗口。

截图与贴图工具栏使用单行主栏，完整保留标注工具和场景操作，马赛克、复制所选文字、翻译、二维码和设置都有直接按钮。长截图、精确尺寸和全屏仅在截图中显示；贴图另有复制图片和打开原文件，缩放、透明度与位置锁定留在贴图菜单。框选/移动、取色不显示颜色与粗细；标注时下方显示色板和可拖动滑条。滑条基础粗细为 1–32，数值显示当前工具的实际笔触范围或字号；调整只影响后续标注，并自动保存供下次使用。提示在鼠标旁悬浮，靠近屏幕边缘自动调整位置，拖动时收起。

## 官方插件目录（0.4.0）

保留严格的 plugin.json。独立的 plugins.json 含 schema（1）、revision、commit 和 plugins 数组。每条记录声明 id、name、description、keywords、version、min_host、可选 max_host、platform（windows-x64）、runtime、file、size、sha256、notes。兼容范围含两端。目录与插件程序分别版本化。相同 ID 和版本必须复用同一包，发布前校验文件索引、清单和宿主兼容范围。

默认准备列表只有 applications 和 capture。其他插件需用户选装。本地安装不纳入自动下载。插件更新不得写入用户的 plugin-data 目录。详见 [更新与发布](updating.md)。
