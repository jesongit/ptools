# 当前验证基准与证据索引

0.3.17 录屏复制修复：录屏“复制”改为与截图复制共用 `native::copy_file`（有界重试打开剪贴板、RAII 内存、检查 `EmptyClipboard`、`Preferred DropEffect = COPY`、复制前检查文件存在）。自动化：137 项工作区测试通过，新增 CF_HDROP 载荷布局测试与“文件不存在不触碰剪贴板”测试；载荷测试在实现中抓到漏掉一个 NUL 的错误。实机：0.3.16 隔离包上 GIF / MP4 复制在自动脚本中本就成功（`GetFileDropList()` 返回存在文件），说明问题出在用户环境的剪贴板竞争（单次 `OpenClipboard` 失败），与截图路径的重试实现差异一致。0.3.17 隔离包实机复验：状态“已复制文件”，`DragQueryFile` 直接读到 1 个文件且路径完整，剪贴板格式为 `CF_HDROP` + `Preferred DropEffect`，WinForms `GetFileDropList()` 亦返回 1。期间一次自动脚本检查出现瞬时读空，经跨进程 A/B 探针确认是另一进程刚发布后 WinForms（OLE）立即读取的时序现象（不带 DropEffect 同样 15/15 读空），与本次改动无关；用户真实粘贴发生在数秒后，不受影响。未覆盖：用户粘贴目标程序的具体表现。

0.3.16 首选更新源切换到 `git.posase.net`：实测该域名经反向代理提供同一 Forgejo 的 Release API（无需令牌，v0.3.15 四个附件齐全），`https://git.posase.net/posase/ptools/releases/download/...` 可下载且 ZIP SHA256 与 `SHA256SUMS.txt` 一致；但 API 返回的附件链接指向内网 `ROOT_URL`，因此更新客户端新增附件钉源。自动化：135 项工作区测试通过（新增反代附件钉源、私网主机判定、旧默认值迁移三项）；完整包检查通过。隔离实机（`scripts/verify-public-update.py`，证据 `artifacts/public-update-20261130-231610`）：0.3.16 隔离副本删除 `plugins/capture/ptools-capture.exe`，宿主自动修复经注入的字节计数 CONNECT 代理访问 `git.posase.net:443`，三条隧道分别为 Release 元数据 11,916 字节、校验清单 8,500 字节、完整包 3,897,807 字节，无任何内网目标；被删文件恢复且 SHA256 与原件一致，`last-update.txt` 记录“已修复到 0.3.16”。同一脚本的前一次运行（`public-update-20261130-231149`）因测试代理串行尝试被黑洞的 IPv6 地址而失败，属测试工具缺陷，已修正为上游仅用 IPv4。`run/` 日常实例：0.3.15 → 0.3.16 经自身更新器完成（`last-update.txt`“已更新到 0.3.16”），`--check-update` 返回“未发现更高版本 · git.posase.net”，证明旧内网默认值在加载时被迁移；settings.json 中的旧地址将在下一次保存设置时才被持久化为新值。

0.3.15 图片历史内嵌：图片历史改为主启动器 `Page::History`，不再创建独立窗口。隔离实机截图（175% DPI，1400×1050）确认启动器展开为内嵌页面、缩略图 / 预览 / OCR 文本正常渲染、截图插件运行中且无可见历史窗口；同时验证了 OCR 经插件 `history_ocr` 后台识别并回填。另用 0.3.13 旧版宿主实测确认能解析带内部动作的新插件清单（`--doctor` 退出码 0、无错误），修复了已撤回的 0.3.14 在原地升级时因未知清单字段中止更新的问题。完整 workspace 测试、完整包检查与 `run/` 更新链路随发布完成。

0.3.13 当前隔离验证：完整 workspace 测试通过（宿主 44、核心 17、截图插件 65、共享 UI 5；原有忽略项保留），`scripts/build.ps1` 完整构建通过，`scripts/check-package.ps1` 完整包与插件升级/数据保留检查通过；`verify-window-frames.ps1` 的 history、pin、settings 双 DPI 窗口帧检查通过。图片历史宿主启动阶段保持隐藏，WebView2 就绪后显示，并通过 owner 关系贴在启动器下方；仍需用户在 run 日常实例中确认实际使用感受。

0.3.12 图标修复：`.lnk` 快捷方式目标图标不再显示角标，应用图标改为 64px 提取并清晰缩放，`shell:AppsFolder` 中的 PowerShell / Windows Terminal 等系统应用显示真实图标。隔离实机截图确认终端图标已从通用占位符变为真实终端图标；完整工作区测试与包检查随发布完成。

0.3.11 交互细节修复：支持输入框区域与更多空白区拖动窗口、修复多屏异构 DPI 打开居中定位（168 DPI 与 96 DPI 双屏互切 `diff=0`）、彻底禁用主启动器与图片历史 WebView2 浏览器右键菜单。已完成双屏实机验证、全工作区单测及完整包检查；仅发布供用户在 `run/` 自行升级体验。

0.3.10 参考 uTools 的 Win32 + WebView2（`wry`）现代浅色界面重写：完成全工作区单元测试、完整包检查（`scripts/check-package.ps1`）、零外部 `WebView2Loader.dll` PE 导入检查，以及 168 DPI 独立隔离实机 10 页面截图验收（含图片历史 WebView2 与贴图工具栏）。本次仅发布供用户在 `run/` 自行升级体验，未修改或重启 `run/` 日常实例。

