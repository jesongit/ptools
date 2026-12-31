# 更新与发布

## 日常使用

日常更新沿用当前程序的安装目录和数据目录。默认数据目录为 `%APPDATA%\ptools`。便携模式使用程序旁的 `data`，启动时显式指定的 `--data-dir` 优先。运行 `ptools.exe --doctor` 时使用与日常启动相同的数据目录参数，可核对实际路径。

发布后，在日常运行的 ptools 中检查更新并实测。无需在源码仓库内另建运行目录，也不要直接复制构建文件代替更新器。

## 单文件与离线版

从 v0.4.0 起，可把 `ptools.exe` 放到一个可写的固定目录，直接运行。首次联网后台准备应用启动和截图与贴图。断网时仍能使用计算、命令和已经安装的插件。首次离线使用请解压完整 Windows ZIP。

程序包里的 `plugins/<id>` 是随包来源。已安装插件位于数据目录下的 `plugins/<id>`，插件数据另放在同一数据目录下的 `plugin-data/<id>`。

- 搜索“插件中心”或用 `--plugin-center` 打开。已安装页支持启停、自动更新、快捷键、卸载和本地导入。发现页按名称、功能和关键词查找官方插件。新插件需要用户选装，主动卸载的插件不会装回。
- 插件下载后校验分发索引、大小、摘要和清单身份，再等待工具空闲切换。程序文件和用户数据分开，切换中断后根据安装记录恢复。来源不明的同名本地插件保留原样。
- 默认启动后和每 24 小时后台检查。关闭例行检查后仍可手动检查及准备缺失的默认插件。主程序升级需要确认，更新当前 EXE 并重启，保留路径、配置与历史。旧客户端仍通过完整 ZIP 升级。
- 默认只访问 Distributor 的签名目录和已就绪节点。分发不可用时保留健康版本。旧自定义源暂停联网，点击检查更新可选择改用官方分发。运行时不读取发布令牌。命令行保留 `--check-update` 和 `--update`。
- 查看数据目录里的 `last-update.txt`、`last-plugin-check.txt` 和 `last-repair.txt` 诊断失败。发生冲突时保留备份并核对实际来源。

## 独立插件发布

源码仍由本仓库维护。插件发布仓库 ptools-plugins 以递增的 vX.Y.Z 标签发布完整目录，客户端另按每个插件自身的正式版本比较。默认组保留所有兼容包。新版本生成新附件，禁止重建后覆盖同版文件。

在 PowerShell 7 中准备插件目录。首次快照传入全部默认插件包，以后加入 `-PreviousRoot` 指向前次已核验的快照并只传入新包。每个包的文件名遵循 `id-版本.ptplugin`。

```powershell
$packages = (Get-ChildItem dist/release-0.4.0/*.ptplugin).FullName
./scripts/build-plugin-catalog.ps1 -Revision 1.0.0 -OutputRoot dist/plugins-1.0.0 -Packages $packages
./scripts/publish-release.ps1 -PluginRepoPath ../ptools-plugins -DistributionRoot dist/plugins-1.0.0 -WhatIf
```

在单独的插件发布仓库提交目录和源码提交记录，创建对应标签并同步 lan、origin。核对上传预演后按下文草稿、双端校验、转正步骤执行。确认 Distributor 已绑定该项目和两个就绪节点，检查插件可用后再发布单文件入口。

## 发布前隔离验证

在仓库根目录使用 PowerShell 7。以下命令适用于 0.4.0 首次迁移，使用经过核对的 0.3.23、0.3.24 本地发布物。后续版本验证时应调整基线，确保旧版只有截图插件需要更新。隔离数据保存在 `artifacts/`。

