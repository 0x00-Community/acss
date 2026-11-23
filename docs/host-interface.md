# 宿主接口

宿主是 blitz-dom (acdert 的 `vendor/blitz`) 和它上面的 acdert `src/render`. 这一篇定两边各管什么. 接口是从宿主现在怎么用 stylo 推出来的
(2026-11-17 读 blitz `c9047cf`、acdert `0f329f9`), 不是照 stylo 的 trait 列的. 函数名以代码为准, 这里的名字是示意.

## 分工

| | 宿主 | acss |
| --- | --- | --- |
| DOM | 存节点、属性值、文字; 是事实的来源 | 存一份样式要用的: 元素表 |
| 改动 | 每次改动报一次 | 记快照, 算失效 |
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

**编号.** `NodeId` 是宿主给的 `u64`: 低 32 位是槽位下标 (密, 会复用), 高 32 位是代数. blitz-dom 的 `NodeId` 就是这个布局 (slotmap 的键). acss 的
表按下标取, 存着代数; 代数对不上的调用返回错误, 不动表.

**生命周期.** 元素有四个状态, 宿主各报一次:

| 宿主的事 | 调用 | acss 做什么 |
| --- | --- | --- |
| 建元素 (还没进树) | `create(node, 命名空间, 标签)` | 建记录, 没有父 |
| 接到父下面 | `insert(node, parent, 后一个兄弟元素)` | 连链接; 子树若因此进了文档: 进倒排表, 标成要算; 按父上的标记给兄弟提示 |
| 从父上摘下 (JS 可能还拿着) | `remove(node)` | 断链接; 子树若因此出了文档: 出倒排表, 丢掉计算值, 结束动画并记 cancel 事件; 按父上的标记给兄弟提示 |
| 节点销毁 | `destroy(node)` | 删记录 |

**父和兄弟只算元素.** 元素的父是非元素 (文档节点、`DocumentFragment`、`<template>` 的内容) 时, 在 acss 里它没有父, 也没有兄弟链接; 宿主对它不调
`insert` / `remove`, 文档根元素经 `set_document_element` 报. 文字节点不进表, 只经 `set_text_children` 报个数. blitz-dom 排版时建的匿名块和伪元素节点
(`NodeData::AnonymousBlock`) 不是元素, 不报.

没进文档的子树也在表里 (有链接, 没有样式): `matches` / `closest` / `querySelector` 在游离的元素上要能用. 「在不在文档里」由 acss 从「是不是
文档根的后代」得出, 宿主不用报.

**其余的改动通知**:

| 调用 | 说明 |
| --- | --- |
| `set_id(node, Option<&str>)`、`set_classes(node, &str)` | 文字进来, acss 分词、变成原子. 原子不出 acss |
| `attribute_changed(node, 命名空间, 名字, 旧值, 新值)` | 改之后调, 带旧值. acss 只在这个属性名被某条选择器用到时才把旧值记进快照 |
| `set_state(node, 状态位, 开关)` | 状态位的全集由 acss 定 (hover、active、focus、focus-visible、focus-within、checked、disabled、enabled、链接、target、modal、popover-open、open、placeholder-shown、required、valid、invalid…, `u64`); 宿主管得了哪些就设哪些 |
| `set_text_children(node, 个数)` | 非空文字子节点的个数变了 |
| `set_inline_style(node, Option<&str>)` | 整个 `style` 属性. 同样的文字不重复解析 (有界的缓存) |
| `set_inline_property(node, 名字, 值, 是否 important)`、`remove_inline_property` | 只改一条声明, 不重新解析整个属性. 现在 JS 侧每次 `el.style.x = v` 都重写整个属性, 接上之后可以改走这个 |
| `set_hints(node, 声明文字)` | 呈现提示 (`width="…"`、`bgcolor`、`hidden`、SVG 的呈现属性): 哪个属性映射成什么仍由宿主定, 结果按 CSS 声明的文字给, 在层叠里是单独的一层. 提示是宿主生成的, 按 UA 模式解析 (认 UA 专用关键字, 比如 blitz 给 `align=center` 生成的 `-moz-center`) |
| `register_property(名字, 语法, 是否继承, 初始值)` | JS 的 `CSS.registerProperty`. 不合法返回 `RegisterError::Syntax` (JS 抛 `SyntaxError`), 同名注册过返回 `AlreadyRegistered` (JS 抛 `InvalidModificationError`); 盖过同名的 `@property` |
| `set_document_element(Option<node>)` | 文档的根元素 |
| `set_xml_document(node, 是否)` (2026-11-20, 还没发版) | 元素所在的文档是不是 XML 文档 (XHTML、`DOMParser` / `createDocument` 建的 XML 文档). 建元素时当 HTML 文档; 宿主在元素的文档是 XML 时报一次, 节点被收养到另一种文档时再报. XML 文档里标签名、属性名、属性值都区分大小写 ([data-model.md](data-model.md)「原子」). 在文档里的元素改了这一项整页重算 (只在收养时发生). blitz 要做的: libacde 建节点后才设 `NodeFlags::IN_XML_DOCUMENT` (`engine_tree.rs` 的 `clone_into`、`adopt_into`), blitz 在设这一位的地方 (或给 libacde 一个设它的方法) 调这个; 影子模式之外也要, 不然 XHTML 页面上 acss 按 HTML 文档匹配 |

通知只改表、记快照和提示, 不算样式, 代价是 O(改动); 算在 `restyle` 里.

## 宿主要实现的

一个 trait (`Host`), `restyle` 和查询时借给 acss 只读地用:

| 方法 | 什么时候调 |
| --- | --- |
| `attr(node, 命名空间, 名字) -> Option<&str>` | 匹配属性选择器 (`[href^=…]`)、`:lang()`、`attr()`. 命名空间给 `None` 是「任意命名空间」(`[*|title]`), acss 只拿它问有没有; 要比值时 (`[*|title=x]`) acss 照元素表里这个名字的每个命名空间逐个问, 因为同名的属性可以有几个, 宿主只回一个 (2026-11-20 之前只比了宿主回的第一个, WPT `css3-modsel-174a.xml` / `174b.xml`) |
| `font_metrics(字体的计算值, 字号) -> FontMetrics` | 算 `ex`、`ch`、`cap`、`ic` 这些单位: x 高、「0」的宽、大写高、「水」的宽、上升; `line-height: normal` 时的 `lh` / `rlh` 用行距 (`line_spacing`, 0.0.4 起: 首选字体的上升 + 下降 + 行间距, 和排版用的 normal 行高一致); 拿不到的项用规范的退路 (行距是字号的 1.2 倍) |
| `container_size(node) -> Option<(宽, 高)>` (默认 `None`) | `@container` 和容器单位 (`cqw`…) 求值: 这个元素上一次排版的内容框 (去掉滚动条, 没取整), 用排版的像素 (带着容器自己的 `zoom`, acss 除以容器的有效缩放). 还没排过是 `None` |
| `element(node) -> 元素的全部事实`、`children(node)` | 只在对账和重建时调 |
| `in_xml_document(node) -> bool` (默认 `false`, 2026-11-20) | 同上, 只在对账和重建时调: 对账时和 `set_xml_document` 报的不一样算 `Name` 不一致, 重建时照它设 |

设备 (视口的 CSS 像素大小、设备像素比、配色方案、媒体类型、指针能力、`prefers-reduced-motion` 这类偏好) 和时钟 (秒, `f64`) 由宿主当参数给:
`set_device(设备)`、`restyle(&host, now)`. 字体装好了调 `fonts_changed()` (用了字体度量单位的元素会重新层叠; 现在的 blitz-dom 不通知样式引擎).
`Device.reduced_transparency` (默认 `false`, 2026-11-23, 还没发版) 是系统的"减少透明度", `@media (prefers-reduced-transparency: reduce)` 照它成立
(原来一律当 `no-preference`); 宿主改了它要 `set_device`, 和配色方案一样触发重算.
`Device.accent` (`Option<[u8; 3]>`, 默认 `None`, 2026-11-23, 还没发版, 要随 0.0.14 发) 是系统强调色 (sRGB 字节, 宿主从设置门户的 `accent-color` 换算): 设了时系统颜色
`AccentColor` 就是它, `AccentColorText` 按对比度取白或黑 (同 `contrast-color()`); 没设时两者照旧取 `named::SYSTEM` 的默认值. 宿主改了它要 `set_device`, 整树重算.
`random()` 的随机种子每个 `Engine` 建的时候自己取; 要可重现 (测试、截图对比、两个引擎对账) 时宿主用 `set_random_seed(种子)` 定下来, 换了种子全部重算.

要从网络取的东西 acss 不取, 列出来由宿主取 (2026-11-22, 还没发版): `pending_imports(表)` 给还没加载的 `@import` (路径和网址),
宿主取到后 `set_import_sheet(…)` 交回文字或失败, 见下「`@import`」; `font_faces(表)` 给 `@font-face` 的描述符和解析好的 `src`, 见下「`@font-face`」.
计算值里的 `url()` 图片宿主从计算值里读.

## 样式表和 CSSOM

| 调用 | 说明 |
| --- | --- |
| `Shared::new(&[UA 样式表的文字…])`、`Engine::with_shared(&shared)`、`shared_sheets() -> &[Option<SheetId>]` | UA 样式表在建 `Shared` 时一次全给 (顺序就是层叠顺序), 进程里建一次, 每个文档用 `with_shared` 建引擎. `shared_sheets()` 按给的顺序是每张在这个文档里的 `SheetId` (超了表数或大小的上限是 `None`), 宿主拿它删表、读统计. 后来再用 `add_sheet(…, Origin::UserAgent, …)` 加的 UA 表照常生效, 只是这个文档的规则索引就不再用共享的那份 ([cascade.md](cascade.md)「UA 样式表」). 共享的表不能经 CSSOM 改 (改规则的调用返回 `NotFound`), 换文字 (`set_sheet_text`) 可以 |
| `add_sheet(文字, 来源, media, 插在哪张之前) -> SheetId` | 用户、作者的表, 和后加的 UA 表 |
| `set_base_url(网址)`、`set_sheet_base_url(表, 网址)` | 解析 `url()` 用的基地址: 文档的 (内联样式、呈现提示和没给自己地址的表用它) 和每张表自己的 (`<link>` 取来的表是表的网址). 计算值里的相对网址照 WHATWG URL 规则拼成绝对的 (`url` crate, 和 blitz-dom、stylo 同一个); 指定值 (CSSOM 读出来的) 保持原文. `@import` 和 `@font-face` 的网址也照它拼 |
| `remove_sheet`、`set_sheet_media`、`set_sheet_disabled`、`sheet_disabled` | `sheet_disabled` 读回 `CSSStyleSheet.disabled`; 没有这张表时是 `None` |
| `set_sheet_text(sheet, 文字)` | `<style>` 的文字变了. 重新解析后按规则和旧的对比, 只对差量失效 (索引现在整个重建, [cascade.md](cascade.md)「整表换文字」) |
| `sheet_css_text(表) -> Option<String>` | 整张表 (含 CSSOM 改过的) 序列化回文字, 顶层规则之间一个换行. 宿主不再需要 stylo 的序列化 |

**CSSOM** (2026-11-22, 还没发版; 做法见 [cascade.md](cascade.md)「CSSOM 和层叠用同一棵规则树」). 规则按**路径**找, 和 blitz `cssom.rs` 一样: `(SheetId, &[usize])`,
下标从表的顶层规则列表一层层往下数, 经过 `@media`、`@supports`、`@layer` 块、`@container`、`@scope`、`@starting-style`、样式规则 (它的嵌套规则, 含
`CSSNestedDeclarations`)、`@keyframes` (它的关键帧)、`@page` (它的边距规则) 的子列表; 空路径是表的顶层列表. 加载了的 `@import` 的子列表是导入的那张表的顶层规则
(`CSSImportRule.styleSheet` 就按这个读写, 路径穿过 `@import` 规则). 路径不对时读返回 `None`, 写返回 `CssomError::NotFound`.

