# 宿主接口

宿主是 blitz-dom (libacde 的 `vendor/blitz` 子模块, 仓库 `Akira-TL/blitz`) 和它上面的 libacde `src/render`. 这一篇定两边各管什么、宿主调 acss 的什么、
实现什么, 和 blitz 现在怎么接. 名字以代码为准: acss 这边是 `src/engine.rs` (`Engine`、`Shared`、`Host`)、`src/engine/` (元素表的改动、失效、层叠、重算、对账, 动画、规则路径的 CSSOM)
和 `src/cssom.rs` (不用 `Engine` 的自由函数); blitz 那边接 acss 的代码在 blitz-dom 的 `acss_sync.rs` 和 `acss_sync/`、`sheets.rs`、`cssom.rs`、
`resolved_style.rs`.

## 分工

| | 宿主 | acss |
| --- | --- | --- |
| DOM | 存节点、属性值、文字; 是事实的来源 | 存一份样式要用的: 元素表 |
| 改动 | 每次改动报一次 | 按改了的键标出要重算的元素 (失效) |
| 样式表 | 取文件 (`<link>`、`@import`、字体、图片), 把文字交过来 | 解析、索引、CSSOM 的读写 |
| 样式 | 读计算值, 自己转成 taffy / parley / 绘制要的 | 算计算值, 给改动清单 |
| 排版 | 全部 | 只在 `@container` 上问容器的尺寸 |
| 动画 | 给时钟, 取事件发给 JS | 状态、采样、事件 |

## 元素表

acss 给每个元素存一条记录: 父、首子、末子、前后兄弟的编号, 命名空间和标签, id, class 列表, 属性名列表 (不存值), 状态位, 非空文字子节点的个数
(`:empty` 用), 匹配时写下的标记, 重算提示, 样式数据 (计算值、伪元素的计算值、命中列表的编号、内联样式和呈现提示的声明块、动画). 只有元素,
没有文字节点.

为什么自己存而不是让宿主实现读的 trait: 见 [architecture.md](architecture.md)「和 stylo 的对应」第一行. 代价是多一份内存 (每个元素几十字节加
class 列表) 和两边要保持一致, 所以有「对账和重建」.

**编号.** `NodeId` 是宿主给的 `u64` (`NodeId::from_u64`): 低 32 位是槽位下标 (密, 会复用), 高 32 位是代数. blitz-dom 的 `NodeId` 就是这个布局
(slotmap 的键). acss 的表按下标取, 记录里存着整个编号; 编号对不上的调用返回 `Error::UnknownNode`, 槽位还被占着时 `create` 返回 `Error::SlotTaken`, 都不动表.

**生命周期.** 元素有四个状态, 宿主各报一次:

| 宿主的事 | 调用 | acss 做什么 |
| --- | --- | --- |
| 建元素 (还没进树) | `create(node, 命名空间, 标签)` | 建记录, 没有父 |
| 接到父下面 | `insert(node, parent, 后一个兄弟元素)` | 连链接; 子树若因此进了文档: 进倒排表, 标成要算; 按父上的标记给兄弟提示 |
| 从父上摘下 (JS 可能还拿着) | `remove(node)` | 断链接; 子树若因此出了文档: 出倒排表, 丢掉计算值, 当场结束动画和过渡并记 cancel 事件 (马上插回来也从头播, 同 Chrome); 按父上的标记给兄弟提示 |
| 换个地方, 状态留着 (`moveBefore`) | `lift(node)`, 紧接着 `insert` / `insert_shadow` | 断链接, 子树仍算在文档里: 计算值、动画、过渡都留着; 插入时提示整棵重算, 新位置让值变了的照常过渡. 插到文档外就跟 `remove` 一样. 两步之间不能重算 |
| 节点销毁 | `destroy(node)` | 删记录 |

**父和兄弟只算元素.** 元素的父是非元素 (文档节点、`DocumentFragment`、`<template>` 的内容) 时, 在 acss 里它没有父, 也没有兄弟链接; 宿主对它不调
`insert` / `remove`, 文档根元素经 `set_document_element` 报. 文字节点不进表, 只经 `set_text_children` 报个数. blitz-dom 排版时建的匿名块和伪元素节点
(`NodeData::AnonymousBlock`) 不是元素, 不报.

没进文档的子树也在表里 (有链接, 没有样式): `matches` / `closest` / `query_first` 在游离的元素上要能用. 「在不在文档里」由 acss 从「是不是
文档根的后代」得出, 宿主不用报.

**其余的改动通知** (都在 `Engine` 上; 对一个元素的调用返回 `Result<_, Error>`):

| 调用 | 说明 |
| --- | --- |
| `set_id(node, Option<&str>)`、`set_classes(node, Option<&str>)` | 文字进来, acss 分词、变成原子. 原子不出 acss |
| `attribute_changed(node, 命名空间, 名字, 旧值, 新值)` | 改之后调 (加、删、改值都调). acss 记属性名的增删, 按属性名失效: 用到这个属性名的选择器, 和计算时读过属性 (`attr()`) 的元素自己. 旧值不用 (blitz 给 `None`). `id`、`class` 另外经 `set_id` / `set_classes` 报 |
| `attribute_changed(node, CUSTOM_STATES, 状态名, None, 新值)` | 自定义元素的 `ElementInternals.states` 加了 (`Some("")`) 或删了 (`None`) 一个状态. `:state(x)` 按 `Host::attr(node, Some(CUSTOM_STATES), "x")` 有没有值来配, 名字区分大小写. 命名空间给 `None` (任意) 时 `attr` 不要返回状态, 否则 `[*\|x]` 会配到它. 宿主建元素时, `ElementFacts::attributes` 里也要列上已有的状态 |
| `set_state(node, 状态位, 开关)`、`replace_state(node, 全部状态位)` | 状态位 (`State`, `u64`) 的全集由 acss 定 (hover、active、focus、focus-visible、focus-within、checked、disabled、enabled、链接、target、modal、popover-open、open、placeholder-shown、required、valid、invalid、播放器的 playing / paused / seeking / buffering / muted…); 宿主管得了哪些就设哪些, 不设的从不匹配. `:stalled`、`:volume-locked`、`:picture-in-picture`、`:window-inactive` 只认写法 (`CSS.supports` 说有), 没有状态位, 从不匹配. blitz 每次用 `replace_state` 给全部 (它的 `ElementState` 换过来, 加上 `<details open>` / `<dialog open>` 的 `:open`) |
| `set_text_children(node, 个数)` | 非空文字子节点的个数变了 |
| `set_inline_style(node, Option<&str>)` | 整个 `style` 属性, 每次调都重新解析. 文字没变就不调是宿主的事 (blitz 记着交过的文字) |
| `set_inline_property(node, 名字, 值, 优先级)`、`remove_inline_property(node, 名字)` | 只改一条声明, 不重新解析整个属性. 前者返回改没改 (值不合法是没改), 后者返回删之前的值. `inline_style(node)` 读回声明块. `el.style` 的写走这两个, 见下「`el.style` 也是 acss 的」 |
| `set_hints(node, Option<&str>)` | HTML 的呈现提示 (`width="…"`、`bgcolor`、`hidden`): 哪个属性映射成什么仍由宿主定 (blitz `hints.rs`), 结果按 CSS 声明的文字给, 在层叠里是单独的一层. 提示是宿主生成的, 按 UA 模式解析 (认 UA 专用关键字, 比如 blitz 给 `align=center` 生成的 `-moz-center`) |
| `set_presentation_attributes(node, &[(属性名, 属性值)])` | SVG 元素的呈现属性, 和 `set_hints` 占同一层 (一个元素只有其中一种). 哪个 SVG 属性在哪个元素上算呈现属性、`gradientTransform` / `patternTransform` 对应 `transform` 由宿主定 (SVG 2 的表, blitz `hints.rs`), 交的是 CSS 属性名和属性的原文; 值怎么解析 (不带单位的数、`d`、`transform` 的写法) 是 acss 的, 见 [data-model.md](data-model.md)「SVG 呈现属性」. 空列表等于没有 |
| `register_property(名字, 语法, 是否继承, Option<初始值>)` | JS 的 `CSS.registerProperty`. 不合法返回 `RegisterError::Syntax` (JS 抛 `SyntaxError`), 同名注册过返回 `AlreadyRegistered` (JS 抛 `InvalidModificationError`), 注册数到了上限 (`REGISTRATIONS`, [stability.md](stability.md)「上限」) 返回 `TooMany`; 盖过同名的 `@property` |
| `set_document_element(Option<node>)` | 文档的根元素 |
| `direction_changed(node)` | `dir=auto` 元素 (或没有合法 `dir` 的 `<bdi>`) 的 `Host::auto_direction` 可能变了 (它下面的文字改了). acss 当作这个元素的 `dir` 属性变了 (有 `:dir()` 规则时重算子树). 宿主自己找该报的元素: blitz 从改了的文字往上, 报一路上的 `dir=auto` / `<bdi>`, 碰到带 `dir` 的元素就停 |
| `default_language_changed()` | `Host::default_language` 的答案变了. acss 当作根元素的 `lang` 属性变了 (有 `:lang()` 规则时重算子树) |
| `attach_shadow(宿主)`、`insert_shadow(node, 宿主, 在谁之前)` | 元素有了影子根; 把元素插进影子根 (后者自己会 `attach_shadow`; 「在谁之前」要是这个影子根的孩子). 拿掉仍用 `remove` (见 [cascade.md](cascade.md)「Shadow DOM」) |
| `set_assigned(slot, Option<&[node]>)` | slot 收的元素, 按次序: `None` 没有分到节点, `Some` 分到了 (只分到文字时是空表). 和上次一样时什么都不做; 收的元素拿掉时自己从表里去掉 |
| `set_xml_document(node, 是否)` | 元素所在的文档是不是 XML 文档 (XHTML、`DOMParser` / `createDocument` 建的 XML 文档). 建元素时当 HTML 文档; XML 文档里标签名、属性名、属性值都区分大小写 ([data-model.md](data-model.md)「原子」). 在文档里的元素改了这一项整页重算 (只在收养时发生). blitz 在建元素时照节点的 `NodeFlags::IN_XML_DOCUMENT` 报, 节点被收养到另一种文档时 (`acss_xml_document_changed`) 再报 |

通知只改表和标记, 不算样式, 代价是 O(改动); 算在 `restyle` 里.

`create` 的名字是 `#document-fragment` (`DOCUMENT_FRAGMENT`) 的节点是文档片段, 不是元素: 哪个复合选择器都配不上它, 它的孩子之间照常算兄弟. 在片段里查询时 `:scope`
什么都配不上 (和浏览器一样).

## 宿主要实现的

一个 trait (`Host`), `restyle`、查询、对账时借给 acss 只读地用. blitz 的实现是 `acss_sync.rs` 里的 `Facts`.