```powershell
cargo test --workspace --locked
cargo build -p ptools --release --locked
$snapshot = Join-Path 'artifacts' ('catalog-' + [guid]::NewGuid().ToString('N'))
$packages = (Get-ChildItem dist/release-0.3.24/*.ptplugin).FullName
./scripts/build-plugin-catalog.ps1 -OutputRoot $snapshot -Revision 1.0.0 -Packages $packages
./scripts/verify-distribution.ps1 -PluginSnapshot $snapshot -LegacyPlugins dist/release-0.3.23/ptools/plugins
./scripts/verify-renamed-update.ps1
$params = @{OfflinePlugins='dist/release-0.3.24/ptools/plugins'; Catalog="$snapshot/plugins.json"}
./scripts/verify-plugin-center.ps1 @params
./scripts/verify-plugin-center.ps1 @params -MissingCapture
```

分发测试使用进程内的签名目录和两个模拟节点，验证默认安装、卸载、旧版识别、单插件更新和节点切换。改名测试通过实际更新助手执行同版本修复。界面测试读取本地缓存，检查窗口、筛选、管理入口和更新偏好。正式发布时还要分别验证两个生产节点和应用内跨版本更新。旧的 Release 和代理验证脚本只用于 0.3.x。

## 发布完整包

Git 推送只同步提交和标签，Release 说明与附件属于平台数据，必须另外创建或迁移。因此只把仓库推到内网，并不会出现 GitHub 上已上传的软件 ZIP。

1. 更新工作区版本和说明，运行 `pwsh -File scripts/build.ps1 -OutputRoot dist/release-x.y.z`。
2. 运行 `pwsh -File scripts/check-package.ps1 -DistributionRoot dist/release-x.y.z`，验证完整包。
3. 提交改动，在该提交创建 `vx.y.z`，运行 `git push lan main refs/tags/vx.y.z` 和 `git push origin main refs/tags/vx.y.z`。
4. 用 `pwsh -File scripts/publish-release.ps1 -DistributionRoot dist/release-x.y.z -NotesFile docs/releases/vx.y.z.md -WhatIf` 查看两端上传计划。
5. 去掉 `-WhatIf` 上传草稿。检查无误后，再增加 `-Publish` 发布。也可以首次执行时直接加 `-Publish`。确认 Forgejo 和 GitHub 的最新正式版均为 `vx.y.z`。

默认 `-Source both` 同时面向 Forgejo 和 GitHub。单端补发可用 `-Source lan` 或 `-Source github`。GitHub 使用 `GH_TOKEN`、`GITHUB_TOKEN` 或已登录的 `gh`，Forgejo 使用 `FORGEJO_TOKEN`、`PTOOLS_UPDATE_TOKEN` 或用户提供的凭据文件。不要将令牌写入脚本或命令行参数。

脚本先检查所选远端的标签和 API 凭据，再向各端上传同一份单 EXE、完整包、两个插件包和校验清单。所有目标的附件都下载并通过 SHA256 校验后，脚本才依次将草稿转为正式版。两端发布请求相互独立，若中途失败，修复问题后使用原始成品重试。脚本复用已有附件，遇到哈希不符时停止，不覆盖文件。

GitHub 正式版发布后，由 `jesongit/distributor` 的定时任务检查标签变化，生成 v2 快照。确认两端节点的 `/v2/ready/ptools.json` 与签名目录一致后，运行 `cargo test -p ptools --locked live_signed_download -- --ignored --nocapture` 验证实际下载。首次升级到支持分发的版本仍通过旧版 Release 检查流程完成。

### 固定插件成品

主程序构建根据 `plugins/packages.json` 中的版本和 SHA256 复用已发布的独立包。可用 `-PluginPackages` 指定已核对的本地来源。默认查找对应发布目录，缺少时由构建脚本取回锁定的历史附件并校验。客户端不执行这个回退。

修改插件后先提升 `plugin.json` 版本，使用 `scripts/build-plugin.ps1 -Id capture -OutputRoot <新目录>` 单独构建，再生成下一个完整插件快照。选择纳入下一个离线版时同步锁定版本和摘要。发布前使用 `scripts/verify-distribution.ps1 -PluginSnapshot <已核对的快照目录>` 运行隔离签名测试。该测试会运行所给目录中的官方插件程序，只可使用可信的构建产物。
