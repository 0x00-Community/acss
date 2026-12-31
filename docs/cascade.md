# 从样式表到计算值

一个元素的计算值是怎么算出来的: 样式表 → 规则索引 → 选择器匹配 → 命中列表 → 层叠. 哪些元素要算、什么时候算, 见 [incremental.md](incremental.md);
存放见 [data-model.md](data-model.md).

算一个元素 (`Engine::compute`) = 收集命中的规则 (`Stylist::collect`) + 层叠 (`cascade::cascade`). `display: none` 的元素自己有样式, 它的后代不算不存;
`computed_value` / `style_of_undisplayed` 从最近的有样式的祖先往下现算, 不存 (有测试保证和正常遍历算出的一样).

## 样式表

一张表 (`src/stylesheets/`) 是一棵规则树 (`Rule`): 样式规则 (选择器列表 + 声明块 + 嵌套的规则)、条件块 (`@media`、`@supports`、`@container`、`@scope`、
`@starting-style`)、`@layer` (块和声明语句, 可以匿名)、`@import` (指向另一张表)、`@namespace`、`@property`、`@keyframes`、`@font-face`、`@position-try`、
`@page` 的边距规则, 其余 CSSOM 看得见的 at 规则 (`@page`、`@counter-style`、`@font-feature-values`、`@font-palette-values`、`@view-transition`) 是
`Rule::Other`. 每种规则都能序列化回文字 (CSSOM 的 `cssText`).

解析在 cssparser 的分词之上, 照 CSS Syntax 的出错恢复: 坏的声明丢那一条, 坏的选择器丢那条规则, 其余照常. 嵌套层数有上限 (`PARSE_NESTING`), 超了的那一块当解析失败.
解析按来源分两种模式 (`ParseMode`): UA 来源的表多认属性表里的 UA 专用关键字 ([data-model.md](data-model.md)「属性表」), 别的来源不认.
怪异模式的文档里别的来源换成 `ParseMode::Quirks`, 多认不带单位的长度和不带 `#` 的颜色 ([data-model.md](data-model.md)「怪异模式的值」).
UA 来源的选择器还多认一个伪类 `:-moz-table-border-nonzero` (blitz 的 UA 表用 Gecko 的写法): HTML 对 `table` 的 `border` 属性「有, 且按非负整数的规则
解析不是 0 (解析出错也算)」的要求 (`0`、`0px`、`+0`、`-0` 算 0, `abc`、空值、`-1` 算出错), 选择器做不到, 所以解析成对 `border` 属性的一种专用比较
(`AttrOp::HtmlNonzero`), 特异性、规则索引和属性变了的失效都和 `[border]` 一样, 序列化写回原来的伪类. 作者表、`CSS.supports`、`matches()` 不认.
带 `var()` 的值记着自己的模式, 替换后照它再解析; 换掉一张表的文字照这张表的来源.

各种 at 规则怎么进层叠:

- `@supports` 在解析时求值, 含 `selector()`、`at-rule()` 和 `named-feature()` (认得的名字在 `supports::NAMED_FEATURES`, 说的是宿主的排版:
  两个轴各找各的滚动容器, 锚点按变换后的位置算). `at-rule()` 只对 acss 当规则解析的 `@media` / `@supports` / `@layer` / `@namespace` / `@import` /
  `@scope` / `@property` / `@keyframes` (含 `@-webkit-keyframes`) 给真 (`supports::SUPPORTED_AT_RULES`). `selector()` 比样式规则里的选择器严:
  只能是一个复合选择器, 用样式表的 `@namespace` 前缀, `:is()` 这类宽容列表里有一项不认得就是假, 不认得的 `::-webkit-*` 伪元素是假 (样式规则里照兼容规则收下它,
  只是从不匹配); WPT `css-conditional/at-supports-*`. 括号里的条件后面还跟着别的记号 (`((color: green) bad)`) 照 Conditional 3 当 general-enclosed, 是假,
  不让整条 `@supports` 作废 (WPT `css-supports-042.xht`).
- `@import` 的表由宿主取 ([host-interface.md](host-interface.md)「`@import`」), 给了文字后照它的位置、媒体、`supports()`、`layer` 层叠; 深度有上限
  (`IMPORT_DEPTH`), 成环的那一条忽略; 没加载的计数在 `Stylist::skipped_imports`.
- `@property` 解析成注册 (描述符不全、语法或初始值不合法的整条丢掉), 见 [data-model.md](data-model.md)「自定义属性」.
- `@keyframes`、`@font-face`、`@counter-style` 见下面各自的一节. `@starting-style` 里的规则只用来算起始样式, 见下「规则索引」和 [incremental.md](incremental.md)「动画和过渡」.
- 不进层叠的 at 规则计数在 `SheetStats::ignored_at_rules` (不含 `@keyframes`), 留在规则树里给 CSSOM 和 `font_faces`.
- 样式规则里嵌套的规则见下「嵌套规则」 (`SheetStats::nested_style_rules` 还在, 总是 0).
- 伪元素不是 `Pseudo` 里那几种 (见下「伪元素」) 的选择器, 和伪元素后面还跟着别的 (`::before:hover`) 的, 不进索引, 计在 `SheetStats::pseudo_element_selectors`.

**三种改法.** 失效都只对动到的规则做 ([incremental.md](incremental.md)「规则变了」); 规则索引只在末尾追加时不重建 (见「规则索引」).

- **单条插删** (`insertRule` / `deleteRule`, CSS-in-JS 的生产模式): 见下「CSSOM 和层叠用同一棵规则树」.
- **改一条规则** (声明或选择器): 声明变了换一个新的声明块; 选择器变了见下「改选择器」.
- **整表换文字** (`set_sheet_text`; `<style>` 的文字变了, CSS-in-JS 的开发模式是往里追加): 重新解析. 解析时给每条顶层规则记它源码文字 (去掉两头空白) 的
  128 位哈希 (`Stylesheet::sources`), 前面不产生规则的那些 (`@namespace`、坏规则) 的文字也混进后面每条的哈希. 新旧两份按哈希取公共的前缀和后缀
  (`Stylist::splice`), 前后缀里的规则留着原来的规则对象 (所以 `:has()` 锚记的键还有效), 中间不一样的那段才当成删和插, 失效只对这一段做.
  只在末尾多了规则 (没有删的) 时规则索引接着追加, 别的情况整个重建. 旧的表对象被别处共用、或者哈希的条数对不上规则数时, 退回整张换.
  所以「在末尾追加一条」的代价是一次分词加一次追加.

### CSSOM 和层叠用同一棵规则树

CSSOM 看得见的规则都在 `Rule` 里, 层叠的遍历跳过不管的那些; CSSOM 的路径 (表 + 下标列表, [host-interface.md](host-interface.md)「样式表和 CSSOM」)
直接按这棵树的列表数, 没有第二份「CSSOM 树」, 所以两边不会对不上.

- 样式规则里嵌套规则之后的声明 (和 `@media` 这类块里直接写的声明、`@scope` 规则体的声明) 包成的规则带 `declarations_only`, CSSOM 里是
  `CSSNestedDeclarations`.
- `@scope` 记下有没有写起点 (`implicit_start`), 序列化时不写补出来的 `&`; `@scope` 规则体和界限里补出来的 `:scope` 关系 (`Complex::implicit_scope`)
  序列化时也不写 (WPT `css-nesting/nested-declarations-cssom.html` 的 `.b { }`、`css-cascade/scope-cssom.html`); 嵌套规则补出来的 `&` 照写
  (WPT `css-nesting/parsing.html` 的 `& .foo`).
- `@font-feature-values`: 前导是族名列表 (不许通用族名和 `--` 开头的名字, 写错整条无效); 特性块里的定义是 `名字: 非负整数+`, 名字区分大小写、
  照标识符转义写回, 个数照块的种类 (`@styleset` 至少一个, `@character-variant` 一到两个, 其余正好一个), 不合的那条丢掉; 同名的后写的原位覆盖,
  同种的块合并 (WPT `css-fonts/test_font_feature_values_parsing.html`).
- **插入** (`insert_rule`): 按插入位置的上下文解析这一条 (外层样式规则的嵌套链、`@scope` 的根、表的 `@namespace`; 插进导入的表时用那张表的).
  照 CSSOM 先查下标 (IndexSize)、再解析 (Syntax)、再查位置: `@import` 只能在 `@import` / `@layer` 语句后面, `@namespace` 只能在 `@import` / `@namespace` 中间,
  别的规则不能插在它们前面 (HierarchyRequest); 表里有别的规则时插 `@namespace` 是 InvalidState; 块里插 `@import` / `@namespace` 是 HierarchyRequest.
  插入和删除记的表大小是同一个量: 规则序列化后的长度 (关键帧是关键帧的), 加上它下面导入的表的文字长度, 所以插了又删回到原来的大小.
  表的 `@namespace` 表 (`Stylesheet::namespaces`) 和没有样式规则的 `@scope` 的起点 / 界限里的原子也算进原子表清扫时的「还在用」, 插入时会接着用它们.
  在样式规则 (或它里面的块、`@scope`) 里, 解析不成规则的文字再按声明解析, 有声明就插一条 `CSSNestedDeclarations` (CSSOM「insert a CSS rule」的 nested 那一步).
  `@keyframes` 里是 `appendRule`: 永远加在最后; `@page` 里只收边距规则.
- **删除** (`delete_rule`): 照 CSSOM 查下标; 表里还有别的规则时删 `@namespace` 是 InvalidState.
- **改声明** (`rule_style_*`): 换一个新的声明块 (`Arc`), 对这条规则做失效.
- **改选择器** (`rule_set_selector_text`): 按规则所在的上下文解析新选择器, 不合法就不动 (CSSOM 不抛错). 嵌套规则的 `&` 指向父规则的选择器列表 (`Nest`),
  特异性在解析时就按父列表算进去了, 包出来的声明规则抄的也是父列表, `@scope` 的起点也相对父规则, 所以父规则换了选择器, 整棵子树都得跟着重建,
  只换父规则的列表不对. 做法 (`Renest`): 规则留着自己的声明块和子规则列表, 从上往下逐个重建: 嵌套的样式规则按新的父规则重新解析自己的选择器
  (从它的序列化), 声明规则换成新的父列表, 里面的 `@scope` 重新解析起点、换一个新的 `Scope` (它里面的规则指向新的). 列表的形状不变, 宿主手里的子规则路径不会挪
  (不能把「新选择器 + 规则体的序列化」整条重新解析: 开头的 `CSSNestedDeclarations` 会并回父规则的声明里, 路径就挪了).
- 失效和整表换文字的差量一样: 动到的那一条规则 (不是它的顶层祖先: 祖先是 `@layer` 时 `Targets::add_rules` 会整页重算) 改之前的目标标「重新匹配自己」,
  改之后的进待确认; 在最后一张作者表的顶层末尾追加接着用增量的索引, 别的改动丢掉索引下次重建. `@keyframes` 的改动只重算 `animation-name` 用到这个名字的元素
  ([incremental.md](incremental.md)「规则变了」).
  动到的顶层规则的源码哈希换成新的, 之后 `set_sheet_text` 给回原来的文字时不会把改过的规则对象当成没变留下来.
- 序列化照 CSSOM 和 Chrome: 条件块 `@media screen {\n  规则\n}` (空的是 `@media  {\n}`, 媒体列表是空的时中间两个空格), 样式规则没有子规则时一行
  (`div { color: red; }`, 空的 `div { }`), 有子规则时 `div {\n  声明\n  子规则\n}` (子规则的换行不再缩进, 规范就是这样), `@keyframes` 照条件块排,
  关键帧 `0% { … }` (`from` / `to` 写成 `0%` / `100%`), `@font-face` / `@page` / `@counter-style` 这些一行, `@import url("…") layer(…) supports(…) 媒体;`,
  `@namespace 前缀 url("…");`. 关键帧的 `animation-timing-function` / `animation-composition` 存在关键帧自己身上 (不在声明块里), 读 `style` 时接在声明后面.
  `@supports` 的条件原样 (WPT `supports-conditionText.html` 要求保留原来的空白), `@container` 的条件规范化.
- 规则体可以是声明块 (`@position-try`、样式规则) 或描述符列表 (`@font-face`、`@page`、边距规则、`@counter-style` 这些; 名字和值的原文, 去掉两头空白).
  `@page` 只收页面描述符 (`size`、`page-orientation`、`marks`、`bleed`) 和 margin / padding / border / background / color 这几族属性
  (WPT `cssom/rule-restrictions.html` 的 `transform` 不收), 值按各自的语法查 (`src/stylesheets/page.rs`). 简写拆成长写存, 写出来时再合 (中间夹着同一逻辑组的别的属性时不合: 合了就会挪到它们前面, 再解析一遍结果不同); 值里有 `var()`
  的简写整条存. 改属性走 `page::set` / `page::remove`, 简写盖掉它管的长写; `@position-try` 只收 css-anchor-position 列的属性 (inset、margin、尺寸这几族,
  `align-self` / `justify-self`, `position-anchor`, `position-area`), 不收自定义属性和 `!important`; `@font-face` 见下「`@font-face`」, `@counter-style` 见下「`@counter-style`」, `@font-palette-values` 见下「字体的规则」. 别的描述符列表不查值.

### 声明块和声明值

- 声明块 (`src/properties/block.rs`) 按出现顺序存条目, 再记一个长写的位集 (`LonghandSet`) 和自定义属性的个数. 按名字找条目时先看位集 / 个数, 没有就不找;
  条目不到 `INDEXED_FROM` (12) 条的块顺着找 (样式表里的块多半只有几条), 到了也要等第一次按名字找时才建按名字的哈希表 (`OnceLock`, 加条目时有表就跟着记,
  删条目时扔掉). 层叠顺着条目读, 不按名字找, 所以加载样式表时一张都不建 (简写展开后过 12 条的块很常见). 自定义属性名是页面给的字符串, 照「表的哈希」用标准库的
  SipHash, 见 [stability.md](stability.md). 两个块相等只比条目, 不比这张表.
- 解析期的 `BlockBuilder` 查重同样先看位集: 长写第一次出现不查表; 第一次重复时才建按长写编号直接下标的位置表 (扫一遍已有的条目), 之后每次重复 O(1),
  所以 `all` 重复几千遍仍是线性的; 自定义属性用按名字的表. 长写在解析期不算哈希.
