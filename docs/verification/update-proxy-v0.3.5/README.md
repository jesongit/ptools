# 0.3.5 更新代理验收

- 更新顺序：内网 → GitHub → 用户指定 gh.pid.im。有效来源没有新版时停止；已知版本附件下载直连失败时重试对应代理 URL。代理不支持 api.github.com，故使用 GitHub 官方 latest Release 附件 URL 取得 SHA256SUMS，再固定 vX.Y.Z 下载。
- 121 项自动化检查和 Clippy 通过。新增覆盖直连失败、已知附件回退、无新版停止、较旧版本拒绝、重复/非正式/错误校验清单、损坏内容、有限重试、内网及非 GitHub 地址/含凭据查询不转发。
- 最终 release 构建通过 scripts/verify-update-proxy.py：仅给隔离子进程设置本地 HTTP CONNECT 故障代理；阻断 api.github.com:443，实际隧道访问 gh.pid.im:443，TLS 不解密。没有修改系统网络、日常设置或运行实例。原生检查返回“GitHub代理”且无可更新版本。
- 另运行忽略的 live_proxy_download_and_checksum 测试：模拟直连 API 故障、真实代理网络获取当前公开 0.1.14 清单/对应 ZIP、校验 SHA256，文件 2541481 字节。没有运行/安装旧版；公网当前旧于本机，故拒绝降级。
- 源文件/程序哈希、进程隔离数据路径、实际响应和隧道事件见 evidence.json。这里没有界面布局、字体、主题或插件代码改动；插件版本仍 capture 0.3.4、applications 0.1.6。

发布与 run 的真实 GUI 更新、配置/历史/启动项保留结果另见后续交付记录。代理路径的线上验证区分实际网络与故障注入，不声称公网已发布 0.3.5。
