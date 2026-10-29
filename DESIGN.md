---
name: ptools 浅色原生工具界面
description: 以用户十屏 Stitch 设计为视觉基准的 Windows 原生工具界面
colors:
  background: "#FFFFFF"
  surface: "#F5F5F7"
  raised: "#EBEDF1"
  border: "#E2E5EA"
  text: "#1D1D1F"
  muted: "#60656F"
  disabled: "#91949A"
  accent: "#0071E3"
  accent-hover: "#0077ED"
  selection: "#EBF4FF"
  success: "#208848"
  danger: "#D2302A"
typography:
  search:
    fontFamily: "Microsoft YaHei UI"
    fontSize: "17px"
    fontWeight: 400
  body:
    fontFamily: "Microsoft YaHei UI"
    fontSize: "14px"
    fontWeight: 400
  label:
    fontFamily: "Microsoft YaHei UI"
    fontSize: "12px"
    fontWeight: 400
  action:
    fontFamily: "Microsoft YaHei UI"
    fontSize: "13px"
    fontWeight: 400
  code:
    fontFamily: "JetBrains Mono"
    fontSize: "13px"
    fontWeight: 400
  result:
    fontFamily: "Plus Jakarta Sans"
    fontSize: "36px"
    fontWeight: 600
  keycap:
    fontFamily: "JetBrains Mono"
    fontSize: "12px"
    fontWeight: 500
rounded:
  list-row: "6px"
  property-bar: "10px"
  floating-panel: "12px"
  launcher: "16px"
spacing:
  tool-y: "6px"
  tool-x: "8px"
  list-gutter: "12px"
  inset: "16px"
  content-inset: "24px"
components:
  button-action-primary:
    backgroundColor: "{colors.accent}"
    textColor: "{colors.background}"
    height: "36px"
  button-action-primary-hover:
    backgroundColor: "{colors.accent-hover}"
  button-action-secondary:
    backgroundColor: "{colors.background}"
    textColor: "{colors.text}"
    height: "30px"
  button-standard-secondary:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.text}"
  button-danger:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.danger}"
  input-search:
    backgroundColor: "{colors.background}"
    textColor: "{colors.text}"
    height: "26px"
  list-row-selected:
    backgroundColor: "{colors.selection}"
    textColor: "{colors.text}"
    rounded: "{rounded.list-row}"
    height: "52px"
  toolbar:
    backgroundColor: "{colors.background}"
    textColor: "{colors.text}"
    padding: "6px 8px"
---

# Design System: ptools

## 0.2.3 可读性细化（2026-10-29 已确认）

用户反馈新字体难辨认，前一轮确认不作为本轮通过证据。当前字号令牌已调整为正文 14px、说明/路径/键帽 12px、动作/命令 13px；小号说明统一可读下限，不再使用禁用色表示有效说明。原生透明 UI 改为灰度抗锯齿，自绘文字通过独立字形覆盖率与磨砂层合成，保留抗锯齿边缘 alpha；实心按钮直接在实际底色上绘字。长组合键徽标预留字形余量，计算值与 DEC 标签缩紧为同一结果组。大号结果保留 Plus Jakarta Sans，中文保留 Microsoft YaHei UI，代码与快捷键保留 JetBrains Mono。原十屏仍是方向，Stitch 新生成的两屏仅作辅助，详见 `design/stitch/legibility-refinement.md`。本轮先展示真实原生逐屏预览，确认后才发布。

## Overview

**Creative North Star: "浅色原生工具界面"**

用户提供的十屏 Stitch 设计是视觉权威，见 [原始设计与完整渲染](design/stitch/README.md)。白色工作面、浅灰辅助区域、蓝色主操作、紧凑双栏和就近浮动工具共同构成这一方向。逐屏构图、密度、字体层级、按钮角色和留白应向原稿靠拢；不能只提取颜色，再把现有原生控件排布称为设计完成。

本文合并保留该方向，并记录当前原生实现的可核查令牌和尺寸。前置令牌用于实现一致性，不代表用户已接受实现与设计的差异；原稿、用户已确认的交互与本轮视觉审核优先。主程序 0.2.3 / capture 插件 0.2.2 已完成逐屏对照，用户于 2026-10-29 确认本版视觉；发布与 run 更新验收按 AGENTS.md 单独记录。