| 调用 (都在 `Engine` 上) | blitz `cssom.rs` 里对应的 | 说明 |
| --- | --- | --- |
| `rule_count(表, 路径) -> Option<usize>` | `stylesheet_rule_count` | 这个列表有几条 (`CSSRuleList.length`) |
| `rule_info(表, 路径) -> Option<CssRuleInfo>` | `stylesheet_rule_info` | `CssRuleInfo { interface, rule_type, css_text, has_child_rules, has_style, has_style_sheet, attributes }`. `interface` 是 `"CSSStyleRule"` 这类接口名; `rule_type` 是 `CSSRule.type`, 照 WPT `cssom/CSSRule-type.html`: 有常量的 (样式 1、import 3、media 4、font-face 5、page 6、keyframes 7、keyframe 8、margin 9、namespace 10、counter-style 11、supports 12、font-feature-values 14) 给常量, 别的 (layer、container、scope、property、nested declarations…) 给 0 (blitz 现在把 stylo 自己的枚举值原样转出去, layer 这些不是 0). `has_child_rules` 是 `cssRules` 有没有 (样式规则一直有, 没有嵌套规则时是空列表; blitz 在 stylo 上没有嵌套规则的样式规则没有列表, 往里 `insertRule` 返回 NotFound); `has_style_sheet` 只有加载了的 `@import` 是真. `attributes` 是这个接口的字符串属性: `selectorText` (样式规则、`@page`)、`conditionText` (`@media` / `@supports` / `@container`; `@container` 只有一个条件时另有 `containerName`、`containerQuery`)、`name` (`@keyframes`、`@layer` 块、`@property`、`@counter-style`、`@position-try`、`@font-palette-values`、边距规则)、`keyText`、`nameList`、`href` / `media` / `layerName` / `supportsText` (`@import`)、`namespaceURI` / `prefix`、`syntax` / `inherits` / `initialValue`、`start` / `end` (`@scope`)、`fontFamily`、`basePalette` / `overrideColors`、`navigation` / `types`、`@counter-style` 的各描述符 (`system`、`symbols`、`additiveSymbols`、`speakAs`…). 值是 `null` 的属性 (`layerName`、`supportsText`、`initialValue`、`start`、`end`) 不给, 宿主当 `null`. `CssRuleInfo::attribute(名字)` 查一个 |
| `rule_css_text(表, 路径) -> Option<String>` | (`stylesheet_rule_info` 的 `css_text`) | 只要 `cssText` 时不用拼整个 `CssRuleInfo` |
| `insert_rule(表, 路径, 文字, 下标) -> Result<usize, CssomError>` | `stylesheet_insert_rule` | 路径是插进去的那个列表 (父). `CSSStyleSheet.insertRule`、`CSSGroupingRule.insertRule` (样式规则也是), 插进 `@keyframes` 是 `appendRule` (忽略下标, 加在最后, 返回新的下标). 错误照 CSSOM 的顺序: 下标大于条数 IndexSize, 解析不成 Syntax, 位置不对 HierarchyRequest, `@namespace` 和别的规则同表 InvalidState, 嵌套层数用完 (路径长加文字里的块嵌套超过 64, 见 [stability.md](stability.md)) 或表的总字节超了 `Limit`. 样式规则里给声明文字会插一条 `CSSNestedDeclarations`. 插了 `@import` 后宿主再问一次 `pending_imports` |
| `delete_rule(表, 路径, 下标) -> Result<(), CssomError>` | `stylesheet_delete_rule` | 同上; `CSSKeyframesRule.deleteRule(键)` 宿主先 `keyframes_find_rule` 找下标 |
| `rule_style_css_text(表, 路径) -> Option<String>` | `stylesheet_rule_style_css_text` | 规则的 `style.cssText`. 有 `style` 的: 样式规则、`CSSNestedDeclarations`、关键帧、`@position-try`、`@page`、边距规则、`@font-face` |
| `rule_style_property_names(表, 路径) -> Option<Vec<String>>` | `stylesheet_rule_style_property_names` | `style.length` / `item()`: 简写展开成长写, 按声明的顺序 |
| `rule_style_get_property(表, 路径, 名字) -> Option<(String, bool)>` | `stylesheet_rule_style_get_property` | `getPropertyValue` (简写由长写拼回, 拼不回是空串) 和 `getPropertyPriority` 是不是 `important`; 不认识的名字是 `("", false)` |
| `rule_style_set_property(表, 路径, 名字, 值, important) -> Result<(), CssomError>` | `stylesheet_rule_style_set_property` | 不合法的值 / 名字不改、返回 `Ok` (CSSOM 不抛错); 空值等于删. 关键帧不收 `!important` 和不能动画的属性 (`animation-name`…), `animation-timing-function` / `animation-composition` 存成关键帧自己的缓动和合成; `@page` 只收页面描述符和 margin / padding / border / background / color; `@font-face` 照描述符的语法查 ([cascade.md](cascade.md)「`@font-face`」). 对没有 `style` 的规则返回 NotSupported |
| `rule_style_remove_property(表, 路径, 名字) -> Result<String, CssomError>` | `stylesheet_rule_style_remove_property` | 返回删之前的值 |
| `rule_style_set_css_text(表, 路径, 文字) -> Result<(), CssomError>` | `stylesheet_rule_style_set_css_text` | 整个换; 文字里的嵌套规则不收 (WPT `css-nesting/cssom.html`). blitz 换之前对文字做 `webkit_compat` (给 stylo 补的: 把 `-webkit-line-clamp` 改成 `--acrender-line-clamp`、`-webkit-box` 改成 `flow-root`), acss 不做也不需要: 这几个 acss 自己认 (`-webkit-line-clamp` 简写、`Inside::WebkitBox`); 但 blitz 的排版现在读 `--acrender-line-clamp`, 换到 acss 的 CSSOM 后排版要改读 acss 的 `line-clamp` |
| `rule_set_selector_text(表, 路径, 文字) -> Result<(), CssomError>` | `stylesheet_rule_set_selector_text` | 按规则所在的上下文解析 (嵌套规则是相对选择器); 不合法不改、返回 `Ok`; 不是样式规则 (含 `CSSNestedDeclarations`) 返回 NotSupported. 嵌套规则跟着新的父选择器重建 |
| `keyframe_set_key_text(表, 路径, 文字) -> Result<(), CssomError>` | (没有) | `CSSKeyframeRule.keyText` 的写; 不合法 Syntax (WPT `CSSKeyframeRule-keyText.html`) |
| `keyframes_set_name(表, 路径, 名字) -> Result<(), CssomError>` | (没有) | `CSSKeyframesRule.name` 的写; 序列化时不是合法标识符的名字 (`none`、`initial`…) 写成字符串 |
| `keyframes_find_rule(表, 路径, 键) -> Option<usize>` | (没有) | `findRule`: 键和关键帧的偏移列表完全一样的最后一个 |

`CssomError` 是 `NotFound`、`Syntax`、`IndexSize`、`HierarchyRequest`、`InvalidState`、`NotSupported`、`Limit`; `dom_exception_name()` 给 DOMException 的名字
(`Limit` 是 `QuotaExceededError`). 改动的失效和 `set_sheet_text` 的差量一样只对动到的那条规则做.

**`@import`** (2026-11-22, 还没发版). acss 解析出 `@import` 的网址、`layer` / `layer(名字)`、`supports(…)` 和媒体列表, 不取文字:

| 调用 | 说明 |
| --- | --- |
| `pending_imports(表) -> Vec<ImportRequest>` | `ImportRequest { path, url }`: 还没加载 (也没失败) 的 `@import` 规则的路径, 和照表的基地址 (`set_sheet_base_url`, 没给就是文档的) 拼好的网址; 两个都没有时是原文. 已加载的表里的 `@import` 也列出, 路径穿过上一层 `@import`, 网址按上一层表的网址拼. `supports()` 不成立的不列 (blitz 也不取; 里面的 `selector()` 照 `@supports` 求); 深度到 16 的和成环的 (网址和这张表、链上任何一层一样) 不列. 宿主在 `add_sheet`、`set_sheet_text`、`insert_rule`、`set_import_sheet` 之后问 |
| `set_import_sheet(表, 路径, 网址, Some(文字) / None, 最终网址, 同源可读) -> bool` | 交回取到的文字, `None` 是取失败了 (不再列出). 路径和网址要和 `pending_imports` 给的一样、而且这条还在等, 否则返回 `false` 不动 (中间表被改过、规则挪了, 晚到的回应不会落到别的规则上). 最终网址是重定向之后的, 给 `None` 就用请求的网址; 导入的表里的相对网址按它拼. 文字算进表的总字节, 超了当失败. 「同源可读」是 cssom-1 的 origin-clean: 别的源上没做 CORS 检查取回的 (宿主的取回是 opaque 的) 给 `false`, 这张表照样参加层叠、它里面的 `@import` 照样列出, 但规则路径进不去 (`rule_count`、`rule_info` 给 `None`, 改动给 `NotFound`), `rule_info` 的 `has_style_sheet` 仍是真 |
| `rule_path_readable(表, 路径) -> bool` | 路径有没有穿过不同源可读的导入表; 宿主拿它抛 `SecurityError` (读 `CSSImportRule.styleSheet.cssRules` 时), 引擎这边本来就进不去 |

加载了的表在 `@import` 的位置层叠: 在它的媒体列表和 `supports()` 里 (`value_source` 报成外面的条件), 有 `layer` 的在那个 layer 里 (匿名 `layer` 是一个新的匿名层).
blitz 现在在 net.rs 里自己取 (`StylesheetLoader`, `MAX_IMPORT_DEPTH` 16), 换成 acss 后网络这部分照旧在宿主, 只是解析和挂接交给 acss.

**`@font-face`** (2026-11-22, 还没发版). `font_faces(表) -> Vec<FontFaceRule>` 给这张表现在生效的字体:
顶层的、`@media` 成立的里面的、`@supports` 成立的里面的、`@layer` 块里的, 和加载了的 `@import` (媒体、`supports()` 成立) 里的, 照文档顺序 (浏览器对条件块里的
`@font-face` 也这样用). 结果随设备变 (`@media`), 宿主在 `set_device` 和表变了之后重新读. `FontFaceRule`:

| 字段 | 说明 |
| --- | --- |
| `path: Vec<usize>` | 规则的 CSSOM 路径 |
| `family: Option<String>` | `font-family`, 去掉引号 |
| `sources: Vec<FontFaceSource>` | `src` 里合法的项: `Url { url (按表或导入的表的网址拼成绝对的, 拼不了是原文), format (小写的关键字或字符串, 没写是 None), tech (小写) }` 或 `Local(名字)`. 选哪个格式、跳过不支持的, 宿主照 blitz 现在的办法做 |
| `weight: Option<(f32, f32)>` | 范围, 单个值两头一样; `auto` 或没写是 `None`; `normal` 400、`bold` 700 (blitz 现在取下界) |
| `style: Option<FontFaceStyle>` | `Normal` / `Italic` / `Oblique(起, 止)` (度, 没写角度是 14deg) |
| `stretch: Option<(f32, f32)>` | 百分比, 关键字换成百分比 |
| `unicode_range: Vec<(u32, u32)>`、`display: FontDisplay` | `FontDisplay` 默认 `Auto` |
| `ascent_override` / `descent_override` / `line_gap_override: Option<f32>`、`size_adjust: f32` | 比例 (90% 是 0.9), `normal` 是 `None`; `size_adjust` 默认 1 |
| `feature_settings: Vec<(String, i32)>`、`variation_settings: Vec<(String, f32)>` | 标签和值 |

**`el.style` 也是 acss 的.** 内联样式的声明块按 CSSOM 的 `CSSStyleDeclaration` 给读写: 条数、第几条的属性名、`property_value(名字)` (规范化后的序列化,
简写由长写拼回)、`property_priority`、`css_text`; 写是上面「元素表」里的 `set_inline_property` / `remove_inline_property` / `set_inline_style`, 非法的值
不收, 返回「没改」. 规则的 `style` 是同一套接口.

blitz 现在的 `element.style` 是对 `style` 属性的文字做字符串进出 (`resolved_style.rs`), acss 有一样的自由函数 (2026-11-22, 还没发版), 都用 acss 自己的声明块解析和序列化:

| 函数 | blitz 里对应的 | 说明 |
| --- | --- | --- |
| `declaration_is_valid(名字, 值) -> bool` | `css_declaration_is_valid` | 名字认得、值能解析 (不带 `!important`) |
| `style_attr_serialize(文字) -> String` | `style_attr_serialize` | `cssText` 的读: 解析后规范地写回 |
| `style_attr_get_property(文字, 名字) -> String` | `style_attr_get_property` | `getPropertyValue`, 简写由长写拼回 |
| `style_attr_property_names(文字) -> Vec<String>`、`style_attr_property_priority(文字, 名字) -> bool` | (没有) | `length` / `item()`、`getPropertyPriority` |
| `style_attr_set_property(文字, 名字, 值, important) -> Option<String>` | `style_attr_set_property` | 新的文字; 名字不认得或值不合法是 `None` (CSSOM 不改); 空值等于删; 没变也给 `Some` |
| `style_attr_remove_property(文字, 名字) -> Option<(String, String)>` | `style_attr_remove_property` | (新的文字, 删之前的值); 名字不认得是 `None` |
| `css_supports_declaration(名字, 值) -> bool` | `css_supports_declaration` | `CSS.supports(名字, 值)`: 名字两头不能有空白, 值里不能有 `!` (优先级不是属性的值); `Engine::supports_declaration` 2026-11-22 起也是这样 (以前收 `!important`) |

cssText 不把 `width` / `height` 合成 css-sizing-4 的 `size` 简写 (`min-size`、`max-size` 也不): 没有浏览器发了这三个, WPT
`css-nesting/nested-declarations-cssom.html` 要的是 `width: 100px; height: 200px;` (属性表里这三条写着 `folds = false`; `getPropertyValue("size")` 照样拼得出). `getComputedStyle` 的对象要能列出全部属性名 (`computed_property_names()`), 每个名字都有值.

宿主的 JS 绑定只做转发, 不解析 CSS、不存声明的文字. 2026-11-17 的基线说明了为什么: 同一个引擎 (stylo, servo 模式) 在 Servo 里过 73.4%, 在 acdert 里只过 29.3%,
差的几乎全在原来用 JS 写的这一层 ([verification.md](verification.md)「裁判」).

## 重算和读样式

`maintain(&host)` 只做家务 (表坏了就重建、原子表该清扫就清扫), 不算样式: 只要元素表、不要样式的宿主 (阶段 2 的接入) 调它.
`restyle(&host, now)` 先做同样的家务, 再做完 [architecture.md](architecture.md)「一次重算怎么走」的全部. 改动清单 (2026-11-21 起, 还没发版) 攒在引擎里,
宿主重算后 `take_changes() -> (Vec<StyleChange>, bool)` 取走: 每个计算值变了的元素一项 `StyleChange { node, pseudo: None, impact }`, 它的 `::before` / `::after`
的样式变了 (有了、没了、值变了) 时各多一项 `pseudo: Some(…)`. 第二项是 `false` 时清单超了上限 ([stability.md](stability.md)), 宿主当整页都变了.
宿主按清单标排版和重画, 不用扫整棵树. 新旧样式不在清单里: 要比的宿主自己留着旧的 `Arc` (`style(node)` 就是现在的).

- **影响范围** (`impact`, [incremental.md](incremental.md)「影响范围」) 是 acss 按属性表给的通用的那部分 (重建盒 / 排版 / 溢出 / 层叠上下文 / 重画 / 无).
  只有有效缩放变了 (祖先的 `zoom` 变了, 自己的值没变) 也算「排版」. 第一次有样式的元素是「重建盒」.
  宿主自己的更细的判断 (blitz-dom 的 `compute_layout_damage`) 自己算; 宿主的标记存在宿主的节点上, 不在 acss 里.
- blitz-dom 在 `ACSS_LAYOUT=1` 下 (阶段 6 第三轮) 用清单决定排版: stylo 这次重算要求的重新排版, acss 没要求的丢掉 (这个盒子要重建、
  或者不是按 acss 的样式排的除外), acss 要求的 (「排版」, 「重建盒」另加重建) 加上; 建盒和绘制的标记照旧来自 stylo. DOM 改动、图片加载这些不是重算来的排版标记不动.
  丢掉和加上的个数在文档关掉时记一行 `acss relayout totals` (`stylo_only`、`acss_only`、`both`).
- **样式的身份**: 重算出的值和旧值相等时, 元素留着旧的那个 `Arc`. 所以 `Arc::ptr_eq` 为真一定没变, 绘制缓存可以拿它当键.
- 读: `style(node)`、`pseudo_style(node, 伪元素)` (只有预先算的: 会生成盒子的 `::before` / `::after` 和 `::selection`)、`pseudo_style_of(&host, node, 伪元素)` (别的伪元素, 要的时候算, 见 [cascade.md](cascade.md)「伪元素」). `display: none` 的子树不算也不存; `getComputedStyle` 要的时候 `style_of_undisplayed(&host, node)`
  现算 (从最近的有样式的祖先往下), 不存.
- 匿名盒 (2026-11-22): `anonymous_style(&父样式, display) -> Option<Arc<ComputedStyle>>` 给一个只继承的样式: 可继承的属性和自定义属性取父的, 其余是初始值,
  `display` 是给的那个 (宿主建盒时已经定了, 不再按父盒子块化或改成 `inline-block`). 不进缓存, 也不留在元素表里; `Arc` 的身份归宿主管 (父样式没变时宿主留着旧的).
