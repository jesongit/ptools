---
name: ptools 浅色原生工具界面
description: 白色工作面、蓝色操作强调与原生桌面交互
colors:
  background: "#FFFFFF"
  surface: "#F5F5F7"
  raised: "#EBEDF1"
  border: "#E2E5EA"
  text: "#1D1D1F"
  muted: "#6E6E73"
  disabled: "#91949A"
  accent: "#0071E3"
  accent-hover: "#0077ED"
  selection: "#EBF4FF"
  success: "#208848"
  danger: "#D2302A"
typography:
  search:
    fontFamily: "Microsoft YaHei UI"
    fontSize: "21px"
    fontWeight: 400
  body:
    fontFamily: "Microsoft YaHei UI"
    fontSize: "15px"
    fontWeight: 400
  label:
    fontFamily: "Microsoft YaHei UI"
    fontSize: "11px"
    fontWeight: 400
  code:
    fontFamily: "Consolas"
    fontSize: "14px"
    fontWeight: 400
  tool-body:
    fontFamily: "Microsoft YaHei"
    fontSize: "16px"
    fontWeight: 400
rounded:
  list-row: "6px"
spacing:
  tool-padding: "6px"
  list-gutter: "12px"
  inset: "16px"
  pane-inset: "20px"
  content-inset: "24px"
components:
  button-action-primary:
    backgroundColor: "{colors.accent}"
    textColor: "{colors.background}"
    height: "35px"
  button-action-primary-hover:
    backgroundColor: "{colors.accent-hover}"
  button-action-secondary:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.text}"
    height: "35px"
  button-danger:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.danger}"
  input-search:
    backgroundColor: "{colors.background}"
    textColor: "{colors.text}"
    height: "34px"
  list-row-selected:
    backgroundColor: "{colors.selection}"
    textColor: "{colors.text}"
    rounded: "{rounded.list-row}"
    height: "58px"
  toolbar:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.text}"
    padding: "6px"
---

# Design System: ptools

## Overview

**Creative North Star: "浅色原生工具界面"**

延续用户选择的 Light Sequoia Acrylic / Clean Minimal 参考方向，以白色工作面、浅灰辅助区域和蓝色主操作建立清晰层次。参考稿用于确定视觉语言；Windows 原生能力、实际功能和用户已确认的操作规则决定最终组件行为。

当前实现是 Rust / Win32 的实底界面。没有网页运行时，也没有将参考稿的磨砂、动画或性能文案当成已实现能力。系统字体、真实应用图标和可选择的原生结果文本服务于快速启动、计算、命令及截图任务。

**Key Characteristics:**
- 白色主区与浅灰辅区，细分隔线建立结构。
- 蓝色指示主操作、选中与键盘焦点。
- 启动器双栏、截图工具就近浮动，保留实际任务能力。
- 原生输入法、文字选择与系统对话框保持平台行为。

## Colors

颜色的唯一实现来源是 `crates/ui/src/lib.rs`；前置令牌以 sRGB 表达，Win32 使用 `rgb` 转为 COLORREF，不直接复制 CSS 十六进制整数。

### Primary

- **操作蓝**（`accent`）：主按钮、选中条、当前工具与焦点。
- **悬停蓝**（`accent-hover`）：可用主按钮的鼠标悬停。
- **浅蓝选择面**（`selection`）：列表选中、激活工具与次按钮按下。

### Neutral

- **白色工作面**（`background`）：窗口主区；同时是蓝色主按钮上的文字。
- **浅灰辅助面**（`surface`）：右侧详情、工具栏、输入结果区域和次级按钮。
- **抬升灰**（`raised`）：可用次按钮与图标的悬停反馈。
- **轻分隔灰**（`border`）：区域边界、细分隔和普通按钮边线。
- **正文墨色**（`text`）：正文、标题和工具图标。
- **说明灰**（`muted`）：路径、状态、时间与辅助说明。
- **禁用灰**（`disabled`）：不可执行的文字与图标，配合真实禁用状态。

### Semantic Status

- **完成绿**（`success`）：成功状态。
- **警示红**（`danger`）：错误和明确的删除、清理操作。

**The 原始内容 Rule.** 图片像素、应用原图标、标注颜色与取色样本属于内容，不套用界面配色。

## Typography

启动器使用 Microsoft YaHei UI，命令输出使用 Consolas；截图工具原生字段使用 Microsoft YaHei。前置字号是当前 `CreateFontW` 的名义值，启动器会按 DPI 缩放，不另行规定浏览器行高或字距。

### Hierarchy

