# 本机运行约定

- 用户要求日常运行及最终交付统一使用 `D:\code\ptools\run\ptools.exe`，数据目录固定为 `D:\code\ptools\run\data`。
- `dist/` 只存构建和发布成品。首次部署、数据迁移或更新故障修复可使用 `scripts/install-run.ps1`；后续版本按下面的流程通过更新器安装到 `run/`。
- 保留 `run/portable.flag`，使直接双击程序也使用 `run/data`。`run/` 不提交到 Git。
- 隔离验证使用 `artifacts/` 下的独立数据，完成后关闭测试实例，最终只保留 `run/` 中的日常实例。

# 后续版本的固定交付流程

按“开发 → 验证与打包 → 发布 → 在 run 中更新 → 实测验收”的顺序完成交付：

1. 开发功能或修复问题，更新版本与相关说明，运行与改动相适应的测试。
2. 使用 `scripts/build.ps1` 生成完整包，使用 `scripts/check-package.ps1` 验证成品。
3. 主仓库提交和版本标签同步到 GitHub（`origin`）和 Forgejo（`lan`）。使用已登录的 `gh` 和 `scripts/publish-release.ps1` 将单 EXE、完整 Windows ZIP、随包插件和 `SHA256SUMS.txt` 发布到 GitHub Releases，附件回下载哈希验证通过后用 `-Publish` 发布。独立插件目录通过 GitHub 的 `jesongit/ptools-plugins` 发布。确认 Distributor 已同步且两个节点均就绪。Forgejo 仅保留主仓库源码镜像。
4. 使用本机日常实例检查更新，下载已发布的更新、校验、原地替换并重启。0.3.x 通过完整包升级，0.4.x 使用单 EXE 更新。正常交付时不能以直接复制构建文件代替更新链路验收。
5. 在 `run/` 的日常实例上实测新增或修复的功能，并核对运行版本、进程路径、`run/data`、配置与历史保留情况、已启用的开机启动路径。最终只保留该日常实例。
6. 汇报版本、提交、GitHub Release 地址和分发节点验证结果，区分自动化检查、实际运行验收和仍未验证的项目。

内网 Forgejo 入口为 `http://192.168.31.10:13000/`。发布及更新所需令牌从用户提供的凭据文件或环境变量读取；不得将令牌值写入仓库、发布包或日志。

# 后续界面开发约定

## 开发前必读与架构约束

- 任何新增/修改界面的工作，开发前必须阅读 `PRODUCT.md`、`DESIGN.md`、`docs/ui-style-guide.md`；涉及截图/贴图/录屏还需阅读 `docs/native-tools.md`。
- 优先顺序：**最新明确用户要求 → 当前有效产品与视觉规范（`PRODUCT.md` / `DESIGN.md`） → 共享前端与原生实现**。
- 界面架构约定：
  - 主启动器（搜索、计算、终端、统一偏好中心）使用 Win32 宿主 + `wry`（WebView2），前端源码位于 `ui/launcher/`，桥接位于 `crates/desktop/src/ui.rs`、`ui/webview.rs`、`ui/icons.rs`。
  - 图片历史内嵌于主启动器（`Page::History`），由 `crates/desktop/src/ui/history.rs` 读取截图插件数据目录并通过插件以 `history_` 为前缀的内部动作（`action_is_internal`）完成 OCR / 贴图 / 回溯 / 复制 / 另存；**不得再为图片历史创建独立窗口**。内部动作必须在 `plugin.json` 中声明，但不得给清单新增字段（旧版宿主的严格反序列化会让更新中止）。`ui/history/` 仅保留为 `ptools-capture.exe --action history` 的独立调试入口。
  - 截图、贴图、长截图、录屏画布与浮动工具栏维持纯原生 Rust / Win32 实现，共享色板与绘制工具位于 `crates/ui/src/`，工具实现位于 `crates/tools/src/capture/`。
- WebView2 用户数据目录必须固定在程序数据目录（`data/webview2` / `plugin-data/capture/webview2`），保持便携模式隔离，不打包 Node 或 Chromium 运行时。

## 实现要求

- 延续 uTools 现代浅色质感：纯白工作面（`#FFFFFF`）、浅灰辅助面（`#F6F7F9`）、品牌蓝主动作（`#3370FF`）、矢量 SVG 图标、细滚动条、统一圆角与平滑状态过渡。
- 保留全部原有功能及可达入口、用户热键、中文输入法（IME）、原生文本选择、配置与历史；不以改版为由清理或重置用户数据。
- 保留已确认工具场景规则：截图主栏单行、更多仅溢出时显示；截图与贴图菜单区分；长截图竖列/独立透明预览与捕获排除；录屏紧凑单栏预览与 `00:00` 时间格式。

## 验收与证据要求

- 在 `artifacts/` 的独立数据上对最终构建的原生程序抓取真机窗口截图，确认目标窗口实际可见且内容完整，逐项检查对齐、图标、长文本/组合键、悬停/选中/禁用/错误状态与键盘/鼠标交互。
- 涉及重大视觉改版或规范变更时，先提供真实运行截图供用户确认，确认后再按上方固定交付流程打包、发布并在 `run/` 实测验收。
- 汇报区分自动化检查、隔离实机截图验收、用户确认和 `run/` 日常验收，列出未覆盖项；完成后关闭测试实例，只保留 `run/` 日常实例。

## 文档维护

- 当前有效规则分别维护在 `PRODUCT.md`（行为）、`DESIGN.md`（视觉）与 `docs/ui-style-guide.md`（入口与验收），并保持 `.impeccable/design.json` 令牌同步。
- 打包继续沿用 `scripts/build.ps1` 的允许文件路径，不把 `PRODUCT.md`、`AGENTS.md` 加入完整包根目录。