- 没写起点的 `@scope` 的根 (2026-11-19): `set_sheet_scope_root(sheet, Some(元素))`, 宿主对 `<style>` 的表给它的父元素; 不给就是文档根.
- 字体量度 (2026-11-19): `Host::font_metrics(&FontFace, 字号) -> Option<FontMetrics>` (默认实现返回 `None`). `ex`、`ch`、`cap`、`ic` 和 `r` 开头的那几个单位第一次用到时问一次宿主
  (一次层叠里每种「自己的 / 父的 / 根的」字体最多问一次), `FontFace` 是算好的字体族列表、字重、斜体、宽度、可变轴; 返回的是这个字号下的像素值 (x 字高、`0` 的前进宽度、大写字高、`水` 的前进宽度),
  哪项是 `None` 就退回老的近似 (`ex` / `ch` 0.5em、`cap` 0.7em、`ic` 1em). 宿主自己缓存. 给量度要用到的 `font-style`、`font-weight`、`font-width`、`font-variation-settings` 因此和
  `font-family`、`font-size` 一样先算 (属性表里 `early = true`); 字体属性里的 `em` 这类单位照 WPT (`using-font-relative-units-in-font-properties.html`) 按父元素的字号算.
- 动画: `set_time(毫秒)` 给文档时间轴的现在 (只往前走: 比现在早的、不是有限数的都不理, `time()` 还是原来的; 宿主的时钟要单调) (还没发版, 见 [incremental.md](incremental.md)「跑着的 CSS 动画」), `time()` 读回; `needs_tick()` (有没有在跑的动画, 宿主据此出帧);
  `take_events() -> Vec<AnimationEvent>` (animationstart / iteration / end / cancel, transitionrun / start / end / cancel; 元素、伪元素、名字或属性名、经过的秒数), 宿主每帧重算后取走, 发给 JS.
  `AnimationEvent::pseudo: Option<Pseudo>` (2026-11-20, 还没发版): `::before` / `::after` 上的动画和过渡的事件是 `Some`, 元素自己的是 `None`; 宿主照样把事件发给元素,
  `event.pseudoElement` 填 `Pseudo::selector()` (`"::before"`), `None` 填空串. 这两个伪元素的动画值在 `pseudo_style` 里 ([incremental.md](incremental.md)「伪元素」).

### `@container` (2026-11-21 起, 还没发版)

样式要排版的结果, 排版要样式, 所以分轮:

1. `restyle` 里规则的选择器匹配之后求它的 `@container` 条件 (嵌套的每一层都要成立; 一层里逗号分开的几个条件有一个成立就行).
   一个条件的查询容器: 从元素的父往上 (伪元素从它的元素自己开始) 第一个名字对得上、`container-type` 支持条件里用到的尺寸特性的祖先
   (`inline-size` 容器只答行内方向: `inline-size`, 横排的 `width`, 竖排的 `height`; 没有查询只有名字的条件只要找到就成立). 找到了问 `Host::container_size`,
   按 css-conditional-5 的三值逻辑求 (`not`、`and`、`or` 照「不知道」走). 下面这些时候尺寸特性是「不知道」: 尺寸是 `None` (还没排过);
   容器没有盒子或尺寸包含对它不起作用 (`display: none` / `contents`、非原子的行内盒、`display: table` / `inline-table`、ruby、表格的内部盒, 表格标题除外).
   长度按容器的字号和行高换算 (`em`、`lh`), `sibling-index()` / `sibling-count()` 按容器元素数 (2026-11-22; 以前上下文里没有兄弟信息, 当成 1, WPT
   `sibling-function-container-query-invalidation.html` 的 100px 容器误匹配). 找不到容器也是「不知道」. 查询里有认不出的部分 (`<general-enclosed>`) 时整个查询是「不知道」, 不按三值逻辑往上算
   (WPT `query-evaluation.html`: `((width) or (unknown))` 不成立). 匹配的预算见 [stability.md](stability.md)「匹配的步数怎么数」.
2. 容器单位 (`cqw`、`cqh`、`cqi`、`cqb`、`cqmin`、`cqmax`) 照同一个规则按轴找最近的尺寸容器 (不看名字), 找不到或尺寸是「不知道」时用小视口 (就是视口) 的那一边.
   一个元素一次层叠里每个轴只找一次.
3. 上面问过尺寸的每个容器记下问到的尺寸 (每个元素按容器去重; 总数上限 `WATCHED_CONTAINERS`).
4. 宿主排版.
5. 宿主调 `containers_changed(&host) -> bool`: acss 对每个记下的容器重新问尺寸, 尺寸变了的把它的子树标成重新匹配 (条件翻没翻都标, 简单、保守), 离开文档的删掉. 返回有没有东西要重算.
6. 返回真就再 `restyle`、再排版, 最多 `Engine::CONTAINER_ROUNDS` (8) 轮. 容器自己的 `container-type`、`container-name`、书写方向、字号、行高、`display` 或有效缩放变了时,
   它的孩子在同一次重算里重新匹配, 不用等宿主.

收敛靠尺寸容器的包含 (`container-type` 不是 `normal` 的元素, 它的尺寸不取决于后代): 宿主的排版要守这一条. 守不住时 (blitz 的 taffy 现在没有尺寸包含) 宿主要自己防回环,
blitz 的做法见 [stability.md](stability.md)「`@container` 的轮」.

blitz-dom (阶段 6 第三轮, `ACSS_LAYOUT=1`): `Facts::container_size` 给 taffy 上一次排版的内容框; `resolve` 排完版调 `containers_changed`, 返回真就重算、按改动清单标排版、
再排一次. 只开影子模式时只调 `containers_changed`, 下一次重算看到新的尺寸, 不多排版 (排版用的是 stylo 的样式, servo 模式的 stylo 没有 `@container`).
servo 模式的 stylo 解析时就把 `@container` 规则丢了, 影子模式交给 acss 的又是 stylo 序列化出来的表, 所以 blitz 记下每张作者表解析前的原文
(`webkit_compat` 之后, 和交给 stylo 的一样), `ACSS_LAYOUT` / `ACSS_ANSWER` 下把原文交给 acss; 被 CSSOM 改过的表退回序列化 (这时 `@container` 又看不到了).
只开 `ACSS_SHADOW` 时照旧给序列化, 和 stylo 比的是同一份规则.

## 查询

| 调用 | 用在 |
| --- | --- |
| `computed_value(node, 伪元素, 属性名) -> Option<String>`、`computed_values(node, 伪元素)` (一次全部)、`custom_property(node, 名字)` | `getComputedStyle`. 给的是计算值的序列化; 要排版结果的那些 (`width`、`height`、margin、padding、inset、`transform` 的矩阵…) 仍由宿主拿排版结果盖掉 |
| `matched_rules(node, 伪元素)` | DevTools 的 `getMatchedStylesForNode` (现在返回空): 每条命中规则的表、位置、选择器文字、特异性、来源. 命中列表里本来就有 |
| `value_source(&host, node, 伪元素, 长写名) -> Option<ValueSource>` (0.0.3 起) | 影子模式给差异分类, 以后也给 DevTools: 这个长写的值是谁给的. `Rule` 带表的 id、来源 (UA / 用户 / 作者)、是不是 `!important`、选择器文字 (单个复合选择器, 嵌套规则里是带 `&` 的原文)、声明的值 (指定值的序列化, 带 `var()` 的就是 `var(…)` 原文) 和外面套着的条件 (由外到内: `Media(查询文字)`、`Supports(条件原文)`、`Layer(名字, 匿名层是 None)`、`Scope`); 别的是 `Inline { important }`、`Hints`、`Animation` (动画层, 现在只有 `sample_animation` 的关键帧会有, 0.0.6 起)、`Inherited` (没有声明, 属性可继承, 有父元素)、`Initial`. 逻辑属性按元素的书写方向换成物理属性再查; 简写、自定义属性和不认识的名字给 `None`. 是在真正的层叠里记下最后胜出的那条 (经过 `revert` / `revert-layer` / `revert-rule` 往下找之后的那条), 不是另算一遍; 要的时候对这一个元素重新层叠一次, 平时的重算不记, 也不变慢 (2026-11-19, Mac release, 3754 个元素的页整页重算 40 次取最小: 改前 20.8 ms 左右, 改后 20.5 ms 左右, 在噪声里). 不管的: 层叠之后的修正 (`display` 的块化、`overflow` 的配对、`text-align: match-parent` 等) 改了值时仍报原来那条声明; 值经 `var()` 来时只报用 `var()` 的那条, 不追自定义属性是谁给的 |
| `sample_animation(&host, node, &Sample, 读哪个属性) -> Option<String>` (还没发版) | 阶段 5 的裁判 (`tests/wpt_interpolation.rs`), 以后真正的动画也走同一套插值: 在元素现在的样式上采样一个效果 (`Sample`: 属性、起止关键帧 `Keyframe::Value(文字)` / `Neutral`、各自的 `Composite`、`Driver` 是 CSS 动画 / Web Animations / CSS 过渡 (带 `all`、`allow_discrete`)、进度) 在进度处的值, 返回 `读哪个属性` (长写或简写) 的计算值, 不留状态. 做法见 [incremental.md](incremental.md)「动画和过渡」的「现在做到的」. 自定义属性现在给 `None` |
| `supports(条件)`、`supports_declaration(名字, 值)` | `CSS.supports`、`@supports`. 两个参数的那种照 `css_supports_declaration` (见上「`el.style` 也是 acss 的」) |
| `media_matches(文字)` | `matchMedia` |
| `parse_color(文字) -> Option<[f64; 4]>` (自由函数, 2026-11-22, 还没发版)、`parse_transform(文字) -> 矩阵` (还没有) | canvas 的 `fillStyle` / `strokeStyle`、DOMMatrix. 颜色是 sRGB 的 r、g、b、a, 各夹到 0 到 1. `currentcolor` 当不透明的黑 (libacde 现在用 stylo 也是对黑解析); 系统颜色和 `light-dark()` 取浅色那一支, 等于 `color-scheme: normal` 的元素 |
| `matches(node, 选择器)`、`closest`、`query_first(根, 选择器)`、`query_all` | 选择器 API. 解析结果按文字缓存 (现在每次调用都重新解析) |

## 计算值的类型归谁

归 acss (`acss::values::computed`). 是普通的数据类型, 照使用方的用法设计:

- 长度是 `f32` 的 CSS 像素. 「长度或百分比」只有一种用法: `resolve(基准)`; 绝大多数 `calc()` 化简成「像素 + 百分比」两个数, 化不掉的
  (`min()` / `max()` / `clamp()` 里混着百分比) 才留一棵树.
- 颜色给 `to_srgb(current_color)`; 使用方不用认颜色空间.
- 变换给 `to_matrix(参考框)`.
- 不会出现 NaN 和无穷 ([stability.md](stability.md)).
- 化不掉的「长度或百分比」(`ComputedLp::Mixed`、`ComputedLp::Tree`) 带着算它的属性的范围 (`Range`, 2026-11-20): 不收负值的属性 `resolve` 夹到 0 (使用值上的范围检查),
  序列化不受影响. `ComputedLp::zoomed(缩放)` 只乘长度部分, 给要乘有效缩放的使用方 (taffy 拿的是句柄, 要一份乘好的副本).
- `zoom` 不改别的长度的计算值; 使用值要乘元素的有效缩放 `ComputedStyle::effective_zoom()` (祖先 `zoom` 的乘积, 2026-11-20), 见「阶段 6」的「要 acss 补的」.
- 名字类的 (网格线名、动画名、字体族、计数器名) 是共享的字符串, 不是原子.
- `display` 的 `Inside` 多了 `WebkitBox` (2026-11-20, 还没发版): `-webkit-box` / `-webkit-inline-box` 照 Chrome 和 Firefox 解析、写回 (钉住的 Chrome 157 读出 `-webkit-box`, 绝对定位或浮动的 `-webkit-inline-box` 读出 `-webkit-box`); 它的孩子不 blockify (Chrome 157 实测孩子的 `span` 读出 `inline`).
  宿主排版要把它当旧式弹性盒 (`-webkit-box-orient` 等), 竖排加 `-webkit-line-clamp` 时照 blitz `webkit_compat` 现在的做法. 对 `Inside` 穷举 `match` 的宿主代码要加这一支, 所以接它的那一版 acss 要升版本号.
- 尺寸 (`width` / `height`、`min-*`、`max-*` 和逻辑的那些、`flex-basis` 里的尺寸) 的 `SizeOf` 多了 `CalcSize(Box<CalcSize>)` (2026-11-19, css-sizing-4 的
  `calc-size()`, 也是 `interpolate-size: allow-keywords` 下关键字和长度插值的中间值). 对 `SizeOf` 穷举 `match` 的宿主代码要加这一支, 所以接它的那一版
  acss 要升版本号. 宿主要做的 (照 css-sizing-4「Resolving calc-size()」):
  - 除了算出尺寸本身, 这个值**当作它的基准**用: 基准是关键字 (`auto`、`min-content`、`max-content`、`fit-content`、`fit-content(…)`、`stretch`,
    `flex-basis` 还有 `content`) 时就当作那个关键字 (比如 `calc-size(auto, …)` 在排版的分支上就是 `auto`); 基准是一个长度百分比时当作
    `calc(那个值)` (定不定看它自己); 基准是 `any` 时是确定的尺寸; 基准是嵌套的 `calc-size()` 时照里面那个.
  - 算尺寸用 `CalcSize::resolve(基准的尺寸, 百分比的基准)`: 宿主只为关键字基准 (`Basis::Keyword` / `Basis::FitContentFn`) 回答「这个关键字在这里的尺寸」
    (排版算出来的, 比如 `auto` 的宽、内容的 `min-content`), 嵌套的和长度的基准 acss 自己算; 计算式里的百分比在百分比基准不确定时 (传 `None`) 当 `0px`,
    长度基准里的百分比不确定时 `resolve` 给 `None`, 宿主照那个百分比平常的规矩处理 (比如当 `auto`). 结果是像素, 再照平常的 `min-*` / `max-*` 夹.
  - 固有尺寸贡献 (intrinsic size contribution) 也用 `resolve` 的结果.
  - `CalcSize::size_free()` (2026-11-21): 计算式消掉系数正好是 0 的 `size` 之后 (`size` 总是有限的长度, 所以 `0 * size` 是 `0px`) 不再依赖基准的尺寸时,
    给出那个计算式 (基准是长度百分比的先代进去), 否则 `None`. 这时值就是这个长度百分比 (非负), 基准不影响结果. `interpolate-size` 动画的两端
    (`calc-size(auto, 10px + (0 * size))`)、`calc-size(any, …)`、`calc-size(50%, size * 0.5)` 都是这种. blitz 的 acss_taffy 现在只能这样接: taffy 拿不到
    基准的尺寸, 依赖 `size` 的照基准的关键字排 (WPT `interpolate-size-*` 的中间点还不对).

acss 不依赖 taffy、parley、peniko. 转换放在 blitz 那边: 现在的 stylo_taffy 换成对着 acss 类型的一个 crate (给 `&ComputedStyle` 实现 taffy 的那几个
style trait, taffy 是懒读的, 不存 `taffy::Style`), `stylo_to_parley`、`stylo_to_kurbo` 和 blitz-paint 里的读法同样改. 化不掉的 `calc()` 交给 taffy 的
办法 (不透明指针 + 回调) 是 blitz 那边的事.

