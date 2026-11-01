---
name: ptools 浅色原生工具界面
description: 以用户确认的 0.2.6 原生界面为基准，统一视觉令牌与组件规则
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

## Overview

当前界面基准是用户确认并已发布验收的 **ptools 0.2.6 / capture 0.2.5**，对应提交 `70e4b7084cd19e76ea6a125aa1c17133f5b8a767`。风格为浅色原生工具界面：白色工作面、浅灰辅助面、蓝色主操作、紧凑双栏与就近浮动工具。后续功能沿用此方向。

[PRODUCT.md](PRODUCT.md) 管行为，[本文](DESIGN.md) 管视觉令牌和组件，[界面开发与验收](docs/ui-style-guide.md) 管核对流程；开发约束见 [AGENTS.md](AGENTS.md)。[当前基准图与清单](design/baselines/v0.2.6/README.md) 是可随仓库保留的实际界面参考。原 [Stitch 十屏](design/stitch/README.md) 保留为设计来源，其示例布局、字体渲染或功能不能推翻已确认的实际界面与后续用户要求。

**基准规则：** 最新明确用户要求优先。已确认规则和基准约束实现；代码中的偶发偏差不自动成为规范。新增方案经用户确认后才更新基准，归档说明只供追溯。

## Colors

前置色值对应 `crates/ui/src/lib.rs` 的共享令牌，由 `rgb` 转换为 Win32 COLORREF。以白、浅灰建立层级，不为不同页面各造一套色板。

- `accent` / `accent-hover`：主动作、可用主按钮悬停、焦点与当前工具。
- `selection`：列表选中、当前工具与按下反馈。
- `background` / `surface` / `raised` / `border`：工作面、辅助面、悬停面、细边界。
- `text` / `muted` / `disabled`：正文、有效说明与路径、真正不可用状态。有效说明不能降为禁用色。
- `success` / `danger`：实际成功、错误或危险操作，不作装饰。

应用原图标、图片像素与标注色板保持原色。

## Typography

中文界面使用 Microsoft YaHei UI，大号计算结果使用 Plus Jakarta Sans，命令正文和实际组合键使用 JetBrains Mono。后两者嵌入程序、私有加载，不要求用户安装。共享字体与可读性下限位于 `crates/ui/src/fonts.rs`，许可随包提供。

前置字号为 96 DPI 下的逻辑像素高度，按 DPI 缩放，不是印刷点数。正文（14）、有效说明/路径/键帽（12）、动作/命令正文（13）、顶部输入（17）、有效计算结果（36）；错误结果使用较小字号，不能套用大号有效数值排版。录制卡片的实际按键逐键测量，中文“未绑定”“录制中”等状态使用界面字体。

透明材质使用灰度抗锯齿和字形覆盖率合成；实心按钮在实际底色上绘字。所有文字保留可读笔画和边缘，不以变细、变浅或缩小字体掩盖空间不足。原生输入、IME、文字选择与 Ctrl+C 语义保留。

## Layout

下表记录当前默认逻辑尺寸，实际窗口受工作区与 DPI 约束；不把截图的物理像素直接当成逻辑尺寸。

| 页面 | 默认尺寸 / 左栏 | 布局规则 |
| --- | --- | --- |
| 搜索、菜单、插件管理 | 760 × 454 / 52% | 顶部分隔 y=62，普通列表 y=94 起；软件名下显示路径，管理行按完整行居中 |
| 计算 | 760 × 454 / 58% | 结果 x=25、y=103，历史 y=224 起、行高 36 |
| 命令 | 760 × 594 / 63% | 原生输出区 x=25、y=112，支持选区及滚动 |
| 主程序/插件快捷键 | 700 × 474 / 44% | 列表 y=65 起、行高 38，紧凑绑定徽标及录制卡片 |
| 图片历史 | 890 × 580 / 45% | 缩略图 y=96 起、行高 86，右侧预览/OCR，底栏高 32 |

主窗底栏高（40）；右栏内缩（24），主按钮高（36）、普通动作高（30）。搜索、计算、命令及插件管理主操作从 y=86 开始；应用与插件管理复用“常用快捷操作”的位置与间距。插件的名称、版本、启用状态放在左侧，不在右栏重复标题占位。

顶部只保留模式入口、输入及菜单/关闭；不重复放“应用检索 / 实时计算”等标签。模式在左下角显示，不带 `ptools ·`。动作快捷键在相关操作旁说明，Ctrl+R 不固定出现在所有页面。

截图与贴图主工具栏始终单行，属性条按需独立显示。常规图标单元（32），主栏内缩横向（8）、纵向（6）；功能按场景和可用宽度计算，不规定过期的固定可见按钮数。空间足够时隐藏“更多”，溢出时显示；取消和完成保持直接可见，所有工具仍从当前场景菜单可达。

长截图保留五个竖排操作与独立缩略预览，按右外、左外、右内、左内适配。预览按实际长图比例显示，预览下方和组件间隙不扩大成白底；采集框坐标与尺寸保持不变。

