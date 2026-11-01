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