## 对账和重建

元素表是一份拷贝, 漏报一次通知它就和宿主的 DOM 不一样了, 而且整页重算也救不回来 (重算用的就是错的数据). 所以:

- `audit(&host) -> Audit`: 宿主列出它全部活着的元素 (`Host::elements`, 含没进文档的), 对每个给出事实 (`Host::element`: 上面规则下的父、兄弟、首末子,
  命名空间和标签、id、class、属性名、状态位、文字个数), 和元素表逐项比; 两边谁多出来的元素也算. 结果是比了几个元素、差异数、按项分的计数和前
  64 个例子. 只读.
- `rebuild(&host)`: 同一遍走法, 以宿主为准重建元素表和倒排表, 所有元素标成要算. acdert 的 `repair_after_panic` 之后调它 (panic 可能发生在改动的
  半中间); acss 自己发现不变量坏了也走它 ([stability.md](stability.md)「出错怎么办」).
- 调试构建和 WPT 运行时, 每次 `restyle` 之前先 `audit`, 有差异就记进结果. 「差异数为 0」是接入阶段的验收条件 ([roadmap.md](roadmap.md) 阶段 2).

## 影子模式

迁移期间 blitz-dom 有一个开关: stylo 照常算样式、驱动排版, acss 在旁边收同样的通知、算同样的元素, 不被排版和绘制用. 每次重算后对每个元素、
每个属性比两边引擎给的计算值的字符串 (blitz-dom 的 `resolved_style_value` 对 acss 的 `computed_value`, 都不经过 JS 那层), 差异计数、列出来. 这是 [verification.md](verification.md) 里「stylo」那个裁判的做法: 不动使用方就能在
真实页面上比两个引擎. 两边的值都一样之后再换使用方 (阶段 6), 那时出的差异多半来自转换的那层.

**现在的做法** (blitz `main` 本地 `5d393ffbf` 起, 特性 `acss`, 环境变量 `ACSS_SHADOW=1`): 每次 stylo 重算之后 (`ACSS_SHADOW_INTERVAL_MS` 可以限成每个文档最多多久一次, 默认每次都比),
把文档的 UA 和作者样式表 (按 stylo 序列化出来的文字, 按树序, 带 media 和 disabled)、每个元素的 `style` 属性 (stylo 序列化的声明块)、呈现提示 (blitz 给 stylo 合成的那些声明, 序列化后经 `set_hints` 给) 和设备 (视口、设备像素比、
配色方案、print) 交给 acss, acss 整页重算, 然后对两边都有样式的元素, 逐个比 acss 属性表里的属性: acss 的 `ComputedStyle::longhand_css` 对 stylo 的
`computed_value_to_string` (解析后的计算值, 不用排版结果). 用 stylo 序列化的文字而不是原始文字, 是为了让 CSSOM 改过的表和 `<link>` 取来的表走同一条路. 有一处例外: 一个声明块里某个带 `var()` 的简写的长写被后面的声明盖掉一个时,
stylo 把这个简写的其余长写都写成空值 (`font-size: ;`), 所以样式规则 (含 `@media`、`@supports`、`@container`、`@layer`、`@starting-style` 和嵌套里的) 和内联样式由 blitz
自己按块写: 在这种简写处切开, 切开的几段仍由 stylo 写 (简写照样写回简写, acss 的简写解析也在比的范围里), 这种简写写回它的原文;
代价是 stylo 解析时丢掉的东西 acss 也看不到, 所以影子模式只说明「同样的输入, 两个引擎算得一样不一样」. 后果要记住 (2026-11-19 踩过): stylo 不认的规则和声明两边都没有, 「没有差异」可能是空的. `@scope` 在 servo 模式的 stylo 里默认关着, 做完 `@scope` 后第一轮对照因此什么也没比;
现在影子模式会打开 stylo 的 `layout.css.at-scope.enabled`. acss 有而 stylo 没有的 (`revert-rule`、带类型的 `attr()` …) 影子模式验不了, 只能靠 WPT 裁判和单元测试. 给新功能写影子模式的测试时要同时断言 acss 算出的值, 不能只断言没有差异. 差异按属性计数, 按可能的原因分桶: 不是 HTML 元素
(2026-11-18 之前 acss 没有 `@namespace`, UA 表里 `svg|` 的规则丢了、HTML 的规则也配到 SVG 元素上; 现在有了)、怪异模式、stylo 的字号量化、`-moz-` 和 `-webkit-` 的写法 (见 [roadmap.md](roadmap.md)
「阶段 3: 影子模式里列出的差异」)、有 acss 没加载的 `@import`、其余算「说不清」. stylo 问不到的属性 (servo 模式没有 `writing-mode`) 单独计数.
每个文档里每种不同的 (属性, acss 的值, stylo 的值) 第一次出现时写一条警告 (最多 200 条, 字号量化的不写), 文档销毁时写一行总数 (含单次比的最多元素数);
`ACSS_SHADOW_LOG=文件` 时这些行也追加到文件里.
不开 `ACSS_SHADOW` 时重算前只调 `maintain` (阶段 2 的接入不付层叠的代价).

比字符串有比不到的地方, 换使用方时要另外留意: 序列化会抹掉细微的差别 (颜色按 8 位、小数按有限位数); stylo 没有的属性没得比
(`accent-color`、`field-sizing`…), 它们只有 WPT 和 Chrome 两个裁判.

## 阶段 6: 使用方读什么

2026-11-20 读 blitz `8a116ce18` (`AC/blitz` main, 依赖 acss 0.0.8) 和 libacde `005eb99c` 的 `src/`. 数的是对 stylo 计算值的读 (样式结构的字段、`clone_*()`、经辅助函数的),
测试代码和 `acss_sync*` 不算; 次数误差一成左右, 属性名逐个对过 stylo 0.22 servo 模式生成的属性表, 抽查了 `layout/list.rs`、`render/border.rs`、`node/scrollbar.rs`.
使用方都不写计算值 (没有 `set_*` / `mutate_*`), 只往 stylo 里写指定值 (呈现提示、`style` 属性、CSSOM).

| | 使用方 | 在哪 |
| --- | --- | --- |
| A | taffy 的转换 | blitz `packages/stylo_taffy` |
| B | 排版和建盒 | blitz-dom `layout/**` (除 `inline/`)、`node/` 里排版用的、`font_metrics.rs`、`scrolling.rs` |
| B2 | parley 的文字 | blitz-dom `stylo_to_parley.rs`、`layout/inline/**` |
| C | `getComputedStyle` | blitz-dom `resolved_style.rs` (`cssom.rs` 不读计算值) |
| D | blitz-dom 其他 | `stylo.rs`、`document.rs`、`stylo_to_kurbo.rs`、`node/serialize.rs` (SVG 交给 usvg)、`node/scrollbar.rs`、命中测试 |
| E | 绘制 | blitz `packages/blitz-paint` |
| F | libacde | `src/render` 里直接读的 (另经 C 的字符串读 `overflow`、`cursor`、`white-space-collapse` 和整份 `getComputedStyle`) |

| 使用方 | 读的属性 | acss 一样 | 形状不同 | acss 没有 |
| --- | --- | --- | --- | --- |
| A | 72 | 45 | 27 | 0 |
| B | 69 | 58 | 10 | 1 |
| B2 | 35 | 31 | 2 | 2 |
| C | 16, 另有通用的一条路: 每个长写都经 `computed_value_to_string` | 10 | 6 | 0 |
| D | 42 | 37 | 5 | 0 |
| E | 71 | 59 | 12 | 0 |
| F | 4 | 3 | 1 | 0 |
| 去重合计 | 185 (183 个 CSS 长写, 加 stylo 的两个内部字段) | 149 | 34 | 2 |

「一样」是 acss 算了同样的信息, 换的时候只改类型名和枚举名 (长度是 `f32` 像素和 `ComputedLp`, 颜色 `to_srgb`); 「形状不同」是 acss 算了, 但使用方要多做一步;
「没有」是 acss 不给. 183 个 CSS 长写 acss 都算了 (stylo 的 `mask-position-x` / `-y` 在 acss 里 2026-11-23 之前合成一个 `mask-position`, 算在形状不同里; 之后照 Chrome 是 `-webkit-mask-position-x` / `-y` 两个长写, 只差名字).
**只有 A 的这一栏由裁判验过** (下「排版的影子裁判」); B 到 F 是读两边类型名做的第一遍判断, 没逐个比 (`content`、`filter`、`box-shadow`、`transform`、`font-family` 这些都标了「一样」, 没验), 换到哪个使用方时由那一步的裁判核对. 阶段 2 时估的「约 205 个属性」含 C 的通用路径, 显式读的是这 183 个. 没有使用方读的: `counter-*`、`quotes`、`text-shadow`、`user-select`、
`mix-blend-mode`、`border-image-*`、`transition-*` / `animation-*` (stylo 自己的动画用)、`cursor` (只经 F 的字符串).

形状不同的几类:

- 对齐 (`align-*`、`justify-*` 共 6 个): acss 存词 (`AlignValue { overflow, value }`), stylo 存 `AlignFlags` 位; `flex-start` / `flex-end` acss 算成 `flow-start` / `flow-end`
  (排版那层当 `FLEX_START` / `FLEX_END`); `justify-items: legacy` acss 在层叠里按父元素解开了.
- `will-change`: acss 存属性名, stylo 存算好的位. 使用方照 css-will-change-1 自己从名字推 (哪些属性的非初始值会让盒子成为包含块).
- 网格: `grid-template-*` acss 的 `[名字]` 项夹在轨道中间, stylo 是轨道表加 (轨道数 + 1) 组线名; `grid-template-areas` acss 存格子的行, stylo 存算好的命名区域;
  `grid-auto-*` 的初值 acss 是 `[auto]`, stylo 是空表 (taffy 里一样: 空表就是重复 `auto`).
- 尺寸 (`width` / `height`、`min-*`、`max-*`、`flex-basis` 共 7 个) 多一支 `SizeOf::CalcSize` (上面「计算值的类型归谁」). 它们和 `padding-*`、`gap` 一起还有一处:
  **`calc()` 化不掉时 (`ComputedLp::Mixed` / `Tree`), acss 的计算值不记得这个属性不收负值**, 解出来是负的照给; stylo 的 `CalcLengthPercentage` 带 `clamping_mode`, 夹到 0
  (css-values-4 的范围检查: 计算值化不掉的, 在使用值上夹). 见下「要 acss 补的」.
- `display`: acss 是 `Pair { outside, inside, list_item }` / `Internal` / `Contents` / `None`, stylo 是内外两段位; stylo 的 `table-caption` 是「外 caption、内 flow」,
  acss 是 `Internal(TableCaption)`.
- 图和形状: `background-image`、`mask-image`、`list-style-image` 里的渐变和 `clip-path` 的形状都是 acss 自己的模型, blitz-paint 的 `gradient.rs`、`render/clip_path.rs` 要照着改写.
- `outline-color` 多一个 `auto`; `mask-position` stylo 拆成 `mask-position-x` / `-y`, acss (2026-11-23 起) 照 Chrome 拆成 `-webkit-mask-position-x` / `-y`, 名字不同; `text-align` 的 `-webkit-*` 对 stylo 的 `-moz-*`.

acss 没有的两个不是 CSS 属性: stylo 的 `-x-lang` (B 的 `text-transform`、B2 给 parley 的语言) 由宿主按 `lang` 属性给, acss 不放进计算值; `original-display` (块化之前的 display,
B2 用来认行内块) acss 不留.

每个属性 (格里是读的次数; C 列只算显式读的):