- 一条声明的值要过几遍记号: 先读到分号拿到原文, 拆 `!important` (`split_important`), 找 `var()` / `random()` 这类要替换的函数 (`scan_property_value`),
  再真正解析. 中间两遍有字节级的快路: 值里没有 `!` 就不可能有 `!important`; 值里没有 `( ) [ ] { } ; ! " '` (`plain_value`) 时扫描一定什么都找不到、
  也一定不报错 (函数、块、坏字符串和坏 URL、闭括号、分号都离不开这些字节), 直接跳过. `text::contains_function` 没有 `( [ {` 时、`contains_delim` 没有那个字符时
  同样直接答「没有」(深嵌套的块在前者里算「有」, 所以三种括号都要看). 单元测试 `plain_values_need_no_scan` 拿 20 万条随机拼的值比快路和完整扫描.
  补齐没闭合的块 (`close_open_blocks`) 按去掉的前导空白算偏移.

### 媒体查询

`src/stylesheets/media.rs`: Media Queries 4 的语法 (含范围写法、`not` / `only`、`and` / `or`), 三值逻辑 (认不得的特征是「不知道」, 整条不命中). `sizes.rs` 用同一套条件解析 `<img sizes>`.
`@media` 后面什么都不写是空列表, 和 `all` 一样命中 (WPT `mq-invalid-media-type-006.html`); 逗号之间空着的那一项才是 `not all`.
特征见代码里的 `FEATURES`; 老网页的 `-webkit-device-pixel-ratio` (和 `-webkit-min-` / `-webkit-max-` 前缀的) 是写成数的 `resolution` (`(-webkit-min-device-pixel-ratio: 1.5)` 就是
`(min-resolution: 1.5dppx)`), `-webkit-transform-3d` 的值总是 1, 两个都按原名序列化; `scripting` 是 `enabled` (acde 跑脚本; `@media (scripting: none)` 不命中, 和 Chrome 一样);
长度里的 `em` 按初始字号算 (默认 16px, 见 [data-model.md](data-model.md)「用户的字号设置」). 数、比和分辨率也收数学函数 (`(resolution >= calc(2x - 96dpi))`、
`(aspect-ratio > calc(sign(17px - 1rem) * 59) / 79)`): 解析时只查类型, 匹配时和长度一样按初始字号求值, 负数夹到 0
(WPT `mq-calc-resolution.html`、`mq-calc-sign-function-003/004.html`).

### `@keyframes`

`src/stylesheets/keyframes.rs`. 照 css-animations-1 解析成规则 `Rule::Keyframes(Arc<KeyframesRule>)`, `@-webkit-keyframes` 一样.

- 名字是 `<custom-ident>` (不能是 `none`、`default` 和 CSS 全局关键字, 不分大小写地比) 或非空的 `<string>`, 名字本身区分大小写; 不合法的整条规则丢掉,
  计入 `invalid_rules`. 可以在 `@media`、`@supports`、`@layer` 里, 不能在样式规则里 (CSS Nesting 只收条件规则), 写在样式规则里的当无效.
- 关键帧块的选择器是 `from`、`to`、0% 到 100% 的百分比 (`calc()` 在解析时能算成一个百分比的也收) 的逗号列表; 有一项不合法 (超出范围、`entry 10%`
  这种时间线范围名、要元素才算得出的 `calc()`) 整个关键帧块丢掉, 计入 `invalid_rules`.
- 块里的声明照样式规则的解析, 但 `!important` 的整条忽略, 属性表里不能动画的 (`animation = "none"`) 丢掉. 例外是 `animation-timing-function` 和
  `animation-composition`: 只认它们自己的长写 (`animation` 简写整个丢), 不进声明块, 存成这一块的 `timing` (列表的第一项) 和 `composition`
  (`initial` / `unset` 存成初始值, 别的全局关键字和带 `var()` 的当没写). 自定义属性留着.
- `KeyframesRule` 留源码顺序的块 (`blocks`: 偏移列表、声明块、`timing`、`composition`), 另外建好按偏移排的 `frames()`: 每个偏移一项, 偏移、`timing`、
  `composition` 都一样的块合成一项 (后面的声明盖前面的), `timing` 或 `composition` 不同的同偏移块各留一项 (css-animations-2, 和 Web Animations 的
  `getKeyframes()` 一样), 排序稳定.
- 上限: 一个关键帧块的选择器数 (`KEYFRAME_SELECTORS`), 一条规则的关键帧数 (`KEYFRAMES`, 每个偏移算一个), 见 [stability.md](stability.md)「上限」.

**名字表.** `Stylist::keyframes(device, 树, name)` 给这个名字在这棵树里赢的那条, `Engine::keyframes(name)` 给文档的. 和 `@property` 的注册一起在建索引的第一遍收: 只看启用的、
媒体匹配的表, 里面不匹配的 `@media` 和假的 `@supports` 里的不算. 同一来源里按 layer 的顺序排 (稳定排序, 同一层里后写的赢), 不在 layer 里的排最后,
所以赢过所有 layer 里的 (css-cascade-5「Layering name-defining at-rules」); 来源之间作者的盖用户的盖 UA 的. 名字精确比较.
作者的 `@keyframes` 按表所在的树分开放. `animation-name` 赢的那条声明写在哪棵树 (`ComputedStyle::animation_tree`; 内联样式是元素自己的树, `inherit` 连树一起继承),
先查那棵树的, 没有就查宿主所在的树, 一层层到文档, 最后才是用户和 UA 的 (css-scoping「tree-scoped names」; Chrome 159 不往外层找, Firefox 和 Safari 找). 所以两个组件里同名的动画互不相干, `::part()`、`:host`、`::slotted()` 的规则用它自己那张表那边的.
加、删、改、换媒体、启停一张含 `@keyframes` 的表 (在条件块里也算) 只重算 `animation-name` 用到这些名字的元素 ([incremental.md](incremental.md)「规则变了」);
`@property` 的表只在注册表真变了时整页重算 (`Engine::restyle` 开头比), 每个组件各带一份同样的注册时不重算.

### `@font-face`

`src/stylesheets/font_face.rs`. 描述符照 css-fonts-4/5 查值并规范化, 不合法的那一条丢掉 (WPT `css-fonts/parsing/font-face-*.html`):

- `font-family`: 字符串或标识符序列, 单个 CSS 全局关键字和 `default` 不行.
- `src`: 逗号分开的若干项, 每项是 `url()` 后面可选 `format()` (一个字符串或 `collection` / `embedded-opentype` / `opentype` / `svg` / `truetype` / `woff` /
  `woff2`) 和 `tech()` (逗号列表), 或 `local(字体名)`; 坏的项丢掉, 一项都不剩才整条无效; `url()` 写成带引号的.
- `font-weight` (`auto` 或一到两个 `normal` / `bold` / 1 到 1000 的数)、`font-style` (`auto` / `normal` / `italic` / `oblique` 加零到两个 -90deg 到 90deg 的角度, 零也要带单位)、
  `font-stretch` (`font-width` 是同一个描述符; `auto` 或一到两个关键字 / 非负百分比)、`unicode-range`、`font-display`.
- `ascent-override` / `descent-override` / `line-gap-override` (`normal` 或非负百分比, 百分比照写的数字写回, `100000000000%` 不变)、`size-adjust`.
- `font-feature-settings` / `font-variation-settings` 借属性的解析和序列化.
- 别的名字 (`font-variant` 这些) 丢掉. 描述符不收 `!important`.

### `@counter-style`

`src/stylesheets/counter_style.rs`. 名字是 `<counter-style-name>` (自定义标识符, 不能是 CSS 全局关键字、`default`、`none`), 另外 `decimal`、`disc`、`square`、
`circle`、`disclosure-open`、`disclosure-closed` 不能重定义 (不分大小写), 名字不合法整条规则丢掉. 描述符照 css-counter-styles-3 查值并规范化, 不合法的那一条丢掉
(WPT `css-counter-styles/counter-style-at-rule/*-syntax.html`):

- `system` (`cyclic` / `numeric` / `alphabetic` / `symbolic` / `additive`、`fixed` 加可选整数、`extends 名字`)、`symbols` (一个以上的符号)、`negative` (一到两个符号)、
  `prefix` / `suffix` (一个符号).
- `range` (`auto` 或逗号分开的若干对 `整数 | infinite`, 下界大于上界整条无效)、`pad` (非负整数和符号, 先后随意, 写回成「整数 符号」)、
  `additive-symbols` (逗号分开的「非负整数 符号」, 先后随意, 权重必须严格递减)、`fallback` (名字)、`speak-as` (`auto` / `bullets` / `numbers` / `words` /
  `spell-out` 或名字).
- 符号是字符串 (写回成双引号)、自定义标识符或图像 (借 `list-style-image` 的解析和序列化, `url()` 写成带引号的). 整数可以是 `calc()`, 这时不查范围和先后.
- 描述符不收 `!important`. 有没有必需的描述符 (`symbols` 个数这些) 不影响规则留在 CSSOM 里.

用规则写数字在 `src/counters.rs` (`Engine::counter_text`, 接口见 [host-interface.md](host-interface.md)「计数器的文字」):

- 名字从元素所在的树往外找, 每棵树里最后一条生效的规则赢, 都没有才用预定义的. 名字先照原样找, 预定义的不分大小写.
- 定义不完整的规则 (`symbolic` 没有符号、`alphabetic` / `numeric` 不到两个、`additive` 没有加法符号、`extends` 又写了 `symbols` 或 `additive-symbols`) 当没有.
  `extends` 一层层并上去; 没有那个名字时当 `decimal`, 绕成环的每一条都当 `extends decimal`.
- 写不出来 (不在 `range` 里, `additive` 凑不齐, 太长) 就用 `fallback`, 绕成环或到头时用 `decimal`; 前后缀还是原来那个样式的.
- 预定义的照 css-counter-styles-3 §6 写在 `src/counters/predefined.css`, `cjk-*`、`japanese-*`、`korean-*`、`*-chinese-*` 和 `ethiopic-numeric` 是算出来的.
  规范只要求前几种到 9999, 这里照 §7.2 按万分组写到 `i32` 的头 (万、亿); 中文补零, 韩文组间空一格, 「一」省不省按各自的习惯. Chrome 的日文到 9999 为止.
- `pad` 按码点数, 规范要按字素簇数: 只有符号里带组合字符时不同.

### 字体的规则

`@font-feature-values` 和 `@font-palette-values`. 收进来的规则在 `src/font_rules.rs`, 和 `@counter-style` 一起建索引: 先按层的先后, 再按出现的先后, 不分影子树.
族名不分大小写. 宿主拿 `Engine::font_rules()` (接口见 [host-interface.md](host-interface.md)「字体的规则」).

- `@font-feature-values`: 同一个族的几条规则里的名字合在一起, 同一块里同名的后来的赢. 名字换成 OpenType 特性: `stylistic(x)` 是 `salt`, `styleset(x…)` 每个数 (1 到 20) 是
  一个 `ss01` 到 `ss20`, `character-variant(x…)` 的头一个数 (1 到 99) 是 `cv01` 到 `cv99`、第二个数是它的值 (没写是 1), `swash(x)` 是 `swsh` 和 `cswh`,
  `ornaments(x)` 是 `ornm`, `annotation(x)` 是 `nalt`; `historical-forms` 是 `hist`, 不用名字. 族里没有的名字什么也不做.
- `@font-palette-values` 的名字是 `--` 开头的标识符 (`--` 自己也行). 描述符照 css-fonts-4 查值并规范化 (`src/stylesheets/font_palette.rs`), 不合法的和不认识的丢掉:
  `font-family` 是不含通用族的族名列表, `base-palette` 是 `light`、`dark` 或非负整数, `override-colors` 是逗号分开的「非负整数 颜色」. 颜色不能与元素有关:
  不收 `currentcolor`、系统颜色、`light-dark()` 和里面有它们的 `color-mix()`. 也不收 `sibling-index()` 和 `random()`. 没有 `font-family` 的规则选不中.
- 同名的几条里用最后一条含这个族的; 没有就当 `normal`. `base-palette` 没写、超出字体有的、或者字体没有标 `light` / `dark` 的调色板时, 用第 0 个. 超出的颜色序号不管.
- `palette-mix()` 逐个颜色照 `color-mix()` 混. `font-palette` 能插值: 中间是 `palette-mix(in oklab, …)`, 进度不在 0 到 1 里时是那一端, 两头一样时就是它;
  动画叠动画时 `palette-mix()` 会越套越深, 上限和颜色的插值共用 `COLOR_INTERPOLATIONS`. 不能相加 (`add` 当 `replace`).
  读出来时 `in oklab` 省掉 (WPT `font-palette-computed.html` 要这样), Chrome 159 写着, `font-palette-interpolation.html` 有两条按写着的比, 因此不过.

### 嵌套规则

样式规则的规则体里可以再写样式规则和 `@media` / `@supports` / `@layer` 这类条件块. 做法:

- 每条嵌套规则带一个指向父规则的引用 (`Nest`: 父规则的选择器列表, 加父规则自己的引用, 一条链). `&` 不展开成父选择器的拷贝: 匹配到 `&` 时拿链上的父列表
  对同一个元素匹配 (等同 `:is(父列表)`), 父列表里的 `&` 再往上一环. 抄的话嵌套几层、每层写两个 `&` 就是指数级的膨胀; 现在内存是线性的.
  匹配会成倍展开, 所以每算一次 `&` 记一步, 由匹配的步数预算截住 (有单元测试: 28 层、每层 4 路).
- `&` 的特异性是父列表里最大的那个 (和 `:is()` 一样), 解析嵌套规则的选择器时算好. 父列表里带伪元素的那几条不算 (它们经 `&` 也匹配不到元素);
  顶层的 `&` (没有父规则) 等同 `:scope`, 特异性是 0.
- 嵌套规则的选择器是相对选择器: 以组合符开头 (`> .b`、`+ .c`) 的, 和整条里 (含 `:is()` 这类的参数里) 没有 `&` 的, 在最左边补一个 `&` (没写组合符就是后代).
  嵌套规则的选择器列表不宽容: 有一条不合法整条规则丢掉. 「有没有 `&`」连 `:is()` / `:where()` 里因为不合法被丢掉的那几项也算 (`:is(.b, !&)` 不补 `&`):
  丢掉的那段文字里任何深度有 `&` 记号就算有.
- `:has()` 不能套 `:has()`: `:has()` 的参数里的 `&`, 父规则链上哪一环的选择器里有 `:has()`, 就不匹配 (`Nest::has` 在建链时算好).
- 声明的先后照源码: 规则体开头的声明是这条规则自己的声明块; 出现过嵌套规则之后再写的声明, 包成一条选择器是 `&` 的规则放在那个位置 (CSSNestedDeclarations),
  所以它和前面嵌套规则的先后是对的. 直接写在样式规则里的条件块 (`.a { @media … { color: red } }`), 它里面的声明同样包成 `&` 规则.
