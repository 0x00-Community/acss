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
| `container_size(node) -> Option<(宽, 高)>` | `@container` 求值: 这个元素上一次排版的内容框. 还没排过是 `None` |
| `element(node) -> 元素的全部事实`、`children(node)` | 只在对账和重建时调 |
| `in_xml_document(node) -> bool` (默认 `false`, 2026-11-20) | 同上, 只在对账和重建时调: 对账时和 `set_xml_document` 报的不一样算 `Name` 不一致, 重建时照它设 |

设备 (视口的 CSS 像素大小、设备像素比、配色方案、媒体类型、指针能力、`prefers-reduced-motion` 这类偏好) 和时钟 (秒, `f64`) 由宿主当参数给:
`set_device(设备)`、`restyle(&host, now)`. 字体装好了调 `fonts_changed()` (用了字体度量单位的元素会重新层叠; 现在的 blitz-dom 不通知样式引擎).
`random()` 的随机种子每个 `Engine` 建的时候自己取; 要可重现 (测试、截图对比、两个引擎对账) 时宿主用 `set_random_seed(种子)` 定下来, 换了种子全部重算.

要从网络取的东西 acss 不取, 列出来由宿主取: `take_requests()` 给出新出现的 `@import` 地址、`@font-face` 的描述符和 `src`、计算值里的 `url()` 图片.
取到 `@import` 的文字后 `import_loaded(句柄, 文字或失败)`.

## 样式表和 CSSOM

| 调用 | 说明 |
| --- | --- |
| `add_sheet(文字, 来源, media, 插在哪张之前) -> SheetId` | 来源是 UA 以外的 (用户、作者); UA 样式表在建 `Shared` 时给 |
| `set_base_url(网址)`、`set_sheet_base_url(表, 网址)` | 解析 `url()` 用的基地址: 文档的 (内联样式、呈现提示和没给自己地址的表用它) 和每张表自己的 (`<link>` 取来的表是表的网址). 计算值里的相对网址照 WHATWG URL 规则拼成绝对的 (`url` crate, 和 blitz-dom、stylo 同一个); 指定值 (CSSOM 读出来的) 保持原文 |
| `remove_sheet`、`set_sheet_media`、`set_sheet_disabled` | |
| `set_sheet_text(sheet, 文字)` | `<style>` 的文字变了. 重新解析后按规则和旧的对比, 只对差量失效 (索引现在整个重建, [cascade.md](cascade.md)「整表换文字」) |
| `insert_rule(父 (表或规则), 位置, 文字)`、`delete_rule(父, 位置)` | 单条, 代价不随表的大小涨 |
| `rule_set_selector(rule, 文字)`、`rule_set_property(rule, 名字, 值, important)`、`rule_remove_property`、`rule_set_css_text` | 规则级的编辑 |
| `rule_count`、`rule(父, 位置)`、`rule_css_text`、`rule_kind`、`rule_selector_text`、声明的枚举 | CSSOM 的读 |

`SheetId` 和规则的句柄带代数, 过期的句柄返回错误.

**`el.style` 也是 acss 的.** 内联样式的声明块按 CSSOM 的 `CSSStyleDeclaration` 给读写: 条数、第几条的属性名、`property_value(名字)` (规范化后的序列化,
简写由长写拼回)、`property_priority`、`css_text`; 写是上面「元素表」里的 `set_inline_property` / `remove_inline_property` / `set_inline_style`, 非法的值
不收, 返回「没改」. 规则的 `style` 是同一套接口. `getComputedStyle` 的对象要能列出全部属性名 (`computed_property_names()`), 每个名字都有值.

宿主的 JS 绑定只做转发, 不解析 CSS、不存声明的文字. 2026-11-17 的基线说明了为什么: 同一个引擎 (stylo, servo 模式) 在 Servo 里过 73.4%, 在 acdert 里只过 29.3%,
差的几乎全在原来用 JS 写的这一层 ([verification.md](verification.md)「裁判」).

## 重算和读样式

`maintain(&host)` 只做家务 (表坏了就重建、原子表该清扫就清扫), 不算样式: 只要元素表、不要样式的宿主 (阶段 2 的接入) 调它.
`restyle(&host, now) -> Changes` 先做同样的家务, 再做完 [architecture.md](architecture.md)「一次重算怎么走」的全部, 返回改动清单. 清单里每个样式变了的元素一项:
元素、旧的计算值 (第一次是空)、新的计算值、影响范围、哪些伪元素的样式变了. 宿主按清单建盒、标排版和重画, 不用扫整棵树.