| 属性 | A | B | B2 | C | D | E | F | acss |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `align-content` | 4 | 1 |  |  |  |  |  | 形不同: 对齐: 词对位 |
| `align-items` | 3 |  |  |  |  |  |  | 形不同: 对齐: 词对位 |
| `align-self` | 5 |  |  |  |  |  |  | 形不同: 对齐: 词对位 |
| `alignment-baseline` | 1 |  | 1 |  |  |  |  | 同 |
| `appearance` |  | 3 |  |  |  |  |  | 同 |
| `aspect-ratio` | 2 |  |  | 1 |  |  |  | 同 |
| `backdrop-filter` | 2 |  |  |  |  | 1 |  | 同 |
| `background-attachment` |  |  |  |  |  | 1 |  | 同 |
| `background-clip` |  |  |  |  |  | 2 |  | 同 |
| `background-color` |  | 1 |  |  |  | 5 |  | 同 |
| `background-image` |  | 1 |  |  | 1 | 3 |  | 形不同: 渐变和图是 acss 自己的模型 |
| `background-origin` |  |  |  |  |  | 1 |  | 同 |
| `background-position-x` |  |  |  |  |  | 1 |  | 同 |
| `background-position-y` |  |  |  |  |  | 1 |  | 同 |
| `background-repeat` |  |  |  |  |  | 1 |  | 同 |
| `background-size` |  |  |  |  |  | 1 |  | 同 |
| `baseline-shift` | 1 |  | 1 |  |  |  |  | 同 |
| `baseline-source` |  |  | 1 |  |  |  |  | 同 |
| `border-bottom-color` |  |  |  |  |  | 2 |  | 同 |
| `border-bottom-left-radius` |  | 1 |  |  |  | 2 |  | 同 |
| `border-bottom-right-radius` |  | 1 |  |  |  | 2 |  | 同 |
| `border-bottom-style` | 2 | 2 |  |  |  | 4 |  | 同 |
| `border-bottom-width` | 2 | 2 |  |  |  | 1 |  | 同 |
| `border-collapse` |  | 1 |  |  |  |  |  | 同 |
| `border-left-color` |  |  |  |  |  | 2 |  | 同 |
| `border-left-style` | 2 | 2 |  |  |  | 4 |  | 同 |
| `border-left-width` | 2 | 2 |  |  |  | 1 |  | 同 |
| `border-right-color` |  |  |  |  |  | 2 |  | 同 |
| `border-right-style` | 2 | 2 |  |  |  | 4 |  | 同 |
| `border-right-width` | 2 | 2 |  |  |  | 1 |  | 同 |
| `border-spacing` |  | 1 |  |  |  |  |  | 同 |
| `border-top-color` |  |  |  |  |  | 3 |  | 同 |
| `border-top-left-radius` |  | 1 |  |  |  | 2 |  | 同 |
| `border-top-right-radius` |  | 1 |  |  |  | 2 |  | 同 |
| `border-top-style` | 2 | 2 |  |  |  | 5 |  | 同 |
| `border-top-width` | 2 | 2 |  |  |  | 1 |  | 同 |
| `bottom` | 1 |  |  | 2 |  |  |  | 同 |
| `box-shadow` |  |  |  |  |  | 2 |  | 同 |
| `box-sizing` | 3 |  |  | 1 |  |  |  | 同 |
| `caret-color` |  |  |  |  |  | 1 |  | 同 |
| `clear` | 2 |  |  |  |  |  |  | 同 |
| `clip` |  |  |  |  |  | 1 |  | 同 |
| `clip-path` |  | 1 |  |  |  | 1 |  | 形不同: 形状是 acss 自己的模型 |
| `color` |  | 1 |  |  | 6 | 18 |  | 同 |
| `column-gap` | 3 |  |  |  |  |  |  | 形不同: calc 不带夹取 |
| `column-span` |  | 2 |  |  |  |  |  | 同 |
| `contain` | 3 | 3 | 1 |  |  | 1 |  | 同 |
| `container-type` | 1 |  |  |  |  |  |  | 同 |
| `content` |  | 3 |  |  |  |  |  | 同 |
| `cx` |  |  |  |  | 2 |  |  | 同 |
| `cy` |  |  |  |  | 2 |  |  | 同 |
| `direction` | 4 | 3 | 1 |  |  | 1 |  | 同 |
| `display` | 8 | 14 | 1 | 2 | 1 | 4 | 4 | 形不同: 外/内/内部三种, 没有 stylo 的 inside()/outside() 位 |
| `fill` |  |  |  |  | 2 |  |  | 同 |
| `fill-opacity` |  |  |  |  | 1 |  |  | 同 |
| `fill-rule` |  |  |  |  | 1 |  |  | 同 |
| `filter` | 2 | 1 |  |  |  | 1 |  | 同 |
| `flex-basis` | 2 |  |  |  |  |  |  | 形不同: `calc-size()` 分支; calc 不带夹取 |
| `flex-direction` | 5 | 1 |  |  |  |  |  | 同 |
| `flex-grow` | 2 |  |  |  |  |  |  | 同 |
| `flex-line-count` | 2 |  |  |  |  |  |  | 同 |
| `flex-shrink` | 2 |  |  |  |  |  |  | 同 |
| `flex-wrap` | 2 |  |  |  |  |  |  | 同 |
| `float` | 2 | 6 | 1 |  |  |  |  | 同 |
| `font-family` |  | 1 | 1 |  | 1 |  |  | 同 |
| `font-feature-settings` |  |  | 1 |  |  |  |  | 同 |
| `font-size` |  | 2 | 2 |  | 2 |  |  | 同 |
| `font-style` |  | 1 | 1 |  | 1 |  |  | 同 |
| `font-variant-caps` |  |  | 1 |  |  |  |  | 同 |
| `font-variant-east-asian` |  |  | 1 |  |  |  |  | 同 |
| `font-variant-ligatures` |  |  | 1 |  |  |  |  | 同 |
| `font-variant-numeric` |  |  | 1 |  |  |  |  | 同 |
| `font-variant-position` |  |  | 1 |  |  |  |  | 同 |
| `font-variation-settings` |  | 1 | 1 |  |  |  |  | 同 |
| `font-weight` |  | 1 | 1 |  | 1 |  |  | 同 |
| `font-width` |  | 1 | 1 |  |  |  |  | 同 |
| `grid-auto-columns` | 2 |  |  |  |  |  |  | 形不同: 初值 `[auto]` 对 `[]` |
| `grid-auto-flow` | 2 |  |  |  |  |  |  | 同 |
| `grid-auto-rows` | 2 |  |  |  |  |  |  | 形不同: 初值 `[auto]` 对 `[]` |
| `grid-column-end` | 2 |  |  |  |  |  |  | 同 |
| `grid-column-start` | 2 |  |  |  |  |  |  | 同 |
| `grid-row-end` | 2 |  |  |  |  |  |  | 同 |
| `grid-row-start` | 2 |  |  |  |  |  |  | 同 |
| `grid-template-areas` | 4 |  |  | 1 |  |  |  | 形不同: 格子的行, 区域要现算 |
| `grid-template-columns` | 3 |  |  | 2 |  |  |  | 形不同: 名字项夹在轨道中间 |
| `grid-template-rows` | 3 |  |  | 2 |  |  |  | 形不同: 名字项夹在轨道中间 |
| `height` | 2 | 1 |  |  | 1 |  |  | 形不同: `calc-size()` 分支; calc 不带夹取 |
| `image-rendering` |  |  |  |  |  | 2 |  | 同 |
| `isolation` |  | 1 |  |  |  |  |  | 同 |
| `justify-content` | 3 |  |  |  |  |  |  | 形不同: 对齐: 词对位 |
| `justify-items` | 3 |  |  |  |  |  |  | 形不同: 对齐: 词对位; `legacy` 已按父解开 |
| `justify-self` | 4 |  |  |  |  |  |  | 形不同: 对齐: 词对位 |
| `left` | 1 |  |  | 2 |  |  |  | 同 |
| `letter-spacing` |  | 2 | 1 |  |  |  |  | 同 |
| `line-break` |  | 2 | 1 |  |  |  |  | 同 |
| `line-height` |  | 2 | 2 |  |  |  |  | 同 |
| `list-style-image` |  | 3 |  |  |  |  |  | 形不同: 渐变和图是 acss 自己的模型 |
| `list-style-position` |  | 3 |  |  |  |  |  | 同 |
| `list-style-type` |  | 3 |  |  |  |  |  | 同 |
| `margin-bottom` | 2 |  |  |  |  |  |  | 同 |
| `margin-left` | 2 | 1 |  |  |  | 1 |  | 同 |
| `margin-right` | 2 | 1 |  |  |  | 1 |  | 同 |
| `margin-top` | 2 |  |  |  |  |  |  | 同 |
| `mask-clip` |  |  |  |  |  | 1 |  | 同 |
| `mask-composite` |  |  |  |  |  | 1 |  | 同 |
| `mask-image` |  | 2 |  |  | 1 | 3 |  | 形不同: 渐变和图是 acss 自己的模型 |
| `mask-mode` |  |  |  |  |  | 1 |  | 同 |
| `mask-origin` |  |  |  |  |  | 1 |  | 同 |
| `mask-position-x` |  |  |  |  |  | 1 |  | 形不同: acss 2026-11-23 前是一个长写 `mask-position`, 之后是 `-webkit-mask-position-x` |
| `mask-position-y` |  |  |  |  |  | 1 |  | 形不同: acss 2026-11-23 前是一个长写 `mask-position`, 之后是 `-webkit-mask-position-y` |
| `mask-repeat` |  |  |  |  |  | 1 |  | 同 |
| `mask-size` |  |  |  |  |  | 1 |  | 同 |
| `mask-type` |  |  |  |  | 1 |  |  | 同 |
| `max-height` | 2 |  |  |  |  |  |  | 形不同: `calc-size()` 分支; calc 不带夹取 |
| `max-width` | 2 |  |  |  |  |  |  | 形不同: `calc-size()` 分支; calc 不带夹取 |
| `min-height` | 2 |  |  | 1 |  |  |  | 形不同: `calc-size()` 分支; calc 不带夹取 |
| `min-width` | 2 |  |  | 1 |  |  |  | 形不同: `calc-size()` 分支; calc 不带夹取 |
| `object-fit` |  |  |  |  |  | 3 |  | 同 |
| `object-position` |  |  |  |  |  | 3 |  | 同 |
| `opacity` |  | 2 |  |  | 1 | 4 | 1 | 同 |
| `order` |  | 5 |  |  |  |  |  | 同 |
| `original-display` |  |  | 1 |  |  |  |  | 无: 块化之前的 display, acss 不留 |
| `outline-color` |  |  |  |  |  | 1 |  | 形不同: 多一个 `auto` |
| `outline-offset` |  |  |  |  |  | 1 |  | 同 |
| `outline-style` |  |  |  |  |  | 1 |  | 同 |
| `outline-width` |  |  |  |  |  | 1 |  | 同 |
| `overflow-wrap` |  | 2 | 1 |  |  |  |  | 同 |
| `overflow-x` | 2 | 3 |  |  | 1 | 3 |  | 同 |
| `overflow-y` | 2 | 1 |  |  | 1 | 2 |  | 同 |
| `padding-bottom` | 3 |  |  |  |  | 1 |  | 形不同: calc 不带夹取 |
| `padding-left` | 3 | 1 |  |  |  | 1 |  | 形不同: calc 不带夹取 |
| `padding-right` | 3 | 1 |  |  |  | 1 |  | 形不同: calc 不带夹取 |
| `padding-top` | 3 |  |  |  |  | 1 |  | 形不同: calc 不带夹取 |
| `perspective` | 1 |  |  |  |  |  |  | 同 |
| `perspective-origin` |  |  |  | 1 |  |  |  | 同 |
| `pointer-events` |  |  |  |  | 2 |  |  | 同 |
| `position` | 5 | 15 | 1 | 1 | 1 | 1 | 2 | 同 |
| `r` |  |  |  |  | 2 |  |  | 同 |
| `right` | 1 |  |  | 2 |  |  |  | 同 |
| `rotate` | 1 | 1 |  |  | 1 |  |  | 同 |
| `row-gap` | 3 |  |  |  |  |  |  | 形不同: calc 不带夹取 |
| `rx` |  |  |  |  | 1 |  |  | 同 |
| `ry` |  |  |  |  | 1 |  |  | 同 |
| `scale` | 1 | 1 |  |  | 1 |  |  | 同 |
| `scroll-behavior` |  | 1 |  |  |  |  |  | 同 |
| `scrollbar-color` |  |  |  |  | 1 |  |  | 同 |
| `scrollbar-width` |  |  |  |  | 1 |  |  | 同 |
| `stroke` |  |  |  |  | 2 |  |  | 同 |
| `stroke-dasharray` |  |  |  |  | 1 |  |  | 同 |
| `stroke-dashoffset` |  |  |  |  | 1 |  |  | 同 |
| `stroke-linecap` |  |  |  |  | 1 |  |  | 同 |
| `stroke-linejoin` |  |  |  |  | 1 |  |  | 同 |
| `stroke-miterlimit` |  |  |  |  | 1 |  |  | 同 |
| `stroke-opacity` |  |  |  |  | 1 |  |  | 同 |
| `stroke-width` |  |  |  |  | 1 |  |  | 同 |
| `table-layout` |  | 1 |  |  |  |  |  | 同 |
| `text-align` | 2 | 1 | 1 |  |  | 1 |  | 形不同: `-webkit-*` 对 stylo 的 `-moz-*` |
| `text-align-last` |  |  | 1 |  |  |  |  | 同 |
| `text-decoration-color` |  |  |  |  |  | 1 |  | 同 |
| `text-decoration-inset` |  |  |  |  |  | 1 |  | 同 |
| `text-decoration-line` |  |  |  |  |  | 1 |  | 同 |
| `text-decoration-style` |  |  |  |  |  | 1 |  | 同 |
| `text-decoration-thickness` |  |  |  |  |  | 1 |  | 同 |
| `text-indent` |  |  | 1 |  |  |  |  | 同 |
| `text-overflow` |  |  | 1 |  |  | 1 |  | 同 |
| `text-rendering` |  | 2 |  |  |  |  |  | 同 |
| `text-transform` |  | 3 |  |  |  |  |  | 同 |
| `text-underline-offset` |  |  |  |  |  | 1 |  | 同 |
| `text-underline-position` |  |  |  |  |  | 2 |  | 同 |
| `text-wrap-mode` |  |  | 2 |  |  |  |  | 同 |
| `top` | 1 |  |  | 2 |  |  |  | 同 |
| `transform` | 1 | 1 |  | 1 | 2 |  |  | 同 |
| `transform-origin` |  |  |  | 1 | 1 |  |  | 同 |
| `translate` | 1 | 1 |  |  | 1 |  |  | 同 |
| `unicode-bidi` |  | 3 | 1 |  |  |  |  | 同 |
| `visibility` |  | 2 |  |  | 2 | 1 | 2 | 同 |
| `white-space-collapse` |  | 4 | 2 |  |  |  |  | 同 |
| `width` | 2 |  |  |  | 1 |  |  | 形不同: `calc-size()` 分支; calc 不带夹取 |
| `will-change` | 3 |  |  |  |  |  |  | 形不同: 属性名对位 |
| `word-break` |  | 2 | 1 |  |  |  |  | 同 |
| `word-spacing` |  | 2 | 1 |  |  |  |  | 同 |
| `x` |  |  |  |  | 2 |  |  | 同 |
| `-x-lang` |  | 1 | 1 |  |  |  |  | 无: 元素语言不进计算值, 宿主自己有 |
| `y` |  |  |  |  | 2 |  |  | 同 |
| `z-index` |  | 2 |  |  |  |  |  | 同 |

不是属性的依赖:

- 书写模式: A 的 `writing_mode.rs` 在 stylo 的 `WritingMode` 位上实现轴的映射, B 存在节点上, C 用它把逻辑属性换成物理的. acss 有 `ComputedStyle::axes` (`WritingAxes`).
  blitz 只在开 `writing-mode` 特性时按书写模式转置 (libacde 不开).
- 缩放: stylo 的计算值里长度已经乘了 `zoom`, 排版和绘制直接用, C 和 D 再用 `effective_zoom` 除回去; acss 的计算值不乘 (和 Chrome 一样, [data-model.md](data-model.md)「第二批补的属性」),
  换了之后要在用的地方乘有效缩放 (祖先 `zoom` 的乘积). 值的对比看不出来 (stylo 序列化时除回去了), 排版的裁判看得出来 (`acss-unzoomed`, 见下).
- 字号: B / B2 读 `used_size`, D 读 `computed_size` (根字号); acss 一个数 (`ComputedFontSize::px`), 没有 stylo 的量化 (影子模式的 `stylo-font-quantize`). 字体度量 stylo 经
  `FontMetricsProvider` 问 blitz, acss 经 `Host::font_metrics`, 两边已经是同一套量法.
- 伪元素: `::before` / `::after` 来自 stylo 元素数据的 `pseudos` 数组 (下标 0 是 after, 1 是 before), B 的 `construct.rs` 建匿名块, D 同步它们的样式; acss 是 `pseudo_style`.
  `::placeholder` stylo 按需算 (`lazily_compute_pseudo_element_style`), E 读它的颜色和透明度; acss 是 `pseudo_style_of`. 匿名盒 (`style_for_anonymous`) 对应 `anonymous_style`.
  `::marker` 没用伪元素: 标记由 `<li>` 自己的 `list-style-*` 合成. `::selection` stylo 算了没人读 (绘制用常量色). `::backdrop`、`::file-selector-button` 没用到.
- 生成内容: 只用 `content` 的字符串项; 计数器、`quotes`、`attr()`、`url()` 都没做.
- 影响范围: `RestyleDamage::compute_style_difference` 跑 stylo 生成的逐属性规则, 再调 blitz 的 `compute_layout_damage` (B 的 `damage.rs`: 整个字体结构比一遍、`ptr::eq` 比
  InheritedText); blitz 在同一组位上加了高位 (`CONSTRUCT_BOX` 这些). acss 的改动清单带通用的影响范围, blitz 自己的那层在新旧 `ComputedStyle` 上照写.