- 嵌套的深度由解析的嵌套上限管 (超了的那一块当解析失败).
- 嵌套规则的 CSSOM (`cssRules`、`insertRule` 进嵌套规则、改父规则的选择器) 见上「CSSOM 和层叠用同一棵规则树」.
- 最右一段只有 `&` 的规则 (上面包出来的那种) 在规则索引里没有键, 进通用桶, 每个元素都要试一次; 没按父列表分桶.

### UA 样式表

UA 样式表由宿主给文字 (`Shared::new(&[文字…])`; blitz 给它的 `default.css` 和 libacde `src/render/engine.rs` 的 `UA_EXTRA`, 约 26 KB), 建 `Shared` 时解析一次
(原子进「进程共享」那层, [data-model.md](data-model.md)「原子」), 再建一份**共享的规则索引** (`SharedRules`: 条目、桶、依赖表、`@property`、`@keyframes`), 只读.
每个文档的索引分两段, 编号连着: `0..n` 是共享的那段 (各文档同一份), 文档自己的用户、作者规则从 `n` 往后编, 出现顺序也接着共享段往下数.
收集规则时两段的桶都走一遍, 依赖表的查询两段取并 (`reach` 按位或、`sibling_reach` 取大、`:has()` 的表先查自己的再查共享的).

数字 (chat 页, `tests/common/html.rs` 的 `load_wpt_page` 连着建 2000 个文档、各重算一次, 取平均, M3 Pro): 每个文档自己解析、自己建索引时加载 570 微秒、
第一次重算 75 微秒; 共享时 110 和 33 (完全没有 UA 表时 30).

- **`@media` 不在建索引时判.** 共享的那段要对任何 `Device` 都对, 所以 UA 表里每个 `@media` 块记一位 (最多 64 个), 每条规则记它外面那些块的位;
  文档建索引时按自己的 `Device` 算一次哪些位成立, 收集规则时位不全成立的规则跳过. 不成立的块的规则也进了依赖表和 `wide` / `siblings` 这些标记,
  只会多失效、不会少 (blitz 的 `default.css` 里不成立的块只多一个 `:popover-open` 的状态依赖).
- **共享不了就各自建.** UA 表里有 `@import`, `@media` 里有 `@layer`、`@property`、`@keyframes` (它们的生效与否会改层的顺序和注册表), 或者 `@media` 块超过 64 个,
  或者超了表数、大小的上限: `Shared` 不准备共享的东西 (记一条警告), 每个文档自己解析、自己建索引. 一个文档里 UA 来源的生效的表不正好是共享的那几张
  (删了、停用了、换了文字、改了基地址、前面或后面又加了 UA 表) 时, 这个文档建索引时整个自己走一遍 (共享的表照样读, 原子在共享层里照样认), 结果一样, 只是慢.
  停用后再启用又回到共享的索引.
- **测试.** `tests::shared_ua` (单元) 和 `tests/shared_ua.rs` (真页面: 共享的和不共享的引擎比每个元素的计算值、`::before` / `::after` / `::marker`、
  九个属性的来源, 三种 `Device`, 中途翻 `print`, 删第一张 UA 表, 还有 12 轮增量的改动 (每轮 6 个随机元素改 class、`hidden` / `open` / `disabled` / `type` /
  `lang` / `dir` 这些 UA 规则看的属性, 或翻 hover / focus / checked 这些状态, 再重算比一遍, 查两段依赖表取并有没有漏失效)); perf 的 10 个页面和
  WPT `html/rendering`、`css/css-lists` 等 8 个目录里每三个取一个共 1997 个页面, 0 处不同. 故意弄坏来验这个测试: 把「位不全成立的跳过」去掉,
  10 个页面上报 645 处不同; 依赖表只查文档自己那段, 增量那几轮报出不同.

## 规则索引

`src/stylist.rs`. 样式规则摊平成**条目** (`IndexEntry`), 选择器列表里每条复杂选择器一个, 声明块是空的规则不进. 条目记: 选择器列表和第几条、特异性、
来源的级别 (普通的和 important 的)、layer 的名次、出现顺序、声明块、基础网址、嵌套链 (`Nest`)、作用域链 (`Scope`)、`@container` 链、所属元素、
祖先要求、要不要重新验 (给下面「命中列表共用」); 另有一张旁表记它所在的表和外面的条件链 (给 `value_source`). 条目编号就是它在索引里的次序.
索引的上限见 [stability.md](stability.md)「上限」(`RULES`).

**建.** 按来源 UA → 用户 → 作者, 来源里按表的顺序走规则树 (`walk_origin`), 只看启用的、媒体匹配的表. 第一遍收 layer 树 (`LayerTree`)、`@property`、
`@keyframes`; layer 的名次按第一次出现建树、后序编号: 子 layer 在父 layer 自己的规则之前, 不在任何 layer 里的规则最后. 第二遍发条目, 出现顺序是整个索引的
一个计数. 条件:

- `@supports` 在解析时已经求了值, 假的块不进.
- 文档自己的 `@media` 在建的时候按 `Device` 判, 不成立的块的规则不进索引; 设备变了索引整个重建 (要重算哪些元素见 [incremental.md](incremental.md)「环境变了」).
  共享的 UA 那段不这样, 见上「UA 样式表」.
- `@container` 和 `@scope` 是逐元素的, 在选择器匹配上之后求 (`match_unfiltered`).
- `@starting-style` 里的规则照它的层和先后进同一个索引, 记上 `starting`; 平时的匹配跳过它们, 只有算起始样式 (`Subject::Starting`) 时才算数. 它们不参加失效
  (`Rules::depends_on` 不记它们): 起始样式只在元素第一次有样式那一刻算一次, 之后变了什么都不用重算. 里面的 `@keyframes`、`@layer`、`@font-face` 和写在外面一样.

索引是 `Option<Box<Index>>`: 改动把它清掉, 下一次要用时 (`ensure_index`) 整个重建, `Stylist::generation` 加一; 例外是下面「追加的规则不重建索引」.
放在堆上是因为索引里每种伪元素两套桶, 放在引擎里的话宿主或基准每挪一次引擎就要拷几 KB (引擎本身因此从约 6 KB 降到 1 KB; 基准每次采样把引擎移出再移回,
这占了 MDN 上不做事的改动的一半时间). 依赖表 (`src/selectors/deps.rs`) 和新规则确认用的键集合用快的哈希 (用 SipHash 时 Tailwind 上重建约 15% 花在哈希上);
`@media` / `@supports` 的条件在重建时只存共享的引用, 到 `value_source` 要的时候才写成文字.

**分桶.** 条目按最右一段的键放进桶 (`Buckets`), 桶里存 `Slot` (条目编号、要不要重新验、祖先要求). 键按这个次序挑:

1. id.
2. class / 属性名 / 标签里加入时桶最短的那个 (一样长时 class > 属性名 > 标签). 挑最短的是为了不让一个常见的 class (`.x.c1` … `.x.c5000`)
   把几千条规则堆进一个桶, 每个 `.x` 元素都要全试一遍. 类型和属性选择器按小写和原样两个原子各放一份 (元素存的是宿主给的原样, HTML 文档里的 HTML 元素本来就是小写).
3. 复合选择器自己没有这些键时, 看里面的 `:is()` / `:where()`: 每个分支 (不是相对选择器) 都挑得出键时, 规则放进每个分支的桶 (同一条规则在几个桶里,
   收集时按戳去重), 一层层往里找, 最多 `SELECTOR_NESTING` 层 (Tailwind v4 的 `:where(.space-y-2 > :not(:last-child))`、
   `:is(:is(.\*\:\*\:first\:pt-0 > *) > *):first-child`).
4. `:root` 进根桶, 只有文档元素查; 带命名空间网址的 `ns|*` 进命名空间桶, 按元素的命名空间查; 只剩状态伪类的, 按那个状态位进状态桶, 元素有这一位才查.
5. 都没有的进通用桶.

都是必要条件: 不满足的元素一定不匹配, 所以只影响挑候选, 匹配和特异性照旧. 第 3、4 步的理由: 数过 Wikipedia 整页重算里试过又不中的候选, 只有 1、2、5 时
大头在通用桶, 每个元素都要试 `:root` 的规则 (MDN 上几十条主题变量)、只有状态的 (`:focus`、`:popover-open`)、`svg|*`、`:is(.a, .b)` 这类多个分支的.

伪元素的规则按同样的键另外分桶, 每种伪元素一套 (`Rules::pseudo`); 再有一套只含声明了 `content` 的规则 (`Rules::pseudo_content`), 给 `::before` / `::after`
先问「会不会生成」(见下「伪元素」).

**收集候选.** 给一个元素找候选 = 走通用桶、它的 id、每个 class、每个属性名、标签、命名空间对应的桶, 是根时加根桶, 有某个状态位时加那个状态桶; UA 共享段和文档自己那段
各走一遍. 直接按桶的顺序走 (按桶回调, 不为桶的列表分配 `Vec`), 用一张按条目编号的戳表去重 (每次收集换一个戳, 表的长度跟着条目数, 戳回绕时整表清零),
只给命中的那几条按 (条目编号, 是不是 important) 排序. 匹配的先后只影响步数预算用完时哪些规则当不匹配. 不拷贝、不排序全部候选, 是因为把桶拷到一起再排序去重
在 Wikipedia 上占整页重算的约 19%; 和那样比, 测试机 B 整页重算 MDN 1.77 → 1.61 ms、Wikipedia 23.6 → 21.1、Tailwind 17.9 → 17.0、Stripe 25.9 → 24.5.

**祖先过滤** (stylo 的 bloom filter 那样). 每个条目记最多 4 个 (`ANCESTOR_KEYS`)「祖先上必须有」的键: 只算最右一段往左、中间都是后代或子组合符的那几段;
先 id 和 class, 再标签 (一段是祖先时, 里面名字没有大写字母的类型选择器, 这样 HTML 和别的命名空间的元素比的是同一个原子). 一段如果是祖先, 它里面只有一条选择器的
`:is()` / `:where()` 里那条最右一段的 class / id / 标签也是祖先要求, 那条选择器往左的后代 / 子组合符链上的也是.
`details:not([open]) > :not(summary:first-of-type)` 这类最右一段没键的规则, 不在 `details` 里的元素就不试了.

- 收集时第一次碰到有祖先要求的候选, 拿到这个元素的过滤器: 1024 位, 每个键两位, 放进所有祖先的本地名、id、class. 要求的有一个肯定不在就跳过这条, 不走匹配.
- 一次重算之内按元素记住 (`begin_pass` / `end_pass`): 父的过滤器记着时, 自己的 = 父的加父自己的键 (一次查表、一次插入, 不分配); 没记着时沿父链走到记着的那个,
  一路记下. 记住的个数上限 `ANCESTOR_FILTER_MEMO` (65,536), 满了清空. 祖先超过 `ANCESTOR_FILTER_DEPTH` (4096) 层不用过滤. 重算之外 (`pseudo_style_of` 这类)
  每次沿父链现建.
- 祖先要求连同编号存在桶里的 `Slot` 上, 先拿这份比过滤器, 不中的不去读条目 (条目一百多字节, 散在一个大数组里, 每读一条多半是一次缓存缺失;
  stylo 也是把祖先哈希和规则放在一起).
- 更多的桶键和标签祖先要求加上父推子的过滤器, 测试机 B (单线程钉核, 3 遍交替): 整页重算 MDN 1.62 → 1.21 ms、Wikipedia 20.9 → 18.0、Stripe 23.4 → 21.9、
  Tailwind 16.9 → 16.2、合成页 2.27 → 2.19; 过渡开始那一帧 Wikipedia 61.6 → 57.9、MDN 3.41 → 2.95、Stripe 43.4 → 41.4.

**追加的规则不重建索引.** 加一张表 (`add_sheet`, 插在最后) 或给表换上只在末尾多了规则的文字 (`set_sheet_text` 的差量里没有删掉的, 插进来的在最后)、
CSSOM 在最后一张作者表的顶层末尾插规则, 而这张表是作者来源里的最后一张时, 只记下 (表, 从第几条规则起) (`index_appended`); 下一次要用索引时
(不是加的时候, 所以插一条什么都不命中的规则还是不碰索引) 把这些规则接在索引后面: 条目编号和出现顺序从现在的往后接, 元素和伪元素的桶、依赖表照样加.
整个重建时作者来源排在最后、按表的顺序加, 追加的规则本来就在最后, 加的顺序一样, 所以结果和整个重建一样 (桶按当时的长短挑, 加的顺序一样挑出来也一样).
条件: 新规则 (含嵌套和条件块里的) 没有 `@layer`、`@property`、`@import` (它们改 layer 的名次和注册表); 关掉捷径时不走
(模糊测试的参照整个重建). 别的改动 (删表、插在中间、换 media、禁用、改基础网址或所属元素、注册属性、设备变了) 整个重建.
追加的规则里的 `@keyframes` (不在 layer 里, 因为有 `@layer` 就不走这条路) 照源码顺序写进名字表, 同名的盖掉原来的: 整个重建时不在 layer 里的作者 `@keyframes`
排在所有 layer 后面, 最后一张表的又在最后, 结果一样. 作者来源收的条数上限 (`RULES`) 也接着整个重建时数到的往下数 (`Index::author_keyframes`).
裁判是模糊测试 `incremental`; 拿故意改坏的版本试过: 追加的规则出现顺序从 0 起, 种子 1–6 里 4 个报错; 追加的规则不进依赖表, 种子 1–5 里 4 个报错;
追加的 `@keyframes` 不进名字表, 带动画的种子 1–6 全报错.

**还没做: 单条删、插在中间.** 设计上要的是规则能单条插删 (架构见 [architecture.md](architecture.md)「和 stylo 的对应」): 条目记下自己的桶 (桶是加入时按长短挑的,
重新算不一定算回同一个), 桶不排序所以删是换位删除; 出现顺序 = (表的名次, 表内顺序号), 表内顺序号留空隙 (末尾取「最后一个 + 间隔」, 中间取两边的中点,
用完了才给这张表重新编号), 插一张表只重排表的名次; layer 的先后存在一张小表里, 条目只记 layer 的编号, 多一个 layer 只重排这张表.
现在没做, 挡着的是依赖表: 它只会加, 删规则时没法准确去掉它那份 (同一个键可能还有别的规则要), `:has()` 的依赖按参数列表的地址记, 规则删了地址会被新规则复用.
所以删表、删规则、在中间插表和规则都整个重建, 出现顺序和 layer 名次是建的时候烤进条目的.

## 选择器