- **影响范围** ([incremental.md](incremental.md)「影响范围」) 是 acss 按属性表给的通用的那部分 (重建盒 / 排版 / 溢出 / 层叠上下文 / 重画 / 无).
  宿主自己的更细的判断 (blitz-dom 的 `compute_layout_damage`) 用清单里的新旧样式自己算; 宿主的标记存在宿主的节点上, 不在 acss 里.
- **样式的身份**: 重算出的值和旧值相等时, 元素留着旧的那个 `Arc`. 所以 `Arc::ptr_eq` 为真一定没变, 绘制缓存可以拿它当键.
- 读: `style(node)`、`pseudo_style(node, 伪元素)` (只有预先算的: 会生成盒子的 `::before` / `::after` 和 `::selection`)、`pseudo_style_of(&host, node, 伪元素)` (别的伪元素, 要的时候算, 见 [cascade.md](cascade.md)「伪元素」). `display: none` 的子树不算也不存; `getComputedStyle` 要的时候 `style_of_undisplayed(&host, node)`
  现算 (从最近的有样式的祖先往下), 不存.
- 匿名盒: `anonymous_style(父样式, display)` 给一个只继承的样式.
- 没写起点的 `@scope` 的根 (2026-11-19): `set_sheet_scope_root(sheet, Some(元素))`, 宿主对 `<style>` 的表给它的父元素; 不给就是文档根.
- 字体量度 (2026-11-19): `Host::font_metrics(&FontFace, 字号) -> Option<FontMetrics>` (默认实现返回 `None`). `ex`、`ch`、`cap`、`ic` 和 `r` 开头的那几个单位第一次用到时问一次宿主
  (一次层叠里每种「自己的 / 父的 / 根的」字体最多问一次), `FontFace` 是算好的字体族列表、字重、斜体、宽度、可变轴; 返回的是这个字号下的像素值 (x 字高、`0` 的前进宽度、大写字高、`水` 的前进宽度),
  哪项是 `None` 就退回老的近似 (`ex` / `ch` 0.5em、`cap` 0.7em、`ic` 1em). 宿主自己缓存. 给量度要用到的 `font-style`、`font-weight`、`font-width`、`font-variation-settings` 因此和
  `font-family`、`font-size` 一样先算 (属性表里 `early = true`); 字体属性里的 `em` 这类单位照 WPT (`using-font-relative-units-in-font-properties.html`) 按父元素的字号算.
- 动画: `set_time(毫秒)` 给文档时间轴的现在 (只往前走: 比现在早的、不是有限数的都不理, `time()` 还是原来的; 宿主的时钟要单调) (还没发版, 见 [incremental.md](incremental.md)「跑着的 CSS 动画」), `time()` 读回; `needs_tick()` (有没有在跑的动画, 宿主据此出帧);
  `take_events() -> Vec<AnimationEvent>` (animationstart / iteration / end / cancel, transitionrun / start / end / cancel; 元素、伪元素、名字或属性名、经过的秒数), 宿主每帧重算后取走, 发给 JS.
  `AnimationEvent::pseudo: Option<Pseudo>` (2026-11-20, 还没发版): `::before` / `::after` 上的动画和过渡的事件是 `Some`, 元素自己的是 `None`; 宿主照样把事件发给元素,
  `event.pseudoElement` 填 `Pseudo::selector()` (`"::before"`), `None` 填空串. 这两个伪元素的动画值在 `pseudo_style` 里 ([incremental.md](incremental.md)「伪元素」).

### `@container`

样式要排版的结果, 排版要样式, 所以分轮:

1. `restyle` 里求 `@container` 的条件时问 `Host::container_size`, 拿上一次排版的尺寸 (`None` 时条件为假), 并记下「这个容器被问过、问的是哪些条件、
   各是真是假、用的什么尺寸」.
2. 宿主排版.
3. 宿主调 `containers_changed(&host) -> bool`: acss 对每个被问过的容器重新问尺寸, 重新求记下的条件. 有条件翻转的容器, 它的子树标成重新匹配;
   尺寸变了但没有条件翻转的, 只让用了容器单位 (`cqw`…) 的后代重新层叠. 返回有没有东西要重算.
4. 返回真就回到 1, 最多 [stability.md](stability.md)「上限」里的轮数.