- 样式的身份: E 的绘制缓存用 `Arc::ptr_eq(旧样式, 新样式)`; acss 值没变时留着旧的 `Arc` (上「重算和读样式」), 组也是 `Arc`.
- 文字节点没有样式, parley 的样式段来自元素; 没用 stylo 的样式共享.
- 颜色: E 到处用 `resolve_to_absolute(currentcolor)`, acss 是 `to_srgb(current_color)`. 变换: D 的 `stylo_to_kurbo.rs` 和 C 用 stylo 的 `to_transform_3d_matrix`, acss 有 `to_matrix`.
- 设备、`Stylist`、锁、`ElementState`、动画集合、选择器的 trait、快照、遍历都在 D 的 `stylo.rs`, 去掉 stylo 时整块删, 不是换读法.

### taffy::Style 不是唯一的接缝

taffy 排版时读的是 `TaffyStyloStyle` 上 taffy 的样式 trait (懒读); 只有表格 (`table.rs:159`) 用 `to_taffy_style_in` 建 `taffy::Style`. 排版代码还直接调 `stylo_taffy::convert`
(`table.rs`、`inline/layout.rs`、`node.rs` 的 display / position / 按钮的 display), 也直接读 stylo: B 和 B2 的 16 个文件里约 160 行直接读, 经 taffy 包装的约 100 处 (集中在
`layout/mod.rs`、`inline/layout.rs`、`replaced.rs`、`fieldset.rs`). 直接读的是: parley 的文字样式、影响范围、建盒 (display、float、position、伪元素的 `content`、匿名盒)、
表格 (`table-layout`、`border-collapse`、`border-spacing`、缓存下来的边框结构)、列表标记、`text-transform`、书写模式、层叠上下文和绘制顺序、行内盒的边、滚动.
所以 taffy 这条缝只盖住块 / 弹性 / 网格的尺寸、定位和对齐 (A 的 72 个属性), 别的要一处处换.

### 排版的影子裁判

blitz 本地提交 `b6a670108` (新包)、`381524b67` (裁判)、`0e3f654ea` (缩放和浮动) (2026-11-20, 没推). 新包 `packages/acss_taffy` (和 `stylo_taffy` 并排, 只依赖 acss 和 taffy): `TaffyAcssStyle` 在 acss 的 `ComputedStyle` 上实现 taffy 的全部样式 trait, `to_taffy_style`
建 `taffy::Style`, `resolve_calc_value` 解 `calc()` (taffy 拿到的句柄指向 `CalcHandles` 里乘过有效缩放的 `ComputedLp` 副本, 第一轮是直接指向样式里的值). 每个函数照 `stylo_taffy::convert` 里同名的写, 形状不同的 (对齐的词、`will-change`
的名字、网格的线名和区域) 在转换里推出 stylo 预先算好的东西. 做成包而不是 blitz-dom 的模块: 和 `stylo_taffy` 对称, 换完直接顶替它 (上「计算值的类型归谁」本来就这么定的),
不依赖 blitz-dom, 能单独编; 代价是 blitz 工作区多一个包、锁文件多一项、发布时多发一个. 书写模式只做了 libacde 用的那种 (`writing-mode` 特性关着, 都按自己的物理轴),
`stylo_taffy` 开特性时的转置还没照写. 第一轮只用 0.0.8 的接口; 之后的 `calc()` 夹取和有效缩放 (下「要 acss 补的」) 要 0.0.9.
之后的 blitz 本地提交: `61a5ae94a` (转换乘有效缩放, 去掉两个原因)、`c277461cc` (`calc()` 句柄登记)、`6675993f5` (`ACSS_LAYOUT`).

blitz-dom 的 `acss` 特性带上它. 影子模式每比一个元素 (和它的 `::before` / `::after` / `::selection`) 的值, 就用两边各自的转换建 taffy 的样式, 用同一个泛型函数读 taffy 的每个
getter (懒读的那套, 约 100 个字段) 和建好的 `taffy::Style` (表格那条路, 字段名带 `eager.`), 逐字段比. `calc()` 在 0、100、1280 三个百分比基准上各用自己引擎的解法求值再比
(句柄是指针, 不能直接比). 节点的标志 (替换元素、按钮、fieldset) 两边用同一份.

差异的分类: 字段来自的长写 (每个字段列了来源) 在值的对比里已经不同的, 用那条差异的原因 (说不清的值记 `value-unexplained`); 来源的值都一样的是转换自己的差:
`float-noise` (同一个 calc 运算顺序不同, 只差末位: acss 1px + 12.8px 得 13.8, stylo 13.799999), 其余记 `conversion`, 要求是 0. 第一轮另有 `acss-unzoomed`
(有 `zoom` 时 stylo 的长度是 acss 的乘以有效缩放) 和 `acss-calc-unclamped` (不收负值的属性上 calc 解出负数), 下「要 acss 补的」两件做完后这两类删了, 同样的差现在算 `conversion`. 文档销毁时在值的总数行后面写 `acss layout shadow totals:`, 例子行 `acss layout shadow:` 最多 200 条.
代价: 开了 `ACSS_SHADOW` (或 `ACSS_ANSWER`) 的运行, 每比一个元素多建两份 taffy 样式、读约 160 个字段, WPT 的影子整轮会更慢.

blitz-dom 的测试 (`--features acss`, 10 个; 加 `floats` 再多一个浮动的): 弹性; 网格 (带名字的线、带名字的 `repeat()`、`auto-fill` / `auto-fit`、区域、带名字的 span); 定位 (含 transform、filter、
`will-change`、`contain`、`container-type`、`translate`、`backdrop-filter`、`perspective` 建的包含块); box-sizing 和边框; 百分比和 calc (`min()` / `clamp()` / `max()`、网格轨道和
`fit-content()` 里的 calc); min / max 和 aspect-ratio; overflow、表格、按钮 / fieldset / 图片的标志; 字号量化和作者写的 `-webkit-center`; `zoom: 2` (宽 200px、内边距 20px、
边框 6px、gap 8px、calc 高 `[20 30 148]`, 两边一样, 差 0); `float` / `clear` (`floats` 特性下). 每个断言比了东西、没有 `conversion`
和 `value-unexplained`、acss 那边 taffy 值的字面量 (stylo 那边也一样); 一个反例拿一个元素的 stylo 样式对另一个元素的 acss 样式, 断言报出 `conversion`.

页面 (2026-11-20, Mac, debug 构建, 不要运行时: html5ever 读 `.110` 上 `~/acde-test/acss-judge/pages*` 冻结的页面, 页面集 A 的 `/assets/*.css` 换成 `<style>`, 视口 1280×800;
`ACSS_JUDGE_PAGES="目录 …" cargo test -p blitz-dom --features acss,floats layout_judge_on_pages -- --ignored --nocapture`, 带 `floats` 和 libacde 的构建一样, `float` / `clear` 也比):

| | 比的元素和伪元素 | 字段 | 不同 | `conversion` | 其余 |
| --- | --- | --- | --- | --- | --- |
| 页面集 A (10 页) | 879 | 138,882 | 8 | 0 | `float-noise` 8 |
| 页面集 B (12 页) | 19,542 | 3,087,636 | 2,110 | 0 | `stylo-font-quantize` 2,012、`value-unexplained` 64、`float-noise` 28、`stylo-media-query` 6 |

(acss 补了 `calc()` 夹取之后重跑, 第一轮的 `acss-calc-unclamped` 40 个 (A 18、B 22) 没了, 别的数不变.)

比的是 acss 有样式的元素: `display: none` 的子树 acss 不算, 所以 MDN 5052 个元素里只比了 1055 个. 页面上没有 `zoom`.
`value-unexplained` 的 64 个 (Stripe 60、Tailwind 4) 都来自值对比里阶段 3 就说不清的那些: Stripe 祖先字号量化带来的 `em` 长度 (`gap` acss 13.824px, stylo 13.8167px)、
经 `var()` 进来的容器单位 (轮播项的 `flex`, stylo 不认 `cqi`, 整条声明无效), Tailwind 一个把手的 `is_containing_block` (来源的值在值对比里说不清). 测试里另外看到一处值的差 (不是转换): `justify-items: legacy center` 的孩子, acss 照规范继承
`legacy center`, servo 模式的 stylo 是 `normal` (css-align-3, WPT `css-align/default-alignment/justify-items-legacy-001.html` 和 acss 一样); 列进阶段 3 的表和
影子模式的分类规则由另一个会话做.

### 要 acss 补的

前两件 2026-11-20 做了 (acss 本地 `8b75e8a`、`c1a4972`, 改了对外的类型和接口, 要发 0.0.9; blitz 那边在这之前要用 path 补丁编):

1. **`calc()` 的使用值夹取**: `ComputedLp::Mixed` 和 `ComputedLp::Tree` 带上算它的属性的范围 (`Range`, `LengthPercentage::compute` 经 `ComputedLp::within` 填),
   `resolve` 对不收负值的夹到 0 (css-values-4 的范围检查: 计算值化不掉的 calc 在使用值上夹). 序列化不变 (计算值留着没夹的式子, WPT 要的就是这样); 不收负值的属性插值出的
   「像素 + 百分比」从动画的边界拿范围. 数值型和计算时就能化掉的 (`line-height`、`flex-grow`、`font-size`) 本来就在计算值上夹了, 测试一起核对. WPT 里没有裁判能看到使用值的夹取
   (三个裁判都比计算值), 它们的数不变说明序列化没动 (gate: 值 19914、计算值 14715、插值 53222, 没有通过变失败); 页面上 40 处差异变 0.
2. **有效缩放**: 放在 acss, `ComputedStyle::effective_zoom()` = 父元素的有效缩放 × 自己的 `zoom` (父的那份在层叠时记下, 所以动画里的 `zoom` 也算). 理由: css-viewport-1 的
   `zoom` 不改计算值 (WPT `css-viewport/zoom/calc-computed.html`: `zoom: 2` 下 `text-indent: calc(10% + 10px)` 的计算值仍是 `calc(10% + 10px)`, Chrome 一样), 每个使用值先乘
   元素的有效缩放; 有效缩放沿元素树乘下来, 宿主的树里还有 acss 不认识的盒子 (匿名块、伪元素的盒子), 在宿主那边沿父链乘是错的地方. 元素的有效缩放变了, 孩子重新层叠
   (`only_reset_values_differ`). 使用方 (acss_taffy) 把每个给 taffy 的长度乘上它; `calc()` 只乘长度部分 (`ComputedLp::zoomed`), taffy 的句柄指向乘好的副本. 测试里 `zoom: 2`
   的差 0; 页面集上没有 `zoom`. 不管的: 显式继承一个长度时跨了不同的有效缩放 (WPT `length-implicit-and-explicit-inheritance.html`) 还没对.
3. 换 parley 那层时: `original-display` (块化之前的 display) 和元素语言 (宿主给).

### 切到 acss 的排版 (`ACSS_LAYOUT`)

blitz `6675993f5` (本地): `acss` 特性加 `ACSS_LAYOUT=1` (带上影子模式, 每次都重算 acss) 时, acss 有样式的盒子 (元素、`::before` / `::after` 的盒子) 给 taffy 的样式来自
`acss_taffy`; 别的盒子 (匿名块) 和表格那条路仍用 stylo 的, 排版里直接读 stylo 的地方 (建盒、行内文字、表格、基线) 也不变. 用单独的变量而不是 `ACSS_ANSWER` (那个切的是
`getComputedStyle` 和动画事件): 每个使用方能单独打开、单独判. 开 `writing-mode` 特性时不切 (acss_taffy 还没有按书写模式转置的 getter). 默认构建照旧用 stylo 排版.

做法: 排版拿的样式是 `LayoutStyle` (`layout/taffy_style.rs`): stylo 的包装, 或 acss 的包装加这个节点的 stylo 样式 (给还没换的直接读). taffy 整棵树只有一种名字类型,
stylo 的网格线名是借出来的 `Atom`, 所以 acss 那边的网格模板第一次用时转成一份 `taffy::Style<Atom>`. taffy 的 `calc()` 句柄没有类型, 一棵树里两种都会有, 所以 acss 的句柄
都指向登记过的副本 (`acss_taffy::CalcHandles`, 每次排版前清掉), 解 calc 的函数按登记分辨.

结果 (都是 2026-11-20, 对着本地的 acss):

- blitz-dom 测试 `--features acss,floats` 146 个, 不开和开 `ACSS_LAYOUT=1` 都过; 不带 acss 101 个过. `layout_switch_gives_the_same_boxes`: 一页弹性、网格、绝对定位、`zoom`、calc、
  表格、`::before`, 28 个盒子用 acss 的样式, 每个盒子的位置和大小和 stylo 排的一样.
- 盒子 (Mac, 无头, `layout_switch_on_pages`, 22 个冻结页): 26,794 个盒子, 20 页完全一样; 不同的 426 个在两页: Stripe 300 (轮播项: 见下表)、Wikipedia 126
  (`em` 长度在 stylo 字号量化下差一点, 盒子差 1px). 这两页排版裁判的转换差都是 0, 所以盒子的差来自值的差. 默认构建现在经 `LayoutStyle::Stylo` 转给 stylo 的包装: 上面那个单元测试的页上每个有样式的盒子两种读法的
  taffy 字段全一样 (blitz `8ef13272d`; 22 页上还没跑这一项, Mac 磁盘不够重编).
- 像素 (`.110`, 同一个构建 (libacde `005eb99c` + 本地 blitz + 本地 acss, release), 每页从顶上往下每 800px 截一张 1280×800, 最多 10 张; 两种排版各跑两遍. 截下 121 张,
  四遍都有的 111 张拿来比 (有的页同一种排版两遍截的张数不一样, 多出来的不比). 只数「稳定的差」: 同一种排版两遍一样、两种之间不一样的像素):

| 页 | 稳定的差 (像素) | 在哪几张 | 原因 |
| --- | --- | --- | --- |
| 其余 13 页 | 0 | | |
| BBC、时光、MDN、React、Vue | 10、7、4、1、1 | 每张最多 4 | 没查出; 这几页盒子都一样, 排版裁判也没有差 |
| GitHub | 5,893 | 第 2–4 张 | 行内 `code` 的 `padding: .2em .4em`: acss 2.72px / 5.44px, stylo 2.71875px / 5.4375px (stylo 的字号量化, 排版裁判的例子行里就是这几个字段), 亚像素的移动, 每个像素的通道差最多 14/255 |
| Wikipedia | 2,205 | 第 1、2、7 张 | 同一类: `div`、`td`、`th`、`table`、`ul`、`li` 上的 `em` 长度 (排版裁判记成 `stylo-font-quantize`), 盒子差 1px, 通道差最多 14/255 |
| Tailwind | 1,503 | 第 5 张 1,500 | 没查出; 通道差都是 1/255, 同一种排版两遍在那一块也会不一样 (stylo 132、acss 28 个像素) |
| Stripe | 1,071,273 | 第 5–9 张 | 轮播项 `flex: 0 0 var(--carousel-card-width)`, 这个变量是 `clamp(240px, var(…, 30.38cqi), …)`: servo 模式的 stylo 不认容器单位, 这条声明在计算时无效 (`flex-shrink: 1`、`flex-basis: auto`, 卡片挤成窄列); acss 认, 但宿主还不给容器尺寸, `cqi` 按视口宽算 (`flex-shrink: 0`、`flex-basis: 332px`, 一排宽卡片). Chrome 的 `flex-shrink` 是 0 (阶段 3 核对过); 宽度没和 Chrome 比, 也没比 Chrome 的截图 |