0.3.9 截图内快捷键、F1 录入、主窗口拖动及历史打开性能见 [专项验收](verification/local-shortcuts-v0.3.9/README.md)。仅发布，不更新 run。

0.3.8 快捷键设置、整屏历史回溯及双屏原生验证见 [专项验收](verification/history-replay-v0.3.8/README.md)。本次不更新 run，不登记新视觉基准。

0.3.1 直接框选、录制侧栏与紧凑编辑页见 [界面修正验收](http://192.168.31.10:13000/posase/ptools/src/branch/main/docs/verification/recording-compact-20261101.md)。总体已确认视觉基准仍为 0.2.6。

0.3.0 录屏、图片历史四角、双屏原生回归和资源记录见 [录屏专项验收](http://192.168.31.10:13000/posase/ptools/src/branch/main/docs/verification/recording-20261101.md)。已确认视觉基准保持 0.2.6。

0.2.8 WGC 预热复用、速度/资源和 run 交付记录见 [WGC 待命验收](http://192.168.31.10:13000/posase/ptools/src/branch/main/docs/verification/wgc-standby-20261031.md)。0.2.7 搜索文字、图片历史边界和 HDR 截图见 [专项验收](http://192.168.31.10:13000/posase/ptools/src/branch/main/docs/verification/ui-capture-fixes-20261031.md)。已确认视觉基准仍为 0.2.6。

## 已交付：0.2.6（2026-10-30）

- 主程序 0.2.6，capture 插件 0.2.5，applications 插件 0.1.6。
- 源提交 `70e4b7084cd19e76ea6a125aa1c17133f5b8a767`，标签 v0.2.6；[内网 Release](http://192.168.31.10:13000/posase/ptools/releases/tag/v0.2.6)。
- 用户确认实际预览并授权发布后，按项目流程完成正式包、发布、GUI 更新器及 run 日常实例验收。当前规则见 [界面开发与验收](ui-style-guide.md)。

## 自动化与包检查

106 项工作区测试通过，2 项手动 GDI 基准忽略；Clippy 全目标通过。完整包检查通过，真实 0.2.5 更新器接受新包并返回完整性校验通过。完整 Windows ZIP、applications 插件包、capture 插件包和 SHA256SUMS.txt 四个已发布附件全部重新下载，与本地成品和校验清单一致。

正式隔离包原生检查：界面与插件 12 项、计算/命令 49 项、长截图 148 项、自动滚动 19 项通过。首次长截图检查出现一次剪贴板位图读取超时，未改代码完整重测后 148 项通过；保留原始失败记录，不隐去已知测试波动。

## 更新器与日常实例实测

使用运行中的 run 程序查询已发布 Release，经过下载、哈希校验、原地替换及重启，从 0.2.5 更新到 0.2.6；不是复制构建文件替代更新器。进程固定路径和 run/data、portable.flag、启用的开机启动路径均核对。

日常原生检查：界面/插件 12 项、长截图稳定性 22 项、自动滚动 23 项通过。插件启停、卸载确认/取消、每插件独立快捷键管理及页面外按键边界经过实际操作。长截图由日常宿主通过已安装插件的 interactive 协议启动，确认所属路径与父进程。

2.6 秒长截图采样中操作列和预览显示/隐藏均为 0 次，输出逐像素匹配测试内容，没有控制窗、阴影或黑块污染。日常输入录像主按钮固定 6×12 像素区域在 251 个实际解码帧中没有超阈值颜色跳变；该区域统计不代表所有画面像素。

全部主程序偏好、使用记录和截图配置保留；原有 69 条历史记录及 140 个 PNG 字节保留，验收新增 2 条测试图片历史。完成后仅保留 run 日常实例。

## 持久参考与本机原始证据

- [当前基准图片和清单](../design/baselines/v0.2.6/README.md)：可随仓库保留的实际截图、版本/DPI/哈希与覆盖范围。文档整理时从当前日常实例补取只读页面，另标来源，不伪称新一轮完整 GUI 回归。
- [验收摘要](../design/baselines/v0.2.6/acceptance.json)：版本、提交、已完成检查与限制。
- 本机原始日志/更新器/数据保留检查：`artifacts/delivery-v0.2.6-20261030/final-delivery.json` 及同目录。artifacts 被 Git 忽略，临时网页和端口不是唯一规范来源。

## 验证边界

其他 Windows 版本、捕获排除不支持路径的真实跨系统行为、跨屏 DPI 和 UAC 安全桌面未作为本轮通过项目。布局单元测试或受限窗口不等同于真实多屏验收。长截图控制窗被捕获排除后，桌面截图无法证明其实际外观；显隐状态和导出图片用独立原生证据核对。

自动化检查、原生视觉对照、用户确认、隔离运行和日常运行是不同证据，后续报告必须分别说明。

## 历史验证

0.2.5 及以前的验证记录和整理前完整正文见 [原文归档](archive/ui/2026-10-30-pre-consolidation/verification.snapshot.md)。各版本变更事实仍见 [发布说明](releases/)。旧测试结论只覆盖当时版本，不能代替当前回归。
