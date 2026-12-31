# 更新与发布

## 日常使用

本机固定运行目录为 `D:\code\ptools\run`，数据目录为 `run\data`。保留 `run\portable.flag`，直接双击 `run\ptools.exe` 也会使用这里的数据。`run/` 已加入 Git 忽略列表。

首次部署、数据迁移或更新故障修复可用 `scripts/install-run.ps1`；后续版本固定按“开发 → 验证与打包 → 发布 → run 内更新 → run 实测”交付，不能直接复制构建文件代替更新器。迁移脚本会复制数据并验证 SHA256，保留原目录，改写已开启的开机启动项。

启动时以及运行期间每 24 小时后台检查正式版本。自 0.3.23 起，默认先检查 [Distributor 的 ptools 目录](https://cdn.pid.im/#projects/ptools)，优先从腾讯云和 Cloudflare R2 下载完整包。分发不可用时依次尝试 Forgejo、GitHub 和原 GitHub 附件代理。手动指定任一 Release API 后沿用自定义源配置。普通更新只接受更高版本，忽略草稿和预发布。

搜索“更新”，或打开菜单、设置、托盘菜单，选择“检查更新”。有新版时入口变成“更新到 x.y.z”；确认一次后下载、验证 SHA256 和程序版本，再关闭截图、贴图和主程序，原地替换完整包并重新启动。设置里可以关闭后台自动检查，手动检查仍可使用。失败时保留当前程序；替换失败会恢复已备份的文件。错误写入数据目录 `last-update.txt`。

更新只替换主程序、随包插件和随包文档，保留 `data/`、`portable.flag`、其他用户文件和现有开机启动路径。新版启动时按既有规则升级随包插件。程序目录需要当前用户的写入权限。

0.3.7 起，更新文件统一放进程序目录的 `.ptools/`：下载及替换期间使用其中独立的 `update-时间-进程号` 暂存，完成并且帮助进程退出后，后台只保留 `.ptools/backup/old/` 中的一份上一程序备份及其计划，清掉多余暂存和帮助程序。可确认归属的旧 `.ptools-update-*` 目录也会合并清理；准备失败时清掉本次暂存。检查会核对计划目标、版本、允许文件及文件占用，拒绝目录链接，不遍历用户数据；未知内容、被占用、未完成或归属不匹配的目录保留。当前安装不完整时暂停旧备份清理，以便恢复。旧版本首次升级仍由旧更新器生成旧格式目录，新版启动后再收拢。

目前平台为 Windows x64，附件必须包含：

- `ptools-x.y.z-windows-x64.zip`：`scripts/build.ps1` 生成的完整包，包含 `ptools.exe` 和两个随包插件。
- `SHA256SUMS.txt`：包含上述 ZIP 的 SHA256。

网页自动生成的 Source code ZIP/TAR 是源码，不能用于更新。

## 插件更新

| 对象 | 如何发现和安装更新 | 数据处理 |
| --- | --- | --- |
| 主程序 | 开启自动检查后，启动及每 24 小时检查；也可从现有菜单或搜索“检查更新”手动检查。发现更高正式版后，由用户确认下载和安装 | 原地更新并重启，保留数据目录、配置和历史 |
| 随包 applications / capture | 主程序完整包包含插件；重启时对比随包和已安装插件版本，随包正式版本更高才替换 | 只替换插件程序，保留 `plugin-data/<id>` 和宿主启停设置 |
| 第三方 / 自行安装插件 | 当前没有插件市场和独立在线版本检查；取得可信新包后，在插件管理中先卸载旧包，再安装 `.ptplugin` / ZIP / plugin.json | 独立插件数据保留；卸载会移除索引、使用记录和启停状态，重装后核对启用状态及快捷键 |

日常运行固定 `D:\code\ptools\run\ptools.exe`，数据为 `run/data`。`portable.flag` 保留。程序包里的 `plugins/<id>` 是随包来源，实际已安装程序位于 `run/data/plugins/<id>`，插件数据另放 `run/data/plugin-data/<id>`。

### 随包插件的边界

- 主程序版本和插件版本分别比较，主程序升级不表示每个插件都升级；例如 applications 没有代码变化时可保持原版本。
- 当前不是逐个插件在线下载更新。仅上传一个新插件附件，不会触发日常实例自动更新；自动交付依赖更高版本的完整软件包及重启同步。
- 相同或更旧的随包版本不覆盖已安装版本，非正式/自定义版本不参与自动替换。
- 用户已卸载的随包插件会被初始化标记记住，后续启动不会擅自装回。
- 第三方同 ID 包目前不能直接覆盖安装，这是现有安装器的明确限制，不把“先卸载再装”描述成无缝更新。


## 分发节点和备用更新源

客户端从 `cdn.pid.im`、`cdn.posase.net`、`r2.pid.im` 读取 v2 目录，用内置 Ed25519 公钥验证签名，并选择修订号最高的有效目录。数据目录中的 `distributor-v2.json` 记录已接受的目录和项目修订号及摘要，拒绝回退及同一修订的内容冲突。签名公钥更换前需要先通过原有渠道发布带新公钥的客户端。

更新和自动修复共用下载逻辑。客户端按签名目录验证 ptools 发布清单和文件索引，核对节点绑定及就绪版本，从腾讯云、R2 依次尝试下载。完整包和 `SHA256SUMS.txt` 都必须匹配索引中的大小和 SHA256，并且校验清单必须匹配 ZIP。已选定分发包后，备用源也必须提供相同版本和摘要。分发请求不携带 Forgejo 令牌。安装前继续校验解压路径及程序版本。

## Forgejo 与 GitHub 认证

默认 API：`https://git.posase.net/api/v1/repos/posase/ptools/releases/latest`。它是内网 Forgejo `http://192.168.31.10:13000` 的公网入口（反向代理），内网用户与外网用户共用同一套 Release。该实例的 Forgejo `ROOT_URL` 指向内网地址，因此 API 返回的附件链接会写成 `http://192.168.31.10:13000/...`；更新客户端会把首选源的附件地址钉到 API 所在的 origin（只保留路径与查询），外网用户也能从 `https://git.posase.net/posase/ptools/releases/download/...` 下载同一文件并做 SHA256 校验。GitHub 附件地址（`github.com` 与 `api.github.com` 不同源）不做这种改写。

旧版本设置里保存的默认内网地址 `http://192.168.31.10:13000/api/v1/repos/posase/ptools/releases/latest` 会在加载时自动迁移为上述公网地址；手工填写的其他地址保持不变。私网主机（10/8、172.16/12、192.168/16、127/8、169.254/16、`localhost`、`.local`、IPv6 本地/链路本地）直连不走系统代理，公开主机沿用用户代理配置。

Git 仓库的 SSH 密钥只授权 Git 操作。Release 查询、附件下载和上传走 HTTP API；需要认证时，更新客户端优先读取 `PTOOLS_UPDATE_TOKEN` 环境变量，否则读取当前用户的 `%USERPROFILE%\.ssh\.env`。可用 `PTOOLS_UPDATE_TOKEN_FILE` 指定其他凭据文件。支持单行令牌、`FORGEJO_TOKEN=值` 和 `FORGEJO-TOKEN:值` 等格式；文件只作为数据解析，不执行其中的命令，也不导入其他变量。令牌只发送给所选首选 API 的同源地址，不会发送给 GitHub，也不复制到设置、日志或发布包。发布脚本使用同一凭据文件，也支持单独配置 `FORGEJO_TOKEN` 写入令牌。

高级配置在数据目录 `settings.json`：`update_lan_api`（首选源，字段名沿用旧版以保持兼容）、`update_github_api` 可修改地址；`auto_update_check` 控制自动检查。默认 GitHub API 为 `https://api.github.com/repos/jesongit/ptools/releases/latest`。首选源暂时不可用时，客户端会自动尝试 GitHub，并在更新入口显示回退原因与首选源主机名。

命令行可使用 `ptools.exe --check-update` 查看检查结果；退出 GUI 后使用 `ptools.exe --update` 下载、更新并重新启动。便携标记或 `--data-dir` 同样适用。

## 发布完整包

Git 推送只同步提交和标签，Release 说明与附件属于平台数据，必须另外创建或迁移。因此只把仓库推到内网，并不会出现 GitHub 上已上传的软件 ZIP。

1. 更新工作区版本和说明，运行 `pwsh -File scripts/build.ps1 -OutputRoot dist/release-x.y.z`。
2. 运行 `pwsh -File scripts/check-package.ps1 -DistributionRoot dist/release-x.y.z`，验证完整包。
3. 提交改动，在该提交创建 `vx.y.z`，运行 `git push lan main refs/tags/vx.y.z` 和 `git push origin main refs/tags/vx.y.z`。
4. 用 `pwsh -File scripts/publish-release.ps1 -DistributionRoot dist/release-x.y.z -NotesFile docs/releases/vx.y.z.md -WhatIf` 查看两端上传计划。
5. 去掉 `-WhatIf` 上传草稿。检查无误后，再增加 `-Publish` 发布。也可以首次执行时直接加 `-Publish`。确认 Forgejo 和 GitHub 的最新正式版均为 `vx.y.z`。

默认 `-Source both` 同时面向 Forgejo 和 GitHub。单端补发可用 `-Source lan` 或 `-Source github`。GitHub 使用 `GH_TOKEN`、`GITHUB_TOKEN` 或已登录的 `gh`，Forgejo 使用 `FORGEJO_TOKEN`、`PTOOLS_UPDATE_TOKEN` 或上文的凭据文件。不要将令牌写入脚本或命令行参数。

脚本先检查所选远端的标签和 API 凭据，再向各端上传同一份完整包、两个插件包和校验清单。所有目标的附件都下载并通过 SHA256 校验后，脚本才依次将草稿转为正式版。两端发布请求相互独立，若中途失败，修复问题后使用原始成品重试。脚本复用已有附件，遇到哈希不符时停止，不覆盖文件。

GitHub 正式版发布后，由 `jesongit/distributor` 的定时任务检查标签变化，生成 v2 快照。确认两端节点的 `/v2/ready/ptools.json` 与签名目录一致后，运行 `cargo test -p ptools --locked live_signed_download -- --ignored --nocapture` 验证实际下载。首次升级到支持分发的版本仍通过旧版 Release 检查流程完成。

代理只用于公开 GitHub Release 附件，不代理首选源或任意自定义地址，不携带首选源令牌。GitHub API 访问失败时通过 `gh.pid.im` 获取最新校验清单，按正式版本固定完整包地址。附件直连下载失败时也会重试代理。

`releases/latest/download/<附件名>` 的地址规则参考 [GitHub 官方说明](https://docs.github.com/en/repositories/releasing-projects-on-github/linking-to-releases)。仅有 ptools.exe 或官方程序文件不完整时会自动修复；用户主动卸载的随包插件不自动装回。

## 不完整检测与自动修复

启动时先使用健康的本地随包副本修复已安装的官方插件。核心程序/随包来源缺失、为空或清单损坏时，在后台按既有来源顺序查找同版本或更高的完整包。当前版本在所有来源都不可用时保留现有功能，不降级。普通更新仍需要更高版本及用户确认；自动修复不再额外确认。关闭版本自动检查不关闭必要文件自动修复。

完整下载、SHA256、包路径、插件身份和宿主版本均校验后，才等待当前命令及截图/贴图等工具窗口结束，备份替换并重启。保留数据目录、配置、历史、插件私有数据、停用状态、portable.flag 和启动项。检测限于官方必需文件及可加载清单，不对任意自定义插件或所有文件做逐字节损坏诊断。主程序本身无法启动时仍需重新下载完整包。

`bundled-state.json` 记录官方插件的预期安装状态；`removed-bundled-<id>` 保留明确卸载意图。旧版已有 initialized 标记但整个插件目录缺失时无法区分意外删除和主动卸载，保守地保留为已卸载；旧版存在的目录会纳入新状态，以后整目录意外丢失也能修复。显式重装会清除卸载状态。不用修复覆盖版本更高或自定义版本的插件。

检测每 30 秒做轻量文件/清单检查，不持续校验全盘或抓屏。网络失败至少五分钟再自动重试，现有“更新/修复程序”入口可手动重试；`last-repair.txt` 记录失败原因，`repair-attempt.json` 防止相同问题连续重启。