- 要默认打开还差的 (这一轮看到的): 宿主给容器尺寸 (blitz 的 `Host` 还没实现 `container_size`, 排版之后也不调 `containers_changed`; `@container` 的条件现在都是假, 容器单位按视口算);
  acss 的改动清单 (现在 `restyle` 还不返回) 要把「只有有效缩放变了」的孩子算成要重新排版; `writing-mode` 特性下的转置; WPT 整轮在 `ACSS_LAYOUT=1` 下跑一遍; acss 0.0.9 发版.
  第三轮 (2026-11-21) 做了前两项: 见上「`@container`」和「重算和读样式」.
  `is_acss_calc` 在没有登记的句柄时不加锁 (只开影子模式的运行不付这把锁的代价).

第三轮 (2026-11-21, 对着本地的 acss `dd152ab`; blitz 本地 `143b22d84`、`b2c829bbf`):

- `@container` 和容器单位接通: 见上「`@container`」. blitz 在 `ACSS_LAYOUT` / `ACSS_ANSWER` 下把作者表的原文交给 acss (servo 模式的 stylo 解析时就丢了 `@container`,
  之前 acss 一条容器查询都没收到过).
- 排版标记跟 acss 的改动清单走 (见上「重算和读样式」). blitz 测试: 容器查询的规则只靠 acss 的清单就能让盒子重排, 两份清单都不用时盒子留着旧宽度
  (`acss_decides_relayout_under_the_switch`); 只有有效缩放变了时 acss 要求重排 (`only_the_effective_zoom_changed_is_relayout`; stylo 在 `zoom` 变了时总要重建盒子,
  所以这一项在 blitz 里分不出谁让它重排, 证明靠 acss 的单元测试和模糊测试的清单裁判).
- Stripe 的轮播项 (`.case-study-carousel__item`, 8 个, 页面集 B, 1280×800, `container_sizes_on_pages`): acss 排版 `flex-basis` 327.324px、宽 327.324px;
  Chrome 157 (`.234` 的 `out-b/chrome/stripe/styles.json`) `flex-basis` 327.324px、宽 327.312px (Chrome 的布局单位是 1/64 像素); stylo 排版 119–159px.
  这一页排版时容器查询多走了 2 轮, 没有回环.
- WPT `css/css-conditional/container-queries` (322 个文件, `.110`, 同一份源码的两个构建: 不带 acss 的和带 acss 的; 子测试数是 1045 个里过的):

| 跑法 | 子测试 | 参照测试 (48) | 和不带 acss 的比 |
| --- | --- | --- | --- |
| 不带 acss | 250 | 12 | |
| `ACSS_LAYOUT=1` | 266 | 16 | +22 −2 |
| `ACSS_LAYOUT=1 ACSS_ANSWER=1` | 427 | 16 | |
| 第二轮的构建, `ACSS_LAYOUT=1 ACSS_ANSWER=1` | 249 | 12 | |

  `ACSS_LAYOUT` 多过的: 容器单位 (`container-units-*`, 13 个子测试)、`flex-basis-with-container-type`、`inline-size-containment`、`scrollbar-container-units-block` 等;
  少过的 2 个都在 `percentage-padding-orthogonal.html` 的「两个孩子都还在时量的高度」: Chrome 在排版当中求容器查询, 量固有尺寸时用的是查询翻转之前的样式;
  我们排完再按翻转后的样式整棵重排, 落在另一个不动点上. 这两个以前过是因为根本没有容器查询. 再加 `ACSS_ANSWER` 多过的 160 多个是读计算值的
  (`getComputedStyle` 读 acss 的样式, 之前读 stylo 的, stylo 没有容器查询). 剩下的 80 个整页 `ERROR` 是 `scroll-state()` (54) 和 `style()` 查询 (24) 两类没做的功能 (测试的 `setup` 先检查支持)
  和一处 CSSOM `insertRule` 插 `@container` (stylo 解析不了). acss 自己的裁判 (WPT 计算值和取值的调用) 在这个目录里只有 `container-*` 属性的解析和计算值
  (计算值 40 个、取值 113 个, 之前就全过), 尺寸查询都要排版, 所以只在运行时里判.
- 中途修的: 查询里任何一处是认不出的 (`<general-enclosed>`, 比如 `(unknown)`) 整个查询就不成立 (`query-evaluation.html` 期望 `((width) or (unknown))` 不成立, 4 个子测试).
- WPT 整个 `css/` (`.110`, 35,222 个, 同一份源码: 不带 acss 的构建和带 acss 的构建加 `ACSS_LAYOUT=1`, 各跑两遍, 每遍约 40 分钟, 显卡一直在;
  acss `dd152ab` + blitz `b2c829bbf`, 即下面「包含块」那一处修正之前):

| | 第一遍 | 第二遍 |
| --- | --- | --- |
| 不带 acss: 子测试 / 参照测试 / 崩溃测试 | 83,912 / 11,449 / 1,162 | 83,887 / 11,445 / 1,162 |
| `ACSS_LAYOUT=1` | 84,265 / 11,394 / 1,162 | 84,187 / 11,428 / 1,162 |

  只数两遍一样的结果 (同一种跑法两遍不一样的算不稳: 子测试 207 / 204 个, 参照测试 1,276 / 1,324 个): 子测试 +415 −86, 参照测试 +185 −195, 崩溃测试 0.
  参照测试里两遍都只差不超过 3 个像素、每个通道差不超过 2 的算绘制的噪声 (+129 −151; 把输的那些重跑一遍, 不带 acss 的构建自己也有 69 个不过), 剩下 +56 −44.
  按目录 (子测试 / 参照测试, 不含噪声):

| 目录 | 多过 | 少过 | 原因 |
| --- | --- | --- | --- |
| `css-cascade` | 142 / 3 | 1 / 1 | `@scope` (stylo 的 `@scope` 做得少, 子测试 140 个是读排版后的尺寸); 少的是 `revert-layer-011` (经 `var()` 的 `revert-layer`, acss 150px、stylo 100px, 没查) 和 `scope-implicit` |
| `css-sizing` | 132 / 0 | 3 / 2 | `stretch` 关键字 (stylo 不认, 128 个); 少的: `fieldset-intrinsic-size-percent` (竖排), `block-size-with-min-or-max-content-1b`、`intrinsic-percent-replaced-029` (竖排下逻辑属性的映射, 见下) |
| `css-values` | 46 / 0 | 67 / 1 | 多的是 `calc-size` 动画里能化成关键字的那些、`random()`、`hypot()`; 少的: `interpolate-size-*` 58 个 (过渡里的值是 `calc-size(auto, …)`, taffy 只能拿到它的基准 `auto`), `typed-arithmetic-negated-product` 5 个 (长度乘长度, acss 不认, 声明无效), `attr-all-types` 2 个, `min-max-percentage-length-interpolation` (Web Animations 的动画值只在 stylo 那边) |
| `css-conditional` | 18 / 3 | 2 / 0 | 容器查询和容器单位; 少的 2 个见上 `percentage-padding-orthogonal` |
| `css-logical` / `css-writing-modes` | 28 / 1 | 0 / 1 | 逻辑属性的动画、竖排下的逻辑属性 |
| `css-inline` | 0 / 22 | 0 / 2 | `text-box-trim` 竖排的 22 个; 少的 `alignment-baseline-vertical-rl-003` 两个 |
| `css-flexbox` | 2 / 7 | 0 / 13 | 多的 `flow-start` / `flow-end` 对齐 (acss 认); 少的 `gap-00*-lr` / `-rl` 13 个: 竖排 |
| `css-grid` | 11 / 8 | 2 / 7 | 少的: 子网格的线名 (`subgrid/line-names-002`、`-003`, grid-lanes 的 4 个, acss 的 `grid-template-*: subgrid` 带线名, 转给 taffy 的不对)、`subgrid/auto-track-sizing-002`、`subgrid-baseline-011` |
| `css-viewport` | 0 / 6 | 0 | `zoom` (边框宽度关键字、`column-gap`、显式继承的 `flex-basis`、网格) |
| `css-transforms` / `filter-effects` / `css-position` | 0 / 0 | 2 / 8 | 包含块的出现和消失 (`transform-containing-block-dynamic-*`、`perspective-*`、`filter-cb-dynamic-1a`、`position-fixed-dynamic-containing-block`): 已修, 见下; 还剩竖排 + 多列的静态位置 2 个和 `position-absolute-dynamic-static-position-inline` |
| `css-variables` | 12 / 0 | 4 / 0 | 少的 `variable-animation-guaranteed-invalid`: acss 跑 CSS 动画时不动自定义属性 (`@keyframes` 里的 `--x`), 排版拿到的是没动画的值 |
| `css-overflow` | 0 / 0 | 3 / 3 | 竖排 (`no-scrollable-overflow-vertical-rl*`)、`scrollable-overflow-…-rtl`、`overflow-auto-scrollbar-gutter-intrinsic-003` |
| `css-view-transitions` | 0 | 0 / 4 | 竖排 (`massive-element-*`) |
| 其余 | 少量 | 少量 | |

  「竖排」那一类: 这个运行时不带 `writing-mode` 特性, 整个排版按横排做; servo 模式的 stylo 也不认 `writing-mode`, 逻辑属性照横排映射, 和横排的排版、
  用物理属性写的参照页凑巧一致; acss 按真的书写模式映射 (例如竖排 `margin-block` 落到左右), 和横排的排版对不上. 要等 `writing-mode` 特性下的转置.
- 包含块 (WPT 找出来的, acss `4a37050`, blitz `153d19265`): `transform` 这类从 `none` 变成别的 (或反过来) 时元素开始 / 不再给定位的后代当包含块, 要重新排版,
  但这些属性本身只是「层叠上下文」. 现在 acss 判断包含块 (`ComputedStyle::establishes_fixed_containing_block` / `establishes_absolute_containing_block`,
  acss_taffy 改成问 acss), 改动清单在它变了时报「排版」. 把上面整轮里输的 211 个测试用修正后的构建重跑两遍: 修好 5 个参照测试和 2 个子测试 (上表「包含块」那一行),
  别的真的少过 (参照测试 38、子测试 84) 都还在, 不带 acss 的构建重跑全过.
- 又修了两处 (都是重跑和页面裁判找出来的): 绝对定位的元素块化之前的 `display` (`ComputedStyle::original_display`, acss `eef8524`; 它从 `inline` 变成 `block`
  时计算值不变, 改动清单什么都没报, 静态位置留着行内的: `position-absolute-dynamic-static-position-inline`), 和紧跟在函数或括号后面的 `!important`
  (acss `248096c`: `rotate(1deg)!important`、`calc(…)!important`、`rgb(…)!important`、`var(…)!important` 整条声明被丢掉; 压缩过的表都这么写, stylo 序列化时会加空格,
  所以一直没看出来; GitHub 的 `.show-on-focus:not(:focus) { clip:rect(…)!important }` 就丢了).
  用全部修正之后的构建 (acss `248096c` + blitz `748d487cb`) 再跑两遍 `ACSS_LAYOUT=1`: 子测试 84,253 / 84,121, 参照测试 11,374 / 11,417, 崩溃测试 1,162 / 1,162;
  和上面同两遍不带 acss 的比, 两遍都一样的: 子测试 +406 −86, 参照测试 +176 −186 (去掉噪声 +55 −40). 上面「包含块」那一行和 `position-absolute-dynamic-static-position-inline`
  不再少过; 子测试多出一个少过的 `grid-automatic-minimum-for-auto-columns-001` (2 个子测试; 第一轮两遍里一遍过一遍不过, 量出来的是 Ahem 字体到之前的宽度, 看着是时序, 没查);
  参照测试多出的 `font-stretch-05` / `-14` / `-16` 是字体加载时序 (第一轮的 `-04` / `-06` 也是这一类, 这一轮又过了).
- 重跑时按页记的「stylo 要求、acss 没要求、被丢掉的重新排版」(`acss relayout totals` 的 `stylo_only`, 现在写进 `ACSS_SHADOW_LOG`): 修正后还不过的 116 个测试里只有 3 个有,
  都不是丢排版引起的 (`attr-all-types` 是值不同, `interpolate-size-*` 是 `calc-size` 的转换).
- 页面裁判 (`layout_switch_on_pages`, 22 个冻结页, 修正之后): 26,794 个盒子里 731 个不一样, 在 4 页: Stripe 332 (容器单位, 见上, 和 Chrome 一样)、Wikipedia 233
  (`em` 长度在 stylo 字号量化下差 1px, 第二轮是 126 个)、Tailwind 165 (它的 `@md:` 这类容器查询工具类现在生效: 第一个 `@md:flex-row` 的盒子 Chrome 157 是 `row`、高 160px,
  acss 排的也是 160px, stylo 排成一列 240px; 根元素高 stylo 9843、acss 9363、Chrome 10271.8 (冻结页不加载图片, 高度不全可比))、GitHub 1. 第二轮是 2 页 426 个.
  `container_sizes_on_pages` 另外比根元素的高: 把 stylo 的序列化交给 acss 时, Bootstrap、GitHub、Tailwind 都和 stylo 排的一样高 (Stripe 不一样: 它的容器单位在 `var()` 里,
  序列化也带着), 所以这几页的差来自 acss 读到了 stylo 丢掉的规则.
- `css-animations` / `css-transitions` 在 `ACSS_ANSWER=1` 下 (动画值和事件由 acss 答; 同一个构建不开时): 动画 609 / 1424 (不开 580)、过渡 1936 / 3439 (不开 1908).
  `text-decoration-inset-auto.html` 仍是 53 / 90 (不开 74): 不是 stylo 丢声明 (stylo 认这个属性), 是 acss 的 `auto` 和长度之间插值时不把 `auto` 换成长度,
  动画开头读到的是 `auto`, 测试拿它算期望值得到 `NaN`; 第二轮的 `answer-j5-*` 也是这个数.

第四轮 (2026-11-21, acss `aeb06f9` / `a48dd7b`, blitz `f40699cd1` → `329755f12`, 都在 0.0.9 之后):

- 竖排: acss_taffy 有了 `Frame` (blitz `e7dd5c422`, 对着 acss 的 `WritingAxes`, 和 stylo_taffy 的 `WritingModeExt` 同一套映射), getter 按排它的算法的书写方向给值
  (边、尺寸、溢出、宽高比、`direction`、`float` / `clear` / `text-align`、对齐的轴), 外加和 stylo 那边一样的 `align_axis_is_inline` 和正交流里内边距百分比的基准.
  不开 `writing-mode` 特性时所有方向都是横排, getter 就是原来的物理值. blitz-dom 的开关现在和 `writing-mode` 特性一起用; 排版的方向还是从 stylo 的样式来 (stylo
  开了这个特性也认 `writing-mode`), 属于后面「排版的直接读」那一步. libacde 的 `acss` 特性要带上 blitz-dom 的 `writing-mode` (默认构建不变).
