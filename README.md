# ptools

Windows 原生应用启动器与轻量工具。Rust 本体 + 按需运行的 EXE / 配置插件，无 WebView、Node 或常驻脚本引擎。

[内网最新正式版](http://192.168.31.10:13000/posase/ptools/releases/latest) · [GitHub 备用下载](https://github.com/jesongit/ptools/releases/latest) · [插件开发](docs/plugin-development.md)

更新与发布流程见 [更新说明](docs/updating.md)。本机固定运行路径为 `D:\code\ptools\run\ptools.exe`，数据保存在 `run\data`。

## 使用

解压 `ptools-0.3.7-windows-x64.zip`，双击 `ptools.exe` 后直接驻留托盘；按 `Alt + Space` 或点击托盘图标打开搜索框。需要启动时显示搜索框，可使用 `ptools.exe --show`。第一次会安装随包的应用启动、截图与贴图两个插件；仅有本体或官方程序文件不完整时，会后台下载校验完整包自动修复，并在后台建立索引。程序会后台检查更新，内网优先，失败时回退 GitHub，GitHub 连接或附件下载失败再使用 gh.pid.im；通过菜单、设置或托盘的“检查更新 / 更新到 x.y.z”下载、校验并原地重启。也可以手动退出旧版后启动新版完整包；启动时会自动升级版本较旧的随包插件，保留配置、历史、使用记录和停用状态。本包随附截图与贴图插件 0.3.5，旧版插件会自动升级。已卸载的随包插件不会重新安装，也不会降级已安装的较新版本。0.1.3 移除了自研软件卸载器，升级会移除以前随包安装的旧卸载插件，保留其插件数据。

- `Alt + Space` 显示 / 隐藏搜索框。冲突时可点击托盘图标查看提示，输入“设置”可切换。
- 唤起时在鼠标所在屏幕的可用区域居中，结果和菜单展开后保持居中，适配不同屏幕缩放。
- 点击右上角 `···` 打开内置菜单；各模式也可按 `Tab` 打开。菜单与搜索框使用相同的列表样式，`Esc` 返回搜索。
- 右键托盘图标可勾选“自启动”开启开机启动，取消勾选即可关闭；点击“关闭”彻底退出程序，无需先打开搜索框。
- 输入应用名称、拼音或首字母，`↑↓` 选择，`Enter` 启动；鼠标双击也可启动。也可用 `Ctrl+J` 向下、`Ctrl+K` 向上选择，支持搜索结果、菜单和设置等列表；中文输入法正在组词时不接管这些按键。
- 应用搜索时输入 `=` 进入计算，左侧图标显示计算模式，输入框自动移除触发符号。随后输入 `2 + 3 * 4` 实时显示结果，输入框中按 `Enter` 复制；支持小数、科学计数法、括号、`+ - * / % ^` 和 `pi` / `e` / `π`。
- 应用搜索时输入 `>` 进入命令模式，左侧图标显示命令模式，输入框自动移除触发符号。随后输入 `Get-Date` 或 `ipconfig`，在输入框按 `Enter` 执行 PowerShell 命令。结果面板显示可选择、可滚动的输出、退出码与耗时；再次按 `Enter` 可重新执行，运行期间不会重复启动命令。命令中的 `>`、`=` 保持普通正文，不会切换模式。
- 计算和命令面板右侧“复制结果”或 `Ctrl+Shift+C` 复制结果正文；选中结果文字后可用 `Ctrl+C` 复制选区。`Tab` 在各模式统一打开菜单；不提供焦点切换。工具模式按 `Esc` 返回进入前的搜索并恢复查询，再按 `Esc` 隐藏；正文已为空时按 `Backspace` / `Delete` 也可返回。`Ctrl+A` 后删除全文只清空正文，空输入上再次删除才退出工具。命令按次启动新进程，默认从用户目录开始；30 秒超时或输出超过 1 MiB 时停止，只保留已捕获输出。详见 [计算与命令输入](docs/quick-input.md)。
- 列表使用方向键或 `Ctrl+J/K` 选择，`Enter` 打开；不再显示序号或使用 `Alt+数字` 选择。`Ctrl+R` 在启动器内后台刷新应用索引，保留当前输入。
- `Esc` 从设置 / 插件管理返回搜索，再按一次隐藏。关闭窗口保留托盘；托盘菜单可以彻底退出。
- 输入“刷新”重新发现应用。索引刷新后插件进程退出。
- 输入“设备管理器” / `sbglq` / `devmgmt.msc`，或“任务管理器”“显示设置”“网络连接”“下载文件夹”，直接打开 Windows 常用工具、设置和目录。系统入口归入应用启动插件，支持中文、拼音、首字母和英文命令别名；详见 [Windows 快开](docs/windows-launcher.md)。
- 输入“插件”安装、启用、停用或卸载插件。支持 `.ptplugin` / `.zip` 和插件目录里的 `plugin.json`。
- 输入“设置”修改快捷键、开机启动、查看数据和日志。开机启动默认关闭。
- 符合全部输入条件的结果优先按启动次数降序排列，次数相同时比较匹配程度和最近使用时间；空查询显示常用应用。使用记录跨刷新和重启保留，可在设置中清空。
- 截图的控件探测在后台运行，底图和暗色遮罩缓存复用；鼠标移动仅重画变化的边界、尺寸与放大镜区域。截图后点击贴图或按 `Ctrl+2` 可在原位置贴图；复制截图后再按 `Ctrl+2` 同样保留位置。其他来源的剪贴板内容仍在当前显示器居中贴出。
- `Ctrl+1` 截图，`Ctrl+2` 贴出剪贴板，`Ctrl+3` 图片历史，`Alt+1` 延时 / 固定区域截图。
- `Ctrl+4` 录屏，选择区域或当前屏幕，电脑声音与麦克风可独立开关。录制中再按 Ctrl+4 暂停/继续，Ctrl+Shift+4 结束；录制窗内 Space 也可暂停/继续。结束后默认选择左侧 GIF，也可切换 MP4，复制文件到剪贴板或另存为。
- 暂停预览可用箭头、矩形、文字、画笔和矩形马赛克标注。拖动进度条上方的起止指针设置时段，松开恢复当前播放画面；开始、结束与当前相等时只作用于当前帧。标注时段与片段裁剪独立。
- 关闭录屏预览会保留编辑草稿，“上次录制”可恢复。草稿与复制用文件位于插件数据的 `recordings/` 内，关闭窗口后复制文件仍然有效；GIF 无声，MP4 保留启用的声音。
- 截图及贴图的第一个按钮默认开启“文字框选”，图标为文本框与文字光标；再次点击切换为普通鼠标箭头，关闭文字框选。仅在框选工具下拖选文字，松开即复制；标注工具直接绘制。无文字区域可移动截图选区或贴图。连续点击或双击工具栏不会完成或关闭截图。
- 标注颜色和粗细自动记住上次设置，新截图、新贴图及重启后继续使用。工具快捷键可在中文输入法下直接切换；文字标注输入框仍支持中文输入。
- 文字标注在点击的图片位置直接输入；`Enter` 确认，`Shift+Enter` 换行，`Esc` 取消。
- 标注工具合并为“矩形 / 椭圆”“直线 / 折线 / 箭头”“画笔 / 荧光笔”三组。右键展开带图标与名称的选项，主按钮直接使用该窗口最近选择的工具；原快捷键仍可直接切换。
- 按住 `Win`，用鼠标左键拖动框选；先松开左键即可复制并在原选区贴图，再松开 `Win`。`Esc` 或先松开 `Win` 取消。停用截图插件会移除此手势。
- 输入“截图插件设置”配置缓存天数、圆角、取色格式和翻译服务。功能和快捷键说明见 [原生工具](docs/native-tools.md)。
- 软件卸载可直接使用 Geek 等现有工具；将它的快捷方式放到开始菜单或桌面后，刷新应用索引即可像普通应用一样搜索启动。也可搜索 Windows 的“已安装应用”或“程序和功能”。

应用来源包括开始菜单快捷方式、桌面快捷方式和 Windows AppsFolder，并补充内置 Windows 系统入口。不会扫描整个磁盘。新安装应用可通过“刷新”更新；每次程序启动也会后台刷新。某些没有注册入口的便携软件需要手动添加配置插件。 系统应用在右侧与右键菜单显示 Windows 实际支持的管理员运行、卸载等操作；`Ctrl + Enter` 可管理员运行，卸载会先确认。

默认数据在 `%APPDATA%/ptools`。便携模式：在 `ptools.exe` 旁创建空文件 `portable.flag`，或者使用 `ptools.exe --portable`；数据位于旁边的 `data/`。已有用户数据不会自动搬迁。使用开机启动后请保持程序路径不变，移动后重新设置。

原生插件以当前用户身份执行，不是安全沙箱；只安装可信来源。第一版不支持 JS、WASM 或网页插件，也不兼容 uTools 插件。

## 构建

需要 Windows x64 和 Rust stable 工具链（GNU 或 MSVC，及对应链接器）。

```powershell
.\scripts\build.ps1
```

输出：`dist/ptools/ptools.exe`、便携分发 ZIP，以及 `applications`、`capture` 两个可单独安装的 `.ptplugin` 插件包。

程序、窗口和托盘图标使用 `assets/ptools.ico`。更换 `assets/ptools.png` 后运行 `./scripts/generate-icon.ps1` 重新生成多尺寸 ICO，再构建即可。

```powershell
.\dist\ptools\ptools.exe --help
.\dist\ptools\ptools.exe --data-dir D:\temp\ptools-test --refresh-index
.\dist\ptools\ptools.exe --data-dir D:\temp\ptools-test --search wx
.\dist\ptools\ptools.exe --data-dir D:\temp\ptools-test --doctor
```

CLI 操作已运行实例的数据时，请先退出该实例；GUI 内管理不需要退出。`--search`、`--plugins`、`--doctor` 为只读查询。开发者协议参见 `docs/plugin-development.md`（分发包中为 `plugin-development.md`）。

## 界面

采用浅色蓝色原生界面：启动器左侧展示搜索、计算或命令结果，右侧提供详情与操作。截图、贴图、图片历史和设置共享主题。所有现有工具保留；工具组右键展开，属性按需显示。当前确认基准为 0.2.6，后续界面开发的参考顺序、共享实现、逐屏核对与验收要求统一见 [界面风格规范](docs/ui-style-guide.md)；历史改版说明仅作追溯。

## 结构

- `crates/ui`：共享颜色令牌、原生控件主题和绘制辅助。
- `crates/core`：清单、索引、搜索、安装、插件进程协议。
- `crates/desktop`：Win32 原生窗口、托盘、快捷键、设置、实时计算和命令执行。
- `crates/applications`：独立应用发现与 Windows 快开插件，刷新后退出。
- `crates/tools`：按需启动的截图与贴图工具；离线 OCR 使用短期子进程。
- `plugins`：两个随包插件的清单。

Windows 10/11 x64 为目标平台；实际验收环境与资源占用记录在源码的 `docs/verification.md`（分发包中的 `verification.md`）。

## 验证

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
