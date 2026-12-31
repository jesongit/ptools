---
name: ptools uTools 现代浅色界面
description: 基于 Win32 宿主 + wry (WebView2) 的 uTools 风格现代浅色界面与共享原生工具视觉体系
colors:
  background: "#FFFFFF"
  surface: "#F6F7F9"
  raised: "#EEF0F5"
  border: "#E5E8EF"
  window-border: "#D0D6E0"
  text: "#181C24"
  muted: "#5C6573"
  disabled: "#949DAA"
  accent: "#3370FF"
  accent-hover: "#245BDB"
  selection: "#EEF4FF"
  success: "#00B42A"
  danger: "#F53F3F"
typography:
  search:
    fontFamily: "Microsoft YaHei UI"
    fontSize: "20px"
    fontWeight: 400
  body:
    fontFamily: "Microsoft YaHei UI"
    fontSize: "13px"
    fontWeight: 400
  label:
    fontFamily: "Microsoft YaHei UI"
    fontSize: "12px"
    fontWeight: 400
  code:
    fontFamily: "JetBrains Mono"
    fontSize: "12.5px"
    fontWeight: 400
  result:
    fontFamily: "Microsoft YaHei UI"
    fontSize: "38px"
    fontWeight: 700
  keycap:
    fontFamily: "JetBrains Mono"
    fontSize: "12px"
    fontWeight: 600
rounded:
  control: "8px"
  card: "10px"
  panel: "12px"
  pill: "999px"
---

# Design System: ptools

## Overview

`ptools` 采用 **混合原生 + WebView2 架构**：
- **主启动器（搜索、计算、终端、统一偏好中心、内嵌图片历史）**：使用现有 Win32 宿主直接嵌入系统自带 WebView2（`wry`），静态资源通过自定义协议内嵌于单 EXE，不打包 Node 或 Chromium，缓存固定在便携数据目录的 `webview2/` 下。
- **截图、贴图、长截图与录屏引擎**：继续使用纯原生 Rust / Win32 / WGC / Media Foundation，并复用 `crates/ui` 中与 WebView2 完全一致的 uTools 现代浅色令牌，保证跨表面视觉统一。

风格遵循 **uTools 现代浅色质感**：纯白工作面、极淡冷灰侧栏与卡片、克制的 Indigo 蓝主强调色（`#3370FF`）、精致 SVG 线性图标、极细自定义滚动条、丝滑 CSS 胶囊开关与 Windows 11 原生 DWM 圆角阴影。

## Colors

Web 前端（`ui/launcher/styles.css`、`ui/history/styles.css`）与原生共享库（`crates/ui/src/lib.rs`）共用同一套色板：

- `background` (`#FFFFFF`)：顶部超级搜索框、主内容工作面、卡片主体。
- `surface` (`#F6F7F9`) / `raised` (`#EEF0F5`)：左侧导航栏、计算/终端结果卡片、悬停态与输入胶囊。
- `border` (`rgba(15,23,42,0.08)` / `#E5E8EF`) / `window-border` (`#D0D6E0`)：细边界与原生 DWM 窗口描边。
- `text` (`#181C24`) / `muted` (`#5C6573`) / `disabled` (`#949DAA`)：正文、辅助说明与禁用态。
- `accent` (`#3370FF`) / `accent-hover` (`#245BDB`) / `selection` (`#EEF4FF`)：主动作、模式胶囊、网格选中框、开关开启态与当前工具。
- `success` (`#00B42A`) / `danger` (`#F53F3F`)：实际成功/退出码 0 与危险删除/卸载/退出语义。

## Layout & Surfaces

| 界面 | 默认逻辑尺寸 | 结构说明 |
| --- | --- | --- |
| 主搜索框（空输入无历史） | `800 × 60` | 纯净单行超级搜索条，首次顶部居中偏上，拖动后记忆位置，展开时向下平滑延伸并适应工作区边界 |
| 主搜索框（图标网格） | `800 × 236–428` | 8 列多行图标网格（40px 真实应用图标 + 居中名称），底部 32px 轻提示条显示路径与快捷键，右键弹出浮层菜单 |
| 实时计算（`=`） | `800 × 456` | 顶部 `[计算]` 胶囊 + 全宽主结果卡片（大号等宽对齐数字、DEC/HEX/BIN/KiB 胶囊、内联操作按钮）+ 全宽可滚动历史 |
| 终端命令（`>`） | `800 × 548` | 顶部 `[终端]` 胶囊 + 状态与内联操作栏 + 全宽等宽字体可选择输出区 |
| 统一偏好中心 | `800 × 540` | 左侧 `184px` 导航栏（插件中心 / 快捷键设置 / 通用设置 / 返回搜索）+ 右侧卡片化内容区 |
| 图片历史（内嵌于启动器） | `800 × 600` | 顶部 `[图片历史]` 胶囊，搜索框作筛选；左栏 `270px` 缩略图卡片列表（支持 Ctrl 多选、删除选中、清空历史），右栏棋盘格预览、OCR 文本框与四个操作按钮，底部状态条 |
| 截图 / 贴图 / 长截图 / 录屏 | 随选区与屏幕自适应 | 沿用原生单行浮动工具栏、独立属性条、长截图竖列与录屏紧凑单栏预览，统一 `#3370FF` 强调色与高通透浅色材质 |

## Components & Craft

- **模式胶囊（Mode Pill）**：进入计算、终端、插件中心、快捷键或通用设置时，顶部搜索框左侧显示浅蓝胶囊标签，点击或空输入按 Backspace 退出。
- **右上角品牌入口**：显示 `ptools` 真实图标，点击切换统一偏好中心（等价 `Tab`），进入偏好中心时呈浅蓝激活态。
- **图标体系**：应用与可执行插件通过自定义协议实时提取 Windows 32-bit 透明 PNG 原图标；系统操作与 UI 控件统一使用 `ui/launcher/icons.js` 的 24×24 矢量 SVG 线性图标。
- **开关与按键帽**：插件启停、开机启动、自动检查更新使用统一平滑动画胶囊开关；快捷键录制页使用自动换行、永不溢出的 `<kbd>` 按键帽。
- **窗口与交互**：无边框窗口统一采用 Windows 11 DWM `DWMWCP_ROUND` 硬件抗锯齿圆角与原生阴影；顶部空白区支持原生拖动；保留全部原生中文 IME 合成、文本选区与键盘快捷键语义。

## 插件中心

沿用偏好中心左右分栏，右侧使用“已安装 / 发现”分段按钮、本地安装入口和底部更新状态。卡片区独立滚动。核对实际版本、官方与本地来源、快捷键、自动更新、离线缓存、等待空闲和长文本。安装与更新按钮使用现有品牌蓝和 SVG，禁用态保持可读。