- `calc-size()`: `CalcSize::size_free()` (见上「尺寸」), acss_taffy 对不依赖基准的 `calc-size()` 给长度 (blitz `f40699cd1`); 依赖 `size` 的还照基准的关键字排.
- WPT `css/` 整轮 (`.110`, 同一份源码, 8 个 worker, 各两遍): 不带 acss 的默认构建对「带 acss 和 `writing-mode` 的构建 + `ACSS_LAYOUT=1`」子测试 +3392 −49、
  参照测试 +456 −183 (第三轮是 +406 −86 / +176 −186); 多过的大头 (`css-grid` +988、`css-flexbox` +800、`css-align` +714、`css-writing-modes`) 来自竖排特性,
  stylo 开了这个特性也拿得到. 公平的比法是同一个构建里开关关和开: 子测试 +312 −14、参照测试 +159 −169 (两边都很不稳). 把每个少过的文件用 3 个 worker
  关开各跑 3 遍, 真的少过的剩 20 条: 子网格 9 (taffy 没有 subgrid)、依赖基准的 `calc-size()` 3、`attr-all-types` 2、隐式 `@scope` 1、
  Web Animations 的值只在 stylo 那边 1、`random-computed` 1 (同一个文件多过 11)、`viewport-units-writing-mode-font-size` (`vi` / `vb` 没按书写方向, acss `a48dd7b` 修了)、
  `margin-right-052.xht` (`-0mm`: acss 存 `-0.0`, 没查下去)、`transition-zero-duration-with-delay` (没查). `interpolate-size-*` 从少过 58 条到 2 条.
- 默认打开 (blitz `9df0e592a`, 变基后): 带 `acss` 特性的构建里 `ACSS_LAYOUT`、`ACSS_SHADOW`、`ACSS_ANSWER` 都没设时打开, acss 跟着 DOM、taffy 用 acss 的样式,
  但不做影子模式的逐值比较 (每次重算都比会拖慢每一页); `ACSS_LAYOUT=0` (或空) 关掉; 设了任何一个的跑法和原来一样 (只设 `ACSS_SHADOW` / `ACSS_ANSWER` 时仍是 stylo 排版,
  也比较). 默认构建不变. 容器查询 (`.234`, 最终的树): 不带 acss 250、`ACSS_LAYOUT=1` 268、再加 `ACSS_ANSWER` 431、什么都不设 268 (线 250 / 266 / 429). 核对 (`.110`, 6 个 worker, `css-conditional/container-queries`、`css-writing-modes`、
  `css-values/calc-size` 共 1642 个文件): 新构建什么都不设, 对上面两遍 `ACSS_LAYOUT=1` 子测试 +0 −0.
- `writing-mode` 特性自己带来的 (不带 acss 的默认构建对「带 acss 和这个特性、`ACSS_LAYOUT=0`」, stylo 排版; 默认构建没有这个特性, 不受影响):
  整轮子测试 +3085 −38. 少过的那些用 3 个 worker 各跑 3 遍 (`.234`, 最终的树) 之后剩: 子测试 28 (`css-break` 12、`fieldset-intrinsic-size-percent` 3、
  `flex` / `grid-align-baseline-overflow` 4、`CSS-supports-CSSStyleDeclaration` 2、`button-appearance-native-computed-style` 2、`scroll-overflow-padding-block-001` 2、
  `anchor-center-vrl-htb`、`getclientrects-004`、`wm-propagation-body-scroll-offset-vertical-rl`), 参照测试 32 (竖排的绝对定位 `abs-pos-non-replaced-v*` 8、
  竖排边框 / 内边距 6、`text-combine-upright-*` 3、多列里的静态位置 2 等). 都是上游竖排实现的缺口: 不开这个特性时它们过, 是因为横排的排版和参照页凑巧一致.
  中途找出并修了一处 fork 的漏移植: 开这个特性时 CSSOM 几何 (`getBoundingClientRect`、`scrollIntoView`) 走 `layout/writing_mode.rs` 里上游的那份
  `physical_unrounded_geometry`, 减了元素自己的滚动偏移 (横排的滚动容器也错), blitz `e40e9a285` 改成和不开特性的那份一样, 那 7 条不再少过.
- 开了 `writing-mode` 特性后整个 `css/` 的影子模式 (`ACSS_LAYOUT=0`, stylo 也认竖排): 「stylo 不认竖排」那一类从 2133 降到 238, 但说不清的值先是 3484 (296 个文件).
  查出 acss 的错: 书写方向和父盒子不同的 `inline` 要算成 `inline-block` (acss `5be60c6`, 见 [cascade.md](cascade.md)); 修后 3084 (217 个文件, `.234`).
  剩下新多的大多是 `sideways-rl` / `sideways-lr`: servo 模式的 stylo 开了竖排也不认, 元素和后代的 `writing-mode` 对不上, blitz `ba3ed04dc` 认成 `stylo-no-sideways`
  (这一轮还没带上它; 按统计行估, 有 `writing-mode` 差异的文档里说不清的最多 1015 个, 其余约 2069, 低于线 2231; 带上这条原因的整轮没再跑).
  `properties-value-inherit-001` 8 个 worker 下也只剩 7 个.

截图的做法: `scripts/judge/stage6/` 拷成 acdev 的 `crates/stage6-pixels` (依赖 `../../../libacde` 带 `acss` 特性), `cargo build --release -p stage6-pixels`; 页面先把本地的
`<link rel=stylesheet>` 换成 `<style>` 存成 `index.inlined.html`; `stage6-pixels 输出目录 页面目录…` 在 `ACSS_SHADOW=1` (stylo 排版) 和 `ACSS_LAYOUT=1` (acss 排版) 下各跑两遍,
加载器拒掉所有网络请求 (图都不加载, 两种一样), 每页每 800px 一张 RGBA 和 PNG; `cmp.py 输出根目录` 比 `stylo-1`、`stylo-2`、`acss-1`、`acss-2` 四份. `.110` 上的环境在
`~/acde-test/stage6` (从 `acss-lib2` 拷的, acdev 的 `Cargo.toml` 末尾加了 acss 的 path 补丁).

### 切换的顺序

2026-11-23 六步都做完了, blitz 里不再有 stylo (blitz `0a803a105`…`2ed2f0188`, libacde `10786ff0`): `stylo.rs`、`stylo_taffy`、影子模式、
`ACSS_LAYOUT` / `ACSS_ANSWER` / `ACSS_SHADOW` 都删了, workspace 里没有 stylo、`selectors`、`stylo_*` 依赖. 宿主怎么接 acss 的 (blitz 现在的做法):

- **样式表**直接交给 acss (blitz `sheets.rs`): UA 表各加一次; 每个 `<style>` / `<link>` 一张作者表, 按树序插 (`add_sheet` 的 `before`),
  `media` 属性给 `set_sheet_media`, `<link disabled>` 给 `set_sheet_disabled`, `<style>` 的父元素给 `set_sheet_scope_root`; 原文直接给, 不再先改写
  (以前给 stylo 补的 `webkit_compat` 删了, `-webkit-box` / `-webkit-line-clamp` acss 自己认). `@import` 照 `pending_imports` 去取, 取回的 (或失败) 交
  `set_import_sheet`, 深度、回环和总字节数的上限在 acss; `<link>` 的 `load` 事件等它的 `@import` 都回来. `@font-face` 从 `font_faces` 拿.
- **设备**: 每次 `resolve` 开头最多 `set_device` 一次 (视口、缩放、配色、`print`), 排版用的视口尺寸也从 `device()` 读, 和媒体查询看到的一致.
- **CSSOM** 全走规则路径接口 (`rule_count`、`rule_info`、`insert_rule`…); 插进来的 `@import` / `@font-face` 照上面取.
  行内样式就是 `style` 属性的原文: `CSSStyleDeclaration` 的编辑用 `style_attr_set_property` 等改写属性文字.
- **选择器 API** (`querySelector[All]`、`matches`、`closest`) 用 `query_first` / `query_all` / `matches` / `closest`: 根是 `scope` 的元素孩子,
  `:scope` 是 `scope` 本身 (文档时没有).
- **getComputedStyle** 只读 acss (使用值覆盖层不变); `::placeholder` 的样式用 `pseudo_style_of` 按需算.
- **元素状态** (`:hover` 等) 是 blitz 自己的位标志, 改了调 `replace_state`; 没有快照, 也没有 restyle hint 和 dirty 标记: 失效全由 acss 的改动清单定.
- **动画事件**: 页面开始听 (libacde `wantAnimationEvents`) 之前, 每次重算后把 `take_events` 的丢掉.

下面是切换时的记录. 每一步当时都在 `acss` 特性加一个环境变量下切 (taffy 是 `ACSS_LAYOUT`, `getComputedStyle` 是 `ACSS_ANSWER`), 默认构建不动;
先有这一步的影子裁判, 差异是 0 (或列出) 再切.

1. **taffy (A)**: 做了, 2026-11-21 在带 acss 的构建里默认打开 (见上「第四轮」). 盖住的属性最多 (72), 接缝最窄. 还少过的 20 条列在第四轮里.
2. **getComputedStyle (C)**: 做了, 2026-11-22 在带 acss 的构建里默认打开 (blitz `ANSWER_BY_DEFAULT`; 动画和过渡的值、事件也由 acss 给; `ACSS_ANSWER=0` 关).
   blitz `resolved_style.rs` 的使用值覆盖层只有一份 (`UsedInputs`: stylo 和 acss 各一个适配), 要排版结果的 (`width`、inset、`transform` 的矩阵、网格轨道) 在 acss 的值上盖;
   acss 没有的属性 (Chrome 也没有的 `mask-position-x` / `-y`) 仍问 stylo
   (`-webkit-text-security`、`position-area`、`position-try-fallbacks`、`-webkit-mask-position-x` / `-y`、`-webkit-border-image` 2026-11-23 acss 补了, blitz 的 `knows()` 看 `value()` 有没有值, 换成 acss 的版本后自动由 acss 答).
   裁判: 两条路对同一批元素比 (blitz `acss_and_stylo_answer_the_same_used_values`, 37 个属性 × 20 个元素, 只剩已知的 stylo 差异);
   chrome-diff 页面集 A / B 对 Chrome 157 的样式差异 38.4% → 10.3%、39.4% → 17.3%; WPT `css/` 整轮 (`.110`, acss `d508340`) 同一个构建
   `ACSS_LAYOUT=1` 对 `ACSS_LAYOUT=1 ACSS_ANSWER=1`: 子测试 +4343 −122. 那 171 个少过的文件 3 个 worker 各重跑 3 遍: 修之前 −196, 修之后 −62,
   剩下的逐条定了性: 子测试改名 (名字里带着运行时读出的值: `text-decoration-inset-auto` 20、`minmax-angle-serialize` 19), 宿主没有的
   (`resize-interactive` 10 拖拽缩放、`featureless-006` / `is-specificity-shadow` Shadow DOM、WAAPI 的 `composite` 和 `headingOffset` / `headingReset` 反射,
   后两样 libacde 已补: Web Animations 相关的 894 个文件默认构建 +1794 −0、带 acss +1852 −0), acss 没做的 `if()` (`attr-security-if` 2) 和
   自定义属性的过渡 (`attr-security-transition-2`, 见 incremental.md「还没做」), 和还没定的 4 条 (注册的 `<color>` 在 `step-end` 的进度 0 处
   Chrome / Firefox 原样给关键帧值、Safari 和 acss 在 Oklab 里插; `has-with-pseudo-class` 的 option `:disabled`; `animation-iteration-event-001`;
   `random-in-animations.tentative`). 真是 acss 错的都修了 (acss `c4661b3`…`a178a6c`). 最后一轮 (`.110`, acss `0ea9a54` + 默认打开的 blitz + libacde 的
   WAAPI / 反射, 上面这些文件的合集 818 个, 各跑两遍): 不设变量 (新的默认) 对 `ACSS_LAYOUT=1` 子测试 +217 −23、参照测试 +34 −0 (另 32 个
   ≤4 像素、色差 ≤2 的绘制噪声), 23 条全是上面列了名的; 对之前显式的 `ACSS_LAYOUT=1 ACSS_ANSWER=1` 只少 target6 的 `--varC` 一条 (acss `a178a6c` 修了).
   参照测试的「少过」查过: `css/` 整轮新旧对比里 layout 67 / 69、回答 61 / 62 是这种噪声 (默认构建同一批文件也一样抖).
   `ComputedTransform::used_css(宽, 高)` (2026-11-21): 用给的盒子 (CSS 像素, 不带缩放) 解出 `transform` 的矩阵并写成 `matrix(…)` / `matrix3d(…)`,
   能写成 2D 就写 2D (照 Chrome 158: `translateZ(0)` 是 `matrix(1, 0, 0, 1, 0, 0)`、`perspective(100px)` 是 `matrix3d`, 带缩放的元素平移和百分比都不带缩放); `none` 给 `None`.
   旋转用整角的 sin / cos 直接构造 (90° 的整数倍取精确值, 像 Blink / Gecko 的图形库那样), 写出矩阵时绝对值小于 1e-12 的分量当 f64 的残差写成 0
   (Chrome 用 f32 算矩阵, 这类残差本来就不出现): `rotate(-90deg)` 是 `matrix(0, -1, 1, 0, 0, 0)`, `rotate3d(1, 1, 0, 90deg)` 的第 11 项是 0.
   F 读的字符串跟着走.
3. **parley (B2)**: 做了 (2026-11-22). 35 个属性, 文字样式的裁判 (两边建 parley 的 `TextStyle` 逐字段比) 在页面集上 2.03 万个盒子转换差 0.
4. **排版的直接读 (B)**: 做了 (2026-11-22). 建盒、表格、列表、层叠上下文读 acss; 改动的影响由 blitz 自己的 `RestyleDamage` 按 acss 的
   `Affects` 和新旧样式算 (blitz `layout/damage.rs`); `display` 的 `run-in` 当块盒 (blitz 不并入后面的块).
5. **绘制 (E)**: 做了 (2026-11-22). blitz-paint 只读 acss; 裁判比绘制命令 (56 次绘制、3.88 万条命令, 差的都定了性, 见 blitz `0432a575c` 之后的提交说明),
   `background-clip: text` 和 `-webkit-text-fill-color` 跟着接通.
6. **D 剩下的和删 stylo**: 做了 (2026-11-23). SVG 序列化、滚动条、命中测试、`matchMedia` 读 acss; 删 `stylo.rs`、`stylo_taffy` 和 stylo 依赖.
   整轮 WPT 的数字见 roadmap.md「阶段 6」.