| 方法 | 什么时候调 |
| --- | --- |
| `attr(node, 命名空间, 名字) -> Option<&str>` | 匹配属性选择器 (`[href^=…]`)、`:lang()`、`:dir()`、`:heading()`、`attr()`. 命名空间给 `None` 是「任意命名空间」(`[*\|title]`), acss 只拿它问有没有; 要比值时 (`[*\|title=x]`) acss 照元素表里这个名字的每个命名空间逐个问, 因为同名的属性可以有几个, 宿主只回一个 (WPT `css3-modsel-174a.xml` / `174b.xml`) |
| `font_metrics(&FontFace, 字号) -> Option<FontMetrics>` (默认 `None`) | 算 `ex`、`ch`、`cap`、`ic`、`r` 开头的那几个单位和 `line-height: normal` 时的 `lh` / `rlh` (根元素自己的 `font-size`、`line-height` 里用到时按初始字体). 第一次用到时问 (一次层叠里每种「自己的 / 父的 / 根的」字体最多问一次), 宿主自己缓存. `FontFace` 是算好的字体族列表、字重、斜体、宽度、可变轴, 和 `font-size-adjust` 要的比值 (`size_adjust`: 哪种度量、几倍字号; 有就按「字号 × 这个数 / 字体自己的比值」的字号量); `FontMetrics` 是这个字号下的像素值: `x_height`、`zero_advance` (「0」的前进宽度)、`cap_height`、`ic_width` (「水」的前进宽度)、`zero_height` / `ic_height` (这两个字在竖排里立着时占的行长; `text-orientation: upright` 的竖排里 `ch` 用前者, 不是 `sideways` 的竖排里 `ic` 用后者, 没给就用宽度, 都没有时立着的 `ch` 是 1em)、`script_scales` (公式的字体说的上下标比例, 见 [data-model.md](data-model.md) 的 MathML; `font-size: math` 且 `math-depth` 和父的不同时才问)、`line_spacing` (首选字体的上升 + 下降 + 行间距, 和排版用的 normal 行高一致). 能用的字体变了时宿主调 `Engine::font_metrics_changed()`. 哪项是 `None` 就用规范的退路: `ex` / `ch` 0.5em、`cap` 0.7em、`ic` 1em、行距是字号的 1.2 倍. 给量度要用到的 `font-style`、`font-weight`、`font-width`、`font-variation-settings` 因此和 `font-family`、`font-size` 一样先算 (属性表里 `early = true`); 字体属性里的 `em` 这类单位照 WPT (`using-font-relative-units-in-font-properties.html`) 按父元素的字号算. blitz 的实现在 `font_metrics.rs` (`acss_font_metrics`) |
| `scroll_state(node) -> ScrollState` (默认什么都不成立) | `@container scroll-state(…)` 求值: 这个元素往哪几边还能滚 (`scrollable`, 只算用户能滚的)、最近一次相对滚动往哪边 (`scrolled`)、`position: sticky` 贴在哪边 (`stuck`)、它的滚动容器在哪个轴上吸附着它 (`snapped`). 全是物理方向. 一次 `resolve` 里答案要稳定: 宿主排完版取一份, 下次取之前都答这一份 |
| `container_size(node) -> Option<(宽, 高)>` (默认 `None`) | `@container` 和容器单位 (`cqw`…) 求值: 这个元素上一次排版的内容框 (去掉滚动条, 没取整), 用排版的像素 (带着容器自己的 `zoom`, acss 除以容器的有效缩放). 还没排过是 `None` |
| `document_element()`、`elements()`、`element(node) -> Option<ElementFacts>`、`children(node)` | 只在对账和重建时调 (见「对账和重建」) |
| `in_xml_document(node) -> bool` (默认 `false`) | 同上, 只在对账和重建时调: 对账时和 `set_xml_document` 报的不一样算 `Name` 不一致, 重建时照它设 |
| `shadow_children(node) -> Option<Vec<node>>`、`assigned(slot) -> Option<Vec<node>>` (默认 `None`) | 同上: 影子根的元素孩子 (`None` 是没有影子根) 和 slot 收的元素, 对账时不一样算 `ShadowChild` / `Children` 不一致, 重建时照它设 |
| `scroll_geometry(滚动容器) -> Option<ScrollGeometry>` (默认 `None`) | 滚动和视图时间线采样 (下面「滚动和视图时间线」): `ScrollGeometry { offset, max, port }`, 各是 `[x, y]`, 排版的像素 (带着滚动容器自己的 `zoom`, acss 除以它的有效缩放). `offset` 是现在的滚动位置, 从可滚区域的左上角量起 (不是负数, 右到左的内容也一样); `max` 是最大的滚动位置; `port` 是滚动视口 (内边距框去掉滚动条). 对根元素答视口的滚动. 还没排过或不是滚动容器是 `None` |
| `box_in_scroller(主体, 滚动容器) -> Option<[x, y, 宽, 高]>` (默认 `None`) | 视图时间线采样: 主体的边框盒在滚动容器的可滚区域里的位置 (滚动位置是 0 时, 相对可滚区域左上角), 同样是排版的像素, 没取整. 在 `position: sticky` 的盒子里时是没贴住的位置. 还没排过是 `None` |
| `sticky_in_scroller(主体, 滚动容器, 竖向) -> Vec<StickyRoom>` (默认空) | 视图时间线采样: 主体和滚动容器之间每一层粘住的盒子在这个轴上能挪多少, 从外到里 ([incremental.md](incremental.md)「时间线」) |
| `default_language() -> Option<&str>` (默认 `None`) | 匹配 `:lang()` 时, 自己和祖先都没有 `lang` 的元素的语言: HTML 的 pragma-set default language (`<meta http-equiv=content-language>`, 没有时是响应的 `Content-Language`). 变了要宿主报 `default_language_changed` |
| `auto_direction(node) -> Option<Direction>` (默认 `None`) | 匹配 `:dir()` 时, 对 `dir=auto` 和没有合法 `dir` 的 `<bdi>` 问: HTML 的 auto directionality (文本里第一个强方向字符, 跳过带 `dir` 的、`<bdi>`、`<script>`、`<style>`、`<textarea>` 后代; 表单控件看它的值). 没有强方向字符是 `None` (acss 当 `ltr`). 文本变了要宿主报 `direction_changed` |

**设备.** 宿主用 `set_device(Device) -> bool` 给, 和上一次不一样时引擎丢掉依赖设备的结果 (媒体查询、视口单位、`light-dark()`、系统颜色) 重算 (只有视口大小变了时只重算翻转的媒体查询下的规则和用了视口单位的元素, 见 [incremental.md](incremental.md)「环境变了」); `device()` 读回. 返回值说生效的规则是不是可能变了: 视口以外的项变了或有媒体查询翻转时是 `true`, 宿主这时才重新读 `font_faces` 这类按规则来的东西.
`Device` (`src/values/mod.rs`) 的字段:

| 字段 | 默认 | 说明 |
| --- | --- | --- |
| `width`、`height` | 800、600 | 视口, CSS 像素 |
| `dppx` | 1 | 设备像素比 |
| `dark` | `false` | 用户偏好深色 (`prefers-color-scheme`); 元素用不用深色看它的 `color-scheme` 和下一行 |
| `page_color_schemes` | `PageColorSchemes::default()` (页面没说) | 页面支持的配色方案, 即 `<meta name=color-scheme>`: `color-scheme: normal` 的元素照它, 见「配色方案」 |
| `fonts` | `FontSettings { medium: 16, monospace_medium: 13, minimum_logical: 0 }` | 用户设置里的默认字号、等宽默认字号和最小字号, 见 [data-model.md](data-model.md)「用户的字号设置」. 不显示的文档 (Chrome 清理粘贴内容用的那种) 是 0、0、1, 每个关键字都是 1px |
| `reduced_motion`、`more_contrast`、`reduced_transparency` | `false` | `prefers-reduced-motion`、`prefers-contrast`、`prefers-reduced-transparency` 照它们成立 |
| `print` | `false` | 媒体类型 `print` |
| `hover`、`fine_pointer` | `true` | 指针能力 (`hover`、`pointer`) |
| `color_gamut` | `ColorGamut::Srgb` | 屏幕色域 (`Srgb` < `P3` < `Rec2020`). `(color-gamut: X)` 在屏幕色域不小于 X 时成立 (规范的「大致覆盖」), 所以 P3 屏上 `srgb` 和 `p3` 都成立 |
| `high_dynamic_range` | `false` | 屏幕能显示高动态范围: `(dynamic-range: high)`、`(video-dynamic-range: high)` 成立; `standard` 总是成立 |
| `accent` | `None` | 系统强调色 (sRGB 字节, 宿主从设置门户的 `accent-color` 换算): 设了时系统颜色 `AccentColor` 就是它, `AccentColorText` 按对比度取白或黑 (同 `contrast-color()`); 没设时两者取 `named::SYSTEM` 的默认值 |

blitz (`device.rs` 的 `acss_device`) 填 `width`、`height`、`dppx`、`dark`、`print`、`reduced_transparency`、`accent`, 别的留默认值; 视口、缩放、
配色、媒体类型、减少透明度、强调色变了时攒着, 下一次 `resolve` 开头 `set_device` 一次.

**配色方案.** `color-scheme` 的计算值保持原样 (`normal` 还是 `normal`), 用的是深色还是浅色按 css-color-adjust-1 定: 支持深色, 并且用户偏好深色或不支持浅色时是深色.
`normal` 支持的是页面支持的那些 (`Device::page_color_schemes`), 页面没说就是浅色.