自己写, 不用 Servo 的 selectors crate (理由见 [architecture.md](architecture.md)「依赖」). 代码在 `src/selectors/` (解析 `parse.rs`、匹配 `matching.rs`、
序列化 `serialize.rs`、失效用的依赖表 `deps.rs`).

**表示.** 一条复杂选择器 (`Complex`) 存成复合选择器的数组 (从右往左, 最右一段在最前) 加组合符的数组, 匹配时顺着读. `:is()`、`:where()`、`:not()`、`:has()`、
`:nth-child(… of S)` 的参数是嵌套的选择器列表, 直接放在组件里; 匹配时对它们递归, 深度不超过函数嵌套的上限 (`SELECTOR_NESTING`, 16), 是常数.
嵌套规则里的 `&` 是指向父规则选择器列表的引用 (见上「嵌套规则」), 顶层的 `&` 等同 `:scope`. 特异性在建的时候算好.

**匹配.**

- 先过祖先过滤 (见上「规则索引」), 祖先链上肯定没有的直接排除.
- 从最右一段开始比; 遇到组合符, 沿着元素表的链接找候选 (父、祖先、前一个兄弟、前面的兄弟), 回溯点压显式的栈, 不递归. 后代组合符找遍了祖先还没找到,
  整个匹配直接判失败 (再换前面的候选只会让祖先更少), 所以 `a a a … b` 这类是线性的.
- 步数预算: 每次匹配 `MATCH_STEPS`, 每个元素 `ELEMENT_MATCH_STEPS`, `:has()` 另算 (见 [stability.md](stability.md)「匹配的步数怎么数」). 用完当不匹配,
  每个用完的元素记一条警告 (选择器 API 每次调用记一条). 用完时整条选择器判不匹配, 不只是用完的那一段: 否则 `:not()` 里用完会翻成「匹配」. 下一条规则从一份新的 `MATCH_STEPS` 开始,
  到了每元素的上限, 这个元素剩下的规则都当不匹配.
- `:nth-child()` / `:nth-last-child()` / `:nth-of-type()` / `:nth-last-of-type()` (不带 `of S` 的) 的下标有缓存 (`NthCache`): 第一次问到某个兄弟序列时
  一遍算出整串的下标, 一次查询 (选择器 API) 或一次重算里共用, 所以长兄弟列表上是线性的 (10 万个兄弟的测试 0.1 秒). 这一遍不算进单次匹配的步数,
  上限是元素表的大小. 带 `of S` 的每次数.
- `:lang()` 要沿祖先找最近的 `lang` 属性, 一次重算里按元素记住找到的语言 (沿途走过的祖先也记). 比较语言范围 (RFC 4647 的扩展过滤) 直接在两个
  `split('-')` 上走, 不分配. 语言标记写坏了 (有一段不是 1 到 8 个字母数字, 或者第一段带数字) 的元素不属于任何语言, 和 Chrome 一样.
- `@namespace` 的默认命名空间管每个没写类型的复合, `:is()`、`:where()`、`:not()`、`:has()` 里只管主语以外的 (主语不受它管), `:nth-child(of S)` 里全管. 和 Chrome 一样.
- `:dir(ltr)` / `:dir(rtl)` 照 HTML 的 directionality: 从元素自己往上找第一个定了方向的 HTML 元素, 一次重算里按元素记住结果 (沿途走过的祖先也记,
  同 `:lang()`). 定方向的是 `dir` 属性 (`ltr` / `rtl`, 不区分大小写); `dir=auto` 和没有合法 `dir` 的 `<bdi>` 问宿主 `Host::auto_direction`
  (文本里第一个强方向字符), 宿主没答案是 `ltr`; 没有合法 `dir` 的 `<input type=tel>` 是 `ltr`. 别的值、非 HTML 元素看父元素, 走到头是 `ltr`.
  参数是别的标识符的照写、永不命中; 参数不是一个标识符的无效.