**Key Characteristics:**
- 十屏设计逐屏对照，白色主区、浅灰辅区与蓝色主操作保持清楚层级。
- 保留真实应用图标、原始图片、原生输入法与文字选择。
- 所有既有功能继续可达，次要工具收进菜单而不删除。
- 适配差异明确展示，视觉确认先于发布和日常实例更新。

## Colors

前置色值提取自 `crates/ui/src/lib.rs` 的共享原生主题；该文件使用 `rgb` 转换为 Win32 COLORREF。它记录当前实现配色，不替代原稿的表面关系和实际视觉对照。

### Primary

- **操作蓝**（`accent`）：主按钮、当前工具和键盘焦点。
- **悬停蓝**（`accent-hover`）：可用主按钮悬停。
- **浅蓝选择面**（`selection`）：列表选择、当前工具与按下反馈。

### Neutral

- **白色工作面**（`background`）：窗口主区、浮动工具栏和普通动作行；同时用于蓝色按钮文字。
- **浅灰辅助面**（`surface`）：详情背景、标准次按钮和辅助区域。
- **抬升灰**（`raised`）：可用次按钮、普通动作和图标悬停。
- **轻分隔灰**（`border`）：细分隔与普通控件边界。
- **正文墨色**（`text`）、**说明灰**（`muted`）、**禁用灰**（`disabled`）：分别用于正文、路径状态、真实不可用状态。

完成绿与警示红仅表达真实成功、错误或删除语义。图片像素、标注色板和应用原图标不套用主题色。

**The 视觉基准 Rule.** 共享主题保证跨窗口一致；十屏原稿决定视觉目标，不能用代码当前的颜色、尺寸或布局为自身验收。

## Typography

原稿采用 Plus Jakarta Sans、JetBrains Mono 与 Material Symbols。当前程序嵌入未经修改的 Plus Jakarta Sans 与 JetBrains Mono，通过 `AddFontMemResourceEx` 私有加载，不安装到系统。较大计算结果使用 Plus Jakarta Sans，命令正文和真实组合键使用 JetBrains Mono；中文界面及未绑定、录制等状态使用 Microsoft YaHei UI。图标仍由共享 GDI 矢量系统绘制；字体许可证记录在 `THIRD_PARTY_NOTICES.txt` 并随完整包和插件包提供。Windows 字形栅格化与原稿浏览器渲染仍需逐屏确认。

### Hierarchy

- **Search / Body / Label / Action**：分别对应前置令牌的输入、列表与正文、说明、动作行。字号是 `CreateFontW` 的逻辑像素高度，经 DPI 缩放，不是印刷点数。
- **Result**：有效计算值使用大号半粗体；错误或无法复制的结果改为较小半粗体（16px）。命令正文使用 Code，保持原生选区与滚动。
- **Keycap**：启动器动作中已有的快捷键提示（12px / 500）；热键录制卡片中的实际按键为（13px / 500），逐键测量并居中。中文状态不套用等宽键帽。截图鼠标工具栏不常驻键帽。
- 历史窗口正文及截图工具栏文字为 Microsoft YaHei UI（13px）；截图画布基础字体为 Microsoft YaHei（15px）。分组菜单标题及说明分别使用（15px / 12px）。

不规定尚未实现的浏览器行高、字距或动画。逐屏检查中文字重、基线、截断和 DPI 后的可读性。

**The 原生文字 Rule.** 原生输入、中文组词和选区复制保留平台语义；视觉排版不能破坏它们。

## Layout

以下是 2026-10-29 当前源代码的逻辑尺寸，用于复核截图，不是已通过的视觉结论。原稿 PNG 的完整参考画布为（1400 × 1000）；画布尺寸不等于产品窗口尺寸。