收敛靠尺寸容器的包含 (`container-type` 不是 `normal` 的元素, 它的尺寸不取决于后代): 宿主的排版要守这一条. 之前的做法 (acdert `02c1bfa` 之前
blitz-dom 的 `resolve_containers`, 最多 3 轮) 是容器尺寸一变就重算整个子树; 这里改成条件翻转才重算, 拖窗口大小的时候绝大多数帧不用多一轮.

## 查询

| 调用 | 用在 |
| --- | --- |
| `computed_value(node, 伪元素, 属性名) -> Option<String>`、`computed_values(node, 伪元素)` (一次全部)、`custom_property(node, 名字)` | `getComputedStyle`. 给的是计算值的序列化; 要排版结果的那些 (`width`、`height`、margin、padding、inset、`transform` 的矩阵…) 仍由宿主拿排版结果盖掉 |
| `matched_rules(node, 伪元素)` | DevTools 的 `getMatchedStylesForNode` (现在返回空): 每条命中规则的表、位置、选择器文字、特异性、来源. 命中列表里本来就有 |
| `value_source(&host, node, 伪元素, 长写名) -> Option<ValueSource>` (0.0.3 起) | 影子模式给差异分类, 以后也给 DevTools: 这个长写的值是谁给的. `Rule` 带表的 id、来源 (UA / 用户 / 作者)、是不是 `!important`、选择器文字 (单个复合选择器, 嵌套规则里是带 `&` 的原文)、声明的值 (指定值的序列化, 带 `var()` 的就是 `var(…)` 原文) 和外面套着的条件 (由外到内: `Media(查询文字)`、`Supports(条件原文)`、`Layer(名字, 匿名层是 None)`、`Scope`); 别的是 `Inline { important }`、`Hints`、`Animation` (动画层, 现在只有 `sample_animation` 的关键帧会有, 0.0.6 起)、`Inherited` (没有声明, 属性可继承, 有父元素)、`Initial`. 逻辑属性按元素的书写方向换成物理属性再查; 简写、自定义属性和不认识的名字给 `None`. 是在真正的层叠里记下最后胜出的那条 (经过 `revert` / `revert-layer` / `revert-rule` 往下找之后的那条), 不是另算一遍; 要的时候对这一个元素重新层叠一次, 平时的重算不记, 也不变慢 (2026-11-19, Mac release, 3754 个元素的页整页重算 40 次取最小: 改前 20.8 ms 左右, 改后 20.5 ms 左右, 在噪声里). 不管的: 层叠之后的修正 (`display` 的块化、`overflow` 的配对、`text-align: match-parent` 等) 改了值时仍报原来那条声明; 值经 `var()` 来时只报用 `var()` 的那条, 不追自定义属性是谁给的 |
| `sample_animation(&host, node, &Sample, 读哪个属性) -> Option<String>` (还没发版) | 阶段 5 的裁判 (`tests/wpt_interpolation.rs`), 以后真正的动画也走同一套插值: 在元素现在的样式上采样一个效果 (`Sample`: 属性、起止关键帧 `Keyframe::Value(文字)` / `Neutral`、各自的 `Composite`、`Driver` 是 CSS 动画 / Web Animations / CSS 过渡 (带 `all`、`allow_discrete`)、进度) 在进度处的值, 返回 `读哪个属性` (长写或简写) 的计算值, 不留状态. 做法见 [incremental.md](incremental.md)「动画和过渡」的「现在做到的」. 自定义属性现在给 `None` |
| `supports(条件)`、`supports_declaration(名字, 值)` | `CSS.supports`、`@supports` |
| `media_matches(文字)` | `matchMedia` |
| `parse_color(文字) -> sRGB`、`parse_transform(文字) -> 矩阵` | canvas、DOMMatrix |
| `matches(node, 选择器)`、`closest`、`query_first(根, 选择器)`、`query_all` | 选择器 API. 解析结果按文字缓存 (现在每次调用都重新解析) |

## 计算值的类型归谁

归 acss (`acss::values::computed`). 是普通的数据类型, 照使用方的用法设计:

- 长度是 `f32` 的 CSS 像素. 「长度或百分比」只有一种用法: `resolve(基准)`; 绝大多数 `calc()` 化简成「像素 + 百分比」两个数, 化不掉的
  (`min()` / `max()` / `clamp()` 里混着百分比) 才留一棵树.
- 颜色给 `to_srgb(current_color)`; 使用方不用认颜色空间.
- 变换给 `to_matrix(参考框)`.
- 不会出现 NaN 和无穷 ([stability.md](stability.md)).
- 名字类的 (网格线名、动画名、字体族、计数器名) 是共享的字符串, 不是原子.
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