- `:heading()` 的级别照 HTML 的 computed heading level (whatwg/html#11086): `h1`–`h6` 的数加上 computed heading offset, 最多 9. offset 从元素自己往上
  累加 HTML 元素的 `headingoffset` (照「非负整数」的规则解析, 解析不了的、负的不加), 走到带 `headingreset` 的元素 (加完它自己的) 就停. 一次重算里按元素
  记住 offset (沿途的祖先也记, 每个记的值夹到 9). 不跨影子根到宿主. `:heading` 不带级别时 7–9 级也算 (`h1`–`h6` 都是 heading).
- 匹配时在元素上留标记, 给失效用: 「它的孩子里有人用了要数兄弟的选择器」「有人看了它是不是第一个 / 最后一个 / 空的」(`child_flags`)、
  「它是某个 `:has()` 的锚」(`has_anchor`). 怎么用见 [incremental.md](incremental.md).

**`:has()`.** 从锚往里找, 按开头的组合符定候选: `>` 且后面没有组合符时只看孩子, `+` / `~` 且后面只有兄弟组合符时只看后面的兄弟, 其余看整棵子树
(无栈地走). 每个候选从右往左匹配, 最后一步要落在锚上, 边走边计步. 一个匹配上下文 (收集规则时一个元素, 选择器 API 一次调用) 里 `:has()` 的步数有上限
(`HAS_STEPS`, 2000 万, 候选和候选上测的每个简单选择器都算). 结果不缓存: 每次问都重走, 由这个上限截住. 失效见 [incremental.md](incremental.md).

**选择器 API** (`querySelector`、`matches`、`closest`) 用同一个匹配器, 不留标记. 解析结果按文字缓存 (`SELECTOR_CACHE`, 256 条, 先进先出), 缓存里的选择器是原子
清扫的根之一. 无效的选择器返回 `InvalidSelector` (JS 那边抛 `SyntaxError`), 和「没有匹配」分开. 查询接口里 `:scope` 是传进来的作用域元素, 没有时
(文档、片段) 等同 `:root`; 带伪元素的选择器永不匹配.

**怪异模式** ([Quirks Mode](https://quirks.spec.whatwg.org/), 宿主用 `set_quirks_mode` 打开) 里选择器有两处不同, UA 样式表不受影响:

- class 和 id 选择器不分 ASCII 大小写 (`É` 和 `é` 仍然不同). 两边都在取原子之前换成小写 (`Atoms::fold`): 元素的 class、id 和选择器里的名字, 所以匹配、规则索引、
  失效、`:has()` 的键都不用知道有怪异模式. 选择器另存着源文字, 序列化照原样. `[class=…]`、`[id=…]` 比的是宿主给的属性值, 照旧分大小写.
- 只由 `*` 和 `:hover`、`:active` 组成的复合选择器 (规则、查询的顶层和 `:has()` 的参数里的; `:is()`、`:where()`、`:not()`、`:nth-child(of)` 里的不算) 只配链接,
  不然页面写的 `:hover {…}` 会作用在指针下的每个祖先上. 解析时在它末尾添一个要求 `State::LINK` 的组件, 名字是空的 (`IMPLIED_STATE`): 不算特异性, 不序列化,
  别的地方当普通的状态类.

**解析的细节.**

- `::part()`、`::slotted()`、`::highlight()`、`:host()` 的参数按语法解析后用我们的序列化重建, 不回显源文字.
- `::highlight(*)` 配每个名字, 不算特异性 (所以写了名字的规则总在它上面); `::highlight(\*)` 是名叫 `*` 的那个. 高亮伪元素 (`::highlight()`、`::selection` …) 后面不能跟 `:hover` 这样的伪类.
- 宽容的列表 (`:is()`、`:where()`) 里解析不了的项按原文留着, 序列化时原样写回, 永不匹配 (WPT 要求 `:is(.a, 123)` 序列化后还是它). 原文两头的空白裁掉,
  没闭合的块和字符串补上闭合; 例外是被换行截断的字符串 (坏字符串): 留一个换行, 不补引号, 不然再解析一遍它成了好字符串, 序列化不稳定. 原文以落单的 `\` 结尾
  (转义碰到文件尾) 时, 在字符串里照 css-syntax 丢掉它, 在字符串外换成 U+FFFD (WPT `css-syntax/escaped-eof.html`).
- 伪元素后面能跟什么: `::before` / `::after` 后只能跟 `::marker`; `::part()` 后能跟除 `::part` / `::slotted` 以外的伪元素和除结构伪类、`:has()`、`:host`
  以外的伪类; `::slotted()` 后只能跟一组树内伪元素和 (内容全被丢掉的) `:is()` / `:where()`; 其余伪元素后只能跟用户操作类 (`:hover` …) 和只含它们的
  `:is()` / `:where()` / `:not()`. `:host()` 的参数只收复合选择器 (里面的 `:not()` 也一样).
- 命名空间: 样式表开头 (`@import` 之后、别的规则之前) 的 `@namespace` 给这张表 (含 `@media` 这类嵌套的规则) 一张表: 前缀 (区分大小写) → 网址,
  加可选的默认命名空间. 有默认命名空间时不带前缀的类型和 `*` 只配这个命名空间的元素 (属性选择器不受默认命名空间影响); `前缀|名字` 配那个网址;
  表里没有的前缀让整个选择器无效. 放错位置的 `@namespace` 不生效. DOM 查询 (`querySelector`) 没有命名空间表, 带前缀的选择器无效 (和浏览器一样).
  没有默认命名空间时 `*|x` 序列化成 `x`, `[|a]` 序列化成 `[a]`; 带前缀的照写 `svg|rect`.
- 还没有的 (解析时当无效, 不假装支持): 媒体状态类 (`:playing` …)、试验中的 `.foo-*` 和 `:has-slotted`.
  片段 (`DocumentFragment`) 的顶层元素之间没有兄弟链接 ([host-interface.md](host-interface.md)「元素表」), 在它们上面的 `:first-child` 这类结构伪类不对.

### `@scope`

`@scope (起点)? to (界限)? { … }`, 规则体里是样式规则、条件块和直接写的声明 (包成 `:where(:scope)` 的规则).

- 解析: 起点是选择器列表 (不宽容, 不能有伪元素). 顶层的 `@scope` 起点是普通选择器; 写在样式规则里或另一个 `@scope` 里时它和嵌套规则的选择器一样是相对的
  (可以用组合符开头, 没写 `&` / `:scope` 的补一个指向外层的后代关系, `&` 是外层规则或外层作用域的根; WPT `scope-nesting.html` 的 `@scope (> #child)`),
  写在样式规则里又没有起点的, 根就是外层规则匹配的元素. 界限和规则体里的选择器是相对作用域根的: 没写 `:scope` 也没写 `&` 的在最左边补一个指向根的后代关系,
  可以用组合符开头 (`> .b`); `&` 等同 `:where(:scope)`, 补上的那一段不加特异性, 显式写的 `:scope` 加. 做法上复用嵌套规则的 `Nest`: 每个 `@scope`
  带一个只含 `:where(:scope)` 的 `Nest` 给规则体和界限用.
- 每条样式规则带着它外面的作用域链 (`Scope`: 起点、界限、外层作用域), 和 `Nest` 一样是引用, 不展开.
- 匹配: 从元素往上逐个祖先 (含自己) 试作根: 祖先要匹配起点 (有外层作用域时, 它自己得在外层某个根的作用域里, 起点里的 `:scope` 是那个外层根; 没有起点时
  根是宿主给这张表定的元素 (`Engine::set_sheet_scope_root`, blitz 给 `<style>` 的父元素), 没定就是文档根), 而且从元素到这个根的路上 (含两头) 没有元素匹配界限
  (界限里的 `:scope` 是这个根). 根成立就拿它当 `:scope` 匹配规则的选择器, 最近的那个成立的根算数. 每试一个祖先、每查一次界限记一步, 由每元素的匹配步数预算截住
  (单元测试: 401 层深的树、12 层嵌套的作用域, release 0.02 秒). 找根这一段从一份新的单次匹配预算开始, 不接着用上一条规则剩下的
  (否则上一条规则把单次预算用完了, 这条带作用域的规则也跟着当不匹配; 单元测试 `a_scoped_rule_after_a_match_that_ran_out_still_matches`).
- 层叠: `Priority` 在特异性和出现顺序之间多了「就近度」: 有作用域的规则是 `u32::MAX - 代数` (根离得越近越大), 没有作用域的是 0, 所以同特异性时
  有作用域的赢没作用域的、近的赢远的, 特异性高的仍然先赢 (WPT `scope-proximity.html`、`scope-specificity.html`).

### Shadow DOM

影子根不是元素, 元素表里没有它: 影子根的孩子的父是宿主元素, 但自成一条兄弟链 (`Tree::shadows`, 宿主 → 头尾; `Element::shadow_child` 说元素在哪条链上),
和宿主自己的 (light) 孩子互不为兄弟, 所以结构伪类、兄弟组合符和 `:has()` 天然只看自己的树. 宿主用 `attach_shadow` 报影子根,
`insert_shadow` 插它的孩子. 一个元素所在的树 = 往上 (含自己) 第一个影子根孩子的父 (`Tree::shadow_host_of`, 那个宿主), 没有就是文档; 一次重算里按元素记住 (沿途走过的也记,
上限同 `ANCESTOR_FILTER_MEMO`, 满了清空), 所以每个元素一遍只往上走一次.

slot 的分配由宿主算好, 用 `set_assigned(slot, 节点)` 报进来 (`None` 是没有分到节点, 显示后备内容; `Some(&[])` 是只分到文字). 继承走扁平树 (`Tree::flat_parent`):
分到 slot 的元素从 slot 继承, 影子根的孩子从宿主继承; 宿主没有 slot 收的 light 孩子和分到节点的 slot 的后备内容不在扁平树里, 没有样式 (`style`、`computed_value` 回 `None`).
容器查询、滚动时间线和 `display: contents` 的父盒也按扁平树往上找. 重算先走影子树再走 light 孩子, 所以 slot 的样式总在它收的节点之前算好; slot 的样式变了直接带上它收的节点.
表在哪棵树里由宿主给 (`SheetSetup::tree` / `set_sheet_tree`, blitz 给 `<style>` / `<link>` 所在的树). 文档里没有影子根、也没有带树的表时
(`Tree::has_shadow()`、`Index::shadowed`) 下面这些都不走, 收集和匹配同没有 Shadow DOM 时一样.

- 索引: 带树的表的条目照常进条目表 (编号连着), 桶按树分开 (`Rules::trees`, 树 → `TreeRules`): 树里的元素用的 (`inside`, 按键分桶)、主语是
  `:host` / `:host()` / `:host-context()` 的 (`host`)、主语带 `::slotted()` 的 (`slotted`), 后两种不分键 (主语的键说的不是被匹配的元素). 文档的表里主语是
  `:host` 或 `::slotted()` 的条目永不命中, 不进索引. `::slotted()` 的条目不带祖先要求 (它的祖先在影子树里, 不是被匹配元素的祖先).
- 收集 (`Index::reach_of`): 元素在文档里时走文档的桶; 在某棵树里时走这棵树的 `inside`, 文档那段只看 UA 和用户来源的条目 (文档的作者规则进不去;
  UA 表在每棵树里都生效, 所以共享的 UA 段照走); 元素自己是某棵树的宿主时再走那棵树的 `host`; 元素分到某个 slot 时再走 slot 所在的树的 `slotted` (slot 自己又分到内层的 slot 时一层层往里都走).
- 匹配: 匹配带树的条目时上下文记着那个宿主 (`Ctx::shadow_host`; UA 条目记元素自己所在的树). 宿主在自己的树里是 featureless 的: 只有 `:host`、
  `:host()`、`:host-context()` 能叫出它 (`Complex::may_be_host`: 复合里有它们, 或者有带它们的 `:is()` / `:where()` / `:not()`、`&`), 同一个复合里别的简单选择器都不中,
  跟它们写在一起的 `:has()` 从影子根往下找 (宿主没有兄弟). 既能配宿主又能配普通元素的规则 (`:is(:host, div)`) 在 `inside` 和 `host` 里各进一条. 复合里只有
  `:host…` 和伪元素时不受 `@namespace` 的默认命名空间管; 祖先组合符走到宿主为止, 不再往外. 
  `:host(复合)` 拿复合去配宿主 (当普通元素); `:host-context(复合)` 从宿主往上找一个配得上的. `X::slotted(Y)`: 元素分到
  这棵树的一个 slot (`Tree::slot_of`, 顺着套着的 slot 找到在这棵树里的那个), 配得上 Y, 再拿这个 slot 从右往左配 `X` 和前面的部分.
- `X::part(名字…)`: 主语复合里 `::part()` 前面的部分 (和更前面的复合) 配宿主, 后面的 (`:hover`、`::before`) 配元素自己 (`Compound::parted`、`matches_part`).
  这类条目单独放 (`TreeRules::parts`, 文档的在 `Rules::doc_parts`), 有这类条目时才算元素的 `part` 名字 (`Index::parts_of`): 从元素所在的树往外, 每层记
  宿主和在那里叫得出的名字, 出宿主时按宿主的 `exportparts` 换名 (没有就断). 一个条目的表在第 d 层树里 (0 是元素自己的树, `:host::part()` 才用得上),
  它配第 d - 1 层的宿主, 或者以 `:host` 配这棵树自己的宿主. 名字分大小写; 有 `part` 的元素不共享样式. `@scope` 里的从宿主往上找根.
- 层叠: `Priority` 按「样式表的级别 (内联和作者同级)、上下文、级别、layer、特异性 …」比. 上下文是 `u8`: `:host` 和 `::slotted()` 的条目来自内层 (被配的元素所在的树之内)
  是 0, 元素自己的树和内联样式是 1, 从外面第 d 层树来的 `::part()` 是 1 + d; important 的取 `255 - 上下文`. 所以外层的 `::part()` 赢元素的 `style` 属性,
  `:host { … !important }` 赢宿主 `style` 里的 `!important` (同 Chrome 159). `revert-layer` 退到同一上下文更低的 layer, 或别的上下文. 普通声明外层赢、
  `!important` 内层赢 (css-cascade-5「Context」), 排在 layer 和特异性之前. 内联样式、呈现提示和动画算外层.
- 特异性: `:host` 是一个伪类, `:host()` / `:host-context()` 再加参数的; `::slotted()` 是一个伪元素再加参数的.
- 老网页的选择器写法解析时就换成标准的: `::-webkit-input-placeholder` 是 `::placeholder`, `::-webkit-file-upload-button` 是 `::file-selector-button`, `:-webkit-any()` 是 `:is()`,
  `:-webkit-any-link` 是 `:any-link`, `:-webkit-full-screen` 是 `:fullscreen`; `:-webkit-drag` 解析得了但从不匹配.
- 浏览器自己的影子树 (日期框的字段、颜色框的色块) 由宿主搭: 元素的 `part` 写成 `::-webkit-datetime-edit` 这样的整个伪元素名, 样式表里的
  `::-webkit-datetime-edit` 就是叫这个名字的 `::part()` (`USER_AGENT_PARTS`). 名字带 `::`, 页面写的 `::part(-webkit-datetime-edit)` 叫不出它. 表外的 `::-webkit-` 名字
  照旧能解析、不匹配. `::details-content` 是同一回事 (`<details>` 影子树里装内容的 slot). 这些部件写在 `::part()`
  或 `::slotted()` 之后时能解析, 但不匹配任何元素.
  滑块、进度条、计量条的部件和数字框、搜索框的按钮也在表里 (`::-webkit-slider-thumb`、`::-webkit-progress-bar`、`::-webkit-inner-spin-button`、`::-webkit-search-cancel-button` 等). 宿主可以等到有规则写了这些名字再搭它们的树: `Engine::styles_part("::-webkit-slider")` 说有没有这样开头的部件被选过.
- 视频字幕 (`::cue`、`::cue(…)`): 宿主在 `<video>` 的影子树里把一条字幕搭成元素. 装整条的那个的 `part` 写 `::cue ::cue()`, 里面标记出来的 (`<b>`、`<v>`) 写 `::cue()`.
  `::cue` 是叫 `::cue` 的部件; `::cue(列表)` 配叫 `::cue()` 而且匹配列表里某一个复合选择器的元素 (`Simple::Cue`), 特异性是一个伪元素再加列表里最大的. 参数同 Chrome 159:
  只能是复合选择器, 不能有伪元素和 `:has()`; `::cue` 后面只能跟 `:hover` 这类用户操作伪类, `::cue(…)` 后面什么都不能跟. 这些规则里只有
  WebVTT 列出的属性起作用 (`selectors/accepted.rs` 的 `CUE`, 自定义属性照收), 别的声明留在 CSSOM 里. `:past`、`:future` 是宿主给的状态位 `State::PAST`、`FUTURE`, `:current` 从不匹配. `:root` 在参数里是装整条的那个.
- 字幕文件自带的样式 (WebVTT 的 `STYLE` 段): `Engine::add_captions_sheet(文字, 轨名)`. 解析后改写一次 (`stylesheets/captions.rs`), 之后就是一张普通的作者表: 只留 `::cue` / `::cue(…)` 规则
  (可以在 `@media`、`@supports` 里), 并要求部件的 `part` 里有轨名, 所以只作用于那条轨的字幕. `::cue` 前面的部分按标准配一个没有名字、没有属性的元素, `video::cue` 因此不匹配.
  `@import`、`@font-face` 和会加载 `data:` 以外资源的声明都丢掉. 优先级里的上下文是最外的一层 (`CONTEXT_CAPTIONS`), important 也是, 所以总赢页面写的 `::cue`.
- 失效 (`::part()`): `part` 变了重算元素自己, `exportparts` 变了重算宿主的子树; `::part()` 前面的部分在依赖表里算祖先. 加删带 `::part()` 规则的表重算全部.
- 失效: 带树的表加、删、改文字、换树都只重算那个宿主的子树. `set_assigned` 重算换了 slot 的节点的子树, 后备内容出现或消失时重算或清掉它. 依赖表里 `:host()` /
  `::slotted()` 的参数按所在的位置算, `:host-context()` 的参数还算作祖先 (改祖先的 class 会重算宿主). 
- 共享样式: 宿主和宿主的 light 孩子不共享; 别的元素只和所在的树相同的共享.
- 选择器 API: `query_all` / `query_first` / `matches` / `closest` 在起点所在的树里找, 不进影子根, 也不越过宿主.
- 视图过渡 (`::view-transition` 和 `::view-transition-{group,image-pair,old,new,group-children}(名字.类…)`): 宿主把过渡的各层搭成元素, 挂在 `<html>` 的叠层里
  (`Engine::attach_overlay`, 再 `insert_shadow`). 叠层是一种影子树: 里面的元素是宿主元素的部件, 但宿主元素原来的孩子不用插槽, 照旧是它的孩子; 用完 `detach_overlay`.
  部件的 `part` 用 `TransitionPseudo::part(名字, 类)` 写, 一层一个词: 哪一种、叫什么、有哪些类; 名字里的空白和 `\` 转成别的写法 (`text` 写成伪元素的样子, `read` 读回来, 供脚本接口用). 选择器
  (`Simple::Transition`) 要的词部件都有就配上, `*` 不要求名字. 特异性: 有名字或类就算一个伪元素, 只有 `*` 是零. 后面只能跟 `:only-child` (含
  `:is()`、`:where()`、`:not()` 里的), `::view-transition` 后面什么都不能跟. 读回时 `.类` 前补 `*`. 都同 Chrome 159.
- `:active-view-transition` 是宿主给 `<html>` 的状态位 `State::VIEW_TRANSITION`; `:active-view-transition-type(a, b)` 还要有其中一个类型, 类型是名字以
  `VIEW_TRANSITION_TYPE` 开头的自定义状态.
- 滚动容器的部件 (`::scroll-marker-group`、`::scroll-marker`、`::scroll-button()`、`::column`、`::column::scroll-marker`) 是和 `::before` 一样存在元素上的伪元素.
  标记和按钮要有 `content` 才有样式, 组看元素的 `scroll-marker-group`, 分栏的两种只在多栏容器上算. 四个按钮的规则放在同一格 (`Pseudo::of_rules`),
  参数写的是哪一面到匹配时照元素自己的书写方向定 (`ScrollSide::read`). 它们有自己的状态 (`:hover`、`:disabled`、`:target-current` 等,
  `Engine::set_pseudo_state`), 和元素的状态是两回事: 写在伪元素后面的状态类解析成 `Simple::PseudoState`, 只看这一份. 哪种后面能跟哪些同 Chrome 159.
  组和按钮排在滚动容器旁边, 所以变不变块级看容器外面的盒子, 容器查询和 `cq*` 单位也不看容器自己 (根元素的除外; `Engine::box_around`).
  组总是块级的, `contain` 总带 `layout`, 在文档流里时还带 `size`.

## 命中列表

给一个元素收集的结果 (`Stylist::collect`) 是一个 `Applied` 的数组, 每项: 层叠优先级 (`Priority`)、是不是 important、声明块、基础网址、来源 (条目编号).
命中的条目给一项; 它的块里有 `!important` 声明时再给一项 important 的 (级别换成 important 的那级, layer 反过来: `u32::MAX - layer`). 数组按 (条目编号, important) 排好,
层叠时再按优先级排.

- 优先级的比较顺序: 级别 (来源和是不是 important, 见下「层叠」) → 上下文 (见上「Shadow DOM」) → layer 的先后 → 特异性 → `@scope` 的远近 → 出现顺序.
- **元素自己的块不进列表**: 内联样式和呈现提示每个元素一份, 进了列表就人人不同, 共用和缓存就废了, 而且每次 `el.style.x = v` 都会改列表.
  所以一个元素的样式来源是三样: (命中列表, 内联样式的块, 呈现提示的块). 层叠时 (`cascade::cascade`) 才把后两样和动画值各当一级加进去.
  内联样式变了只换第二样, 不重新匹配 (见下).
- `value_source` (DevTools 要的「这个值从哪来」) 从层叠记下的条目编号读规则的选择器、表、条件链 (`Stylist::rule_source`).

**还没做: 去重存表.** 设计上内容相同的列表是同一个 `MatchId`, 当缓存的键, 是 stylo 规则树的替代 ([architecture.md](architecture.md)「和 stylo 的对应」):
一个元素的样式来源就是一个 `u32`, 两个元素 `MatchId` 相同就是命中了同样的规则. 不要规则树是因为它的好处 (一个指针、O(1) 的键、换某一层不用重新匹配)
这里都有, 而列表通常只有几项到几十项, 整个哈希一遍比逐层查树还省; 代价是不共享前缀, 多用一点内存. 现在每次算一个元素都现收集,
层叠结果缓存的键里放的是列表本身 (见下「缓存」), 没有清扫.

**复用上次的列表.** 算完把 (条目编号, important, `@scope` 远近) 的数组记在引擎的旁表 `MatchTable` 里 (按节点的槽位, 带节点编号防槽位复用; 不放进 `Element`,
元素表不变大; 样式清掉、离开文档时忘掉), 连同索引的代数 (`Stylist::generation`) 和当时的条目数 (水位线). 索引只在「追加的规则不重建索引」那种情况下不重建,
追加的条目编号接着往后排、各个桶里也按编号有序, 所以同一代里旧列表仍然是旧规则的完整结果, 新规则只可能排在后面.
复用时按旁表的编号从索引还原旧的那些项 (`Stylist::restore`), 再只匹配编号不低于水位线的规则 (`Subject::Appended`, 同一个匹配器, 每个桶用二分跳到水位线) 接在后面.
匹配顺带记下的 `:has()` 锚、孩子的位置标记、问过的容器都是累加的, 跳过旧规则不会丢. 复用的不进兄弟元素的共用缓存: 共用项要带全部规则的复查表.

能复用的条件: 元素有旧样式、旁表里的代数等于现在的代数, 元素自己没有 `RESTYLE_SELF` / `RESTYLE_SUBTREE`、父带下来的不是 `Force::Subtree`. 三种情况会走到:

- **追加的规则**: 追加的规则确认命中某个元素时 (`apply_pending_sheets`), 那个元素标 `RESTYLE_APPENDED`.
- **只换了元素自己的声明块**: `set_inline_style` / `set_inline_property` / `remove_inline_property` / `set_hints` / `set_presentation_attributes` 标 `RESTYLE_DECLARATIONS`.
  选择器不看内联样式和呈现提示; `style` 属性本身变了 (`[style]` 这类选择器要看) 由宿主报的 `attribute_changed` 照常经依赖表标 `RESTYLE_SELF`, 那时整个收集.
- **父元素带下来的重算** (父的计算值变了, 孩子带 `Force::Cascade` 重新层叠): 命中哪些规则只看元素表 (标签、属性、class、状态、结构), 不看父的计算值;
  会改变命中的事 (元素表变了、`:has()`、兄弟位置) 都由失效标 `RESTYLE_SELF` / `RESTYLE_SUBTREE`, 容器相关的值变了孩子带的是 `Force::Subtree`, 这些情况都整个收集.

裁判: 单元测试构建里每次复用都再整个收集一遍断言相同 (`appended_rules_reuse_the_stored_match_list` 一定走到); 增量的随机裁判 (`tests/fuzz_smoke.rs`)
每次重算后和从头算的比, `INC_STATS=1` 时打印复用的次数 (种子 77 的 400 个序列里 319 个走过复用, 共 3355 次); 种子 1、2、3 各 3000 个序列全过.

数字:

- 插一张命中多的表 (Mac, 负载约 8, 两版交替 4 遍取最小): Tailwind 2.24 → 1.46 ms、Stripe 0.726 → 0.542、Wikipedia 1.164 → 0.998、MDN 0.0183 → 0.0175;
  合成页 0.368 → 0.389 (+6%, 600 个一样的兄弟本来走共用缓存, 比还原旧列表还省). 每次计算多记一个数组, 整页重算在噪声里 (合成页 +4%, 别的页 -3% 到 +2%).
- blitz-dom 里 perf 的 tree 页 (5000 个元素、1500 条规则) 改一个元素的内联 `color` (它和它继承的孩子重算, 每次平均 1.8 个元素): 每次 33 → 18 微秒
  (M3 Pro, 同一测量两遍); 切 class (标 `RESTYLE_SELF`, 整个收集) 20 微秒.

## 层叠

`src/cascade.rs` (自定义属性的求值在 `cascade/custom.rs`, 按元素的调整在 `cascade/fixups.rs`). 输入: 命中列表、内联样式、呈现提示、父的计算值、根的计算值、设备、宿主的字体度量; 可选的动画值. 输出: 计算值 (`ComputedStyle`).

**级别**, 从低到高 (`LEVEL_*`): UA 普通、用户普通、呈现提示、作者普通、内联普通、`@position-try` (只在给锚点定位的盒子换位置时有, 见下「锚点函数」)、动画、作者 important、内联 important、用户 important、UA important.
同级内比 layer (important 时 layer 反过来)、特异性、`@scope` 远近、出现顺序. 内联样式排在所有 layer 之上, 呈现提示在所有 layer 之下.

**顺序.**

1. **摊平.** 命中的块按优先级从高到低, 每块里的条目从后往前, 摊成一串声明 (只取和这一项 important 一致的条目). 后面每个属性都是「先见到的赢」.
   `::first-line`、`::first-letter`、`::selection`、`::marker` 在这里丢掉它们不适用的属性 (见下「伪元素」).
2. **自定义属性**, 见下「自定义属性和 `var()`」.
3. **先算的属性.** 别的属性的计算要用的那 15 个 (属性表里 `early = true`: `writing-mode`、`direction`、`text-orientation`、字体族 / 风格 / 粗细 / 宽度、`math-style`、`math-depth`、
   `font-size`、`font-variation-settings`、`font-size-adjust`、`line-height`、`color-scheme`、`color`), 按属性表的顺序算 (表里的顺序就是依赖顺序). 没有声明 (也没有动画值) 的直接跳过;
   字号除外: 没有声明时还要按等宽字体换算继承来的字号. `font-*` 属性 (除 `font-size` 自己已经这样) 里的 `em` 这类字体相对单位按父元素的字号算
   (WPT `using-font-relative-units-in-font-properties.html`).
4. **其余属性.** 只看有声明 (或有动画值) 的长写, 按属性表的顺序 (第 3、4 步都按位集 `LonghandSet::iter()` 走置位的属性, 位的顺序就是属性表的顺序;
   2026-11-24 以前每个元素把 452 个长写各看一遍再跳过, 首次算样式里占了 `cascade` 自身时间的约四分之一). 逻辑属性 (`margin-inline-start`) 按第 3 步算出的书写模式换成物理属性再判断「见过没有」,
   所以逻辑和物理写法之间谁赢是对的. 每条赢了的声明: 指定值 → 计算值, 写进构建器. 没被任何声明碰到的属性: 继承的取父的, 不继承的取初始值 (都是整组共用).
5. **修正**, 见下「修正」.

第 3、4 步里每个属性:

- **动画值** 在挑声明之前看: 这个属性有动画值、而赢的声明不在更高的级别 (过渡的值连 important 也盖过, `Animated::over_important`) 时直接抄动画值.
  动画和过渡的值怎么来见 [incremental.md](incremental.md)「动画和过渡」.
- **`var()` 的值** 替换后按属性的语法再解析, 不合法就当 `unset`. 简写展开出来的长写共用一份待替换的值, 同一个元素上只替换和解析一次
  (记住上一份的结果; 模糊测试找到的 `all: <带 var() 的长值>` 不这样的话每个元素要替换 380 次, 2.8KB 的输入 85ms, 这样 10ms). 跨元素的缓存见下「缓存」.
- **全局关键字.** `initial`、`inherit`、`unset` 直接取对应的值. `revert`、`revert-layer`、`revert-rule` 记下「这个属性回退到哪以下」, 后面优先级更低的声明里
  第一个满足的赢:
  - `revert` 退到更低的来源 (UA 里的 `revert` 等于 `unset`).
  - `revert-layer` 退到同一来源里声明得更早的 layer, 再往下是更低的来源. 不分是不是 `!important`: 带 `!important` 的 `revert-layer` 也是回到更早的 layer 的规则里
    去挑, 而不是回到 `!important` 次序里排在它下面的更晚的 layer (WPT `css-cascade/revert-layer-005.html`).
  - `revert-rule` 退到层叠次序里紧挨着的下一条规则: 当这条规则不存在, 接着往下挑 (跨不跨 layer、来源都按次序来; 带 `!important` 的也是往次序更低的去,
    WPT `css-cascade/revert-rule-*.html`); 下面没有了就是 `unset`.
  - `var()` 替换出来的整个值是一个全局关键字时 (`margin: var(--x, revert-layer)`), 照写了这个关键字算: 普通属性在替换后才知道, 这时从赢了的那条声明的优先级
    往下重新挑一次; 自定义属性在解引用的顺序里当场处理 (`initial` 删掉、`inherit` / `unset` 取父的), 依赖它的自定义属性看到的是处理后的值, 不是关键字的字面;
    自定义属性替换出 `revert` / `revert-layer` 时整轮重算, 这个属性从新的下限挑. 重新挑的次数有上限 (`VAR_REVERTS`、`VAR_REVERT_STEPS`,
    见 [stability.md](stability.md)「上限」).

### 自定义属性和 `var()`

自定义属性先层叠, 然后在一个元素里按需求值 (显式栈, 不递归): 替换到一个还没求的 `var()` 就停下, 先求它再从头替换. 停下重来时已经读过的字节数从这个元素的
替换预算 (`VAR_ELEMENT`) 里扣, 一个值引用很多还没求的名字也不会无限重读. 替换的长度受上限管 (`VAR_VALUE`).

- **环** (css-values-5 的 cyclic substitution context): 要的那个正在栈上就是成环. 栈上从它起的全部记成「在环里」(按条目入栈时记下的位置, 一次替换里所有成环引用
  取最低的位置只标一次, 引用再多也是线性的: `many_references_back_into_a_deep_cycle_stay_linear`), 这个 `var()` 当无效值 (有回退值走回退值), 替换照样往下走完
  剩下的函数: 值里别的引用也可能成环 (`--b: var(--c, x) var(--a, y)` 先经 c 绕回 b, 还要走到 `var(--a)` 才知道 a 也在环里, WPT「Cycle with secondary cycle」).
  一个值替换完, 记成在环里的就「计算值时无效」.
- 嵌套的替换 (回退值) 开头要先看上下文成没成环: 正在求的这个已经在环里时不再求回退值 (结果反正无效), 回退值里的引用也就不算走到
  (WPT `variable-substitution-variable-declaration.html` target6: `--varB: var(--varA) var(--varDoesNotExist, var(--varC))` 里 B 先经 A 成环, C 不在环里, 是 13px;
  顶层的函数照样走, target5 的 `var(--varA) var(--varC)` 让 C 进环).
- 求自定义属性时, 替换中遇到无效的结果 (没有回退值的 `var()` 指向无效的名字等) 也不提前结束, 记下「已无效」、走完剩下的再作废, 为的是找全真走到的引用;
  `attr()` 带 `type()` 的嵌套替换各自记, 不影响它自己走回退值. 只有真走到的引用才算, 没用上的回退值里的 `var()` 不成环
  (CSSWG #11500; WPT `variable-cycles.html`「Cycle in unused fallback」、`variable-substitution-variable-declaration.html`).
- **注册过的名字**: `initial` 回到注册的初始值, `unset` 按 `inherits` 当 `inherit` 或 `initial`, `inherit` 从父取 (父的不继承的值也取得到).
  值不合注册的语法、`var()` 找不到、成环, 都是「计算值时无效」: 语法是 `*` 的变成明确无效 (读出来是空), 有类型的当 `unset`
  (WPT `invalid-at-computed-value-time.html`). 不带 `var()` 的值在层叠时就查语法, 带的在解引用的那一步查, 依赖它的属性看到的是查过之后的值.
- **引用注册属性读到的是计算值** (css-properties-values-api「substitution via var()」): `--a: var(--len)` 而 `--len: 10em` 注册成 `<length>` 时, `--a` 是 `110px`,
  子元素字号不同也还是它. 类型化的值要等本元素的字体定了才算得出 (`compute_typed`), 所以先按写的替换一遍, 供本元素的字体用; 算完以后, 直接或间接引用了它们的自定义属性
  (`Customs::readers`, 只有声明了类型化的注册属性时才找) 照计算值再替换一遍 (`read_computed`, 预算另算一份 `VAR_ELEMENT`). 值都和写的一样时不重来.
- **经字体相对单位成的环** (css-properties-values-api「dependency cycles via relative units」, `cascade::custom::unit_cycles`): 语法不是 `*` 的注册属性, 替换后的值里有
  `em` / `ex` / `cap` / `ch` / `ic` (在根元素上还有 `rem` / `rex` / `rcap` / `rch` / `ric`) 就依赖 `font-size`, 有 `lh` (根元素上还有 `rlh`) 就依赖 `line-height`.
  `font-size` / `line-height` 胜出的声明带 `var()` 时, 把这两个属性当成图上的点, 和本元素声明的自定义属性一起找: 从它出发能走到、又能走回它的自定义属性都在环上,
  全部当「计算值时无效」重新解一遍 (注册的取初始值, 没注册的明确无效, `var(--y, 5px)` 取后备), `font-size` / `line-height` 自己当 `unset`.
  钉住的 Chrome 157 在测试机 A 上实测: 语法是 `<number>` 的 `calc(1 * tan(atan2(1em, 1px)))` 也算, 非根元素上的 `rem` 不算, `line-height: var(--l)` 而 `--l: 2em`
  不成环 (按元素的字号算); WPT `typed_arithmetic_cycle.html`、`var-reference-unit-cycles.html` 三家浏览器都过. 只在 `font-size` / `line-height` 的声明引用了
  本元素声明的自定义属性时才建图, 别的元素不多花.
- **被 `font-*` 引用的注册属性** (`cascade::custom::font_referenced`): 不成环、但被 `font-*` 的声明 (直接或经别的自定义属性) 引用到的注册属性, 在算 `font-*` 之前先求,
  字体相对单位按父元素的字体算 (和 `font-size` 里的一样), 它自己的计算值和别处用到它的地方都是这个值; 没被 `font-*` 引用的按本元素的字体算.
  WPT `font-property-unit-cycles.tentative.html`: `font-weight` / `font-style` / `font-stretch` / `font-size-adjust` / `font-feature-settings` /
  `font-variation-settings` 这样期望, Chrome 和 Firefox 过, Safari 不过.
- **`if()`** 走到的 `style()` 里提到的名字和 `var()` 一样算引用: 还没求的先求, 正在求的成环; 没走到的条件和没取的分支不算.
  自定义属性里的 `if()` 要按元素自己的字号和颜色比 (`style(--length: 2em)`), 而这时字体属性还没算: 先拿继承来的字体和颜色算一遍, 早算的那几个属性定下来以后
  字体、行高或颜色和假设的不同, 就用定下来的再算一遍, 只重来一次. 没有 `if()` 的元素不多花.
  结果和元素有关, 不进替换缓存. 问过 `media()` 的计算样式带 `Uses::MEDIA`, 视口尺寸变了重算它们.
- **自定义函数的调用**: 函数体读到的元素自定义属性和 `var()` 一样, 还没求的先求, 正在求的成环 (`Running::depends_on_a_running_property`).
  上面两条「经字体单位的环」要在求值以前知道引用了谁, 所以顺着调用把函数体里没被参数或局部变量挡住的名字也算进去 (`functions::Reading`),
  只有值里写着 `--名字(` 的声明才走这一步. 加减 `@function` 规则、改它的声明、里面的 `@media` 翻转都重算整页.
- 元素的自定义属性表、注册表见 [data-model.md](data-model.md)「自定义属性」.

### 锚点函数

`anchor()`、`anchor-size()`: 解析和序列化照 css-anchor-position-1 (名字和边 / 尺寸关键字顺序不限, 写回时名字在前; 前面什么都不写时后备值前面没有逗号;
后备值是 `<length-percentage>`, 光一个 `0` 当 `0px`, `calc(0)` 这类算出纯数的不行; 边可以是算成百分比的数学函数, 写回成 `calc(…)`), 在 `calc()` 树里是
`Node::Anchor`, 化简时和 `size` 一样当一个不能合并的长度项. 哪些属性认它们见 [data-model.md](data-model.md)「属性表」的锚点函数一列.
锚点在哪是排完版才知道的, 所以平常的重算当「这个元素没有可用的锚点」: 层叠时带锚点函数的值, 后备值链能走到底的就用后备值算 (计算值里没有锚点函数, 宿主不用认它),
走不到底的 (没给后备值) 是计算值时无效, 当 `unset` (照规范「anchor-valid」那一节).

宿主排绝对定位的盒子时再要一份**按锚点算的样式** (`Engine::anchored_style`, 怎么调见 [host-interface.md](host-interface.md)「锚点定位」), 整个层叠重走一遍, 不同的是:

- `position-anchor` 和 `position-area` 最先算好, 交给宿主 (`AnchorSource::settle`): 宿主据此定默认锚点和 `position-area` 占的那块, 后面的锚点函数才有得问.
- 锚点函数逐个问宿主: `anchor()` 先换成物理的边 (`start` / `end` 按包含块的书写模式, `self-*` 按盒子自己的, `inside` / `outside` 看写在哪个内缩上), 轴对不上的、
  写在内缩以外的 `anchor()` 无效; 宿主答「从包含块的那条边到锚点那个位置多远」, 答不出就走后备值.
- 试 `@position-try` 的规则时, 它的声明进 `@position-try` 那一级: 压过内联样式, 让给动画和 `!important`.
- `flip-*` 在层叠之后做: 内缩、外边距 (`flip-start` 还有尺寸和 `align-self` / `justify-self`) 换到翻过去的那边, 要翻到中间的 `align-self` / `justify-self` 首尾对调.
  锚点函数问的已经是翻过去的边, 所以 `left: anchor(right)` 翻过来就是 `right: anchor(left)`.
- 正在动画的属性保持动画的值. 结果不进缓存, 也不写回元素: 元素存的一直是没有锚点的那份.

`@position-try` 按名字收进索引 (同名的后一条赢, 也比 layer), 规则变了 `Engine::position_tries_version` 加一. 测试在 `src/tests/anchoring.rs`. WPT 的 `anchor-parse-valid`、`anchor-size-parse-valid` 这些 4440 个子测试靠它过.

### 修正

规范要求的按元素的调整 (`fixup`):

- `display: ruby` 和 `ruby-text` 里面的反过来变成行内的 (`block` 变 `inline-block`, `flex` 变 `inline-flex`), `float` 变 `none` (照 Chrome 159). 不只是直接的孩子:
  隔着行内元素 (`<ruby><span><div>`) 也是, 到第一个不是普通行内盒的元素为止 (`inline-block` 里面的不变); `ComputedStyle::in_ruby` 记着这件事.
- 根元素、`legend` (照 Chrome, 不管在哪)、绝对 / 固定定位、浮动、弹性、网格和公式 (`display: math`) 的子项 blockify (`inline-block` 变 `block`; `-webkit-box` 的孩子不, 照 Chrome); 绝对定位时和在公式里 `float` 变 `none` (MathML Core 说浮动在公式里不起作用; Chrome 仍把写的值报给脚本). MathML 元素的 `display: contents` 算成 `none` (照 Chrome 159).
  所以引擎往下传的是「父盒子」(`ParentBox`: display、`writing-mode` 和是不是在 ruby 里), 不只是 display; 层叠结果缓存的键里也有它.
- `overlay` 由宿主给的状态定: 元素有 `State::MODAL`、`POPOVER_OPEN` 或 `FULLSCREEN` (根元素除外) 时是 `auto`, 否则是 `none`; 样式表、行内样式、CSS 动画和
  `Element.animate()` 写的都不算 (带 `!important` 也不算), 只有过渡的值留着 (Chrome 159 实测). 所以关掉的对话框和弹层在 `overlay` 的过渡期间还在顶层.
  只看状态, 不看选择器, 所以这三个状态一变就重算这个元素.
- `overlay: auto` 的元素和 `::backdrop`: `position` 不是 `absolute` / `fixed` 的变 `absolute`, `display: contents` 变 `block`
  (css-position-4「The Top Layer」, Chrome 的 `StyleAdjuster` 也这样).
- `writing-mode` 的值和父盒子 (最近的不是 `display: contents` 的祖先) 不同的 `display: inline` 变 `inline-block` (css-writing-modes-4「正交流」那一节;
  Chrome 158 实测: `vertical-rl` 里的 `sideways-rl` 也算不同, 父元素是 `contents` 时看再上面的盒子, 表格单元格保持 `table-cell`).
- `content-visibility: auto` 时 `contain-intrinsic-width` / `-height` 都带上 `auto` (`10px` 算成 `auto 10px`, `none` 算成 `auto none`), 同 Chrome 159: 宿主记得住它上次的大小.
- `overflow` 的一个轴是 `hidden` / `scroll` / `auto` 时另一个轴的 `visible` 变 `auto` (`clip` 不变, 照 WPT 现在的期望). 表格 (`table`、`inline-table`) 不滚动: 两个轴不都是 `hidden` 而有一个是 `hidden` / `scroll` / `auto` 时, 两个轴都算成 `visible`, 同 Chrome.
- `-webkit-box` 竖排且 `continue` 收起时 (`-webkit-line-clamp` 的写法) 变 `flow-root`; 不在 MathML 元素上的 `display: math` 变 `flow`.
- `text-align: match-parent` 取父的值, 父是 `start` / `end` 时按父的方向换成 `left` / `right` (没有父时是 `start`); `-moz-center-or-inherit`
  在父是 `start` 时是 `center`, 否则取父的值. `justify-items: legacy` 取父的 `legacy …`, 父不是时是 `normal`.
- `outline-style` 不是 `auto` 时 `outline-color: auto` 变 `currentcolor`.
- `content`: 普通元素上的 `none` 算成 `normal` (css-content-3: 在普通元素上和 `normal` 一样; 钉住的 Chrome 157 在测试机 A 上实测 `<div style="content: none">`
  读出 `normal`); `::before` / `::after` 上的 `normal` 算成 `none`.
- HTML 的 `<table>` 元素 (看元素, 不看 `display`; `display: none` 时不管) 的 `text-align` 是 `-webkit-left` / `-webkit-right` / `-webkit-center`
  (多半是从 `<center>` 或 `align` 继承来的) 时变 `start`: 规范和 WPT 没写, Chrome 157 实测 `<center>` 里的 `<table>` (含 `display: block` 的) 是 `start`,
  `display: table` 的 `div`、`inline-table` 的 `span`、`display: none` 的 `<table>` 留着 `-webkit-center` (页面集 B 的 Hacker News 用 `<center><table>`).
- 原生外观的复选框和单选钮 (HTML 的 `<input type=checkbox>` / `type=radio`, 不分大小写, `appearance` 不是 `none`) 的 padding 和边框 (宽度、线型、颜色、圆角、
  `border-image`) 变回初始值, 不管页面设了什么, 连 `!important` 和动画也盖住; 单选钮的四个圆角是 `50%`. 规范没写, 照 Chrome 159 实测 (`corner-shape`、`margin`、背景不动).
  `appearance` 写别的控件名 (`button`、`textfield` 等) 和 `auto` 一样. Chrome 159 不认 `appearance: base`, acss 认, 宿主画的还是原生控件, 所以也重置.
  `type` 是层叠时向宿主问的 (`Host::attr`), 它变了 (`attribute_changed`) 这个 `<input>` 重新层叠.
- 原生外观的控件 (HTML 的 `button`、`select`、`textarea`、`meter`、`progress`, 和 `type` 不是 `file`、`image`、`hidden` 的 `input`; `appearance` 不是 `none`) 的 `display`:
  `inline` 和 `inline-table` 变 `inline-block`, 表格的内部值 (`table-row`、`table-cell`、`table-caption` …) 也是, `table` 和 `list-item` 变 `block`, 别的 (flex、grid、ruby、
  `inline list-item`) 不动. 在 blockify 之前做, 所以弹性子项里的是 `block`. 规范没写, 照 Chrome 159 实测; 只看是不是控件, `<span>` 写了 `appearance: button` 不变, 页面设了背景或边框
  也照样变. Chrome 把控件 (`button` 除外) 的 `display: contents` 算成 `none`, 没做.

- 原生外观的下拉框 (`<select>`, 不是列表框: 没有 `multiple`, `size` 不大于 1) 和 `<input type=button>` / `submit` / `reset` 的 `line-height` 是 `normal`, 不管页面设了什么, 连
  `!important` 也盖住, `getComputedStyle` 读出来也是. 下拉框写了 `appearance: none` 或 `base-select` 就照页面的 (Bootstrap 的 `.form-select`); 那几种 `<input>` 写了 `none` 或
  `button`, 或者页面设了背景或边框, 就照页面的. `<button>`、输入框、列表框一直照页面的. 规范没写, 照 Chrome 159 实测. `multiple`、`size`、`type` 变了, 这个控件重新层叠.

### 可定制的 `<select>`

`<select>` 自己写 `appearance: base-select` (或 `base`) 就是基础外观; 它的 `::picker(select)` 也写了才是基础外观的弹出面板. 里面的 `<option>` / `<optgroup>` 照最近的 `<select>`:
是列表框就看它自己, 是下拉框还要看面板. `ComputedStyle::has_base_select_appearance()` 说的是算完以后是不是.

- 浏览器的样式表用伪类 `:-acss-base-select` 写只在基础外观时生效的规则 (只有 UA 样式表认, 页面写了选择器无效). `appearance` 自己也是层叠出来的, 所以先不带这些规则层叠一遍,
  是基础外观再带上重算一遍; 别的元素不受影响.
- `:-acss-list-box` (状态位 `State::LIST_BOX`) 匹配显示成列表框的 `<select>`, 也只有 UA 样式表认: 是不是由宿主按 `multiple` 和 `size` 解析出来的数定, 属性选择器写不出来 (`size=""`、`size=-1` 是下拉框).
- `::picker(select)`、`::picker-icon`、`::checkmark` 是宿主在 `<select>` / `<option>` 的影子树里建的元素 (和 `::details-content` 一样, 靠 `part` 属性认). UA 样式表里它们的规则
  进得了每一棵影子树; `::slotted(select)::picker(select)` 这种只在影子树的样式表里、宿主是被分配的元素时匹配.
- 后面能跟的: `::picker(select)` 后可以有 `:popover-open` (只有 UA 样式表认, 页面写了无效, 照 WPT)、`::before` / `::after`、`::backdrop`、`::first-letter`、`::first-line`、`::selection`、`::target-text`;
  `::picker-icon` 和 `::checkmark` 后可以有 `::before` / `::after`.

**线宽和线型.** `border-*-style` 是 `none` / `hidden`、`outline-style` 是 `none` 时, 对应的宽度读出来是 `0px` (解析值), 但计算值里留着原来的宽度:
子元素写 `border-top-width: inherit` 拿到的是父元素声明的宽度 (WPT `css-backgrounds/border-width-computed.html`). 所以不在修正里清零; 用值的地方 (排版) 要自己看线型.

### 作者的背景和边框

表单控件用原生外观 (`appearance` 不是 `none`) 时, 页面设了背景或边框就不画原生的框, 设的值和 UA 的一样也算, 所以只比计算值看不出来. 层叠把「赢的声明是作者的」
记在样式上: `ComputedStyle::has_author_background()` 和 `has_author_border()` (`style::AuthorBox`). 只要其中一个长写由作者的声明 (样式表或内联, 带不带
`!important`, 值是 `inherit` / `initial` / `unset` 或计算值时无效的也算) 赢了就是 `true`; `revert` 这类退到 UA 的、用户的、呈现提示的不算.

- 背景: `background-color`、`-image`、`-position-x` / `-y`、`-size`、`-attachment`、`-origin`、`-clip`. `background-repeat` 和 `background-blend-mode` 不算.
- 边框: 四边的颜色、宽度、线型, 四个圆角, `border-image` 的五个长写. `corner-shape` 不算.
- 外边距: 同样的规矩, 四边各记一位 (`author_margins()`, 上右下左, 物理边). 怪异模式里正文和单元格开头不留 UA 的外边距, 作者写了一样的值就留,
  排版靠它分 (<https://html.spec.whatwg.org/#margin-collapsing-quirks>).
- 动画和过渡的值不影响它: 照没有动画时赢的那条声明记, 所以动画值盖住的这些长写仍要挑一次声明.

清单和动画的规矩是 Chrome 159 上逐个长写截图量的 (`<button>` 画原生的框还是 CSS 的斜面).

## 伪元素

选择器最右边的复合选择器以伪元素结尾时, 规则归这个伪元素 (后面再跟伪类的, 比如 `::before:hover`, 不支持, 当不匹配并计数). 认的 9 种 (`Pseudo`), 滚动条的 7 种另说 (见下):
`::before`、`::after`、`::marker`、`::placeholder`、`::selection`、`::first-line`、`::first-letter`、`::file-selector-button`、`::backdrop`; 别的伪元素的规则不进索引.
伪元素的规则在索引里各有一套桶 (见上「规则索引」). 伪元素的样式是拿它的规则对这个元素匹配 (伪元素那一段当匹配), 有命中的就以元素的样式为父做一次层叠
(没有内联样式和呈现提示); 没有规则命中就没有这个伪元素的样式. `overlay` 不是 `auto` 的元素问 `::backdrop` (`style_of_ungenerated`), UA 样式表的规则不算: Chrome 159 那时只认页面写的. 伪元素不进元素表 (宿主建的伪元素节点不报给 acss).

滚动条的伪元素 (`::-webkit-scrollbar`、`-button`、`-track`、`-track-piece`、`-thumb`、`-corner`, `::-webkit-resizer`) 后面能跟状态伪类: `:horizontal`、`:vertical`、
`:start`、`:end`、`:increment`、`:decrement`、`:single-button`、`:double-button`、`:no-button`、`:corner-present`、`:window-inactive`、`:hover`、`:active`、`:enabled`、`:disabled`,
和只含它们的 `:not()` / `:is()` / `:where()`. 这些问的是部件的状态, 不是元素的, 只有宿主知道, 所以现算: `Engine::scrollbar_style(元素, 部件, ScrollbarState)`,
没有规则命中就是 `None`. 结果不存, 也不进变化列表: 元素重算过样式之后, 宿主对它的滚动条再问一遍.
`Engine::take_restyled` 给出上次问到现在重算过的元素 (`Restyled::These`, 只改了祖先的类也算在内; 整个文档重算过是 `Restyled::All`).

- **预先算并存下来的只有 `::before` / `::after`** (`Pseudo::EAGER`), 而且只在命中的声明块里有 `content` 时 (没有的话 `content` 是 `none`, 不生成盒子, 不用层叠).
  先在只含声明了 `content` 的规则的那套桶里匹配 (`Stylist::may_generate`), 一条都不中就不生成, 不收集全部规则; 中了再照常收集
  (Tailwind 的 `*, ::before, ::after { … }` 让每个元素都有这两种伪元素的候选规则, 不先问的话每个元素为它们多收集两遍). 匹配时留给失效的标记照记
  (以后哪条 `content` 规则变得能中, 走的是它自己的依赖). 关掉捷径时不走这条快路. `display: none` 的元素不算. 结果存在元素上
  (`Engine::pseudo_style(node, Pseudo)`, `pseudo_computed_value`), 每个元素上存伪元素样式的是一个按需分配的小数组 (`Option<Box<PseudoStyles>>`, 9 格),
  没有伪元素样式的元素只占一个指针.
- **别的伪元素, 以及没声明 `content` 的 `::before` / `::after`, 要的时候算、不存**: `Engine::pseudo_style_of(&host, node, 伪元素)`
  (`getComputedStyle(el, "::marker")`、blitz 要的 `::placeholder` 走这里); `pseudo_style(node, 伪元素)` 只读存下来的. `::selection` 也是要的时候算
  (和 Chrome、Gecko 一样; blitz 不读它). 例外是列表项的 `::marker` 和块容器 (`Display::is_block_container`) 的 `::first-line`、`::first-letter`: 页面自己的样式表里有这种规则时预先算并存,
  变了也报 (`StyleChange::pseudo`), 因为宿主按它建盒子. 首字从它所在的那个元素继承, 不一定是写规则的那个块: `pseudo_style_in(&host, node, 伪元素, 父样式)`; 首行里的行内元素从首行继承, `style_in(&host, node, 父样式)` 按它重算元素自己的样式 (不带动画). 原因和数字: Tailwind 的重置规则是 `*, ::after, ::before, ::backdrop, ::file-selector-button { … }`, 全都预先算的话
  每个元素多 4 到 5 次层叠. 5001 个元素、这条重置规则加一条 `::selection` 规则, 整页重算 (Mac, release,
  `cargo test --release` 里计时): 只有元素规则 24.8 ms; 七种伪元素全预先算 81.2 ms (存 25005 份伪元素样式).
- 四种伪元素只收适用的属性, 别的声明在层叠前丢掉, 所以 `getComputedStyle` 读到的是初始值或继承值; 清单在 `selectors/accepted.rs`, 自定义属性都收.
  - `::first-line` (css-pseudo-4「Styling the ::first-line」): 字体、颜色、`opacity`、背景、行高、字距词距、`text-transform` / `text-justify`、文字装饰和
    阴影、`text-autospace`、`visibility`、行内对齐 (`vertical-align` 的长写)、`ruby-position`、动画. 不收过渡、外边距、边框、`word-break`.
  - `::first-letter`: 上面那些除了 `ruby-position`, 加外边距、内边距、边框、`box-shadow`、`float`、`initial-letter`.
  - `::selection`: `color`、`background-color`、文字装饰、`text-shadow`、`-webkit-text-fill-color` / `-webkit-text-stroke`.
- `::marker` 收的是 (字体、`line-height`、`white-space` 的长写、`color`、`content`、`quotes`、`direction`、`unicode-bidi`、动画和过渡、一组文字属性和
  `cursor`; 清单照 css-lists 和 WPT `css-pseudo/parsing/marker-supported-properties.html`, 代码里的 `MARKER`).
- 还没做的: `::placeholder` 的适用属性清单 (现在全收, Chrome 也是)、高亮类伪元素 (`::selection`) 从父元素的同名伪元素继承 (现在从元素继承)、
  带参数的和 `::part()` / `::slotted()` 这类.

## 缓存

规则: 每加一层缓存之前先有数字 (命中率、省了多少) 再决定留不留. 关掉捷径 (`set_shortcuts(false)`, 模糊测试的参照) 时不用层叠结果缓存、命中列表共用、
`var()` 的缓存和祖先过滤. 一次重算 (整页或增量的遍历) 的开头和结尾是 `CascadeCache::begin` / `end` 和 `Stylist::begin_pass` / `end_pass`.

**层叠结果缓存** (`Engine::compute` 里). 只在一次重算之内有效, 开始和结束时清空. 键 (`CacheKey`) = (父的计算值 `Arc` 的地址, 根的计算值 `Arc` 的地址,
命中列表 (每项: 条目编号、是不是 important、`@scope` 的远近), 哪个伪元素, 父盒子 (`ParentBox`), 是不是根, 是不是 HTML 的 `<table>`, 是不是 MathML 元素, 是哪种控件 (复选框、单选钮、别的、不是)).
键相同则计算值一定相同, 直接共用同一个 `Arc<ComputedStyle>`. 缓存项拿着父和根的 `Arc`, 地址在这次重算里不会被别的样式占用.
不进缓存的: 有内联样式、呈现提示或动画值的元素、要追踪来源的 (`value_source`)、层叠时读过元素自己的 (`attr()`、按元素的 `random()`、`sibling-index()` /
`sibling-count()`: 给层叠的回调读的时候记一笔). 项数上限 `CASCADE_CACHE` (4096), 满了整个清空.

**命中列表共用** (`Stylist::collect`, 一次重算之内). 层叠结果缓存只省层叠, 不省匹配; 这一层让「长得一样」的元素直接拿另一个元素的命中列表, 不走匹配.

- 按父的计算值的地址分组 (每组最多 `SHARING_PER_PARENT` (8) 个, 多了挤掉最早的; 共 `SHARING_CACHE` (4096) 个, 满了清空).
- 能共用的条件: 标签、命名空间、id、class 列表、属性名列表、状态位都一样 (这些决定候选规则是哪些); 两个元素的祖先一层层比到共同的祖先为止也都这样一样
  (最多比 `SHARING_ANCESTRY` (32) 层; 只看祖先的规则对两边结果一样, 不同父的「表兄弟」也能共用); 而且「要重新验」的规则在这个元素上的结果和那个元素记下的一样.
- 要重新验的是结果不只取决于上面那些的: 选择器里 (含参数、嵌套的父选择器) 有兄弟组合符、`:has()`、看位置的 (`:first-child`、`:nth-*`、`*-of-type`、`:empty`)、
  属性选择器 (属性值不在比较里)、`:lang()`、`:heading()` (看祖先的 `headingoffset` 值), 还有 `@scope` 和 `@container` 里的规则. 重新验就是对这个元素真的匹配那几条,
  所以 `:has()` 的锚、父上的结构标记照常记下. 这些东西只出现在祖先那几段 (最右一段之外) 的规则, 只在两个元素父不同时重新验: 同一个父的兄弟祖先就是同一批元素,
  结果一定一样.
- 有 id 的元素不共用 (id 在页面里基本唯一, 比了也白比); 一组 (父的计算值, 元素特征) 第二次出现才把命中列表存起来, 只出现一次的不付存的代价.
  文档元素、伪元素、复用上次列表的 (见上「命中列表」) 不共用. 步数用完的元素不存.
- 层叠和动画照常按元素做. stylo 的做法 (style sharing cache) 是共用整个计算值; 这里只共用命中列表, 层叠那步交给层叠结果缓存, 所以 `attr()`、`sibling-index()`、
  内联样式这些按元素的输入不用另外判断.
- 命中率 (整页重算, 共用的 / 进入共用判断的, 有 id 的不算): 合成页 99.5%, Tailwind 63%, MDN 47%, Wikipedia 39%, Stripe 29%.

**`var()` 替换和替换后解析的缓存** (`cascade::ParseCache`). 跨重算留着: 结果只取决于记下的那些自定义属性的值 (查得到时逐个比)、注册表和设备, 所以只在设备变了
(重算开头比) 或注册表换了 (用缓存时比, 不为此提前建索引) 时清空. 缓存持有它对应的那个注册表 (`Arc`), 用 `Arc::ptr_eq` 比: 只记地址的话旧注册表释放后新的可能
分到同一地址, 缓存就不清, 拿旧注册表下的结果. 跨重算留着之前每次整页重算都把每条带 `var()` 的声明重新替换、重新分词解析一遍; 留着之后 Mac 整页重算
MDN 0.55 → 0.49 ms、Tailwind 7.98 → 7.22、Stripe 10.55 → 9.56. 三张表:

- **替换的结果**, 连替换带解析都省: 同一条带 `var()` 的声明 (同一个 `Arc<Unparsed>`) 在很多元素上替换出一样的文字. 键 = (这条声明的 `Arc` 的地址,
  长写声明的话加上是哪个长写); 缓存项拿着这个 `Arc`, 所以项在的时候地址不会被别的声明占用, `Unparsed` 共享之后不再改 (改就新建).
  每个键最多 `SUBSTITUTION_VARIANTS` (8) 个变体, 多了挤掉最早的. 每个变体记: 替换时查过的每个自定义属性 (名字、查到的值、这个值是不是来自 `attr()` (taint)),
  同名的只记第一次 (一次替换里表不变, 查同一个名字结果一样), 替换花掉的 `var()` 预算, 解析出的声明 (`Arc<[Declaration]>`, 命中时不深拷贝).
  - 命中的条件: 剩下的预算不少于记下的花费, 而且每个记下的名字在这个元素上重新查 (同一个查法: 注册成不继承的查自己的表, 都没有用注册的初始值; 再看 taint)
    得到一样的值和一样的 taint. 替换是确定的: 文字固定, 外部输入只有这些查找, 查找结果一样, 走的路 (包括退路值走不走、哪些段落带污染、带污染的段落落没落在地址里)
    就一样; 预算的检查都是「够不够这一笔, 够就扣掉」, 所以剩下的预算不少于整次的花费时每一步都够. 注册属性按类型算出的值 (比如 `2em` 算成 `20px`)
    在替换前已经写进表里, 所以字号不同的元素查到的值不同, 不会错命中. 命中时照扣记下的预算.
  - 不进缓存的: 读了元素自己或父的东西的替换 (`attr()`、`inherit()`、`ident()` (它里面的 `calc()` 可能用 `em`、`sibling-index()`), 替换时记一笔);
    查的不同名字超过 `SUBSTITUTION_LOOKUPS` (32) 个的 (验一次的开销接近重新替换); 替换后的文字超过 `PARSE_CACHE_TEXT` (4096 字节) 的 (项的大小有界);
    失败的替换. 读元素的那几样给层叠结果缓存记的「读过元素自己的」只会出现在不进缓存的替换里, 所以命中不会漏记.
  - 内联样式里的声明每个元素一份 `Arc`, 键改用同样文字 (连同简写、解析模式、命名空间表) 的第一份 `Arc`: 按这几样的哈希记下第一份, 最多 `PARSE_CACHE` 份,
    满了清空, 哈希撞了但内容不同的不共用 (Tailwind 页上 537 个带 `var()` 的内联样式, 不这样的话插一条命中多的规则时每重算一个这样的元素就重新替换一遍).
    `@namespace` 只影响 `attr()` 的前缀, 而且是 `Unparsed` 的一部分.
  - 项数上限 `SUBSTITUTION_CACHE` (4096), 满了整个清空. 命中率 (整页重算一次, 命中 / 全部替换): Tailwind 1811 / 2739 (存了 578 项), Stripe 1675 / 2403,
    Wikipedia 318 / 414, MDN 31 / 95.
  - 测试机 B (单线程钉核, 负载 ≤ 3, 改前和改后交替 5 遍, 每遍 51 次的中位数, 再取中位数): 整页重算 Tailwind 20.20 → 18.02 ms、Stripe 27.57 → 25.84、
    MDN 1.82 → 1.77、Wikipedia 23.97 → 23.66、合成页 2.33 → 2.23; 过渡开始那一帧 Tailwind 40.09 → 37.63、Stripe 47.48 → 45.47、Wikipedia 65.87 → 64.50.
    别的操作 (改 class、`:hover`、插规则、插删子树、动画每帧) 在 ±2% 里, 只有合成页改 class 21.0 → 26.5 µs: 这条路上不走替换, 去掉两处跑不到的代码中的任意一处
    就回到 21 µs, 两边都加 `-C llvm-args=-align-all-functions=6 -C llvm-args=-align-all-nofallthru-blocks=6` 编译后是 21.1 对 21.6 µs, 是代码摆放的差别,
    不是多做了事.
- **替换后的解析结果**: 键 = (属性、解析模式、替换后的文字), 值 = 解析出的声明. 解析只看这三样 (网址到计算时才按基础网址解析), 所以同样的文字在别的元素上结果一样.
  文字超过 `PARSE_CACHE_TEXT` (4096 字节) 不记, 项数上限 `PARSE_CACHE` (4096), 满了清空. 测试机 C 上 (x86, release, 和没有它时交替跑三轮):
  Tailwind 约 19.4 → 17.9 ms, Stripe 约 22.4 → 21.2 ms, Wikipedia 不变.
- 上面说的内联样式的第一份 `Arc`.

**自定义属性的值预先切好** (不是缓存, 和替换的速度有关, 放在这里). 带引用的自定义属性值 (`CustomValue`) 建的时候顺便按替换时的走法切成一串片段 (`Plan`):
连着的普通记号合成一段已经写好的文字 (段内要插的 `/**/` 也插好, 记下第一个和最后一个记号的种类, 和前面接时照旧判断要不要插 `/**/`), `var(--名字)` 和
`var(--名字, 后备)` 成一个引用 (名字已经解出、后备已经写好、`needs` 要报的位置也记下). 替换时只拼片段、查引用, 不再分词.

- 只有这两种形状进计划: 名字不是一个不带转义的标识符 (前后只许空白)、后备里还有替换函数、里面有 `attr()` / `env()` / `inherit()` / `ident()` / `if()` 这些,
  整个值就不建计划, 走分词.
- 计划和分词的结果要一字不差: 测试 `plans_substitute_exactly_like_the_walk` (手写的边界) 和忽略的 `plans_agree_on_a_corpus` (`ACSS_PLAN_CORPUS` 给的文件里
  所有带 `var(` 的值, 每个再做十几种变形: 大小写、去括号、截断、转义、`/**/`) 比两条路的返回值、`needs`、环、剩余预算、污染的范围、无效标记和记下的查找,
  每段在三种就绪状态、三种预算下都比. 跑五个页面加 WPT `css-variables` / `css-properties-values-api` / `css-mixins` / `css-values` 共 1122 个文件时,
  145938 段里 114700 段建了计划.
- 计划里的文字都取自原文 (片段和后备各一份), 另加每个接缝 `/**/` 四个字节、每个没闭合的括号补一个字节, 所以不到原文的两倍多一点, 和原文一样随
  `SHEET_BYTES` 有上限.
- Mac (负载约 8, 两版交替 5 遍取最小) 整页重算: Stripe 9.76 → 8.92 ms、MDN 0.477 → 0.451、Tailwind 7.51 → 7.25、合成页 0.961 → 0.943、
  Wikipedia 8.76 → 8.82 (噪声内); 过渡在 ±5% 的噪声里 (Stripe 每帧两次都慢 3–4%, 计划不在每帧的路上, 待 测试机 B 钉核复测).

**一次重算之内的小缓存**: `:nth-*` 的下标、`:lang()` 的语言、`:heading()` 的 offset (`NthCache`, 见上「选择器」), 祖先过滤器 (见上「规则索引」).

整页重算和 stylo 的同机对比见 [incremental.md](incremental.md)「数字」.

**还没做.**

- 层叠结果缓存跨重算保留 (hover 切回去直接命中). 设计: 键里存父的那个 `Arc` 本身 (缓存拿着它, 它就不会被释放后地址又被别的样式占用), 有界 (最近最少用的淘汰),
  设备变了、字体变了整个清空; 键里的命中列表要在规则删了、索引重建之后不错命中 (设计上靠带代数的 `MatchId`, 见上「命中列表」).
- 不继承的组的缓存: 同样的命中列表、不同的父, 不继承的那些组整组复用, 只重算继承的. 条件是这些组不依赖父 (没有显式 `inherit`、没有用字号相关单位之类),
  由计算值上的标记判断.
- 共用整个计算值 (stylo 的 sharing cache): 现在只共用命中列表 (上面), 层叠交给层叠结果缓存.