录屏直接沿用截图冻结遮罩、选区、调整手柄和单行磨砂工具栏，省去精准尺寸。开始前三秒在选区中央显示蓝色数字与收拢圆环，圆盘只作短暂收拢，双缓冲绘制；倒计时结束立即消失。录制时使用横向紧凑工具栏，仅状态点、计时、暂停/继续、关闭，图标单元 32dp、外框 12dp 圆角，摆放沿用截图选区右下、上方及内部回退。编辑预览默认 860×590dp，画面及时间轴尺寸固定，画面内左侧放竖向图标栏，副栏紧贴其右侧且点击工具立即出现；切换控件的几何与显隐一次性提交，不复用旧位置图像，控件相互裁剪并按状态变化重绘；标记副栏为窄单列，整段按钮固定在所有标记副栏最上方，标注列表为可滚动副栏。内容不超过画面，主副竖栏溢出支持滚轮及拖动；标记副栏约 60dp 宽，32dp 控件以 4dp 以上间隔排布，整段固定顶部。删除“标注时段”说明行；底部左侧重录、尺寸和帧率选项常显，参数复用圆角按钮、向下箭头与共享菜单，避免经典系统下拉框边框；标题区不显示 GIF 无声提示，右侧 GIF/MP4 分组和复制/保存，GIF 默认且靠左；不设独立导出设置或范围模式按钮，复制按钮固定为“复制”，不挤动画面。时间轴当前蓝色圆点、进度填充与上方独立起止指针保持原语义。此为用户明确要求的修正，实际构建另行验收，不自动登记新确认基准。

## Elevation & Depth

主窗、设置、历史与浮动面板复用 `crates/ui/src/glass.rs`。系统具备所需能力时使用实时原生 Acrylic；不支持时保留实底回退。输入、列表和结果背景与同一材质连续，文字、图像和选择保持清晰。截图工具栏仅模糊冻结画面中其覆盖的局部背景，不改原图和导出像素。

白色磨砂底只覆盖长截图操作列；预览显示实际图像，其余区域透明。圆角和系统阴影随原生窗口合成，不照搬网页 CSS 阴影或虚构跨系统一致效果。

输入、移动选中项和采样时只同步实际变化的文字、字体、几何、显隐与材质；相同列表不重建。列表行缓冲提交，按钮文字更新不露出默认白底。长截图在捕获排除成功时保持控制窗可见；兼容回退见 `docs/native-tools.md`。这些是视觉稳定性约束。

## Shapes

窗口、浮层、属性条、选择行使用前置圆角令牌。共享普通按钮采用现有 GDI RoundRect 计算：椭圆直径为 `min(控件高度 × 5 / 9, 20 × DPI / 96)`，不能把所有按钮强改成相同固定半径。

截图和长截图复用图标单元（32）、按钮圆角（6）、工具列外框圆角（12）及外置蓝色选框线（2）。长截图锁定选区不显示可拖动手柄。菜单通过原生合成裁剪圆角和材质，避免圆角内容后露出方形磨砂底。

## Components

### 操作与图标

每个上下文的主操作用蓝底白字，常用操作为轻量动作行，卸载/删除用危险色。共享按钮角色见 `crates/ui/src/lib.rs`；历史的贴图、复制、另存为，插件的快捷键管理等复用对应语义图标。应用显示真实图标，功能菜单使用合适的共享线性图标，不用无关图标凑数。

单行项目的图标与文字按完整行垂直中线对齐；双行标题/路径作为整体居中。图文按钮按完整组合测量并居中，独立快捷键提示按操作布局对齐。不能用单行标题的局部矩形定位整行内容。

### 输入、列表与快捷键

保留原生只读/多行结果、文字选区、滚动与输入法。空结果、错误、运行中、未绑定、冲突与禁用状态需与实际可用操作一致。真实组合键按内容测量徽标，长按键名和中文提示均不裁切；录制界面分键呈现，不把截图鼠标工具栏变成键帽列表。

搜索/命令右栏保留主动作与后续操作，内容在左侧。每个插件独立管理动作快捷键，插件管理的启停和卸载位于右栏；精确键位及完成语义由 PRODUCT.md 约束。

### 截图、贴图、长截图、历史与菜单

截图与贴图分别构造场景工具和菜单，工具组右键展开，颜色/粗细副栏仅在相关工具激活时出现。长截图五个图标的尺寸、圆角、图形与普通截图一致，尺寸和状态用悬停提示，异常在操作列反馈。

历史保留缩略图、原图预览、OCR、独立图片动作与危险操作区；“删除选中”位于“清空历史”左侧。托盘、贴图及工具菜单保持图标、缩进、行中线、分组与危险语义一致。完整功能入口见 [原生工具说明](docs/native-tools.md)。

快捷键设置以当前组合键为可点击主信息，修改、清除和恢复默认保持独立位置；录入时显示取消及操作提示。图片历史的回溯与贴图并列，沿用共享次要按钮与历史图标，底部显示可用、保存中或失败状态。

## Do's and Don'ts

- **Do** 复用共享颜色、字体、图标、材质及按钮角色，以当前已确认的实际界面核对新增页面。
- **Do** 检查同一组件在其他界面的排版、长文本、DPI 和真实运行状态，按实际构建留存证据。
- **Do** 保留全部已有能力、用户数据和平台交互；基准变更连同规范和证据一起更新。
- **Don't** 用原始设计、历史文档、生成稿或代码中的临时偏差覆盖已确认基准。
- **Don't** 引入双行截图主栏、预览白底留白、重复模式标签、无关场景功能或固定显示的全局刷新提示。
- **Don't** 把构建通过、旧截图、空背景帧或 HTML 仿制图当作原生界面视觉通过。