- 宿主按树序找文档里 `name` 是 `color-scheme` (不分大小写) 且有 `content` 的 `<meta>`, 第一个 `PageColorSchemes::from_meta(content)` 是 `Some` 的就是它
  (HTML 规范的「page's supported color schemes」); 一个都没有时用默认值. `normal`、不认识的名字、全局关键字都是合法的值, 找到就停 (Chrome 159 同). `<meta>` 或它的
  `name` / `content` 变了就重找, 变了的话 `set_device`.
- 元素用的方案读 `ComputedStyle::uses_dark_scheme()`: 系统颜色、`light-dark()` 和 `color` 的初始值就是照它算的, 画控件和画布也读它. 别拿
  `color_scheme().is_dark(偏好)` 自己算, 那样不知道页面的 `<meta>`. 只有它变了的元素影响是「重画」.
- 手上没有元素样式时 (画布的底色而根元素没有样式) 问 `Device::is_dark(&ColorScheme::Normal)`.

**标准字体族.** `set_standard_family(Some(名字)) -> bool` 给 `font-family` 的初始值 (返回值说变没变, 变了整页重算). 默认 (`None`) 是 `serif`. `Some("")` 是「没有标准字体」:
计算值是空的字体族列表, 宿主拿它就能认出「谁也没写过字体族」, 和页面写的 `serif` 分开 (见 [data-model.md](data-model.md)「标准字体族」).

**怪异模式.** `set_quirks_mode(true) -> bool` 让文档按怪异模式解析和匹配; `quirks_mode()` 读回来. 要在建好引擎之后、第一个元素和第一张作者样式表之前调
(UA 样式表可以已经在, `Engine::with_shared` 的也行), 晚了不改、记一条警告、返回 `false`, 因为已经取了原子的 class 和解析过的规则都是照原来的模式. 默认是标准模式.
换了什么见 [cascade.md](cascade.md)「选择器」、[data-model.md](data-model.md)「怪异模式的值」和「用户的字号设置」. 不经引擎的函数 (`style_attr_*`、`css_supports_declaration` 这些) 不知道文档, 总照标准模式. 浏览器在怪异模式另加的 UA 规则
(`table` 不继承字体这些) 是样式表, 由宿主给.

**环境变量.** `env()` 的值先问宿主给的, 没给的再用内置表 (`substitute::env_value`: `safe-area-*`、`keyboard-inset-*` 都是 `0px`,
`preferred-text-scale` 是 `1`). `titlebar-area-*` 不在内置表里: 宿主没给或收回时 (窗口控件浮层不可见) 用页面写的后备值, 和浏览器一样. 宿主用 `set_environment(名字, Some(值))` 给、`set_environment(名字, None)` 收回 (表和检查在 `properties/substitute/environment.rs`), 返回值说表是不是变了.
名字是一个不带 `--` 的标识符; 值是一段不含替换函数 (`var()`、`env()`、`attr()` …) 和 `random()` 的记号 (如 `32px`), 不合的、超了上限
([stability.md](stability.md)「上限」) 的不收、返回 `false`. 表变了时用过 `env()` 的元素重算 (见 [incremental.md](incremental.md)「环境变了」).
blitz 照它透出 `BaseDocument::set_environment`, libacde 用它给窗口控件浮层的 `titlebar-area-*`.

**时钟.** `set_time(毫秒)` 给文档时间轴的现在, 宿主在 `restyle(&host)` 之前调 (blitz 每次 `resolve` 给 `now * 1000.0`). 见下「重算和读样式」.

**字体.** acss 没有「字体装好了」的调用. blitz 装上 `@font-face` 取来的字体后只让行内排版重来 (`invalidate_inline_contexts`), 不告诉 acss.

**随机数.** `random()` 的种子每个 `Engine` 建的时候自己取; 要可重现 (测试、截图对比、两个引擎对账) 时宿主用 `set_random_seed(种子)` 定下来, 换了种子全部重算.

**网络.** 要从网络取的东西 acss 不取, 列出来由宿主取: `pending_imports(表)` 给还没加载的 `@import` (路径和网址), 宿主取到后 `set_import_sheet(…)`
交回文字或失败, 见下「`@import`」; `font_faces(表)` 给 `@font-face` 的描述符和解析好的 `src`, 见下「`@font-face`」. 计算值里的 `url()` 图片宿主从计算值里读.

## 样式表和 CSSOM

| 调用 | 说明 |
| --- | --- |
| `Shared::new(&[UA 样式表的文字…]) -> Arc<Shared>`、`Engine::with_shared(&shared)`、`shared_sheets() -> &[Option<SheetId>]` | UA 样式表在建 `Shared` 时一次全给 (顺序就是层叠顺序), 进程里建一次, 每个文档用 `with_shared` 建引擎. `shared_sheets()` 按给的顺序是每张在这个文档里的 `SheetId` (超了表数或大小的上限是 `None`), 宿主拿它删表、读统计. 后来再用 `add_sheet(…, Origin::UserAgent, …)` 加的 UA 表照常生效, 只是这个文档的规则索引就不再用共享的那份 ([cascade.md](cascade.md)「UA 样式表」). 共享的表不能经 CSSOM 改 (改规则的调用返回 `NotFound`), 换文字 (`set_sheet_text`) 可以 |
| `add_sheet(文字, 来源, media, 插在哪张之前) -> Option<SheetId>`、`add_sheet_with(…, SheetSetup { base_url, scope_root, tree, disabled })` | 用户、作者的表, 和后加的 UA 表. 超了表数或总字节的上限是 `None`. 表一出生就知道自己的基地址、`@scope` 的根、所在的影子树和启停时用 `add_sheet_with`: 加表只对这张表能命中的元素失效, 追加在最后一张作者表后时规则索引也接着用; 加完再调下面的三个 setter 改成别的值时, 基地址和根是整页重算 (索引也重建), 启停是对这张表的目标失效 (索引重建). setter 给的值和现在的一样时什么都不做 |
| `set_base_url(Option<网址>)`、`set_sheet_base_url(表, Option<网址>)` | 解析 `url()` 用的基地址: 文档的 (内联样式、呈现提示和没给自己地址的表用它) 和每张表自己的 (`<link>` 取来的表是表的网址). 计算值里的相对网址照 WHATWG URL 规则拼成绝对的 (`url` crate, 和 blitz-dom 同一个), 只有片段的 (`url(#clip)`, 指向本文档里的元素) 照 css-values-4 保持原文 (先照 WHATWG URL 去掉首尾的空格和控制字符: `url(' #g ')` 是 `url("#g")`, SVG 的 linking.html「Processing URL references」也这样); 指定值 (CSSOM 读出来的) 保持原文. `@import` 和 `@font-face` 的网址也照它拼 |
| `move_sheet(表, 插在哪张之前)` | `<style>`、`<link>` 在文档里换了位置: 表还是那张 (编号、脚本改过的规则都在), 从新位置参加层叠. 已经在那里就什么也不做 |
| `remove_sheet`、`set_sheet_media`、`set_sheet_disabled`、`sheet_disabled` | `sheet_disabled` 读回 `CSSStyleSheet.disabled`; 没有这张表时是 `None` |
| `set_sheet_scope_root(表, Option<元素>)` | 没写起点的 `@scope` 的根: 宿主对 `<style>` 的表给它的父元素; 不给就是文档根 |
| `set_sheet_tree(表, Option<宿主>)`、`sheet_tree(表)` | 表在哪个宿主的影子树里 (`None` 是文档的): 只管那棵树和宿主 (见 [cascade.md](cascade.md)「Shadow DOM」). 换树重建索引, 重算新旧两个宿主的子树. blitz 给 `<style>` / `<link>` 所在的树, 节点进出影子根时改 |
| `set_sheet_text(表, 文字) -> bool` | 表的文字变了. 重新解析后按规则和旧的对比, 只对差量失效 (索引整个重建, [cascade.md](cascade.md)「整表换文字」) |
| `sheet_css_text(表) -> Option<String>` | 整张表 (含 CSSOM 改过的) 序列化回文字, 顶层规则之间一个换行 |
| `sheet_stats(表)`、`sheet_imports(表)` | 规则数、声明数这些统计 (blitz 记内存用); 表里 `@import` 的网址 |

**CSSOM** (做法见 [cascade.md](cascade.md)「CSSOM 和层叠用同一棵规则树」). 规则按**路径**找, 和 blitz `cssom.rs` 一样: `(SheetId, &[usize])`,
下标从表的顶层规则列表一层层往下数, 经过 `@media`、`@supports`、`@layer` 块、`@container`、`@scope`、`@starting-style`、样式规则 (它的嵌套规则, 含
`CSSNestedDeclarations`)、`@keyframes` (它的关键帧)、`@page` (它的边距规则) 的子列表; 空路径是表的顶层列表. 加载了的 `@import` 的子列表是导入的那张表的顶层规则
(`CSSImportRule.styleSheet` 就按这个读写, 路径穿过 `@import` 规则). 路径不对时读返回 `None`, 写返回 `CssomError::NotFound`.

blitz `cssom.rs` 里的 `stylesheet_*` 方法 (按 `<style>` / `<link>` 节点找到表) 转发到下面去掉前缀的同名调用 (`stylesheet_rules_readable` 转到
`rule_path_readable`; `rule_css_text` blitz 没用).

| 调用 (都在 `Engine` 上) | 说明 |
| --- | --- |
| `rule_count(表, 路径) -> Option<usize>` | 这个列表有几条 (`CSSRuleList.length`) |
| `rule_info(表, 路径) -> Option<CssRuleInfo>` | `CssRuleInfo { interface, rule_type, css_text, has_child_rules, has_style, has_style_sheet, attributes }`. `interface` 是 `"CSSStyleRule"` 这类接口名; `rule_type` 是 `CSSRule.type`, 照 WPT `cssom/CSSRule-type.html`: 有常量的 (样式 1、import 3、media 4、font-face 5、page 6、keyframes 7、keyframe 8、margin 9、namespace 10、counter-style 11、supports 12、font-feature-values 14) 给常量, 别的 (layer、container、scope、property、nested declarations…) 给 0. `has_child_rules` 是 `cssRules` 有没有 (样式规则一直有, 没有嵌套规则时是空列表); `has_style_sheet` 只有加载了的 `@import` 是真. `attributes` 是这个接口的字符串属性: `selectorText` (样式规则、`@page`)、`conditionText` (`@media` / `@supports` / `@container`; `@container` 只有一个条件时另有 `containerName`、`containerQuery`)、`name` (`@keyframes`、`@layer` 块、`@property`、`@counter-style`、`@position-try`、`@font-palette-values`、边距规则)、`keyText`、`nameList`、`href` / `media` / `layerName` / `supportsText` (`@import`)、`namespaceURI` / `prefix`、`syntax` / `inherits` / `initialValue`、`start` / `end` (`@scope`)、`fontFamily`、`@font-feature-values` 各块的定义 (`annotation`、`styleset`、`characterVariant`…, 一条定义一项 `数字…: 名字`, 名字去掉转义)、`basePalette` / `overrideColors`、`navigation` / `types`、`@counter-style` 的各描述符 (`system`、`symbols`、`additiveSymbols`、`speakAs`…). 值是 `null` 的属性 (`layerName`、`supportsText`、`initialValue`、`start`、`end`) 不给, 宿主当 `null`. `CssRuleInfo::attribute(名字)` 查一个 |
| `rule_summary(表, 路径) -> Option<CssRuleInfo>` | 同 `rule_info`, `css_text` 留空: 只要接口名或属性时不拼整条规则 (一大块 `@media` 的文字可能很长) |
| `rule_css_text(表, 路径) -> Option<String>` | 只要 `cssText` 时不用拼整个 `CssRuleInfo` |
| `insert_rule(表, 路径, 文字, 下标) -> Result<usize, CssomError>` | 路径是插进去的那个列表 (父). `CSSStyleSheet.insertRule`、`CSSGroupingRule.insertRule` (样式规则也是), 插进 `@keyframes` 是 `appendRule` (忽略下标, 加在最后, 返回新的下标). 错误照 CSSOM 的顺序: 下标大于条数 IndexSize, 解析不成 Syntax, 位置不对 HierarchyRequest, `@namespace` 和别的规则同表 InvalidState, 嵌套层数用完 (路径长加文字里的块嵌套超过 `PARSE_NESTING` 64, 见 [stability.md](stability.md)) 或表的总字节超了 `Limit`. 样式规则里给声明文字会插一条 `CSSNestedDeclarations`. 插了 `@import` 后宿主再问一次 `pending_imports` |
| `delete_rule(表, 路径, 下标) -> Result<(), CssomError>` | 同上; `CSSKeyframesRule.deleteRule(键)` 宿主先 `keyframes_find_rule` 找下标 |
| `rule_style_css_text(表, 路径) -> Option<String>` | 规则的 `style.cssText`. 有 `style` 的: 样式规则、`CSSNestedDeclarations`、`CSSFunctionDeclarations` (只有自定义属性和 `result`)、关键帧、`@position-try`、`@page`、边距规则、`@font-face` |
| `rule_style_property_names(表, 路径) -> Option<Vec<String>>` | `style.length` / `item()`: 简写展开成长写, 按声明的顺序 |
| `rule_style_get_property(表, 路径, 名字) -> Option<(String, bool)>` | `getPropertyValue` (简写由长写拼回, 拼不回是空串) 和 `getPropertyPriority` 是不是 `important`; 不认识的名字是 `("", false)` |
| `rule_style_set_property(表, 路径, 名字, 值, important) -> Result<(), CssomError>` | 不合法的值 / 名字不改、返回 `Ok` (CSSOM 不抛错); 空串等于删, 只有空白的值按值解析 (自定义属性存成空值, 别的不合法). 关键帧不收 `!important` 和不能动画的属性 (`animation-name`…), `animation-timing-function` / `animation-composition` 存成关键帧自己的缓动和合成; `@page` 只收页面描述符和 margin / padding / border / background / color; `@font-face` 照描述符的语法查 ([cascade.md](cascade.md)「`@font-face`」). 对没有 `style` 的规则返回 NotSupported |
| `rule_style_remove_property(表, 路径, 名字) -> Result<String, CssomError>` | 返回删之前的值 |
| `rule_style_set_css_text(表, 路径, 文字) -> Result<(), CssomError>` | 整个换; 文字里的嵌套规则不收 (WPT `css-nesting/cssom.html`). 文字原样给, `-webkit-line-clamp` 简写、`-webkit-box` 这些 acss 自己认 |
| `rule_set_selector_text(表, 路径, 文字) -> Result<(), CssomError>` | 按规则所在的上下文解析 (嵌套规则是相对选择器); 不合法不改、返回 `Ok`; `@page` 按页面选择器解析; 别的规则 (含 `CSSNestedDeclarations`) 返回 NotSupported. 嵌套规则跟着新的父选择器重建 |
| `rule_set_media_text(表, 路径, 文字) -> Result<(), CssomError>` | `@media` 和 `@import` 的 `media.mediaText` 的写: 解析不了的查询成 `not all`, 空的是空列表 (都成立); 别的规则返回 NotSupported |
| `acss::property_names() -> &'static [&'static str]` | 认得的属性名 (长写、简写和它们的别名), 按字典序; 宿主列举 `style` 的属性用 |
| `ComputedStyle::custom_names() -> Vec<String>` | 这份样式里有值的自定义属性 (含注册过、只有初始值的), 按字典序; `getComputedStyle` 的下标用 |
| `acss::media_queries(文字) -> Vec<String>` | 媒体列表的每条查询序列化后的文字, 宿主做 `MediaList` 用 |
| `keyframe_set_key_text(表, 路径, 文字) -> Result<(), CssomError>` | `CSSKeyframeRule.keyText` 的写; 不合法 Syntax (WPT `CSSKeyframeRule-keyText.html`) |
| `keyframes_set_name(表, 路径, 名字) -> Result<(), CssomError>` | `CSSKeyframesRule.name` 的写; 序列化时不是合法标识符的名字 (`none`、`initial`…) 写成字符串 |
| `keyframes_find_rule(表, 路径, 键) -> Option<usize>` | `findRule`: 键和关键帧的偏移列表完全一样的最后一个 |

`CssomError` 是 `NotFound`、`Syntax`、`IndexSize`、`HierarchyRequest`、`InvalidState`、`NotSupported`、`Limit`; `dom_exception_name()` 给 DOMException 的名字
(`Limit` 是 `QuotaExceededError`). 改动的失效和 `set_sheet_text` 的差量一样只对动到的那条规则做.

**`@import`.** acss 解析出 `@import` 的网址、`layer` / `layer(名字)`、`supports(…)` 和媒体列表, 不取文字:

| 调用 | 说明 |
| --- | --- |
| `pending_imports(表) -> Vec<ImportRequest>` | `ImportRequest { path, url }`: 还没加载 (也没失败) 的 `@import` 规则的路径, 和照表的基地址 (`set_sheet_base_url`, 没给就是文档的) 拼好的网址; 两个都没有时是原文. 已加载的表里的 `@import` 也列出, 路径穿过上一层 `@import`, 网址按上一层表的网址拼. `supports()` 不成立的不列 (里面的 `selector()` 照 `@supports` 求); 深度到 `IMPORT_DEPTH` (16) 的和成环的 (网址和这张表、链上任何一层一样) 不列. 宿主在 `add_sheet`、`set_sheet_text`、`insert_rule`、`set_import_sheet` 之后问 |
| `set_import_sheet(表, 路径, 网址, Some(文字) / None, 最终网址, 同源可读) -> bool` | 交回取到的文字, `None` 是取失败了 (不再列出). 路径和网址要和 `pending_imports` 给的一样、而且这条还在等, 否则返回 `false` 不动 (中间表被改过、规则挪了, 晚到的回应不会落到别的规则上). 最终网址是重定向之后的, 给 `None` 就用请求的网址; 导入的表里的相对网址按它拼. 文字算进表的总字节, 超了当失败. 「同源可读」是 cssom-1 的 origin-clean: 别的源上没做 CORS 检查取回的 (宿主的取回是 opaque 的) 给 `false`, 这张表照样参加层叠、它里面的 `@import` 照样列出, 但规则路径进不去 (`rule_count`、`rule_info` 给 `None`, 改动给 `NotFound`), `rule_info` 的 `has_style_sheet` 仍是真 |
| `rule_path_readable(表, 路径) -> bool` | 路径有没有穿过不同源可读的导入表; 宿主拿它抛 `SecurityError` (读 `CSSImportRule.styleSheet.cssRules` 时), 引擎这边本来就进不去 |

加载了的表在 `@import` 的位置层叠: 在它的媒体列表和 `supports()` 里 (`value_source` 报成外面的条件), 有 `layer` 的在那个 layer 里 (匿名 `layer` 是一个新的匿名层).
网络这部分在宿主: blitz `sheets.rs` 的 `request_imports` 照 `pending_imports` 去取 (每条只取一次), 取回的或失败的交 `set_import_sheet`; `<link>` 的 `load` 事件等它的
`@import` 都回来.

**`@font-face`.** `font_faces(表) -> Vec<FontFaceRule>` 给这张表现在生效的字体 (表停用着或它自己的媒体列表不成立时一个也没有): 顶层的、`@media` 成立的里面的、`@supports` 成立的里面的、
`@layer` 块里的, 和加载了的 `@import` (媒体、`supports()` 成立) 里的, 照文档顺序 (浏览器对条件块里的 `@font-face` 也这样用). 结果随设备变 (`@media`),
宿主在 `set_device` 返回 `true` 和表变了、停用、启用、换了媒体列表之后重新读 (acdom `web_fonts.rs`). `FontFaceRule` (`src/stylesheets/font_face.rs`):

| 字段 | 说明 |
| --- | --- |
| `path: Vec<usize>` | 规则的 CSSOM 路径 |
| `family: Option<String>` | `font-family`, 去掉引号 |
| `sources: Vec<FontFaceSource>` | `src` 里合法的项: `Url { url (按表或导入的表的网址拼成绝对的, 拼不了是原文), format (小写的关键字或字符串, 没写是 None), tech (小写) }` 或 `Local(名字)`. 选哪个格式、跳过不支持的, 由宿主定 (acdom `net.rs` 的 `FontFormat`) |
| `weight: Option<(f32, f32)>` | 范围, 单个值两头一样; `auto` 或没写是 `None`; `normal` 400、`bold` 700 |
| `style: Option<FontFaceStyle>` | `Normal` / `Italic` / `Oblique(起, 止)` (度, 没写角度是 14deg) |
| `stretch: Option<(f32, f32)>` | 百分比, 关键字换成百分比 |
| `unicode_range: Vec<(u32, u32)>`、`display: FontDisplay` | `FontDisplay` 默认 `Auto` |
| `ascent_override` / `descent_override` / `line_gap_override: Option<f32>`、`size_adjust: f32` | 比例 (90% 是 0.9), `normal` 是 `None`; `size_adjust` 默认 1 |
| `feature_settings: Vec<(String, i32)>`、`variation_settings: Vec<(String, f32)>` | 标签和值 |

**`el.style` 也是 acss 的.** 元素的内联样式是 acss 里的一个声明块 (`DeclarationBlock`), 按 CSSOM 的 `CSSStyleDeclaration` 给读写: `len()`、`item(下标)`、
`property_value(名字)` (规范化后的序列化, 简写由长写拼回)、`property_priority(名字)`、`css_text()`. libacde 的 JS 绑定这样接:

- **写** (`setProperty`、`removeProperty`、`cssText =`、`el.style.x = v`): blitz `BaseDocument::edit_inline_style(node, &[InlineEdit])` 按顺序对元素的
  声明块调 `set_inline_property` / `remove_inline_property` / `set_inline_style`, 返回序列化后的整块, 宿主把它写回 `style` 属性 (那份文字算交过了, 不再解析一遍).
  直接改声明块而不是改文字再解析, 是为了写回的序列化解析不回同一个值时 (相对颜色的 `hsl()` 写成旧式 `rgb()`) 留住设的那个.
- **读** (`getPropertyValue`、`length` / `item()`、`cssText`) 和不属于元素的声明块: 对 `style` 属性的文字用 `src/cssom.rs` 的自由函数, 解析和序列化都是 acss 自己的:

| 函数 | 说明 |
| --- | --- |
| `declaration_is_valid(名字, 值) -> bool` | 名字认得、值能解析 (不带 `!important`) |
| `style_attr_serialize(文字) -> String` | `cssText` 的读: 解析后规范地写回 |
| `style_attr_get_property(文字, 名字) -> String` | `getPropertyValue`, 简写由长写拼回 |
| `style_attr_property_names(文字) -> Vec<String>`、`style_attr_property_priority(文字, 名字) -> bool` | `length` / `item()`、`getPropertyPriority` |
| `style_attr_set_property(文字, 名字, 值, important) -> Option<String>` | 新的文字; 名字不认得或值不合法是 `None` (CSSOM 不改); 空串等于删, 只有空白的值按值解析 (自定义属性存成空值, 别的属性不合法); 没变也给 `Some` |
| `style_attr_remove_property(文字, 名字) -> Option<(String, String)>` | (新的文字, 删之前的值); 名字不认得是 `None` |
| `css_supports_declaration(名字, 值) -> bool` | `CSS.supports(名字, 值)`: 名字两头不能有空白, 值里不能有 `!` (优先级不是属性的值); `Engine::supports_declaration` 就是它 |

cssText 不把 `width` / `height` 合成 css-sizing-4 的 `size` 简写 (`min-size`、`max-size` 也不): 没有浏览器发了这三个, WPT
`css-nesting/nested-declarations-cssom.html` 要的是 `width: 100px; height: 200px;` (属性表里这三条写着 `folds = false`; `getPropertyValue("size")` 照样拼得出).
`getComputedStyle` 的对象列出的属性名是全部长写 (blitz `resolved_style_property_names()`, 从 `LonghandId::ALL` 来), 每个名字都有值.

宿主的 JS 绑定只做转发, 不解析 CSS、不存声明的文字. 理由是 2026-11-17 的基线: 同一个引擎 (stylo, servo 模式) 在 Servo 里过 73.4%, 在我们的运行时里
只过 29.3%, 差的几乎全在当时用 JS 写的这一层 ([verification.md](verification.md)「裁判」).

## 重算和读样式

`maintain(&host)` 只做家务 (表坏了就重建、原子表该清扫就清扫), 不算样式. `restyle(&host)` 先做同样的家务, 再做完
[architecture.md](architecture.md)「一次重算怎么走」的全部. blitz 每次 `resolve` 先 `maintain` (开 `ACSS_AUDIT` 时之前先对账, 见「对账和重建」),
再交呈现提示和内联样式、`set_time`、`restyle`.

改动清单攒在引擎里, 宿主重算后 `take_changes() -> (Vec<StyleChange>, bool)` 取走: 每个计算值变了的元素一项 `StyleChange { node, pseudo: None, impact }`,
它的 `::before` / `::after` 的样式变了 (有了、没了、值变了) 时各多一项 `pseudo: Some(…)`. 第二项是 `false` 时清单超了上限 ([stability.md](stability.md)), 宿主当整页都变了.
宿主按清单标排版和重画, 不用扫整棵树. 新旧样式不在清单里: 要比的宿主自己留着旧的 `Arc` (`style(node)` 就是现在的).

- **影响范围** (`impact: Affects`, [incremental.md](incremental.md)「影响范围」) 是 acss 按属性表给的通用的那部分 (`Rebuild` / `Layout` / `Overflow` /
  `Stacking` / `Repaint` / `Nothing`). 属性表之外另算的: 有效缩放变了 (祖先的 `zoom` 变了, 自己的值没变)、开始或不再给定位的后代当包含块
  (`establishes_fixed_containing_block` / `establishes_absolute_containing_block` 变了, 例如 `transform` 从 `none` 变成别的; `filter` 和 `backdrop-filter` 在根元素上不算) 至少是 `Layout`;
  块化之前的 `display` (`ComputedStyle::original_display`) 变了是 `Rebuild` (绝对定位的元素从 `inline` 变成 `block` 时计算值不变, 静态位置却要按块算);
  第一次有样式的元素是 `Rebuild`. 宿主自己的更细的判断在新旧 `ComputedStyle` 上自己算 (blitz 的 `layout/damage.rs`), 标记存在宿主的节点上, 不在 acss 里.
  宿主只关心画出来的东西时用 `same_with(&旧, &mut |_, _| true)` 比 (自定义属性表不比: 表只影响 `var()`, 用到它的值已经在别的字段里); 整份 `==` 在表的指针不同时要展开两条表链.
- **样式的身份**: 重算出的值和旧值相等时, 元素留着旧的那个 `Arc`. 所以 `Arc::ptr_eq` 为真一定没变, 绘制缓存可以拿它当键.
- 读: `style(node)`、`pseudo_style(node, 伪元素)` (只有预先算的: `::before` / `::after`, 页面有规则时还有列表项的 `::marker` 和块容器的 `::first-line`、`::first-letter`)、`pseudo_style_in(&host, node, 伪元素, 父样式)`、`style_in(&host, node, 父样式)`、`pseudo_style_of(&host, node, 伪元素)`
  (别的伪元素, 含 `::selection`、`::placeholder`, 要的时候算, 见 [cascade.md](cascade.md)「伪元素」). `display: none` 的子树不算也不存;
  `getComputedStyle` 要的时候 `style_of_undisplayed(&host, node)` 现算 (从最近的有样式的祖先往下), 不存.
- 列表的标记: 有规则选中 `::marker` 时, 列表项 (`Display::is_list_item`) 的 `pseudo_style(node, Pseudo::Marker)` 也存着, 变了照样进改动清单; 没有这种规则就没有,
  宿主用列表项自己的样式画.
- 计数器的文字: `counter_text(node, &ListStyleType, 值) -> CounterText { prefix, text, suffix }`, 按 `node` 所在的树找 `@counter-style`. 标记写三段, `counter()` 只写 `text`.
  `node` 是用这个样式的元素. `counter_styles_version()` 在哪条 `@counter-style` 变了时变, 宿主据此重写已经写好的.
- 字体的规则: `font_rules() -> Arc<FontRules>`, 规则没变时是同一个 `Arc`. `alternates(&FontVariantAlternates, 族名)` 是 `font-variant-alternates` 在这个族里要开的 OpenType 特性
  和值 (排在 `font-variant-*` 的里面, `font-feature-settings` 之前); `palette(&ComputedFontPalette, 族名, &[FontPaletteColors])` 是彩色字形要用的颜色, 宿主给出字体有的每个调色板
  (颜色, 标没标给亮的或暗的背景), 一个也没有时是 `None`.
- 包含: `ComputedStyle::containment() -> ContainFlags { layout, style, paint, size, inline_size }` 是 `contain` 加上 `content-visibility` 带来的 (`auto` 有 layout、style、paint,
  `hidden` 再加 size). `display` 说它没有的已经去掉: 表格里除了单元格和标题的部分、注音的部分只剩 style, `display: contents` 一样也没有. 行内盒也没有
  layout、paint 和 size, 但替换元素有, 所以由宿主定.
- 高亮的文字 (选中的, 和 `::highlight(名字)` 的): `highlight_style(&host, node, HighlightOf, 上面那份) -> Option<Highlight>`, `HighlightOf` 是 `Selection` 或
  `Custom(名字)`. 高亮伪元素沿扁平树继承 (css-pseudo-4): 没写的、写成 `inherit` / `unset` 的属性取父元素那份高亮的, 不管它平时继不继承; 最上面没有可继承的, 取初始值,
  `color` 则是 `currentcolor`. 字号、行高和自定义属性仍是元素自己的. 宿主从根往下一层层地问, 每次把父元素的结果当「上面那份」传进来; 这一层没有规则时返回的就是传进来的那份.
  `background` / `color` / `shadow` 说这几样有没有规则写过 (算上祖先的), 都没写过才用自己的默认高亮; `color_from_text` 说 `color` 是 `currentcolor`, 即它下面那层文字的颜色.
  `whole_highlight_style(&host, node, HighlightOf)` 自己走完这条路, 给 `getComputedStyle` 用. `has_rules_for(伪元素)` 先问有没有这种规则, 没有就不用逐个元素问.
  `Pseudo::highlight_name(文字)` 从 `"::highlight(foo)"` 读出名字.
- 没有盒子的伪元素: `style_of_ungenerated(&host, node, 伪元素)`: 存着的那个, 否则它要是生成了会有的样式 (没有规则也没有 `content` 也给, 元素 `display: none` 也给),
  连同脚本放在它上面的动画. 不存. `getComputedStyle(el, "::before")` 用它.
- 换个父亲: `style_under(&host, node, &父样式, top) -> Option<Arc<ComputedStyle>>` 给这个元素在一份副本里时的样式 (SVG `<use>` 引用的元素从 `<use>`
  继承). `top` 是副本的根 (`node` 自己或它的祖先): 选择器匹配时它没有父亲也没有兄弟, 也不是 `:root`, 所以 `.sprite path` 这样要看副本外面的规则不中
  (SVG 2 §5.6, 副本在影子树里); 继承的值取给的父样式. 中的规则和继承到的都和它自己的一样时就是存着的那个 `Arc`; 否则现算, 不存, 也没有它身上动画的值.
  影子树里的元素照它在文档里的位置匹配, 它的样式表只认得那棵影子树.
- 副本在另一份文档里 (`<use href="sprites.svg#x">`): 在元素自己的引擎上调 `style_elsewhere(&host, node, &父样式, top, Surroundings { root, device })`, 父样式是
  另一份文档的引擎算的, `ComputedStyle` 不带引擎自己的编号, 可以跨引擎继承. `rem` 照 `root` (那份文档的根元素的样式), 视口单位和深浅色照 `device`;
  哪些规则中, 包括 `@media`, 照元素自己的文档 (Chrome 159 同). 总是现算, 不存.
- 匿名盒: `anonymous_style(&父样式, display) -> Option<Arc<ComputedStyle>>` 给一个只继承的样式: 可继承的属性和自定义属性取父的, 其余是初始值,
  `display` 是给的那个 (宿主建盒时已经定了, 不再按父盒子块化或改成 `inline-block`). 不进缓存, 也不留在元素表里; `Arc` 的身份归宿主管 (父样式没变时宿主留着旧的).
- 不属于元素的样式: `detached_style(&Arc<DeclarationBlock>, Option<&父样式>, &metrics) -> Option<Arc<ComputedStyle>>` 把一组声明算成样式 (2D canvas 的 `font` 和颜色就是这样算的):
  没写的属性同匿名盒 (没有父样式时全是初始值), `em` / `currentcolor` / `bolder` 照父样式, `rem` 照根元素现在的样式, 视口单位照引擎的设备, `ex` / `ch` 用给的 `metrics` 量. 不进缓存.
- 动画: `set_time(毫秒)` 给文档时间轴的现在 (只往前走: 比现在早的、不是有限数的都不理, `time()` 还是原来的; 宿主的时钟要单调, 见
  [incremental.md](incremental.md)「跑着的 CSS 动画」), `time()` 读回; `needs_tick()` (有没有在跑的动画, 宿主据此出帧);
  `take_events() -> Vec<AnimationEvent>` (`AnimationEvent { node, pseudo, animation, kind, name, elapsed, at }`: animationstart / iteration / end / cancel,
  transitionrun / start / end / cancel; 名字或属性名、经过的秒数), 宿主每帧重算后取走, 发给 JS. `pseudo` 是 `::before` / `::after` 上的动画和过渡的
  `Some`, 元素自己的是 `None`; 宿主照样把事件发给元素, `event.pseudoElement` 填 `Pseudo::selector()` (`"::before"`), `None` 填空串. 这两个伪元素的
  动画值在 `pseudo_style` 里. blitz 在页面开始听 (libacde 的 `wantAnimationEvents`) 之前, 每次重算后把取到的事件丢掉.

### 脚本的动画

`element.animate()`、`getAnimations()` 和动画对象上的操作用这些 (怎么算见 [incremental.md](incremental.md)「脚本的动画」). 时间都是毫秒, 和 `set_time` 同一个时钟 (按滚动走的动画是百分比);
元素一律写成 (节点, `Option<伪元素>`). 改了的元素自己标上重算, 宿主照常 `restyle`.

| 调用 | 作用 |
| --- | --- |
| `create_animation() -> AnimationId` | 要一个 id. CSS 动画和过渡的 id 也从这里出, 大小就是先后 |
| `set_animation(id, 元素, (关键帧, 合成), &TimingChange, Playback, Option<&ScrollDrive>) -> bool` | 放上或整个换掉脚本的动画, 有 `ScrollDrive` 的按滚动走. 元素不在表里、时间不合法、时间线或范围写得不对或到了 `ANIMATIONS_PER_ELEMENT` 时是假 |
| `remove_animation(id, 元素) -> bool` | 拿掉脚本的动画 |
| `set_playback(id, 元素, Playback, own_play_state) -> bool` | 播放、暂停、跳转、改速度; 三种动画都行. CSS 动画给 idle 的是取消 (出 cancel 事件), 过渡给 idle 的删掉 |
| `align_playback(id, 元素, rate, own_play_state) -> bool` | 按滚动走的动画从范围的起点 (或终点) 开始, 以后跟着范围走 |
| `scroll_progress(&host, &ScrollTimeline, [起, 止], 目标) -> Option<ScrollProgress>` | 时间线现在的位置和两端 (像素)、动画那段的百分比、各个有名字的范围 (百分比, 顺序同 `RANGE_NAMES`; 滚动时间线的每个都是整段). 不活跃时是 `None` |
| `timeline_source(&ScrollTimeline) -> Option<节点>` | 视图时间线的滚动容器 |
| `change_range(id, 元素, [起, 止]) -> bool` | 改按滚动走的动画的范围, CSS 动画的从此盖住样式表里的; `None` 的那一头不动 |
| `change_timing` / `change_keyframes(id, 元素, …) -> bool` | 改 CSS 动画的时间 / 关键帧, 从此盖住样式表里的 |
| `release_transition(id, 元素) -> bool` | 过渡归了脚本 (改了效果或目标): 从元素上拿掉, 不出事件, 宿主自己接着放 |
| `animation(id, 元素)` / `animations(Option<节点>) -> AnimationInfo` | CSS 动画和过渡现在的样子; `generation` 是 `animation-name` 上一次变的那次重算, 排先后用; 按滚动走的带 `scroll`: 时间线是谁、按什么名字找的 (`TimelineName`: 不按名字、没人声明、找得到)、范围、是不是还跟着范围走、有没有位置 (`placed`) |
| `animation_keyframes(&host, id, 元素) -> Vec<KeyframeValues>` | CSS 动画或过渡的关键帧: 位置 (在有名字的范围里时带 `range`)、缓动、合成, 和声明在这个元素上的计算值 |
| `animated_properties` / `animated_values(…)` | 见 [incremental.md](incremental.md)「脚本的动画」; 伪元素上的值是 `None` |
| `parse_easing(文字) -> Option<String>`、`ease(文字, 进度, before) -> Option<f64>` | `acss::` 下的函数: `easing` 的规范写法 (不合法是 `None`), 和它在某个进度的值 |

### SVG 的动画

`<animate>`、`<set>` 动一个 CSS 属性时 (SMIL), 什么时候开始、到哪一段由宿主算, 值由引擎算: `set_svg_effects(节点, Vec<SvgEffect>) -> bool` 换掉这个元素上的全部效果
(下层在前), 和上次一样时什么也不做、返回假. `SvgEffect { property, from, to, progress, additive, repeats }`:

- `from` 到 `to` 之间按 `progress` 插值 (插不了就翻转); 值是文字, 照 SVG 的表现属性解析 (长度可以不带单位), `inherit` 这样的 CSS 通用关键字照声明解析. `Keyframe::Neutral` 是下层的值.
  两个颜色的分量不先乘上透明度再插值 (Chrome 159; CSS 动画是乘的).
- `additive`: 值加在下层的值上. `repeats: Some((最后一个值, n))`: 再加上 n 份最后一个值 (`accumulate="sum"` 的第 n 次重复).
- 它们盖住作者样式和内联样式, 在 CSS 动画、脚本的动画和 `!important` 之下, 照常继承. 不开始过渡, 不出事件, 也不让 `needs_tick` 成立.
  没有显示的元素 (`style_of_undisplayed`) 和 `<use>` 里的副本 (`style_under`、`style_elsewhere`) 上也有.
- 解析不了的值, 这一项就不起作用. 每个元素最多 `ANIMATIONS_PER_ELEMENT` 项.

### `@container`

样式要排版的结果, 排版要样式, 所以分轮:

1. `restyle` 里规则的选择器匹配之后求它的 `@container` 条件 (嵌套的每一层都要成立; 一层里逗号分开的几个条件有一个成立就行).
   一个条件的查询容器: 从元素的父往上 (伪元素从它的元素自己开始) 第一个名字对得上、`container-type` 支持条件里用到的尺寸特性的祖先
   (`inline-size` 容器只答行内方向: `inline-size`, 横排的 `width`, 竖排的 `height`; 没有查询只有名字的条件只要找到就成立). 每个元素都是样式容器, 条件里没有尺寸特性时
   只看名字, 也不问尺寸 (不进第 3 步的表). 有尺寸特性时问 `Host::container_size`,
   按 css-conditional-5 的三值逻辑求 (`not`、`and`、`or` 照「不知道」走). 下面这些时候尺寸特性是「不知道」: 尺寸是 `None` (还没排过);
   容器没有盒子或尺寸包含对它不起作用 (`display: none` / `contents`、非原子的行内盒、`display: table` / `inline-table`、ruby、表格的内部盒, 表格标题除外).
   样式查询见下「样式查询」, 一个条件里可以和尺寸混着写, 尺寸「不知道」不妨碍样式那一半.
   长度按容器的字号和行高换算 (`em`、`lh`), 尺寸里可以写 `var()`、`env()`、`attr()`, 按容器的值换掉再解析, 换不成长度的是「不知道」; `sibling-index()` / `sibling-count()` 按容器元素数 (WPT `sibling-function-container-query-invalidation.html`).
   找不到容器也是「不知道」. 查询里有认不出的部分 (`<general-enclosed>`) 时整个查询是「不知道」, 不按三值逻辑往上算
   (WPT `query-evaluation.html`: `((width) or (unknown))` 不成立). 匹配的预算见 [stability.md](stability.md)「匹配的步数怎么数」.
2. 容器单位 (`cqw`、`cqh`、`cqi`、`cqb`、`cqmin`、`cqmax`) 照同一个规则按轴找最近的尺寸容器 (不看名字; 尺寸包含对它不起作用的跳过), 找不到或尺寸是「不知道」时用小视口 (就是视口) 的那一边.
   一个元素一次层叠里每个轴只找一次.
3. 上面问过尺寸或滚动状态的每个容器记下问到的 (每个元素按容器去重; 总数上限 `WATCHED_CONTAINERS`).
4. 宿主排版.
5. 宿主调 `containers_changed(&host) -> bool`: acss 对每个记下的容器重新问当时问过的 (尺寸、滚动状态), 变了的把它的子树标成重新匹配 (条件翻没翻都标, 简单、保守), 离开文档的删掉. 返回有没有东西要重算.
6. 返回真就再 `restyle`、再排版, 最多 `Engine::CONTAINER_ROUNDS` (8) 轮. 容器自己的 `container-type`、`container-name`、书写方向、字号、行高、`display` 或有效缩放变了时,
   它的孩子在同一次重算里重新匹配, 不用等宿主.

**样式查询** (`style(…)`, 解析在 `stylesheets/style_query.rs`, 求值在 `container/style.rs`) 问的是查询容器自己的自定义属性, 都在 acss 里, 不用宿主:

- `style(--a: 值)`: 值按容器自己声明这条属性那样算 (换 `var()`、`attr()`、`env()`; 注册过的按语法算出计算值, `em` 用容器的字号), 和容器的计算值比. 没注册的比的是文字,
  空白和大小写都算; 注册成单个 `<color>` 的按 css-color「颜色相等」比. `initial`、`inherit`、`unset` 是那条属性对容器而言的初始值、父的值; `revert` 一类不成立. 值里
  换出无效的引用时就是初始值.
- `style(--a)`: 有值而且不是初始值.
- `style(--a > 10px)` 这类范围: 两头各是自定义属性名或值, 读成一个数和它的类型 (数、百分比、长度、角度、时间、频率、分辨率), 类型一样才能比 (数字 0 和长度可以).
- 标准属性 (`style(color: red)`)、认不出的写法是「不知道」. 里面的 `not`、`and`、`or` 和外面一样是三值逻辑.

**滚动状态查询** (`scroll-state(…)`, 求值在 `scroll_state.rs`) 只有 `container-type` 里有 `scroll-state` 的祖先能答, 问 `Host::scroll_state`. 特性是 `scrollable`、`scrolled`、`stuck`、`snapped`,
值是 `none`、某一边、某个轴 (`snapped` 还有 `both`), 流相对的边和轴按容器自己的书写方向换算; 不带值问的是「有没有」. 值里可以写 `var()`, 换出认不出的词是「不知道」.
只有写在 `scroll-state()` 里才算, `(stuck: top)` 单写是认不出的部分, 和 Chrome 一样. 宿主的取法见 acdom 的 `scrolling/state.rs`: 每次 `resolve` 开头取一份, 第一轮排完版变了就再算一轮样式和排版,
还有变的留给下一帧, 不连着两帧追 (样式可能把自己问的状态改掉).

`acss::container_conditions(条件文字)` 把 `@container` 后面的文字拆成 `(名字, 查询)` 的规范写法, 宿主的 `CSSContainerRule` 用; 不合法是 `None`.

收敛靠尺寸容器的包含 (`container-type` 不是 `normal` 的元素, 它的尺寸不取决于后代): 宿主的排版要守这一条. 守不住时 (taffy 没有尺寸包含) 宿主要自己防回环.
blitz 的做法 (`acss_sync/relayout.rs` 的 `acss_settle_containers`, 规则见 [stability.md](stability.md)「`@container` 的轮」): `Facts::container_size` 给 taffy 上一次排版的
内容框; 排完版调 `containers_changed`, 返回真就 `restyle`、按改动清单标排版、再排一次; 尺寸回到这次 `resolve` 里排过的某一组就停 (回环), 到了轮数还在变就留给下一次重算.
文档关掉时记一行 `acss container totals` (轮数、回环、没收敛、清单不完整的次数).

### 滚动和视图时间线

`animation-timeline` 不是 `auto` 的动画按滚动进度跑, 进度从宿主的滚动位置和排版来, 层叠时不问宿主:

1. 宿主调 `timelines_changed(&host) -> bool`: acss 对每个按滚动跑的动画找时间线的来源, 问 `Host::scroll_geometry` (和视图时间线的
   `Host::box_in_scroller`、`Host::sticky_in_scroller`), 算出这一帧的进度存在动画上; 进度变了的元素标成重跑动画, 返回有没有要重算的. 来源怎么找、进度怎么算见
   [incremental.md](incremental.md)「时间线」.
2. 之后的 `restyle` 用存下的进度采样. 新出现的动画还没有进度, 这次重算不出值, 等下一次 `timelines_changed`.

时机照 scroll-animations-1 的「帧里的顺序」: 进度取帧开头的滚动位置和上一次排版. blitz (acdom 的 `resolve`) 每帧重算前调一次 `placed_timelines_changed` (这一帧之前的滚动生效; 只管已经有位置的动画);
排完版再调 `timelines_changed`, 返回真就当场再重算、再排一次版 (只多一轮), 免得新动画或刚变了的几何差一帧. 滚动本身已经让宿主出帧 (`write_scroll_offset` 要重画),
所以按滚动跑的动画不要 `needs_tick`, `set_time` 也不标它们.

### 锚点定位

绝对定位的盒子用了锚点函数、`position-area`、`anchor-center`、`position-try-fallbacks`、`position-visibility: no-overflow` 或写了 `position-anchor` 时 `ComputedStyle::is_anchored()` 为真. 宿主排到它时:

1. 对每个要试的位置 (先是样式本身, 再是 `position-try-fallbacks` 里的每一项, 顺序照 `position-try-order`) 调
   `anchored_style(&host, (元素, 伪元素), &AnchoredBox { container, fallback, source })`. `container` 是包含块的书写模式, `fallback` 是正在试的那一项 (`None` 是样式本身).
   返回 `None` 是没有这个名字的 `@position-try` 规则, 跳过这一项.
2. 引擎在里面先调 `source.settle(position-anchor, position-area 占的那块)`, 再按需调 `side(名字, 内缩, 从, 百分比)` 和 `size(名字, 是不是宽)`.
   名字是 `None` 时问的是默认锚点. `side` 的两条边都已经是物理的、翻过的: 答从包含块的 `内缩` 那条边量到锚点上那个位置的距离 (CSS 像素), 那个位置从锚点的 `从` 那条边起占百分比 (0 到 100).
   没有合格的锚点就返回 `None`, 引擎用后备值. 这些调用里不能再调引擎.

锚点函数的结果不在元素存的样式里, 所以换一个锚点、换一条带锚点函数的规则, 存的样式可能一个值都不变. 用了锚点函数的元素 (改之前或之后) 只要重算过,
`StyleChange::impact` 至少是 `Layout`, 宿主照常重排就会重新来问.
3. 用返回的样式排这个盒子, 放得下就停. 样式里的内缩已经是长度; 没有写的内缩留着 `auto`, 有 `position-area` 时由宿主当 0.

`@position-try` 规则变了元素的样式不变, 宿主比 `position_tries_version()` 决定要不要重排.

## 查询

| 调用 | 用在 |
| --- | --- |
| `computed_value(&host, node, 属性名) -> Option<String>`、`pseudo_computed_value(&host, node, 伪元素, 属性名)` | 计算值的序列化 (`ComputedStyle::value`: 长写、简写、自定义属性 `--x` 都行). 元素在 `display: none` 的子树里时现算. blitz 的 `getComputedStyle` 不走这两个, 直接读 `ComputedStyle` (见「阶段 6」的 C) |
| `ComputedStyle::computed_text(属性名) -> Option<String>` | 计算值本身, 不像 `value` 那样照 `getComputedStyle` 改写: 没有线型的边框也给它的宽度, `line-height` 的数字还是数字, `animation-duration: auto` 还是 `auto`. Typed OM 的 `computedStyleMap()` 用它 |
| `registered_syntax(名字) -> Option<Arc<str>>` | 自定义属性注册的语法 (`@property` 或 `register_property`), 照写的原文; 没注册是 `None` |
| `value_source(&host, node, Option<伪元素>, 长写名) -> Option<ValueSource>` | 给 DevTools 的规则视图和测试里的差异分类 (blitz 现在不调): 这个长写的值是谁给的. `ValueSource::Rule(RuleSource { sheet, origin, important, selector, value, conditions })`: 表的 id、来源 (UA / 用户 / 作者)、是不是 `!important`、选择器文字 (单个复合选择器, 嵌套规则里是带 `&` 的原文)、声明的值 (指定值的序列化, 带 `var()` 的就是 `var(…)` 原文) 和外面套着的条件 (由外到内: `Media(查询文字)`、`Supports(条件原文)`、`Layer(名字, 匿名层是 None)`、`Scope`、`Container(条件)`); 别的是 `Inline { important }`、`Hints`、`Animation` (动画层)、`Inherited` (没有声明, 属性可继承, 有父元素)、`Initial`. 逻辑属性按元素的书写方向换成物理属性再查; 简写、自定义属性和不认识的名字给 `None`. 是在真正的层叠里记下最后胜出的那条 (经过 `revert` / `revert-layer` / `revert-rule` 往下找之后的那条), 不是另算一遍; 要的时候对这一个元素重新层叠一次, 平时的重算不记, 也不变慢 (Mac release, 3754 个元素的页整页重算 40 次取最小: 加之前 20.8 ms 左右, 加之后 20.5 ms 左右, 在噪声里). 不管的: 层叠之后的修正 (`display` 的块化、`overflow` 的配对、`text-align: match-parent` 等) 改了值时仍报原来那条声明; 值经 `var()` 来时只报用 `var()` 的那条, 不追自定义属性是谁给的 |
| `sample_animation(&host, node, &Sample, 读哪个属性) -> Option<String>`、`sample_animation_style(&host, node, &Sample)` | 插值的裁判 (`tests/wpt_interpolation.rs`) 用它, 跑着的动画走同一套插值: 在元素现在的样式上采样一个效果 (`Sample`: 属性 (长写、简写或自定义属性)、起止关键帧 `Keyframe::Value(文字)` / `Neutral`、各自的 `Composite`、`Driver` 是 CSS 动画 / Web Animations / CSS 过渡 (带 `all`、`allow_discrete`)、进度) 在进度处的值, 返回 `读哪个属性` 的计算值 (或整个样式), 不留状态. 做法见 [incremental.md](incremental.md)「动画和过渡」 |
| `supports(条件)`、`supports_declaration(名字, 值)` | `CSS.supports`、`@supports`. 两个参数的那种照 `css_supports_declaration` (见上「`el.style` 也是 acss 的」) |
| `media_matches(文字)`、`media_text(文字)` | `matchMedia`; 媒体查询列表的规范化写法 |
| `source_size(sizes 属性的文字, auto) -> f32` | 响应式图片: HTML 的 parse a sizes attribute, 回第一个条件成立的来源尺寸 (CSS px), 都不成立是视口宽. 媒体条件同媒体查询 (认不得的当不成立), 长度里的 `em` / `rem` 按初始字号, 百分比不收, `calc()` 的负数当 0. `auto` 是 `sizes=auto` 时图片自己排版出来的宽, 给 `None` 时 `auto` 那一项跳过 |
| `parse_color(文字) -> Option<[f64; 4]>` (自由函数) | canvas 的 `fillStyle` / `strokeStyle`. 颜色是 sRGB 的 r、g、b、a, 各夹到 0 到 1. `currentcolor` 当不透明的黑; 系统颜色和 `light-dark()` 取浅色那一支, 等于页面没说配色方案时 `color-scheme: normal` 的元素 |
| `matches(&host, node, 选择器)`、`closest`、`query_first(&host, 根们, scope, 选择器)`、`query_all` | 选择器 API. 解析结果按文字缓存 (有界, `SELECTOR_CACHE` 条); 选择器不合法返回 `InvalidSelector`. blitz 的 `querySelector[All]` 给的根是 `scope` 的元素孩子, `:scope` 是 `scope` 本身 (在文档上调时没有) |

没有的: 一次读出全部计算值、DevTools 的 `getMatchedStylesForNode` 要的命中规则列表 (命中列表里本来就有, 没开接口)、DOMMatrix 要的变换解析.

## 计算值的类型归谁

归 acss (`acss::ComputedStyle` 和 `acss::values` 下各模块的计算值类型: `calc`、`length`、`display`、`color`…). 是普通的数据类型, 照使用方的用法设计:

- 长度是 `f32` 的 CSS 像素. 「长度或百分比」(`ComputedLp`) 只有一种用法: `resolve(基准)`; 绝大多数 `calc()` 化简成「像素 + 百分比」两个数, 化不掉的
  (`min()` / `max()` / `clamp()` 里混着百分比) 才留一棵树.
- 化不掉的 (`ComputedLp::Mixed`、`ComputedLp::Tree`) 带着算它的属性的范围 (`Range::All` / `NonNegative`, 经 `ComputedLp::within` 填): 不收负值的属性
  `resolve` 夹到 0 (css-values-4 的范围检查: 计算值化不掉的 calc 在使用值上夹), 序列化不受影响 (计算值留着没夹的式子, WPT 要的就是这样).
  不收负值的属性插值出的「像素 + 百分比」从动画的边界拿范围. 数值型和计算时就能化掉的 (`line-height`、`flex-grow`、`font-size`) 在计算值上就夹了.
- `zoom` 不改别的长度的计算值 (css-viewport-1, 和 Chrome 一样: WPT `css-viewport/zoom/calc-computed.html` 里 `zoom: 2` 下 `text-indent: calc(10% + 10px)`
  的计算值仍是 `calc(10% + 10px)`); 每个使用值要乘元素的有效缩放 `ComputedStyle::effective_zoom()` = 父元素的有效缩放 × 自己的 `zoom` (父的那份在层叠时记下,
  所以动画里的 `zoom` 也算). 放在 acss 而不是宿主, 是因为有效缩放沿元素树乘下来, 宿主的树里还有 acss 不认识的盒子 (匿名块、伪元素的盒子),
  在宿主那边沿父链乘会错. 元素的有效缩放变了, 孩子重新层叠. `ComputedLp::zoomed(缩放)` 只乘长度部分, 给要乘有效缩放的使用方 (taffy 拿的是句柄,
  要一份乘好的副本). 还没对的: 显式继承一个长度时跨了不同的有效缩放 (WPT `length-implicit-and-explicit-inheritance.html`).
- 颜色: 计算值是 `ComputedColor`, `resolve(&currentcolor 的值)` 得 `AbsoluteColor`, `to_srgb()` 给夹好的 sRGB 四个数; 使用方不用认颜色空间.
- 变换: `ComputedTransform::to_matrix(宽, 高)` 给 4×4 矩阵 (`none` 是 `None`); `used_css(宽, 高)` 给 `getComputedStyle` 要的 `matrix(…)` / `matrix3d(…)`:
  用给的盒子 (CSS 像素, 不带缩放) 解出矩阵, 能写成 2D 就写 2D (照 Chrome 158: `translateZ(0)` 是 `matrix(1, 0, 0, 1, 0, 0)`、`perspective(100px)` 是
  `matrix3d`, 带缩放的元素平移和百分比都不带缩放). 旋转用整角的 sin / cos 直接构造 (90° 的整数倍取精确值, 像 Blink / Gecko 的图形库那样), 写出矩阵时
  绝对值小于 1e-12 的分量当 f64 的残差写成 0 (Chrome 用 f32 算矩阵, 这类残差本来就不出现): `rotate(-90deg)` 是 `matrix(0, -1, 1, 0, 0, 0)`.
- 不会出现 NaN 和无穷 ([stability.md](stability.md)).
- 名字类的 (网格线名、动画名、字体族、计数器名) 是共享的字符串, 不是原子.
- `display` 的 `Inside` 有 `WebkitBox`: `-webkit-box` / `-webkit-inline-box` 照 Chrome 和 Firefox 解析、写回 (钉住的 Chrome 157 读出 `-webkit-box`, 绝对定位或浮动的
  `-webkit-inline-box` 读出 `-webkit-box`); 它的孩子不 blockify (Chrome 157 实测孩子的 `span` 读出 `inline`). 宿主排版把它当旧式弹性盒 (blitz 当 flex,
  `-webkit-box-orient` 定方向, 见 `acss_taffy` 的 `convert.rs`); `-webkit-line-clamp` 是 `line-clamp` 的旧写法, 排版读 `continue` 和 `max-lines` 的计算值
  (blitz `layout/inline/mod.rs` 的 `line_clamp`).
- 尺寸 (`width` / `height`、`min-*`、`max-*` 和逻辑的那些、`flex-basis` 里的尺寸) 的 `SizeOf` 有 `CalcSize(Box<CalcSize>)` (css-sizing-4 的
  `calc-size()`, 也是 `interpolate-size: allow-keywords` 下关键字和长度插值的中间值). 宿主要做的 (照 css-sizing-4「Resolving calc-size()」):
  - 除了算出尺寸本身, 这个值**当作它的基准**用: 基准是关键字 (`Basis::Keyword`: `auto`、`min-content`、`max-content`、`fit-content`、`stretch`,
    `flex-basis` 还有 `content`; `Basis::FitContentFn`: `fit-content(…)`) 时就当作那个关键字 (比如 `calc-size(auto, …)` 在排版的分支上就是 `auto`);
    基准是一个长度百分比 (`Basis::Sum`) 时当作 `calc(那个值)` (定不定看它自己); 基准是 `any` (`Basis::Any`) 时是确定的尺寸; 基准是嵌套的 `calc-size()`
    (`Basis::Nested`) 时照里面那个.
  - 算尺寸用 `CalcSize::resolve(关键字基准的尺寸, 百分比的基准)`: 宿主只为关键字基准回答「这个关键字在这里的尺寸」
    (排版算出来的, 比如 `auto` 的宽、内容的 `min-content`), 嵌套的和长度的基准 acss 自己算; 计算式里的百分比在百分比基准不确定时 (传 `None`) 当 `0px`,
    长度基准里的百分比不确定时 `resolve` 给 `None`, 宿主照那个百分比平常的规矩处理 (比如当 `auto`). 结果是像素, 再照平常的 `min-*` / `max-*` 夹.
  - 固有尺寸贡献 (intrinsic size contribution) 也用 `resolve` 的结果.
  - `CalcSize::size_free()`: 计算式消掉系数正好是 0 的 `size` 之后 (`size` 总是有限的长度, 所以 `0 * size` 是 `0px`) 不再依赖基准的尺寸时,
    给出那个计算式 (基准是长度百分比的先代进去), 否则 `None`. 这时值就是这个长度百分比 (非负), 基准不影响结果. `interpolate-size` 动画的两端
    (`calc-size(auto, 10px + (0 * size))`)、`calc-size(any, …)`、`calc-size(50%, size * 0.5)` 都是这种, 宿主当长度排. acrender 对依赖
    `size` 的: 外面的盒子照基准的关键字排它, 它自己排版时把给它的尺寸 (或者内容的尺寸) 代进计算式 (acdom `src/layout/calc_size.rs`).

acss 不依赖 taffy、parley、peniko. 转换在 blitz 那边: `packages/acss_taffy` (给 `&ComputedStyle` 实现 taffy 的样式 trait, taffy 是懒读的, 不存 `taffy::Style`;
化不掉的 `calc()` 交给 taffy 的是不透明指针 + 回调: 句柄指向 `CalcHandles` 里登记的乘过有效缩放的 `ComputedLp` 副本, 每次排版前清掉, `resolve_calc_value` 解),
blitz-dom 的 `acss_to_parley.rs`、`acss_to_kurbo.rs` 和 blitz-paint 的 `values.rs`. 各使用方读什么见「阶段 6」.

## 对账和重建

元素表是一份拷贝, 漏报一次通知它就和宿主的 DOM 不一样了, 而且整页重算也救不回来 (重算用的就是错的数据). 所以:

- `audit(&host) -> Audit`: acss 用宿主的 `Host::elements` (全部活着的元素, 含没进文档的)、`Host::children` (只留元素) 和 `Host::document_element`
  重建出上面规则下的父、兄弟、首末子, 再对每个元素取 `Host::element` 给的事实 (`ElementFacts`: 命名空间和标签、id、class、属性名、状态位、文字个数) 和
  `Host::in_xml_document`, 和元素表逐项比; 两边谁多出来的元素也算. 结果 `Audit { elements, mismatches, by_field, examples }`: 比了几个元素、差异数、
  按项分的计数和前 `AUDIT_EXAMPLES` (64) 个例子. 只读.
- `rebuild(&host)`: 同一遍走法, 以宿主为准重建元素表和倒排表 (内联样式和呈现提示的声明块留着), 所有元素标成要算. blitz 的 `repair_after_panic`
  (libacde 的渲染引擎接住 panic 之后调; panic 可能发生在改动的半中间) 最后调它, 同时让 blitz 下次把内联样式和提示全部重交一遍; acss 自己发现
  不变量坏了也走它 ([stability.md](stability.md)「出错怎么办」).
- blitz 在环境变量 `ACSS_AUDIT` 设了 (非空、不是 `0`) 时每次 `resolve` 之前先 `audit`, 有差异时记警告 (每个文档最多 20 行), 文档关掉时记一行
  `acss audit totals`, 整个进程的累计由 `acss_audit_totals()` 给. 「差异数为 0」是接入的验收条件 ([roadmap.md](roadmap.md) 阶段 2).

## 阶段 6: 使用方读什么

blitz 里每个读样式的地方都读 acss 的 `ComputedStyle`; blitz 的工作区里没有 stylo、`stylo_taffy` 和 Servo 的 `selectors`, libacde 也没有切换引擎用的
特性或环境变量. 使用方都不写计算值, 只往 acss 里写指定值 (呈现提示、`style` 属性、CSSOM). 替换算不算完成看 [verification.md](verification.md)「毕业标准」.

| | 使用方 | 在哪 |
| --- | --- | --- |
| A | taffy 的转换 | blitz `packages/acss_taffy`: `TaffyAcssStyle` 实现 taffy 的样式 trait, `to_taffy_style` / `to_taffy_style_in` 建 `taffy::Style` (表格那条路用), `Frame` 按排它的算法的书写方向给值; blitz-dom `layout/taffy_style.rs` 的 `LayoutStyle` 就是 `TaffyAcssStyle` |
| B | 排版和建盒 | blitz-dom `layout/**` (除 `inline/`)、`node/` 里排版用的、`font_metrics.rs` |
| B2 | parley 的文字 | blitz-dom `acss_to_parley.rs`、`layout/inline/**` |
| C | `getComputedStyle` | blitz-dom `resolved_style.rs` (`resolved_style_value`: 使用值覆盖层) 读 `acss_sync/answer.rs` 的 `AcssInputs` |
| D | blitz-dom 其他 | `acss_to_kurbo.rs` (变换)、SVG 序列化、滚动条、命中测试、`matchMedia` |
| E | 绘制 | blitz `packages/blitz-paint` (`values.rs` 读计算值, `gradient.rs`、`render/clip_path.rs` 按 acss 的渐变和形状模型画) |
| F | libacde | `src/render`: 直接读几个关键字 (`Visibility`、`Position`、`UserSelect`), 别的经 C 的 `resolved_style_value` 读字符串 (`white-space-collapse`、`display`、`cursor`、整份 `getComputedStyle`) |

**和 taffy、绘制要的形状不一样的值** (转换照这些推出要的东西; `acss_taffy` 的 `convert.rs` 每个函数照它):

- 对齐 (`align-*`、`justify-*`): acss 存词 (`AlignValue { overflow, value }`), 转换时一个个对到 taffy 的常量; `flex-start` / `flex-end` acss 算成
  `flow-start` / `flow-end`, 转换当 `FLEX_START` / `FLEX_END`; `justify-items: legacy` acss 在层叠里按父元素解开了.
- `will-change`: acss 存属性名. 使用方照 css-will-change-1 自己从名字推 (哪些属性的非初始值会让盒子成为包含块、层叠上下文).
- `ComputedStyle.animates`: 元素上生效的动画和过渡 (等着开始的、跑着的、结束后保留的) 按 web-animations-1 当作 `will-change` 列了它们改的属性:
  `stacking_context` 是盒子因此成为层叠上下文, `fixed_containing_block` 是因此成为固定定位后代的包含块
  (`establishes_fixed_containing_block()` 已经算进去), `filters` 是动画里有 `filter` 或 `backdrop-filter`
  (根元素不因此成为包含块, 也已经算进去). 值没变也一样, 如延迟里的 `scale: 1` → `scale: 1`.
- 网格: `grid-template-*` 的 `[名字]` 项夹在轨道中间; `grid-template-areas` 存格子的行, 命名区域由转换现算; `grid-auto-*` 的初值是 `[auto]`.
  `grid-template-*: subgrid` 带线名, taffy 没有子网格.
- 尺寸 (`width` / `height`、`min-*`、`max-*`、`flex-basis`) 多一支 `SizeOf::CalcSize`, 化不掉的 `calc()` 带范围 (上「计算值的类型归谁」).
- `display`: `Pair { outside, inside, list_item }` / `Internal` / `Contents` / `None`; `table-caption` 是 `Internal(TableCaption)`; `-webkit-box` 是 `Inside::WebkitBox`;
  `run-in` blitz 当块盒 (不并入后面的块).
- 图和形状: `background-image`、`mask-image`、`list-style-image` 里的渐变和 `clip-path` 的形状都是 acss 自己的模型. 渐变的颜色在哪个色彩空间里混、色相往哪边走由 `ComputedGradient::interpolation()` 给出
  (没写时, 都是老式颜色用 sRGB, 否则用 Oklab).
- `outline-color` 多一个 `auto`; `mask-position` 照 Chrome 拆成 `-webkit-mask-position-x` / `-y` 两个长写; `text-align` 的厂商值是 `-webkit-*`.

**不是属性的依赖:**

- 书写模式: `ComputedStyle::axes` (`WritingAxes`; `writing_axes()` 一样). C 用 `axes.to_physical` 把逻辑属性换成物理的. libacde 带 blitz-dom 的
  `writing-mode` 特性编 (排版在每个盒子的书写方向里做, blitz `layout/writing_mode.rs`), `acss_taffy::Frame` 按 `WritingAxes` 给 getter 换轴
  (边、尺寸、溢出、宽高比、`direction`、`float` / `clear` / `text-align`、对齐的轴、正交流里内边距百分比的基准). 不开这个特性时都按横排.
- 缩放: 计算值不乘 `zoom` (上「计算值的类型归谁」). A、B2、D、E 用的时候乘 `effective_zoom()`, C 把使用值除回去再写出来.
- 字号: 一个数 (`ComputedFontSize::px`), 不量化. 字体度量经 `Host::font_metrics` 问宿主 (上「宿主要实现的」).
- 伪元素: `::before` / `::after` 的盒子用 `pseudo_style`; `::placeholder` 用 `pseudo_style_of` 按需算 (blitz `placeholder_style`, 绘制读它的颜色和透明度);
  匿名块用 `anonymous_style(&父样式, Display::BLOCK)`. 生成内容只用 `content` 的字符串项.
- 块化之前的 `display`: `ComputedStyle::original_display`, B2 拿它认行内块, B 的影响范围比它.
- 元素的语言不进计算值: 宿主按 `lang` 属性自己给 (`text-transform`、parley 的语言).
- 包含块: acss_taffy 问 acss 的 `establishes_fixed_containing_block` / `establishes_absolute_containing_block`.
- 影响范围: blitz 每次重算后 `acss_take_damage` 取 `take_changes`, `acss_store_styles` 把新样式放到盒子上 (值相等的盒子留着旧的 `Arc`), `layout/damage.rs`
  把 `Affects` 换成 blitz 的 `RestyleDamage`, 再在新旧样式上补自己更细的判断; 清单不完整时全部重算.
- 颜色和变换: E 用 `ComputedColor::resolve` + `to_srgb`, D 和 C 用 `ComputedTransform::to_matrix` / `used_css`.

**blitz 怎么接** (上面各节说了接口, 这里是 blitz 的做法和入口):

- **样式表** (`sheets.rs`): UA 表在进程里建一次 `UserAgentStyles` (`Shared::new`), 每个文档 `Engine::with_shared`; 每个 `<style>` / `<link>` 一张作者表, 按树序插
  (`add_sheet_with` 的 `before`), 表的网址、`<style>` 的父元素 (`@scope` 的根) 和 `<link disabled>` 在加表时一起给 (`SheetSetup`). 换文字: 还有表的 `<style>`
  (离开文档时表就删了, 所以它一直在文档里, 位置和根都没变) 先用三个 setter 给网址、根和启停 (一样时什么都不做), 再 `set_sheet_text`, 一样的文字什么都不重算;
  `<link>` 新取回的表删掉旧表加新表;
  `media` 属性给 `set_sheet_media`. 原文直接给, 不先改写. `@import` 和 `@font-face` 照上「`@import`」「`@font-face`」取.
- **改动通知**: `acss_sync.rs` 的 `acss_created` / `acss_attached` / `acss_detached` / `acss_destroyed` / `acss_attribute_changed` / `acss_text_changed_in` 等,
  DOM 的每个改动点调一个. 呈现提示和内联样式在每次重算前由 `acss_sync/feed.rs` 只交变了的.
- **设备**: 见上「宿主要实现的」; 排版用的视口尺寸也从 `device()` 读, 和媒体查询看到的一致.
- **CSSOM** 全走规则路径接口; **`el.style`** 见上; **选择器 API** 用 `query_first` / `query_all` / `matches` / `closest`.
- **getComputedStyle** 只读 acss: 有盒子的元素读存着的样式, `display: none` 子树里的用 `style_of_undisplayed`; 要排版结果的 (`width`、margin、padding、inset、
  `transform` 的矩阵、网格轨道) 在 acss 的值上盖使用值.
- **元素状态** 是 blitz 自己的位标志, 改了调 `replace_state`; 没有快照, 也没有 restyle hint 和 dirty 标记: 失效全由 acss 定.
- **对账**: `ACSS_AUDIT` (上「对账和重建」).

**换过来时的证据** (每个使用方是先在旁边比、差异为 0 或逐条定了性才换的; 这些是最后一次的数):

| 使用方 | 裁判 | 结果 |
| --- | --- | --- |
| A | 两边的转换各建 taffy 样式, 逐字段比 (懒读的约 100 个 getter 和建好的 `taffy::Style`; `calc()` 在 0、100、1280 三个百分比基准上求值); 22 个冻结页 (页面集 A 10 页、B 12 页, 1280×800) | 转换自己的差 0 (A: 879 个元素和伪元素、13.9 万字段; B: 1.95 万个、309 万字段). 不同的字段都来自值本身 (主要是 stylo 的字号量化) 或只差浮点末位 |
| A | WPT `css/` 整轮, 同一个构建切换前后 (测试机 C, 8 个 worker); 少过的文件 3 个 worker 各重跑 3 遍 | 子测试 +312 −14、参照测试 +159 −169 (两边都很不稳); 真的少过的见下 |
| C | chrome-diff 页面集 A / B 对 Chrome 157 的样式差异 | 38.4% → 10.3%、39.4% → 17.3% |
| C | WPT 里和 `getComputedStyle`、动画相关的文件合集 818 个, 各跑两遍 (测试机 C) | 子测试 +217 −23, 参照测试 +34 −0 (另 32 个 ≤4 像素、色差 ≤2 的绘制噪声); 23 条都定了性 |
| B2 | 两边建 parley 的 `TextStyle`, 逐字段比; 页面集 | 2.03 万个盒子, 转换差 0 |
| E | 比绘制命令 | 56 次绘制、3.88 万条命令, 差的都定了性 (见 blitz `0432a575c` 之后的提交说明) |

**切换时 WPT 里看到的差** (那时的定性, 之后没有逐条复查):

- 子网格 (9 条): taffy 没有 subgrid.
- 依赖基准的 `calc-size()` (3 条, 和 `interpolate-size-*` 的中间点): 上「计算值的类型归谁」.
- 容器查询排完版才求: Chrome 在排版当中求, 量固有尺寸时用的是查询翻转之前的样式; 我们排完再按翻转后的样式整棵重排, 落在另一个不动点上
  (`css-conditional/container-queries/percentage-padding-orthogonal.html` 的 2 个子测试).
- 竖排: 开 `writing-mode` 特性后少过的那些 (`css-break`、竖排的绝对定位、`text-combine-upright` 等) 是 blitz 上游竖排实现的缺口, 不是 acss 的.
- 宿主没有的: `resize-interactive` (拖拽缩放)、Shadow DOM (`featureless-006`、`is-specificity-shadow`).
- 没查的: `attr-all-types` (2 条, 值不同)、隐式 `@scope` (1 条)、`random-computed` (1 条, 同一个文件多过 11 条)、`margin-right-052.xht` (`-0mm`: acss 存 `-0.0`)、`transition-zero-duration-with-delay`;
  还没定对错的: 注册的 `<color>` 在 `step-end` 的进度 0 处 (Chrome / Firefox 原样给关键帧值, Safari 和 acss 在 Oklab 里插)、`has-with-pseudo-class` 的
  option `:disabled`、`animation-iteration-event-001`、`random-in-animations.tentative`.