| 界面 | 当前窗口 / 分栏 | 内容节奏 |
| --- | --- | --- |
| 应用搜索 | 760 × 454；左栏 52% | 顶栏分隔位于 y=62；列表始于 y=94，左右内缩 12，行高 52；软件名下显示路径 |
| 计算 | 760 × 454；左栏 58% | 结果始于 x=25、y=103；历史始于 y=224，行高 36 |
| 命令 | 760 × 594；左栏 63% | 原生结果区始于 x=25、y=112；右侧仅保留重新执行及操作，内缩 24 |
| 热键设置 | 700 × 474；左栏 44% | 列表始于 y=65，左右内缩 8，行高 38；真实组合键徽标按内容收紧 |
| 图片历史 | 890 × 580；左栏 45% | 缩略图列表始于 y=96，行高 86；右侧 OCR 文本内缩 24；底栏高 32 |

启动器底栏高（40）；右侧常规动作内缩（24），主按钮高（36）、其他动作高（30），其他动作步长（32）。顶部输入高（26）、菜单与关闭点击区（28 × 28）。搜索、计算和命令主动作从 y=86 开始。热键录制按钮位于右下角，宽（148）、高（36），Enter 用功能性回车键提示；取消热键在其左侧。顶部右侧不再重复模式标签，左下角不带 `ptools ·` 前缀。布局按显示器 DPI 缩放，窗口受工作区限制并居中。

截图主工具栏有（14）个可见单元；普通图标单元（32 × 32）、文字选择入口宽（90）、完成入口宽（76）。水平 / 垂直内缩分别为（8 / 6），折行步长（38）。属性条与主栏相距（8），色板点击区（20 × 20），三档粗细预设与连续滑条同时存在。工具组、更多菜单保留其他工具入口。窄屏折行、上下避让与每个点击区域须结合实际截图检查。

长截图在工作区至少（640 × 500）时使用横向预览面板，目标宽（880），预览最大高（360）；可用空间不足时使用紧凑侧栏。采集区域本身不因面板适配改变。长截图、贴图与菜单均需单独截图验收。

## Elevation & Depth

原稿的半透明磨砂已落实到原生浮层。`crates/ui/src/glass.rs` 在具备所需透明位图能力的 Windows 11 上启用实时合成 Acrylic；该能力从 Windows 11 build 26100 起提供，当前机器 build 26200 已有诊断证据。无所需能力时保留实底绘制回退，不宣称旧系统具有相同磨砂。材质使用白色合成底色，工作面 alpha 为（112/255）、辅助面为（196/255），其他近白面为（186/255）；合成器自身还有白色 tint，屏幕最终观感不等于单个 alpha 值。文字、图标、选区及图像保留清晰前景，原生输入与列表通过黑白两次绘制恢复前景透明度，避免硬边白底岛。

截图画面本身已冻结，工具栏只对其覆盖的局部画面做模糊与白色混合；未改动存储和导出的图片。浮层、面板与菜单采用原生窗口圆角和细边界；系统阴影依赖 Windows，不编造统一 CSS 阴影令牌，也不宣称存在统一网页动画。

**The 事实状态 Rule.** 仅显示实际版本、配置与程序掌握的运行状态；原稿中的硬件、性能、数据库和机器示例不能作为事实。

## Shapes

启动器、浮动面板、属性条和列表选择圆角使用前置令牌。列表选择面上下各内缩（2），没有将左侧蓝色标记规定为所有列表的必备装饰。

共享按钮使用 GDI RoundRect；其椭圆直径为 `min(控件高度 × 5 / 9, 20 × DPI / 96)`，可见角半径约为该值一半，不是全局固定半径。原生弹出菜单由 DWM 的 ROUND 偏好同时裁剪合成材质与边框，避免仅用窗口区域留下方形磨砂板；普通菜单行高（32）；绘图分组菜单行高（52），用于容纳图标、名称和说明。

## Components

### Buttons

主按钮使用操作蓝与白字，只承载该上下文的首要动作。普通动作行（ACTION_BUTTON）与带图标动作行（ICON_ACTION）以白底呈现，计算辅助动作（TINTED_ACTION）使用近白底；它们与有浅灰底的标准次按钮不是同一角色。危险按钮使用警示红文字，关闭按钮使用关闭图标。历史“贴到桌面”“复制原图”“另存为”分别使用贴图、复制和保存图标；共用测量后的图文整体居中规则。