- **Search**：搜索输入与可复制计算值。
- **Body**：列表标题、面板标题和普通界面文字。
- **Label**：状态、路径、动作提示与右侧操作。
- **Code**：多行命令正文，保留原生滚动和选区。
- **Tool Body**：截图工具表单字段；画布提示另按窗口 DPI 校准。

**The 原生文字 Rule.** 文字输入、中文组词和选区复制依照原生控件处理；字号层次不改变文字的编辑语义。

## Layout

主窗口基准宽度为 760 个逻辑像素；左右分栏为 60% / 40%。顶部统一输入区，左侧显示结果或列表，右侧显示可用动作及详情，底部状态与通用导航说明独立。窗口在目标显示器可用区域居中，并受可用工作区限制；计算窗口基准最小高度 580，其他模式 520，均经 DPI 校准和屏幕空间约束。

列表行高为 58 个逻辑像素，侧边动作高 35、行步长 43。常用内缩沿用前置间距令牌，路径折行，命令结果可选择和滚动。小空间下保留列表滚动与实际动作，不能通过裁切状态或按钮维持固定构图。

历史窗口采用 42% / 58% 分栏：左侧缩略图，右侧大预览、OCR 正文和操作。底栏按 DPI 预留高度并垂直居中文字。截图工具以 32 逻辑像素单元和 6 像素内边距排列，最多 21 列，屏幕变窄时折行；属性仅在相应工具启用时出现。

## Elevation & Depth

层级主要依靠实底色面、细线和窗口位置。启动器启用 Windows 的窗口阴影类样式与平台圆角偏好；阴影外观由系统决定，没有可复用的 CSS 阴影值。浮动截图工具与内容保持近距离，并按可用区域避让；当前代码没有实现 Acrylic 模糊或统一动画时间曲线。

**The 事实状态 Rule.** 仅显示程序实际掌握的状态、配置与环境值；不将设计示例中的帧率、硬件加速、数据库或版本写成事实。

## Shapes

列表选中背景采用温和圆角，左侧蓝色细条提供明确定位。共享原生按钮的圆角由控件高度计算：GDI `RoundRect` 的椭圆直径为高度的一半，视觉角半径约为高度的四分之一；不把它误写成固定的全局 10px 半径。窗口圆角遵循 DWM，工具栏与结果区域保留轻量边界。

## Components

### Buttons

主按钮使用操作蓝与白字；次按钮使用浅灰面与正文色；危险按钮使用警示红文字。悬停、按下、禁用和焦点均有真实控件状态。按下时文字有轻微位移，焦点边界保持可辨认。共享按钮文字左右内缩为 10 个原生绘制像素，不将这个绘制值扩展为所有容器的间距规则。

### Inputs / Fields

统一输入位于启动器顶部，搜索、计算和命令切换左侧模式符号。结果继续使用只读多行 EDIT，命令输出滚动、原生文字选择与复制保留；错误和无输出状态明确呈现。系统文件选择器、消息确认和 UAC 继续使用 Windows 行为。

### Navigation and Result Lists

应用真实图标与名称优先；选中项使用浅蓝面和蓝色位置条。右侧只展示当前目标可用的操作，长路径折行。`Tab` 在各启动器模式统一打开菜单，返回时恢复原模式和输入；不新增焦点轮转功能。单击计算历史后恢复输入焦点，使既有快捷键继续生效。

### Capture Toolbar

绘制工具组左键使用上次选择，右键展开组内菜单；不显示小三角，也不减少工具。工具栏不常驻键帽，帮助可在悬停时显示。粗细预设与 1–32 连续滑条并存，属性依工具说明真实线宽、字号或笔触范围；标注色板与界面主题分离。

### History Preview

关闭按钮仅关闭窗口。预览、OCR 文本和图片动作独立；识别中、无文字和失败分别呈现。失败时提供重新打开重试的说明，保留图片操作。删除和清空使用明确名称及确认，不与关闭贴图共用语义。

## Do's and Don'ts

### Do:

- **Do** 用共享颜色令牌保持启动器、工具、历史和表单一致。
- **Do** 按实际 DPI 为文字、状态与操作保留可见空间。
- **Do** 保留真实应用图标、原始图片与原生文本编辑能力。
- **Do** 用明确文字和实际禁用状态表达不可用、错误及运行状态。

### Don't:

- **Don't** 把视觉参考中的示例数据、材质或性能描述写成已实现功能。
- **Don't** 为减少可见控件而删除原有工具或改变复制、完成、关闭的既有含义。
- **Don't** 用常驻键帽装饰截图工具栏，或通过主题覆盖原生输入法行为。
- **Don't** 将启动器模式符号或临时行徽记推广为新的图标系统。