悬停为抬升灰，按下为浅蓝选择面，主按钮悬停为悬停蓝；禁用使用真实控件状态，焦点使用蓝色边界。普通动作与命令动作可以带右对齐快捷键，不能把截图工具栏变成键帽列表。

### Inputs / Fields

搜索、计算和命令共用原生顶部输入，保留模式符号与左下角模式名称；移除右上角重复模式标签。输入、结果和列表背景接入同一磨砂合成，不能用大块不透明白底切断材质。计算结果、命令输出与 OCR 正文保留原生文字选区；原生文件选择、确认消息和 UAC 使用 Windows 行为。错误、空结果、复制反馈和运行中状态必须与可用动作匹配。

### Navigation and Result Lists

应用真实图标和名称优先，路径位于左侧软件名下，选中行使用浅蓝面；搜索右栏只保留启动及后续操作，命令右栏只保留重新执行及后续操作。Tab 统一打开菜单，不切换焦点；返回恢复原模式和输入。Ctrl+C 复制原生选中文字，Ctrl+Shift+C 复制结果，Ctrl+Shift+E 复制完整算式。单击计算历史后恢复输入焦点。热键录制需显示正在录制、冲突及取消状态。左栏真实组合键徽标按内容测量，未设置等状态只用中文说明；录制卡片按键分别成帽，中文录制提示使用界面字体。

### Capture Toolbar

绘制工具组左键使用上次工具、右键打开组菜单，不显示小三角。额外工具留在“更多”，不能减少功能。粗细预设与（1–32）连续滑条、颜色与粗细记忆继续保留；数值依工具显示实际线宽、文字大小或笔触范围。选择与取色模式不显示无关属性。

截图及长截图完成后复制并关闭；贴图编辑完成收起工具栏并保留贴图。关闭贴图不删历史，原有七天保留规则和用户已有配置不变。不实现鼠标穿透。

### History Preview and Menus

历史窗口提供缩略图、原图预览、OCR 文本与独立图片操作；贴到桌面为主动作，复制和另存为为次动作，清空与删除具有危险语义。“删除选中”位于左栏上方“清空历史”的左侧。Ctrl 支持不相邻多选，筛选刷新保留仍可见的选择；删除数量可见，确认后只删除所选 ID 的历史及图片，取消不改动文件。识别中、无文字、失败及可重试状态须区分。托盘和贴图右键菜单保持轻量圆角、图标、分组与危险操作区分，所有保留功能可达。

## Do's and Don'ts

### Do:

- **Do** 以十屏原始设计为视觉基准，逐屏展示最终构建的真实截图和适配差异。
- **Do** 用共享主题保持跨窗口一致，并按实际 DPI 检查文字、间距和点击区域。
- **Do** 保留全部已确认功能、原生文字编辑、历史与配置。
- **Do** 先取得用户视觉确认，再按 AGENTS.md 发布、通过更新器更新 run 并实测验收。

### Don't:

- **Don't** 把当前实现或自动生成文档当成替代十屏原稿的新视觉标准。
- **Don't** 将修复前截图、自动化测试或构建成功当成最终视觉审核通过。
- **Don't** 把设计示例数据、未验证的系统材质能力或性能描述写成已实现事实。
- **Don't** 为精简画面删除工具、改动完成关闭语义，或改变七天历史保留规则。
- **Don't** 用虚构 HTML/CSS 组件预览冒充原生 GDI 控件的实际外观。

贴图编辑中 Enter 与鼠标“完成”使用同一收起动作，主栏和选色/粗细副栏一同隐藏，贴图和历史保留；Ctrl+C 继续复制。原生文字输入、OCR 选中文字、折线提交的 Enter 上下文优先处理。“贴图编辑”对照页提供两种入口完成后的实际截图。


用户于 2026-10-29 确认本轮可读性优化的实际逐屏预览，授权按项目流程发布 0.2.3（截图插件 0.2.2）、通过更新器更新 run 并实测验收。发布与日常实例验收结果另行记录。
