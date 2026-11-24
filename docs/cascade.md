# 从样式表到计算值

一个元素的计算值是怎么算出来的: 样式表 → 规则索引 → 选择器匹配 → 命中列表 → 层叠. 哪些元素要算、什么时候算, 见 [incremental.md](incremental.md).
存放见 [data-model.md](data-model.md).

## 样式表

一张表是一棵规则树: 样式规则 (选择器列表 + 声明块 + 嵌套的规则)、条件块 (`@media`、`@supports`、`@container`、`@scope`、`@starting-style`)、
`@layer` (块和声明语句)、`@import` (指向另一张表)、`@keyframes`、`@font-face`、`@property`、`@counter-style`、`@namespace`, 以及解析后忽略的那些.
每种规则都能序列化回文字 (CSSOM 的 `cssText`).

解析在 cssparser 的分词之上, 照 CSS Syntax 的出错恢复: 坏的声明丢那一条, 坏的选择器丢那条规则, 其余照常. 嵌套层数有上限, 超了的那一块当解析失败.

**三种改法, 代价都和改动成正比:**

- **单条插删** (`insertRule` / `deleteRule`, CSS-in-JS 的生产模式): 只动这一条规则在索引和依赖表里的条目.
- **改一条规则** (声明或选择器): 声明变了换一个新的声明块; 选择器变了等于删一条插一条.
- **整表换文字** (`<style>` 的文字变了, CSS-in-JS 的开发模式是往里追加): 重新解析, 把新旧两份的顶层规则按源码文字的哈希对比, 取公共的前缀和
  后缀, 中间不一样的那段才当成删和插. 相同的规则留着原来的编号, 索引、命中列表、缓存都不动. 所以「在末尾追加一条」的代价是一次分词加一次插入.
  (现在做到的, 2026-11-19 晚: 解析时给每条顶层规则记它源码文字 (去掉两头空白) 的 128 位哈希, 前面不产生规则的那些 (`@namespace`、坏规则) 的文字也混进后面每条的哈希;
  前后缀相同的规则留着原来的规则对象 (所以 `:has()` 锚记的键还有效), 失效只对删掉的和插进来的那段做; 规则索引还是整个重建, 不是单条插删.
  旧的表对象被别处共用、或者哈希的条数对不上规则数时, 退回整张换.)

`@import` 的表由宿主取 ([host-interface.md](host-interface.md)「`@import`」); 深度有上限, 成环的那一条忽略.

**CSSOM 和层叠用同一棵规则树** (2026-11-22). CSSOM 看得见的规则都在 `Rule` 里有自己的一种 (`@namespace`、`@font-face`、`@page` 和它的边距规则、
`@counter-style`、`@font-feature-values`、`@font-palette-values`、`@position-try`、`@view-transition`、`@starting-style` 原来都折成 `Ignored`),
层叠的遍历跳过不管的那些; CSSOM 的路径 (表 + 下标列表) 直接按这棵树的列表数, 没有第二份「CSSOM 树」, 所以两边不会对不上.
`@font-feature-values` (2026-11-23): 前导是族名列表 (不许通用族名和 `--` 开头的名字, 写错整条无效); 特性块里的定义是 `名字: 非负整数+`,
名字区分大小写、照标识符转义写回, 个数照块的种类 (`@styleset` 至少一个, `@character-variant` 一到两个, 其余正好一个), 不合的那条丢掉;
同名的后写的原位覆盖, 同种的块合并 (WPT `css-fonts/test_font_feature_values_parsing.html`).
样式规则里嵌套规则之后的声明 (和 `@media` 这类块里直接写的声明、`@scope` 规则体的声明) 包成的规则带 `declarations_only`, CSSOM 里是 `CSSNestedDeclarations`.
`@scope` 记下有没有写起点 (`implicit_start`), 序列化时不写补出来的 `&`; `@scope` 规则体和界限里补出来的 `:scope` 关系 (`Complex::implicit_scope`) 序列化时也不写
(WPT `css-nesting/nested-declarations-cssom.html` 的 `.b { }`、`css-cascade/scope-cssom.html`), 嵌套规则补出来的 `&` 照写 (WPT `css-nesting/parsing.html` 的 `& .foo`).

- **插入** (`insert_rule`): 按插入位置的上下文解析这一条 (外层样式规则的嵌套链、`@scope` 的根、表的 `@namespace`; 插进导入的表时用那张表的),
  照 CSSOM 先查下标 (IndexSize)、再解析 (Syntax)、再查位置 (`@import` 只能在 `@import` / `@layer` 语句后面, `@namespace` 只能在 `@import` / `@namespace` 中间,
  别的规则不能插在它们前面: HierarchyRequest; 表里有别的规则时插 `@namespace`: InvalidState; 块里插 `@import` / `@namespace`: HierarchyRequest).
  插入和删除记的表大小是同一个量: 规则序列化后的长度 (关键帧是关键帧的), 加上它下面导入的表的文字长度, 所以插了又删回到原来的大小.
  表的 `@namespace` 表 (`Stylesheet::namespaces`) 和没有样式规则的 `@scope` 的起点 / 界限里的原子也算进原子表清扫时的「还在用」, 插入时会接着用它们.
  在样式规则 (或它里面的块、`@scope`) 里, 解析不成规则的文字再按声明解析, 有声明就插一条 `CSSNestedDeclarations` (CSSOM「insert a CSS rule」的 nested 那一步).
  `@keyframes` 里是 `appendRule`: 永远加在最后; `@page` 里只收边距规则.
- **删除** (`delete_rule`): 照 CSSOM 查下标; 表里还有别的规则时删 `@namespace` 是 InvalidState.
- **改声明** (`rule_style_*`): 换一个新的声明块 (`Arc`), 对这条规则做失效.
- **改选择器** (`rule_set_selector_text`): 按规则所在的上下文解析新选择器, 不合法就不动 (CSSOM 不抛错). 嵌套规则的 `&` 指向父规则的选择器列表 (`Nest`),
  特异性在解析时就按父列表算进去了, 包出来的声明规则抄的也是父列表, `@scope` 的起点也相对父规则, 所以父规则换了选择器, 整棵子树都得跟着重建, 只换父规则的列表不对.
  做法 (`Renest`): 规则留着自己的声明块和子规则列表, 从上往下逐个重建: 嵌套的样式规则按新的父规则重新解析自己的选择器 (从它的序列化), 声明规则换成新的父列表,
  里面的 `@scope` 重新解析起点、换一个新的 `Scope` (它里面的规则指向新的). 列表的形状不变, 宿主手里的子规则路径不会挪
  (2026-11-22 第一版是「新选择器 + 规则体的序列化」整条重新解析, 开头的 `CSSNestedDeclarations` 会并回父规则的声明里, 路径就挪了).
- 失效和整表换文字的差量一样: 动到的那一条规则 (不是它的顶层祖先: 祖先是 `@layer` 时 `Targets::add_rules` 会整页重算) 改之前的目标标「重新匹配自己」, 改之后的进待确认;
  在最后一张作者表的顶层末尾追加接着用增量的索引, 别的改动丢掉索引下次重建. `@keyframes` 的改动整页重算 (同整表换文字). 动到的顶层规则的源码哈希换成新的,
  之后 `set_sheet_text` 给回原来的文字时不会把改过的规则对象当成没变留下来.
- 序列化照 CSSOM 和 Chrome: 条件块 `@media screen {\n  规则\n}` (空的是 `@media  {\n}`, 媒体列表是空的时中间两个空格), 样式规则没有子规则时一行
  (`div { color: red; }`, 空的 `div { }`), 有子规则时 `div {\n  声明\n  子规则\n}` (子规则的换行不再缩进, 规范就是这样), `@keyframes` 照条件块排,
  关键帧 `0% { … }` (`from` / `to` 写成 `0%` / `100%`), `@font-face` / `@page` / `@counter-style` 这些一行, `@import url("…") layer(…) supports(…) 媒体;`,
  `@namespace 前缀 url("…");`. 关键帧的 `animation-timing-function` / `animation-composition` 存在关键帧自己身上 (不在声明块里), 读 `style` 时接在声明后面.
  `@supports` 的条件原样 (WPT `supports-conditionText.html` 要求保留原来的空白), `@container` 的条件规范化.
- 规则体可以是声明块 (`@position-try`、样式规则) 或描述符列表 (`@font-face`、`@page`、边距规则、`@counter-style` 这些; 名字和值的原文, 去掉两头空白).
  `@page` 只收页面描述符 (`size`、`page-orientation`、`marks`、`bleed`) 和 margin / padding / border / background / color 这几族属性 (WPT `cssom/rule-restrictions.html` 的 `transform` 不收);
  `@font-face` 见下「`@font-face`」, `@counter-style` 见下「`@counter-style`」. 别的描述符列表不查值.
- 声明块 (`properties/block.rs`) 按出现顺序存条目, 再记一个长写的位集 (`LonghandSet`) 和自定义属性的个数. 按名字找条目时先看位集 / 个数,
  没有就不找; 条目不到 `INDEXED_FROM` (12) 条的块顺着找 (样式表里的块多半只有几条), 到了才建按名字的哈希表 (自定义属性名是页面给的字符串, 照「表的哈希」
  用标准库的 SipHash, 见 [stability.md](stability.md)). 解析期的 `BlockBuilder` 查重同样先看位集: 长写第一次出现不查表; 第一次重复时才建
  按长写编号直接下标的位置表 (扫一遍已有的条目), 之后每次重复 O(1), 所以 `all` 重复几千遍仍是线性的; 自定义属性用按名字的表. 以前每条声明
  在解析、压实、建块时各算一次 SipHash (2026-11-24 改).

UA 样式表在建 `Shared` 时编译一次, 所有文档共用, 只读.

## 规则索引

样式规则摊平成**条目**, 选择器列表里每条复杂选择器一个条目. 条目放进按「最右一段里最有区分度的那个」选的桶: id 桶、class 桶、属性名桶、标签桶,
都没有的进通用桶. 给一个元素找候选规则 = 查它的 id、每个 class、每个属性名、标签对应的桶, 加通用桶.

条目记: 选择器的编号、规则的编号、祖先哈希 (给 bloom filter)、特异性. 规则记: 声明块、所在的表、表内的顺序号、所在的 layer、最里层的条件.

和 stylo 的索引不一样的三处, 都是为了能单条插删:

- **条目能删.** 删一条规则 = 找到它在哪个桶, 在桶里找到、去掉 (桶是加入时按桶的长短挑的, 重新算不一定算回同一个, 所以条目要记下自己的桶; 现在的索引整个重建, 还没有单条删). 桶不排序 (收集时再排), 所以删是换位删除.
- **出现顺序不靠全局计数器.** 顺序 = (表在文档里的名次, 规则在表内的顺序号). 表的名次存在表上, 收集时现查, 插一张表只重排表的名次 (表很少).
  表内的顺序号留着空隙: 末尾追加取「最后一个 + 间隔」, 中间插入取两边的中点, 空隙用完了才给这张表重新编号 (只改规则上的数, 不动桶).
- **layer 和条件不烤进条目.** 条目只记 layer 的编号和条件的编号; layer 的先后 (按第一次出现的顺序) 存在 layer 表里, 多了一个 layer 只重排这张小表.

**条件.** `@supports` 在解析时就求了值. `@media` 的结果每个文档存一位, 设备变了重新求一遍所有 `@media`; 条件块里的规则一直在桶里, 收集时先看
这一位 (在匹配选择器之前, 一次位测试). 结果翻转了, 等于这个块里的规则被插入或删除, 走同一条失效的路 ([incremental.md](incremental.md)).
`@container` 和 `@scope` 是逐元素的, 在选择器匹配上之后求.

索引有两层: `Shared` 里 UA 的那份 (只读), 文档自己的那份 (用户和作者). 收集时两层都查.

## 选择器

自己写, 不用 Servo 的 selectors crate (理由见 [architecture.md](architecture.md)「依赖」).

**表示.** 一条复杂选择器是一个组件的数组, 从右往左存 (最右一段在最前, 段之间是组合符), 匹配时顺着读. `:is()`、`:where()`、`:not()`、`:has()`、
`:nth-child(… of S)` 的参数是另外的选择器列表, 用编号引用. 嵌套规则里的 `&` 也是一个引用 (指向父规则的选择器列表), **不把父选择器抄进来**:
抄的话嵌套几层、每层写两个 `&` 就是指数级的膨胀. 特异性在建的时候算好.

**匹配.** 一个循环加一个显式的栈, 不递归:

- 先拿条目的祖先哈希问 bloom filter, 祖先链上肯定没有的直接排除.
- 从最右一段开始比; 遇到组合符, 沿着元素表的链接找候选 (父、祖先、前一个兄弟、前面的兄弟), 回溯点压栈. 失败时带着「该退到哪」的信息,
  避免指数级回溯.
- 每次匹配有步数预算, 用完当不匹配并记一次日志. 段数、函数嵌套深度有上限 ([stability.md](stability.md)).
- `:nth-child()` 这类要数兄弟的, 一次重算里按父缓存下标.
- `:lang()` 要沿祖先找最近的 `lang` 属性, 一次重算里按元素记住找到的语言 (沿途走过的祖先也记, 2026-11-20; 以前每条 `:lang()` 规则都重走一遍祖先链, 还为拆子标签分配两个 `Vec`).
- `:heading()` 的级别照 HTML 的 computed heading level (2026-11-22, whatwg/html#11086): `h1`–`h6` 的数加上 computed heading offset, 最多 9.
  offset 从元素自己往上累加 HTML 元素的 `headingoffset` (照「非负整数」的规则解析, 解析不了的、负的不加), 走到带 `headingreset` 的元素 (加完它自己的) 就停.
  一次重算里按元素记住 offset (沿途的祖先也记, 每个记的值夹到 9). 不做 Shadow DOM, 所以没有跨影子根到宿主那一步.
  `:heading` 不带级别时 7–9 级也算 (`h1`–`h6` 都是 heading).
  比较语言范围 (RFC 4647 的扩展过滤) 直接在两个 `split('-')` 上走, 不分配.
- 匹配时在元素上留标记, 给失效用: 「它的孩子里有人用了要数兄弟的选择器」「有人看了它是不是第一个 / 最后一个 / 空的」「它是某个 `:has()` 的锚」
  「`:has()` 往它里面找过」.

**祖先 bloom filter.** 遍历是深度优先的, 进一个元素把它的标签、id、class 的哈希加进去, 出来时减掉. 就是遍历上下文里的一个计数数组.

**`:has()`.** 从锚往里找 (孩子、后代、后面的兄弟), 无栈地走子树. 一次重算里 (锚, 选择器) 的结果缓存. 失效见 [incremental.md](incremental.md).

**选择器 API** (`querySelector`、`matches`、`closest`) 用同一个匹配器, 不留标记. 解析结果按文字缓存 (最多 256 条, 先进先出), 缓存里的选择器是原子
清扫的根之一. 无效的选择器返回 `InvalidSelector` (JS 那边抛 `SyntaxError`), 和「没有匹配」分开.

**现在的实现** (`src/selectors/`, 2026-11-18):

- 一条复杂选择器存成复合选择器的数组 (从右往左) 加组合符的数组. 嵌套的选择器列表 (`:is()` 这些的参数) 现在直接放在组件里, 不经编号; 匹配时对它们
  递归, 深度不超过函数嵌套的上限 (16), 是常数. 嵌套规则里的 `&` 匹配时去看父规则的选择器列表 (见下「嵌套规则」); 顶层的 `&` 等同 `:scope`.
- 组合符的回溯用显式的栈. 后代组合符找遍了祖先还没找到, 整个匹配直接判失败 (再换前面的候选只会让祖先更少), 所以 `a a a … b` 这类是线性的.
- `:has()` 按开头的组合符定候选: `>` 且后面没有组合符时只看孩子, `+` / `~` 且后面只有兄弟组合符时只看后面的兄弟, 其余看整棵子树. 每个候选从右往左匹配,
  最后一步要落在锚上, 边走边计步. 一个匹配上下文 (收集规则时一个元素, 选择器 API 一次调用) 里 `:has()` 的步数有上限 (2000 万, 候选和候选上测的每个简单选择器都算,
  见 [stability.md](stability.md)「匹配的步数怎么数」).
- 步数用完的那个元素算不匹配, 整个元素作废, 不只是用完的那一段: 否则 `:not()` 里用完会翻成「匹配」.
- `:nth-child()` / `:nth-last-child()` / `:nth-of-type()` / `:nth-last-of-type()` (不带 `of S` 的) 的下标有缓存: 第一次问到某个兄弟序列时一遍算出整串的下标,
  一次查询 (选择器 API) 或一次重算里共用, 所以长兄弟列表上是线性的 (10 万个兄弟的测试 0.1 秒). 这一遍不算进单次匹配的步数, 上限是元素表的大小.
  带 `of S` 的仍然每次数. `:has()` 的结果缓存、匹配时留给失效的标记还没做, 随阶段 4 (增量) 一起做.
- `::part()`、`::slotted()`、`::highlight()`、`:host()` 的参数按语法解析后用我们的序列化重建, 不回显源文字.
- 查询接口里 `:scope` 是传进来的作用域元素, 没有时 (文档、片段) 等同 `:root`; 带伪元素的选择器永不匹配.
- 宽容的列表 (`:is()`、`:where()`) 里解析不了的项按原文留着, 序列化时原样写回, 永不匹配 (WPT 要求 `:is(.a, 123)` 序列化后还是它).
  原文两头的空白裁掉, 没闭合的块和字符串补上闭合; 例外是被换行截断的字符串 (坏字符串): 留一个换行, 不补引号, 不然再解析一遍它成了好字符串, 序列化不稳定. 原文以落单的 `\` 结尾 (转义碰到文件尾) 时, 在字符串里照 css-syntax 丢掉它, 在字符串外换成 U+FFFD (WPT `css-syntax/escaped-eof.html`).
- 伪元素后面能跟什么: `::before` / `::after` 后只能跟 `::marker`; `::part()` 后能跟除 `::part` / `::slotted` 以外的伪元素和除结构伪类、`:has()`、`:host`
  以外的伪类; `::slotted()` 后只能跟一组树内伪元素和 (内容全被丢掉的) `:is()` / `:where()`; 其余伪元素后只能跟用户操作类 (`:hover` …) 和只含它们的
  `:is()` / `:where()` / `:not()`. `:host()` 的参数只收复合选择器 (里面的 `:not()` 也一样).
- 命名空间: 样式表开头 (`@import` 之后、别的规则之前) 的 `@namespace` 给这张表 (含 `@media` 这类嵌套的规则) 一张表: 前缀 (区分大小写) → 网址,
  加可选的默认命名空间. 有默认命名空间时不带前缀的类型和 `*` 只配这个命名空间的元素 (属性选择器不受默认命名空间影响); `前缀|名字` 配那个网址;
  表里没有的前缀让整个选择器无效. 放错位置的 `@namespace` 不生效. DOM 查询 (`querySelector`) 没有命名空间表, 带前缀的选择器无效 (和浏览器一样).
  没有默认命名空间时 `*|x` 序列化成 `x`, `[|a]` 序列化成 `[a]`; 带前缀的照写 `svg|rect`.
- 还没有的 (解析时当无效, 不假装支持): `:dir()` (要宿主给 `dir=auto` 的文字方向)、媒体状态类 (`:playing` …)、试验中的
  `.foo-*` 和 `:has-slotted`. 片段 (`DocumentFragment`)
  的顶层元素之间没有兄弟链接 ([host-interface.md](host-interface.md)「元素表」), 在它们上面的 `:first-child` 这类结构伪类现在不对.

## 命中列表

给一个元素收集的结果是一个有序的列表, 每项 (声明块, 层叠优先级), 按优先级从低到高:

- 优先级的比较顺序: 来源和层 (UA < 用户 < 作者) → layer 的先后 → 特异性 → 出现顺序. `@scope` 的远近排在特异性之后.
- 带 `!important` 声明的块另有一个「important 顺序」的下标表 (来源反过来、layer 反过来), 和列表存在一起.

列表**去重存表**: 内容相同的列表是同一个 `MatchId`. 这是 stylo 规则树的替代 ([architecture.md](architecture.md)「和 stylo 的对应」): 一个元素的
样式来源就是一个 `u32`, 两个元素 `MatchId` 相同就是命中了同样的规则, 可以当缓存的键. 不要规则树是因为它的好处 (一个指针、O(1) 的键、换某一层不用
重新匹配) 这里都有, 而列表通常只有几项到几十项, 整个哈希一遍比逐层查树还省; 代价是不共享前缀, 多用一点内存.

**元素自己的块不进列表**: 内联样式和呈现提示每个元素一份, 进了列表就人人不同, 去重就废了, 而且每次 `el.style.x = v` 都会造一个新列表.
所以一个元素的样式来源是三样: (`MatchId`, 内联样式的块, 呈现提示的块). 层叠时内联样式排在作者普通声明的最上面, 呈现提示排在作者声明的最下面.
内联样式变了只换第二样, 不重新匹配.

命中列表表用清扫回收 ([data-model.md](data-model.md)「编号和表」).

**现在的实现** (2026-11-23): 列表还没有去重存表, 每次算一个元素都现收集 (`Stylist::collect`), 按 (规则编号, important) 排好. 算完把
(规则编号, important, `@scope` 远近) 的数组记在引擎的旁表 `MatchTable` 里 (按节点的槽位, 带节点编号防槽位复用; 不放进 `Element`, 元素表不变大;
样式清掉、离开文档时忘掉), 连同规则索引的代数 (`Stylist::generation`, 每次整个重建索引加一: 删规则、在中间插表、换文字有删的、设备或媒体变了、`dirty`)
和当时的规则条数 (水位线). 规则索引只在「最后一张作者表末尾追加、规则种类允许」时不重建 (`index_appended`), 追加的规则编号接着往后排、各个桶里也按编号有序,
所以一个元素的旧列表在同一代里仍然是旧规则的完整结果, 新规则只可能排在后面.

用处: 追加的规则确认命中某个元素时 (`apply_pending_sheets`), 那个元素标 `RESTYLE_APPENDED` 而不是 `RESTYLE_SELF`. 重算时如果它的标记只有这一位、父元素没有
传下任何强制重算、它有旧样式、旁表里的代数等于现在的代数, 就不重新匹配全部规则: 按旁表的编号从索引还原旧的那些项, 再只匹配编号不低于水位线的规则
(`Subject::Appended`, 同一个匹配器, 每个桶用二分跳到水位线) 接在后面. 别的情况 (同一批里还改了 class、父的样式变了等) 都照旧整个收集.
匹配顺带记下的 `:has()` 锚、孩子的位置标记、问过的容器都是累加的, 跳过旧规则不会丢. 快路不进兄弟元素的共享缓存: 共享项要带全部规则的复查表.
裁判: 单元测试构建里每次走快路都再整个收集一遍断言相同 (`appended_rules_reuse_the_stored_match_list` 一定走到); 增量的随机裁判 (`fuzz_smoke`)
每次重算后和从头算的比, `INC_STATS=1` 时打印走快路的次数 (种子 77 的 400 个序列里 179 个走过, 共 2242 次); 6000 个序列全过.
Mac (负载约 8, 两版交替 4 遍取最小, `0652612` 对改后): 插一张命中多的表 Tailwind 2.24 → 1.46 ms、Stripe 0.726 → 0.542、Wikipedia 1.164 → 0.998、
MDN 0.0183 → 0.0175; 合成页 0.368 → 0.389 (+6%, 600 个一样的兄弟原来走共享缓存, 比还原旧列表还省). 每次计算多记一个数组, 整页重算在噪声里
(合成页 +4%, 别的页 -3% 到 +2%).

2026-11-24 起又有两种情况复用旧列表 (同样的代数和水位线条件, 水位线之后追加的规则照样补匹配):
- **只换了元素自己的声明块**: `set_inline_style` / `set_inline_property` / `remove_inline_property` / `set_hints` 标的是 `RESTYLE_DECLARATIONS`,
  不再是 `RESTYLE_SELF`. 选择器不看内联样式和呈现提示; `style` 属性本身变了 (`[style]` 这类选择器要看) 由宿主报的 `attribute_changed`
  照常经依赖表标 `RESTYLE_SELF`, 那时整个收集.
- **父元素带下来的重算** (父的计算值变了, 孩子带 `Force::Cascade` 重新层叠): 命中哪些规则只看元素表 (标签、属性、class、状态、结构),
  不看父的计算值; 会改变命中的事 (元素表变了、`:has()`、兄弟位置) 都由失效标 `RESTYLE_SELF` / `RESTYLE_SUBTREE`, 容器相关的值变了孩子带的是
  `Force::Subtree`, 这些情况都整个收集.
规则: 元素自己没有 `RESTYLE_SELF` / `RESTYLE_SUBTREE`、父带下来的不是 `Force::Subtree` 就复用. 裁判同上 (单元测试构建里每次复用都断言和整个收集相同,
全部单元测试过); 增量随机裁判种子 77 的 400 个序列里 319 个走过复用, 共 3355 次, 种子 1、2、3 各 3000 个序列全过.
blitz-dom 里 perf 的 tree 页 (5000 个元素、1500 条规则) 改一个元素的内联 `color` (它和它继承的孩子重算, 每次平均 1.8 个元素):
每次 33 → 18 微秒 (M3 Pro, 同一测量两遍), 切 class (标 `RESTYLE_SELF`, 照旧整个收集) 不变, 20 微秒.

DevTools 要的「这个元素命中了哪些规则」直接从列表读.

## 层叠

输入: 样式来源 (上面那三样)、父的计算值、设备、宿主的字体度量; 可选的动画值. 输出: 计算值.

1. **第一遍: 自定义属性和先算的属性.** 按优先级从高到低走声明 (先 important 的, 再普通的, 都是从后往前), 同一属性先见到的赢.
   这一遍只看自定义属性和「先算的」那一小批 (书写模式、方向、字号和字体、行高、配色方案…: 别的属性的计算要用它们). 块的位集和这批属性没有交集
   的整块跳过.
2. **替换 `var()`.** 自定义属性之间的引用先解开: 找环 (显式栈), 环上的全部无效; 替换后的长度有上限. 然后算出先算的那批属性.
3. **第二遍: 其余属性.** 同样从高到低、先见到的赢. 逻辑属性 (`margin-inline-start`) 按第一遍算出的书写模式换成物理属性再判断「见过没有」,
   所以逻辑和物理写法之间谁赢是对的. 带 `var()` 的值替换后再解析; 简写展开出来的长写共用一份待替换的值, 同一个元素上只替换和解析一次
   (记住上一份的结果; 模糊测试找到的 `all: <带 var() 的长值>` 原来每个元素要替换 380 次, 2.8KB 的输入 85ms, 改后 10ms). 每条赢了的声明: 指定值 → 计算值, 写进构建器.
4. **全局关键字.** `initial`、`inherit`、`unset` 直接取对应的值. `revert`、`revert-layer` 记下「这个属性回退到哪一层以下」, 后面优先级更低的声明里
   第一个满足的赢. `var()` 替换出来的整个值是一个全局关键字时 (`margin: var(--x, revert-layer)`), 照写了这个关键字算: 普通属性在替换后才知道,
   这时从赢了的那条声明的优先级往下重新挑一次; 自定义属性在解引用的顺序里当场处理 (`initial` 删掉、`inherit` / `unset` 取父的), 依赖它的
   自定义属性看到的是处理后的值, 不是关键字的字面; 自定义属性替换出 `revert` / `revert-layer` 时整轮重算, 这个属性从新的下限挑. 重新挑的次数
   有上限 (见 [stability.md](stability.md)「上限」).
5. **修正.** 规范要求的按元素的调整: 根元素、弹性和网格的子项、浮动和绝对定位的盒 blockify; 绝对定位时 `float` 变 `none`; 一个轴滚动时另一个轴的
   `visible` 变 `auto`; HTML 的 `<table>` 元素 (看元素, 不看 `display`; `display: none` 时不管) 的 `text-align` 是 `-webkit-left` / `-webkit-right` /
   `-webkit-center` (多半是从 `<center>` 或 `align` 继承来的) 时变 `start`: 规范和 WPT 没写, Chrome 157 实测 `<center>` 里的 `<table>`
   (含 `display: block` 的) 是 `start`, `display: table` 的 `div`、`inline-table` 的 `span`、`display: none` 的 `<table>` 留着 `-webkit-center`
   (页面集 B 的 Hacker News 用 `<center><table>`); 等等.
6. **动画值.** 见 [incremental.md](incremental.md)「动画和过渡」.

没被任何声明碰到的属性: 继承的取父的 (整组共用), 不继承的取初始值 (整组共用).

## 缓存

三层, 按这个顺序做, 每层做之前先有数字 (命中率、省了多少) 再决定留不留:

1. **层叠结果缓存.** 键 = (样式来源三样, 父的计算值是哪一个 `Arc`, 修正要看的那几位: 是不是根、父的 `display` 类别). 键相同则计算值一定相同,
   直接共用同一个 `Arc<ComputedStyle>`. 跨重算保留 (hover 切回去直接命中), 有界 (最近最少用的淘汰); 设备变了、字体变了整个清空. 这一层省的是层叠,
   匹配还要做. 键里存的是父的那个 `Arc` 本身 (缓存拿着它, 它就不会被释放后地址又被别的样式占用), 不是地址; `MatchId` 和 `BlockId` 带代数
   ([data-model.md](data-model.md)「编号和表」), 所以规则删了、列表被清扫了之后旧的项不会错命中.
2. **不继承的组的缓存.** 同样的 `MatchId`、不同的父: 不继承的那些组可以整组复用, 只重算继承的. 条件是这些组不依赖父 (没有显式 `inherit`、
   没有用字号相关单位之类), 由计算值上的标记判断.
3. **兄弟共享.** 连匹配也省: 和刚算过的兄弟比, 标签、class、id、状态、属性、父样式都一样, 并且那些「看兄弟位置、看属性值」的选择器对两者的
   结果一样, 就直接用兄弟的样式. 这是 stylo 的 sharing cache; 判断条件多, 容易错, 所以排最后, 而且要有「开和关结果一样」的测试.

### 现在做到的 (2026-11-19, 阶段 4)

- **层叠结果缓存** (第 1 层的简化版, `Engine::compute` 里): 只在一次重算 (整页或增量的遍历) 之内有效, 开始和结束时清空, 不跨重算保留.
  键 = (父的计算值 `Arc` 的地址, 根的计算值 `Arc` 的地址, 命中的规则列表 (每项: 规则编号、是不是 `!important`、`@scope` 的远近), 哪个伪元素,
  父的 `display`, 是不是根, 是不是 HTML 的 `<table>`). 缓存项拿着父和根的 `Arc`, 地址在这次重算里不会被别的样式占用. 不进缓存的: 有内联样式或
  呈现提示的元素、要追踪来源的 (`value_source`)、层叠时读过元素自己的 (`attr()`、`sibling-index()` / `sibling-count()`: 给层叠的两个回调读的时候记一笔).
  项数上限 `CASCADE_CACHE` (4096), 满了整个清空. 没有 `MatchId` (命中列表去重存表), 键里放的是列表本身.
- **命中列表共用** (2026-11-20, `Stylist::collect`, 一次重算之内): 层叠结果缓存只省层叠, 不省匹配; 这一层让「长得一样」的元素直接拿另一个元素的命中列表, 不走匹配.
  按父的计算值的地址分组 (每组最多 `SHARING_PER_PARENT` (8) 个, 共 `SHARING_CACHE` (4096) 个, 满了清空), 能共用的条件: 标签、命名空间、class 列表、属性名列表、状态位
  都一样 (这些决定候选规则是哪些), 两个元素的祖先一层层比到共同的祖先为止也都这样一样 (只看祖先的规则对两边结果一样; 不同父的「表兄弟」也能共用),
  而且「要重新验」的规则在这个元素上的结果和那个元素记下的一样. 要重新验的是结果不只取决于上面那些的: 选择器里 (含参数、嵌套的父选择器) 有兄弟组合符、
  `:has()`、看位置的 (`:first-child`、`:nth-*`、`*-of-type`、`:empty`)、属性选择器 (属性值不在比较里)、`:lang()`、`:heading()` (看祖先的 `headingoffset` 值), 还有 `@scope` 里的规则. 重新验就是对这个元素真的匹配那几条,
  所以 `:has()` 的锚、父上的结构标记照常记下. 这些东西只出现在祖先那几段 (最右一段之外) 的规则, 只在两个元素父不同时重新验: 同一个父的兄弟祖先就是同一批元素, 结果一定一样.
  有 id 的元素不共用 (id 在页面里基本唯一, 比了也白比); 一组 (父的计算值, 元素特征) 第二次出现才把命中列表存起来, 只出现一次的不付存的代价.
  文档元素、伪元素不共用; 关掉捷径 (`set_shortcuts(false)`) 时不共用. 层叠和动画照常按元素做.
  stylo 的做法 (style sharing cache) 是共用整个计算值; 这里只共用命中列表, 层叠那步交给层叠结果缓存, 所以 `attr()`、`sibling-index()`、内联样式这些按元素的输入不用另外判断.
  命中率 (整页重算, 共用的 / 进入共用判断的, 有 id 的不算): 合成页 99.5%, Tailwind 63%, MDN 47%, Wikipedia 39%, Stripe 29%.
- **祖先过滤** (stylo 的 bloom filter 那样): 建规则索引时, 每条规则记下最多 4 个「祖先上必须有」的 class / id (只算最右一段往左、中间都是后代或子组合符的那几段).
  收集规则时, 第一次碰到有这种要求的候选规则, 把元素所有祖先的 class 和 id 放进一个 1024 位的过滤器 (每个两位); 要求的有一个肯定不在就跳过这条, 不走匹配.
  祖先超过 `ANCESTOR_FILTER_DEPTH` (4096) 层不用过滤. 一次重算之内按元素记住 (元素的过滤器 = 父的过滤器加父自己的 class 和 id, 不再每次沿父链走),
  记住的个数上限 `ANCESTOR_FILTER_MEMO` (65,536), 满了清空; 重算结束丢掉. 规则的祖先要求连同编号一起存在桶里 (2026-11-20 夜, `Slot`), 收集时先拿桶里的
  这份比过滤器, 不中的不去读条目 (条目一百多字节, 散在一个大数组里, 每读一条多半是一次缓存缺失; stylo 也是把祖先哈希和规则放在一起).
- **伪元素的规则也按键分桶** (和元素的一样: id、class、属性名、标签、没键的); 以前每种伪元素的规则是一个列表, 每个元素的每种伪元素都要把它们全试一遍.
- **`::before` / `::after` 先看有没有 `content`** (2026-11-20 晚): 预先算的这两种只有命中的规则里声明了 `content` 才生成 (见下「伪元素」). 规则索引给它们另建一份
  只含声明了 `content` 的规则的桶, 先在这份里匹配, 一条都不中就不生成, 不再收集全部规则; 中了再照常收集. 匹配时留给失效的标记照记 (以后哪条 `content` 规则变得能中,
  走的是它自己的依赖). Tailwind 的 `*, ::before, ::after { … }` 让每个元素都有这两种伪元素的候选规则, 以前每个元素为它们多收集两遍. 关掉捷径时不走.
- **候选规则不拷贝、不排序** (2026-11-20): 以前给一个元素找候选是把没键的那桶整个拷一份, 接上 id、各 class、各属性名、标签的桶, 再排序去重 (同一条规则可能
  在两个桶里: 大小写不同的两个键). Wikipedia 上这一步 (含排序) 占整页重算的约 19%. 现在直接按桶的顺序走, 用一张按条目编号的戳表去重 (每次收集换一个戳, 表的长度跟着条目数,
  戳回绕时整表清零), 只给命中的那几条按 (规则编号, 是不是 important) 排序, 命中列表和以前的顺序一样. 匹配的先后变了只影响步数预算用完时哪些规则当不匹配.
  `.243` 整页重算 (改前 = 加了 `var()` 替换缓存的那版): MDN 1.77 → 1.61 ms、Wikipedia 23.6 → 21.1、Tailwind 17.9 → 17.0、Stripe 25.9 → 24.5.
- **`var()` 替换和替换后解析的缓存跨重算留着** (2026-11-23): 以前每次重算开头、结尾都清空, 每次整页重算都把每条带 `var()` 的声明重新替换、重新分词解析一遍.
  替换缓存的键是声明值 (`Unparsed`) 的指针, 条目自己持有这个值, 指针不会被别的值复用; 结果只取决于记下的那些自定义属性的值 (查得到时逐个比)、注册表和设备,
  所以只在设备变了 (重算开头比) 或注册表换了 (用缓存时比指针, 不为此提前建索引) 时清空; 大小照旧有上限.
  缓存持有它对应的那个注册表 (`Arc`), 用 `Arc::ptr_eq` 比: 起初只记地址, 旧注册表释放后新的可能分到同一地址, 缓存就不清, 拿旧注册表下的结果 (2026-11-23 改). 层叠结果缓存 (键里有父样式的指针) 仍每次清空.
  Mac 整页重算: MDN 0.55 → 0.49 ms、Tailwind 7.98 → 7.22、Stripe 10.55 → 9.56.
- **自定义属性的值预先切好** (2026-11-23): 带引用的自定义属性值 (`CustomValue`) 建的时候顺便按替换时的走法切成一串片段 (`Plan`):
  连着的普通记号合成一段已经写好的文字 (段内要插的 `/**/` 也插好, 记下第一个和最后一个记号的种类, 和前面接时照旧判断要不要插 `/**/`), `var(--名字)` 和
  `var(--名字, 后备)` 成一个引用 (名字已经解出、后备已经写好、`needs` 要报的位置也记下). 替换时只拼片段、查引用, 不再分词. 只有这两种形状进计划:
  名字不是一个不带转义的标识符 (前后只许空白)、后备里还有替换函数、里面有 `attr()` / `env()` / `inherit()` / `ident()` / `if()` 这些, 整个值就不建计划,
  照旧走分词. 计划和分词的结果要一字不差: 测试 `plans_substitute_exactly_like_the_walk` (手写的边界) 和忽略的 `plans_agree_on_a_corpus`
  (`ACSS_PLAN_CORPUS` 给的文件里所有带 `var(` 的值, 每个再做十几种变形: 大小写、去括号、截断、转义、`/**/`; 2026-11-23 跑五个页面加 WPT
  `css-variables` / `css-properties-values-api` / `css-mixins` / `css-values` 共 1122 个文件, 145938 段里 114700 段建了计划) 比两条路的返回值、`needs`、环、
  剩余预算、污染的范围、无效标记和记下的查找, 每段在三种就绪状态、三种预算下都比. 计划里的文字都取自原文 (片段和后备各一份), 另加每个接缝 `/**/` 四个字节、每个没闭合的括号补一个字节, 所以不到原文的两倍多一点, 和原文一样随 `SHEET_BYTES` 有上限.
  Mac (负载约 8, 两版交替 5 遍取最小) 整页重算: Stripe 9.76 → 8.92 ms、MDN 0.477 → 0.451、Tailwind 7.51 → 7.25、合成页 0.961 → 0.943、Wikipedia 8.76 → 8.82 (噪声内);
  过渡在 ±5% 的噪声里 (Stripe 每帧两次都慢 3–4%, 计划不在每帧的路上, 待 `.243` 钉核复测).
- **更多的桶键** (2026-11-20): 数过 Wikipedia 整页重算里试过又不中的候选, 大头在没键的那桶: 每个元素都要试 `:root` 的规则 (MDN 上几十条主题变量)、只有状态的
  (`:focus`、`:popover-open`)、`svg|*`、`:is(.a, .b)` 这类多个分支的. 现在最右一段的键按这个次序挑: id; class / 属性名 / 标签里桶最短的; `:is()` / `:where()` 的每个分支
  (不是相对选择器) 都挑得出键时, 规则放进每个分支的桶 (同一条规则在几个桶里, 收集时按戳去重); `:root` 进根桶, 只有文档元素查; 带命名空间网址的 `ns|*` 进命名空间桶,
  按元素的命名空间查; 只剩状态伪类的, 按那个状态位进状态桶, 元素有这一位才查. 都是必要条件: 不满足的元素一定不匹配, 所以只影响挑候选.
  祖先过滤也收标签: 一段是祖先时, 里面的类型选择器 (名字没有大写字母时, 这样 HTML 和别的命名空间的元素比的是同一个原子) 也是祖先要求, 排在 id 和 class 之后 (每条规则最多 4 个);
  过滤器里加每个祖先的本地名. `details:not([open]) > :not(summary:first-of-type)` 这类最右一段没键的规则, 不在 `details` 里的元素就不试了.
  这一步单独让合成页慢了 13%: 合成页的元素几乎都共用命中列表, 不建祖先过滤器, 但每个 `li` 的 `::marker` 收集时碰到 UA 表里带标签祖先的规则, 要现建过滤器
  (记住表里查不到自己, 再沿父链走、分配一个 `Vec`). 现在父的过滤器记着时直接由父的算出来 (一次查表、一次插入, 不分配); 收集候选时按桶回调, 不再为桶的列表分配 `Vec`.
  `.243` (单线程钉核, 3 遍交替, 改前 = 这两步之前的 `929e733`, 同内容): 整页重算 MDN 1.62 → 1.21 ms、Wikipedia 20.9 → 18.0、Stripe 23.4 → 21.9、Tailwind 16.9 → 16.2、合成页 2.27 → 2.19;
  过渡开始那一帧 Wikipedia 61.6 → 57.9、MDN 3.41 → 2.95、Stripe 43.4 → 41.4.
- **`:is()` / `:where()` 里的键也用上** (Tailwind v4 的 `:where(.space-y-2 > :not(:last-child))`、`:is(:is(.\*\:\*\:first\:pt-0 > *) > *):first-child`):
  复合选择器自己没有键 (id、class、属性名、标签) 时, 看它里面只有一条选择器的 `:is()` / `:where()`, 用那条选择器最右一段的键分桶 (一层层往里找, 最多
  `SELECTOR_NESTING` 层); 祖先要求也往里收: 一段如果是祖先, 它里面那条选择器最右一段的 class / id 也是祖先要求, 里面那条选择器往左的后代 / 子组合符链上的
  也是. 元素要匹配外面就必须匹配里面那条, 所以这些键都是必要条件; 只用来挑候选, 匹配和特异性照旧. 之前这类规则最右一段没有键, 每个元素都要试.
- **重建规则索引更快** (2026-11-20 晚): 依赖表 (`src/selectors/deps.rs`) 和新规则确认用的键集合换成快的哈希 (以前是标准库的 SipHash, Tailwind 上重建时约 15%
  花在哈希上); `@media` / `@supports` 的条件在重建时只存共享的引用, 到 `value_source` 要的时候才写成文字 (以前每次重建把每个 `@media` 序列化一遍).
- **追加的规则不重建索引** (2026-11-20 晚): 加一张表 (`add_sheet`, 插在最后) 或给表换上只在末尾多了规则的文字 (`set_sheet_text` 的差量里没有删掉的, 插进来的在最后),
  而这张表是作者来源里的最后一张时, 只记下 (表, 从第几条规则起); 下一次要用索引时 (不是加的时候, 所以插一条什么都不命中的规则还是不碰索引) 把这些规则接在索引后面:
  条目编号和出现顺序从现在的往后接, 元素和伪元素的桶、依赖表照样加. 整个重建时作者来源排在最后、按表的顺序加, 追加的规则本来就在最后, 加的顺序一样, 所以结果和整个重建
  一样 (桶按当时的长短挑, 加的顺序一样挑出来也一样). 条件: 新规则 (含嵌套和条件块里的) 没有 `@layer`、`@property`、`@keyframes`、`@import` (它们改 layer 的名次、
  注册表、关键帧表); 关掉捷径时不走 (模糊测试的参照整个重建). 别的改动 (删表、插在中间、换 media、禁用、改基础网址或所属元素、注册属性、设备变了) 照旧整个重建.
  删表也整个重建: 依赖表只会加, 删规则时没法准确去掉它那份 (同一个键可能还有别的规则要), `:has()` 的依赖按参数列表的地址记, 规则删了地址会被新规则复用.
  所以「条目能删」(上面) 还没做; 插在中间的表和规则也还是整个重建. 拿故意改坏的版本试过裁判 (模糊测试 `incremental`): 追加的规则出现顺序从 0 起, 种子 1–6 里 4 个报错;
  追加的规则不进依赖表, 种子 1–5 里 4 个报错.
- **规则索引放在堆上** (2026-11-20 晚): `Stylist` 里的索引是 `Option<Box<Index>>`, 引擎本身从约 6 KB 降到 1 KB. 索引里每种伪元素两套桶,
  放在引擎里的话宿主或基准每挪一次引擎就要拷几 KB (基准每次采样把引擎移出再移回, 这占了 MDN 上不做事的改动的一半时间).
- **`var()` 替换后的解析结果** 也在一次重算之内记住: 键 = (属性、解析模式、替换后的文字), 值 = 解析出的声明. 解析只看这三样 (网址到计算时才按基础网址解析),
  所以同样的文字在别的元素上结果一样. 文字超过 `PARSE_CACHE_TEXT` (4096 字节) 不记, 项数上限 `PARSE_CACHE` (4096), 满了清空.
  `.110` 上 (x86, release, 和改前交替跑三轮): Tailwind 约 19.4 → 17.9 ms, Stripe 约 22.4 → 21.2 ms, Wikipedia 不变.
- **`var()` 替换的结果** (2026-11-20) 也在一次重算之内记住, 连替换带解析都省: 同一条带 `var()` 的声明 (同一个 `Arc<Unparsed>`) 在很多元素上替换出一样的文字, 上面那层只省了解析,
  替换 (分词、查自定义属性、拼文字) 和给文字算哈希还是每个元素一遍. 键 = (这条声明的 `Arc` 的地址, 长写声明的话加上是哪个长写); 缓存项拿着这个 `Arc`, 所以项在的时候地址不会被别的声明占用,
  `Unparsed` 共享之后不再改 (改就新建). 每个键最多 `SUBSTITUTION_VARIANTS` (8) 个变体, 每个变体记: 替换时查过的每个自定义属性 (名字、查到的值、这个值是不是来自 `attr()`
  (taint)), 同名的只记第一次 (一次替换里表不变, 查同一个名字结果一样), 替换花掉的 `var()` 预算, 解析出的声明 (`Arc<[Declaration]>`, 命中时不深拷贝).
  命中的条件: 剩下的预算不少于记下的花费, 而且每个记下的名字在这个元素上重新查 (同一个查法: 注册成不继承的查自己的表, 都没有用注册的初始值; 再看 taint) 得到一样的值和
  一样的 taint. 替换是确定的: 文字固定, 外部输入只有这些查找, 查找结果一样, 走的路 (包括退路值走不走、哪些段落带污染、带污染的段落落没落在地址里) 就一样;
  预算的检查都是「够不够这一笔, 够就扣掉」, 所以剩下的预算不少于整次的花费时每一步都够. 注册属性按类型算出的值 (比如 `2em` 算成 `20px`) 在替换前已经写进表里,
  所以字号不同的元素查到的值不同, 不会错命中.
  不进缓存的: 读了元素自己或父的东西的替换 (`attr()`、`inherit()`、`ident()` (它里面的 `calc()` 可能用 `em`、`sibling-index()`), 替换时记一笔); 查的不同名字超过
  `SUBSTITUTION_LOOKUPS` (32) 个的 (验一次的开销接近重新替换); 替换后的文字超过 `PARSE_CACHE_TEXT` (4096 字节) 的 (项的大小有界); 失败的替换 (照常重算);
  内联样式里的声明每个元素一份 `Arc`, 键改用同样文字 (连同简写、解析模式、命名空间表) 的第一份 `Arc`: 一次重算之内按这几样的哈希记下第一份, 最多 `PARSE_CACHE` 份, 满了清空, 哈希撞了但内容不同的不共用 (2026-11-20 晚; 以前内联样式不进缓存, Tailwind 页上 537 个带 `var()` 的内联样式, 插一条命中多的规则时每重算一个这样的元素就重新替换一遍). `@namespace` 只影响 `attr()` 的前缀, 而且是 `Unparsed` 的一部分.
  项数上限 `SUBSTITUTION_CACHE` (4096), 满了整个清空. 命中时照扣记下的预算; 读元素的那几样 (`attr()`、兄弟下标) 给层叠结果缓存记的「读过元素自己的」只会出现在不进缓存的替换里,
  所以命中不会漏记. 关掉捷径 (`set_shortcuts(false)`) 时没有这个缓存. 命中率 (整页重算一次, 命中 / 全部替换): Tailwind 1811 / 2739 (存了 578 项; 不进缓存的 350 次多是页面上 537 个带 `var()` 的内联样式),
  Stripe 1675 / 2403, Wikipedia 318 / 414, MDN 31 / 95.
  `.243` (单线程钉核, 负载 ≤ 3, 改前和改后交替 5 遍, 每遍 51 次的中位数, 再取中位数; 改前 = `2ab1e80`): 整页重算 Tailwind 20.20 → 18.02 ms、Stripe 27.57 → 25.84、
  MDN 1.82 → 1.77、Wikipedia 23.97 → 23.66、合成页 2.33 → 2.23; 过渡开始那一帧 Tailwind 40.09 → 37.63、Stripe 47.48 → 45.47、Wikipedia 65.87 → 64.50.
  别的操作 (改 class、`:hover`、插规则、插删子树、动画每帧) 在 ±2% 里, 只有合成页改 class 21.0 → 26.5 µs: 这条路上不走替换, 去掉两处跑不到的代码中的任意一处就回到 21 µs,
  两边都加 `-C llvm-args=-align-all-functions=6 -C llvm-args=-align-all-nofallthru-blocks=6` 编译后是 21.1 对 21.6 µs, 是代码摆放的差别, 不是多做了事.
- **层叠只看有声明的长写**: 以前每个元素把约 500 个长写挨个过一遍, 现在先记下有声明的, 按原来的顺序只算它们; 结果不变.
- **先算的那批长写也只看有声明的** (2026-11-20 晚): 书写方向、字号、行高这 13 个以前每个都建一次字体量度和计算上下文 (要拷字体族名单), 没有声明的也建;
  现在没有声明 (也没有动画值) 的直接跳过, 结果不变 (没有声明时本来就什么都不做). 字号除外: 没有声明时还要按等宽字体换算继承来的字号.
- 数字 (Mac, release, 整页重算 15 次取中位数; 页面集 B 冻结的页, 用测试里的 HTML 加载器): Wikipedia 6503 个元素 74 → 22 ms, Stripe 3025 个 41 → 23 ms,
  Tailwind 2202 个 53 → 27 ms; 合成页 (3605 个, 600 个一样的 `<li>`) 23 → 1.9 ms. 伪元素分桶和过滤器记住之后: Wikipedia 14.8 ms、Stripe 21.2 ms、Tailwind 24.5 ms;
  `:is()` 里的键也用上之后: Wikipedia 14.5 ms、Stripe 18.6 ms、Tailwind 16.7 ms、MDN 1.2 ms.
  对照 stylo (同样的文件, blitz 的 html5ever 加载, 元素个数一样; 单线程, 只计样式那一步, 根元素标子树重算, 它的共享缓存照用): Wikipedia 11.9 ms、Stripe 28.1 ms、
  Tailwind 10.1 ms、MDN 0.63 ms (acss 1.9 ms); 合成页 2 到 5 ms.
  还没做: 第 2、3 层缓存、跨重算保留、遍历里维护祖先过滤、真实页面上和 stylo 的对照.

## 现在的实现 (阶段 3 第一批, 2026-11-18)

整页重算: 任何改动 (元素表、样式表、内联样式、设备) 之后的下一次 `restyle` 把文档里的元素按先序全算一遍; 阶段 4 只换掉这个遍历, 单个元素的
`compute` (收集 → 层叠) 不变. `display: none` 的元素自己有样式, 它的后代不算不存; `computed_value` / `style_of_undisplayed` 从最近的有样式的祖先往下现算,
不存 (有测试保证和正常遍历算出的一样).

- **样式表** (`src/stylesheets/`): 样式规则、`@media`、`@supports` (解析时求值, 含 `selector()` 和 `at-rule()`: `at-rule()` 只对 acss 当规则解析的
  `@media` / `@supports` / `@layer` / `@namespace` / `@import` / `@scope` / `@property` / `@keyframes` (含 `@-webkit-keyframes`) 给真 (`supports::SUPPORTED_AT_RULES`), 解析后忽略的那些做了再加. `selector()` 比样式规则里的选择器严:
  只能是一个复合选择器, 用样式表的 `@namespace` 前缀, `:is()` 这类宽容列表里有一项不认得就是假, 不认得的 `::-webkit-*` 伪元素是假 (样式规则里照兼容规则收下它, 只是从不匹配);
  WPT `css-conditional/at-supports-*`; 括号里的条件后面还跟着别的记号 (`((color: green) bad)`) 照 Conditional 3 当 general-enclosed, 是假, 不让整条 `@supports` 作废, WPT `css-supports-042.xht`)、`@layer` (块和语句, 匿名的)、`@import` (2026-11-22 起宿主给文字后照它的位置、媒体、`supports()`、`layer` 层叠,
  见 [host-interface.md](host-interface.md)「`@import`」; 没加载的计数在 `Stylist::skipped_imports`). `@property` 解析成注册 (描述符不全、语法或初始值不合法的整条丢掉),
  `@keyframes` 见下「`@keyframes`」; `@font-face` 这些不进层叠, 计数 (`SheetStats::ignored_at_rules`, 不含 `@keyframes`), 2026-11-22 起留在规则树里给 CSSOM 和 `font_faces`. 样式规则里嵌套的规则 (CSS Nesting) 见下「嵌套规则」 (`SheetStats::nested_style_rules` 留着, 现在总是 0). 伪元素里 `::before` / `::after` 的规则进索引 (各一个桶, 见下「伪元素」); 别的伪元素 (`::marker`、`::placeholder` …) 的规则还不进, 选择器个数
  计在 `SheetStats::pseudo_element_selectors`; 影子模式的总数行把这两个数加起来报, 让「没比到的」看得见.
- **媒体查询** (`media.rs`): Media Queries 4 的语法 (含范围写法、`not` / `only`、`and` / `or`), 三值逻辑 (认不得的特征是「不知道」, 整条不命中).
  `@media` 后面什么都不写是空列表, 和 `all` 一样命中 (WPT `mq-invalid-media-type-006.html`); 逗号之间空着的那一项才是 `not all`.
  特征见代码里的 `FEATURES`; 长度里的 `em` 按初始字号 16px 算. 数、比和分辨率也收数学函数 (`(resolution >= calc(2x - 96dpi))`、
  `(aspect-ratio > calc(sign(17px - 1rem) * 59) / 79)`): 解析时只查类型, 匹配时和长度一样按初始字号求值, 负数夹到 0 (2026-11-20, WPT `mq-calc-resolution.html`、`mq-calc-sign-function-003/004.html`).
- **规则索引** (`src/stylist.rs`): 现在是每次样式表或设备变了就整个重建 (单条插删在阶段 4). 分桶: 最右一段有 id 的进 id 桶; 否则在它的 class / 属性名 / 标签里挑加入时最短的那个桶 (一样长时 class > 属性名 > 标签), 都没有的进通用桶. 挑最短的是为了不让一个常见的 class (`.x.c1` … `.x.c5000`) 把几千条规则堆进一个桶, 每个 `.x` 元素都要全试一遍;
  类型和属性选择器按小写和原样两个原子各放一份 (元素存的是宿主给的原样, HTML 文档里的 HTML 元素本来就是小写). 没有 bloom filter. 带 `::before` / `::after` 的选择器各进自己的一个桶, 不进元素的桶, 所以元素的匹配不受影响; 上面「伪元素」列的那 9 个之外的伪元素的选择器不进索引.

**`@keyframes`** (2026-11-19, `src/stylesheets/keyframes.rs`). 照 css-animations-1 解析成规则 `Rule::Keyframes(Arc<KeyframesRule>)`, `@-webkit-keyframes` 一样.
名字是 `<custom-ident>` (不能是 `none`、`default` 和 CSS 全局关键字, 不分大小写地比) 或非空的 `<string>`, 名字本身区分大小写; 不合法的整条规则丢掉, 计入 `invalid_rules`.
可以在 `@media`、`@supports`、`@layer` 里, 不能在样式规则里 (CSS Nesting 只收条件规则), 写在样式规则里的当无效. 关键帧块的选择器是 `from`、`to`、
0% 到 100% 的百分比 (`calc()` 在解析时能算成一个百分比的也收) 的逗号列表; 有一项不合法 (超出范围、`entry 10%` 这种时间线范围名、要元素才算得出的 `calc()`)
整个关键帧块丢掉, 计入 `invalid_rules`. 块里的声明照样式规则的解析, 但 `!important` 的整条忽略, 属性表里不能动画的 (`animation = "none"`) 丢掉,
例外是 `animation-timing-function` 和 `animation-composition`: 只认它们自己的长写 (`animation` 简写整个丢), 不进声明块, 存成这一块的
`timing` (列表的第一项) 和 `composition` (`initial` / `unset` 存成初始值, 别的全局关键字和带 `var()` 的当没写). 自定义属性留着.
`KeyframesRule` 留源码顺序的块 (`blocks`: 偏移列表、声明块、`timing`、`composition`), 另外建好按偏移排的 `frames()`: 每个偏移一项,
偏移、`timing`、`composition` 都一样的块合成一项 (后面的声明盖前面的), `timing` 或 `composition` 不同的同偏移块各留一项 (css-animations-2, 和 Web Animations 的
`getKeyframes()` 一样), 排序稳定. 上限: 一个关键帧块的选择器数 (`KEYFRAME_SELECTORS`), 一条规则的关键帧数 (`KEYFRAMES`, 每个偏移算一个),
见 [stability.md](stability.md)「上限」.

**名字表.** `Stylist::keyframes(device, name)` / `Engine::keyframes(name)` 给这个名字赢的那条. 和 `@property` 的注册一起在建索引的第一遍收: 只看启用的、
媒体匹配的表, 里面不匹配的 `@media` 和假的 `@supports` 里的不算. 同一来源里按 layer 的顺序排 (稳定排序, 同一层里后写的赢), 不在 layer 里的排最后,
所以赢过所有 layer 里的 (css-cascade-5「Layering name-defining at-rules」); 来源之间作者的盖用户的盖 UA 的. 名字精确比较.
加、删、改、换媒体、启停一张含 `@keyframes` 的表 (在条件块里也算) 和 `@property` 一样走整页重算 (`Targets::add_rules` 遇到它返回假).

**`@font-face`** (2026-11-22, `src/stylesheets/font_face.rs`). 描述符照 css-fonts-4/5 查值并规范化, 不合法的那一条丢掉 (WPT `css-fonts/parsing/font-face-*.html`):
`font-family` (字符串或标识符序列, 单个 CSS 全局关键字和 `default` 不行)、`src` (逗号分开的若干项, 每项是 `url()` 后面可选 `format()` (一个字符串或
`collection` / `embedded-opentype` / `opentype` / `svg` / `truetype` / `woff` / `woff2`) 和 `tech()` (逗号列表), 或 `local(字体名)`; 坏的项丢掉,
一项都不剩才整条无效; `url()` 写成带引号的)、`font-weight` (`auto` 或一到两个 `normal` / `bold` / 1 到 1000 的数)、`font-style` (`auto` / `normal` / `italic` /
`oblique` 加零到两个 -90deg 到 90deg 的角度)、`font-stretch` (`font-width` 是同一个描述符; `auto` 或一到两个关键字 / 非负百分比)、`unicode-range`、
`font-display`、`ascent-override` / `descent-override` / `line-gap-override` (`normal` 或非负百分比, 百分比照写的数字写回, `100000000000%` 不变)、`size-adjust`、
`font-feature-settings` / `font-variation-settings` (借属性的解析和序列化). 别的名字 (`font-variant` 这些) 丢掉. 描述符不收 `!important`.

**`@counter-style`** (2026-11-23, `src/stylesheets/counter_style.rs`). 名字是 `<counter-style-name>` (自定义标识符, 不能是 CSS 全局关键字、`default`、`none`),
另外 `decimal`、`disc`、`square`、`circle`、`disclosure-open`、`disclosure-closed` 不能重定义 (不分大小写), 名字不合法整条规则丢掉. 描述符照 css-counter-styles-3 查值并规范化,
不合法的那一条丢掉 (WPT `css-counter-styles/counter-style-at-rule/*-syntax.html`): `system` (`cyclic` / `numeric` / `alphabetic` / `symbolic` / `additive`、`fixed` 加可选整数、
`extends 名字`)、`symbols` (一个以上的符号)、`negative` (一到两个符号)、`prefix` / `suffix` (一个符号)、`range` (`auto` 或逗号分开的若干对 `整数 | infinite`, 下界大于上界整条无效)、
`pad` (非负整数和符号, 先后随意, 写回成「整数 符号」)、`additive-symbols` (逗号分开的「非负整数 符号」, 先后随意, 权重必须严格递减)、`fallback` (名字)、
`speak-as` (`auto` / `bullets` / `numbers` / `words` / `spell-out` 或名字). 符号是字符串 (写回成双引号)、自定义标识符或图像 (借 `list-style-image` 的解析和序列化,
`url()` 写成带引号的). 整数可以是 `calc()`, 这时不查范围和先后. 描述符不收 `!important`. 有没有必需的描述符 (`symbols` 个数这些) 不影响规则留在 CSSOM 里.

**嵌套规则** (2026-11-18). 样式规则的规则体里可以再写样式规则和 `@media` / `@supports` / `@layer` 这类条件块. 做法:

- 每条嵌套规则带一个指向父规则的引用 (`Nest`: 父规则的选择器列表, 加父规则自己的引用, 一条链). `&` 不展开成父选择器的拷贝: 匹配到 `&` 时拿链上的父列表对同一个元素匹配
  (等同 `:is(父列表)`), 父列表里的 `&` 再往上一环. 嵌套 n 层、每层写两个 `&` 时内存是线性的; 匹配会成倍展开, 所以每算一次 `&` 记一步, 由匹配的步数预算截住 (有单元测试: 28 层、每层 4 路).
- `&` 的特异性是父列表里最大的那个 (和 `:is()` 一样), 解析嵌套规则的选择器时算好. 父列表里带伪元素的那几条不算 (它们经 `&` 也匹配不到元素); 顶层的 `&` (没有父规则) 特异性是 0.
- 嵌套规则的选择器是相对选择器: 以组合符开头 (`> .b`、`+ .c`) 的, 和整条里 (含 `:is()` 这类的参数里) 没有 `&` 的, 在最左边补一个 `&` (没写组合符就是后代).
  嵌套规则的选择器列表不宽容: 有一条不合法整条规则丢掉. 「有没有 `&`」连 `:is()` / `:where()` 里因为不合法被丢掉的那几项也算 (`:is(.b, !&)` 不补 `&`): 丢掉的那段文字里任何深度有 `&` 记号就算有.
- `:has()` 不能套 `:has()`: `:has()` 的参数里的 `&`, 父规则链上哪一环的选择器里有 `:has()`, 就不匹配 (`Nest::has` 在建链时算好).
- 声明的先后照源码: 规则体开头的声明是这条规则自己的声明块; 出现过嵌套规则之后再写的声明, 包成一条选择器是 `&` 的规则放在那个位置 (CSSNestedDeclarations), 所以它和前面嵌套规则的先后是对的.
  直接写在样式规则里的条件块 (`.a { @media … { color: red } }`), 它里面的声明同样包成 `&` 规则.
- 嵌套的深度由解析的嵌套上限管 (超了的那一块当解析失败).

嵌套规则的 CSSOM (`cssRules`、`insertRule` 进嵌套规则、改父规则的选择器) 2026-11-22 做了, 见上「样式表」. 还没有: 只有 `&` 的规则 (上面包出来的那种) 现在进「通配」那个桶, 每个元素都要试一次, 阶段 4 做索引时改成按父列表分桶.

**线宽和线型** (2026-11-19). `border-*-style` 是 `none` / `hidden`、`outline-style` 是 `none` 时, 对应的宽度读出来是 `0px` (解析值), 但计算值里留着原来的宽度: 子元素写 `border-top-width: inherit`
拿到的是父元素声明的宽度 (WPT `css-backgrounds/border-width-computed.html`; 以前在层叠的修正里直接清零, 整轮 `css/` 对照里和 stylo 差在这). 用值的地方 (以后的排版) 要自己看线型.

**`@scope`** (2026-11-19). `@scope (起点)? to (界限)? { … }`, 规则体里是样式规则、条件块和直接写的声明 (包成 `:where(:scope)` 的规则).

- 解析: 起点是选择器列表 (不宽容, 不能有伪元素). 顶层的 `@scope` 起点是普通选择器; 写在样式规则里或另一个 `@scope` 里时它和嵌套规则的选择器一样是相对的 (可以用组合符开头, 没写 `&` / `:scope` 的补一个指向外层的后代关系,
  `&` 是外层规则或外层作用域的根; WPT `scope-nesting.html` 的 `@scope (> #child)`), 写在样式规则里又没有起点的, 根就是外层规则匹配的元素. 界限和规则体里的选择器是相对作用域根的: 没写 `:scope` 也没写 `&` 的在最左边补一个指向根的后代关系,
  可以用组合符开头 (`> .b`); `&` 等同 `:where(:scope)`, 补上的那一段不加特异性, 显式写的 `:scope` 加. 做法上复用嵌套规则的 `Nest`: 每个 `@scope` 带一个只含 `:where(:scope)` 的 `Nest` 给规则体和界限用.
- 每条样式规则带着它外面的作用域链 (`Scope`: 起点、界限、外层作用域), 和 `Nest` 一样是引用, 不展开.
- 匹配: 从元素往上逐个祖先 (含自己) 试作根: 祖先要匹配起点 (有外层作用域时, 它自己得在外层某个根的作用域里, 起点里的 `:scope` 是那个外层根; 没有起点时根是宿主给这张表定的元素
  (`Engine::set_sheet_scope_root`, blitz 给 `<style>` 的父元素), 没定就是文档根), 而且从元素到这个根的路上 (含两头) 没有元素匹配界限 (界限里的 `:scope` 是这个根). 根成立就拿它当 `:scope` 匹配规则的选择器,
  最近的那个成立的根算数. 每试一个祖先、每查一次界限记一步, 由每元素的匹配步数预算截住 (单元测试: 401 层深的树、12 层嵌套的作用域, release 0.02 秒).
  找根这一段从一份新的单次匹配预算开始 (2026-11-20; 以前接着用上一条规则剩下的, 上一条规则把单次预算用完了, 这条带作用域的规则也跟着当不匹配,
  单元测试 `a_scoped_rule_after_a_match_that_ran_out_still_matches`).
- 层叠: `Priority` 在特异性和出现顺序之间多了「就近度」: 有作用域的规则是 `u32::MAX - 代数` (根离得越近越大), 没有作用域的是 0, 所以同特异性时有作用域的赢没作用域的、近的赢远的,
  特异性高的仍然先赢 (WPT `scope-proximity.html`、`scope-specificity.html`).
- 没做: Shadow DOM 相关的 (`:host` 作根等, 不在功能范围)、`@scope` 里的 `@starting-style`.

**伪元素** (2026-11-18, 第一片: `::before`、`::after`, 即 blitz 从 stylo 取样式的那两个). 选择器最右边的复合选择器以这个伪元素结尾 (后面再跟伪类的, 比如 `::before:hover`, 还不支持, 当不匹配并计数)
时, 规则归这个伪元素. 元素算完自己的样式后 (`display: none` 的不算), 对索引里有规则的每个伪元素: 拿它桶里的规则对这个元素匹配 (伪元素那一段当匹配), 有命中的就以元素的样式为父做一次层叠
(没有内联样式和呈现提示), 结果存在元素上 (`Engine::pseudo_style(node, Pseudo)`, `pseudo_computed_value`); 没有规则命中就没有这个伪元素的样式. `content: normal` 在伪元素上算成 `none`.
伪元素不进元素表 (宿主建的伪元素节点不报给 acss).
第二片 (2026-11-18): `::marker`、`::placeholder`、`::selection`、`::first-line`、`::first-letter`、`::file-selector-button`、`::backdrop` 走同一条路 (索引各一个桶, 有规则命中才有样式,
以元素的样式为父). 每个元素上存伪元素样式的是一个按需分配的小数组 (`Option<Box<[_; 9]>>`), 没有伪元素样式的元素只占一个指针. `content: normal` 算成 `none` 只对 `::before` / `::after`. 反过来, 普通元素上的 `content: none` 算成 `normal` (css-content-3: 在普通元素上和 `normal` 一样; 钉住的 Chrome 157 在 `.234` 上实测 `<div style="content: none">` 读出 `normal`, stylo 也是; 2026-11-20 影子模式 `content-none-select-1.html`), 伪元素上的 `none` 不变.
`::marker` 只收适用的属性 (字体、`line-height`、`white-space` 的长写、`color`、`content`、`quotes`、`direction`、`unicode-bidi`、动画和过渡、一组文字属性和 `cursor`; 清单照 css-lists 和 WPT
`css-pseudo/parsing/marker-supported-properties.html`), 别的声明在层叠前丢掉. 还没做的: 其余伪元素的适用属性清单 (现在全收)、高亮类伪元素 (`::selection`) 从父元素的同名伪元素继承 (现在从元素继承)、
`::first-line` / `::first-letter` 的样式谁来用 (blitz 不排首行首字)、带参数的和 `::part()` / `::slotted()` 这类.
预先算并存下来的只有两种: `::before` / `::after` 在命中的声明块里有 `content` 时 (没有的话 `content` 是 `none`, 不生成盒子, 不用层叠). `::selection` 2026-11-19 起也预先算 (和 servo 模式的 stylo 一样, 为了影子模式能比), 2026-11-23 改成要的时候算 (和 Chrome、Gecko 一样; stylo 删了, blitz 不读它): 测试页都有 `::selection` 规则, 每个元素多一次层叠.
别的伪元素, 以及没声明 `content` 的 `::before` / `::after`, 要的时候算、不存: `Engine::pseudo_style_of(&host, node, 伪元素)` (`getComputedStyle(el, "::marker")`、blitz 要的 `::placeholder` 走这里);
`pseudo_style(node, 伪元素)` 只读存下来的. 原因和数字: Tailwind 的重置规则是 `*, ::after, ::before, ::backdrop, ::file-selector-button { … }`, 全都预先算的话每个元素多 4 到 5 次层叠.
5001 个元素、这条重置规则加一条 `::selection` 规则, 整页重算 (Mac, release, `cargo test --release` 里计时): 只有元素规则 24.8 ms; 七种伪元素全预先算 81.2 ms (存 25005 份伪元素样式);
当时 30.3 ms (存 5001 份, 都是 `::selection`); `::selection` 改成按需算之后这一份也不存了.
- **层叠** (`src/cascade.rs`): 层叠的级别从低到高: UA 普通、用户普通、呈现提示、作者普通、内联普通、作者 important、内联 important、用户 important、
  UA important. 同级内比 layer (important 时 layer 反过来)、特异性、出现顺序. layer 的先后按第一次出现建树, 后序编号: 子 layer 在父 layer 自己的规则之前,
  不在任何 layer 里的规则最后. `revert` 退到更低的来源 (UA 里的 `revert` 等于 `unset`), `revert-layer` 退到同一来源里声明得更早的 layer (不分是不是 `!important`: 带 `!important` 的 `revert-layer` 也是回到更早的 layer 的规则里去挑, 而不是回到 `!important` 次序里排在它下面的更晚的 layer; WPT `css-cascade/revert-layer-005.html`), 再往下是更低的来源; 内联样式排在所有 layer 之上, 呈现提示在所有 layer 之下. `revert-rule` (2026-11-19) 退到层叠次序里紧挨着的下一条规则: 当这条规则不存在, 接着往下挑 (跨不跨 layer、来源都按次序来; 带 `!important` 的也是往次序更低的去, WPT `css-cascade/revert-rule-*.html`); 下面没有了就是 `unset`.
  自定义属性先层叠, 然后在一个元素里按需求值 (显式栈, 不递归): 替换到一个还没求的 `var()` 就停下, 先求它再从头替换; 要的那个正在栈上就是成环 (css-values-5 的 cyclic substitution context): 栈上从它起的全部记成「在环里」 (按条目入栈时记下的位置, 一次替换里所有成环引用取最低的位置只标一次, 引用再多也是线性的: `many_references_back_into_a_deep_cycle_stay_linear`), 这个 `var()` 当无效值 (有回退值走回退值), 替换照样往下走完剩下的函数 (值里别的引用也可能成环, 2026-11-22: `--b: var(--c, x) var(--a, y)` 先经 c 绕回 b, 还要走到 `var(--a)` 才知道 a 也在环里, WPT「Cycle with secondary cycle」); 一个值替换完, 记成在环里的就「计算值时无效」. 但嵌套的替换 (回退值) 开头要先看上下文成没成环: 正在求的这个已经在环里时不再求回退值 (结果反正无效), 回退值里的引用也就不算走到 (WPT `variable-substitution-variable-declaration.html` target6: `--varB: var(--varA) var(--varDoesNotExist, var(--varC))` 里 B 先经 A 成环, C 不在环里, 是 13px; 顶层的函数照样走, target5 的 `var(--varA) var(--varC)` 让 C 进环). 求自定义属性时, 替换中遇到无效的结果 (没有回退值的 `var()` 指向无效的名字等) 也不提前结束, 记下「已无效」、走完剩下的再作废, 为的是找全真走到的引用; `attr()` 带 `type()` 的嵌套替换各自记, 不影响它自己走回退值. 只有真走到的引用才算, 没用上的回退值里的 `var()` 不成环 (CSSWG #11500; WPT `variable-cycles.html`「Cycle in unused fallback」、`variable-substitution-variable-declaration.html`). 停下重来时已经读过的字节数从这个元素的替换预算 (`VAR_ELEMENT`) 里扣, 一个值引用很多还没求的名字也不会无限重读. 替换的长度受上限管. 注册过的名字:
  `initial` 回到注册的初始值, `unset` 按 `inherits` 当 `inherit` 或 `initial`, `inherit` 从父取 (父的不继承的值也取得到); 值不合注册的语法、
  **锚点函数** (`anchor()`、`anchor-size()`, 2026-11-24): 解析和序列化照 css-anchor-position-1 (名字和边 / 尺寸关键字顺序不限, 写回时名字在前;
  前面什么都不写时后备值前面没有逗号; 后备值是 `<length-percentage>`, 光一个 `0` 当 `0px`, `calc(0)` 这类算出纯数的不行; 边可以是算成百分比的数学函数,
  写回成 `calc(…)`), 在 `calc()` 树里是 `Node::Anchor`, 化简时和 `size` 一样当一个不能合并的长度项. blitz 没有锚点定位的排版, 所以 acss 当
  「这个元素没有可用的锚点」: 层叠时带锚点函数的值, 后备值链能走到底的就用后备值算 (计算值里没有锚点函数, 宿主不用认它), 走不到底的 (没给后备值)
  是计算值时无效, 当 `unset` (照规范「anchor-valid」那一节). 以前 stylo 版只是解析得了, `element.style` 改走 acss 后 WPT 的
  `anchor-parse-valid`、`anchor-size-parse-valid` 这些 4440 个子测试从过变成不过, 补上后又过了.
  `var()` 找不到、成环, 都是「计算值时无效」: 语法是 `*` 的变成明确无效 (读出来是空), 有类型的当 `unset` (WPT `invalid-at-computed-value-time.html`).
  经字体相对单位成的环 (css-properties-values-api「dependency cycles via relative units」, 2026-11-21): 语法不是 `*` 的注册属性, 替换后的值里有 `em` / `ex` / `cap` / `ch` / `ic`
  (在根元素上还有 `rem` / `rex` / `rcap` / `rch` / `ric`) 就依赖 `font-size`, 有 `lh` (根元素上还有 `rlh`) 就依赖 `line-height`. `font-size` / `line-height` 胜出的声明带 `var()` 时,
  把这两个属性当成图上的点, 和本元素声明的自定义属性一起找: 从它出发能走到、又能走回它的自定义属性都在环上, 全部当「计算值时无效」重新解一遍 (注册的取初始值, 没注册的明确无效,
  `var(--y, 5px)` 取后备), `font-size` / `line-height` 自己当 `unset` (`cascade::unit_cycles`). 钉住的 Chrome 157 在 `.234` 上实测: 语法是 `<number>` 的
  `calc(1 * tan(atan2(1em, 1px)))` 也算, 非根元素上的 `rem` 不算, `line-height: var(--l)` 而 `--l: 2em` 不成环 (按元素的字号算); WPT `typed_arithmetic_cycle.html`、
  `var-reference-unit-cycles.html` 三家浏览器都过. 只在 `font-size` / `line-height` 的声明引用了本元素声明的自定义属性时才建图, 别的元素不多花.
  不成环、但被 `font-*` 的声明 (直接或经别的自定义属性) 引用到的注册属性, 在算 `font-*` 之前先求, 字体相对单位按父元素的字体算 (和 `font-size` 里的一样),
  它自己的计算值和别处用到它的地方都是这个值; 没被 `font-*` 引用的照旧按本元素的字体算 (`cascade::font_referenced`). WPT `font-property-unit-cycles.tentative.html`:
  `font-weight` / `font-style` / `font-stretch` / `font-size-adjust` / `font-feature-settings` / `font-variation-settings` 这样期望, Chrome 和 Firefox 过, Safari 不过.
  不带 `var()` 的值在层叠时就查语法, 带的在解引用的那一步查, 依赖它的属性看到的是查过之后的值. 先算的属性按属性表的顺序算
  (表里的顺序就是依赖顺序: 书写模式、方向、字体族、字号、行高、颜色), 再按算出的书写模式把逻辑属性换成物理属性, 同一个物理属性先见到的赢.
  `font-*` 属性 (除 `font-size` 自己已经这样) 里的 `em` 这类字体相对单位按父元素的字号算 (WPT `using-font-relative-units-in-font-properties.html`).
  带 `var()` 的值替换后按属性的语法再解析, 不合法就当 `unset`. 最后修正: 根元素、绝对 / 固定定位、浮动、弹性和网格的子项 blockify (`-webkit-box` 的孩子不, 照 Chrome) (`inline-block` 变 `block`),
  绝对定位时 `float` 变 `none`; `overflow` 的一个轴是 `hidden` / `scroll` / `auto` 时另一个轴的 `visible` 变 `auto` (`clip` 不变, 照 WPT 现在的期望).
  `writing-mode` 的值和父盒子 (最近的不是 `display: contents` 的祖先) 不同的 `display: inline` 变 `inline-block` (css-writing-modes-4「正交流」那一节,
  2026-11-21, Chrome 158 实测: `vertical-rl` 里的 `sideways-rl` 也算不同, 父元素是 `contents` 时看再上面的盒子, 表格单元格保持 `table-cell`).
  所以引擎往下传的是「父盒子」(`ParentBox`: display 和 `writing-mode`), 不只是 display; 相似元素共用样式的缓存键里也有它.
- **UA 样式表** 由宿主给文字 (`Shared::new(&[文字…])`), 建 `Shared` 时解析一次 (原子进「进程共享」那层, [data-model.md](data-model.md)「原子」),
  再建一份**共享的规则索引** (`SharedRules`: 规则表、桶、依赖表、`@property`、`@keyframes`). 每个文档的索引分两段, 编号连着: `0..n` 是共享的那段
  (只读, 各文档同一份), 文档自己的用户、作者规则从 `n` 往后编, 层叠顺序 (`order`) 也接着共享段往下数. 收集规则时两段的桶都走一遍, 依赖表的查询
  两段取并 (`reach` 按位或、`sibling_reach` 取大、`:has()` 的表先查自己的再查共享的). 以前每个文档每次整个重建索引都要把 UA 表 (blitz 的
  `default.css` 和 libacde 的 `UA_EXTRA`, 约 26 KB) 再走一遍, 每个文档还各解析一遍: chat 页 (`tests/common/html.rs` 的 `load_wpt_page`
  连着建 2000 个文档、各重算一次, 取平均, M3 Pro, 2026-11-24) 加载 570 → 110 微秒, 第一次重算 75 → 33 微秒 (完全没有 UA 表时 30).
  - **`@media` 不在建索引时判.** 共享的那段要对任何 `Device` 都对, 所以 UA 表里每个 `@media` 块记一位 (最多 64 个), 每条规则记它外面那些块的位;
    文档建索引时按自己的 `Device` 算一次哪些位成立, 收集规则时位不全成立的规则跳过. 不成立的块的规则也进了依赖表和 `wide` / `siblings` 这些
    标记, 只会多失效、不会少 (blitz 的 `default.css` 里不成立的块只多一个 `:popover-open` 的状态依赖).
  - **共享不了就照旧.** UA 表里有 `@import`, `@media` 里有 `@layer`、`@property`、`@keyframes` (它们的生效与否会改层的顺序和注册表), 或者
    `@media` 块超过 64 个, 或者超了表数、大小的上限: `Shared` 不准备共享的东西 (记一条警告), 每个文档像以前一样自己解析、自己建索引.
    一个文档里 UA 来源的生效的表不正好是共享的那几张 (删了、停用了、换了文字、改了基地址、前面或后面又加了 UA 表) 时, 这个文档建索引时
    整个照旧走一遍 (共享的表照样读, 原子在共享层里照样认), 结果一样, 只是慢. 停用后再启用又回到共享的索引. 测试 `tests::shared_ua`
    (单元) 和 `tests/shared_ua.rs` (真页面: 共享的和不共享的引擎比每个元素的计算值、`::before` / `::after` / `::marker`、九个属性的来源,
    三种 `Device`, 中途翻 `print`, 删第一张 UA 表, 还有 12 轮增量的改动 (每轮 6 个随机元素改 class、`hidden` / `open` / `disabled` / `type` /
    `lang` / `dir` 这些 UA 规则看的属性, 或翻 hover / focus / checked 这些状态, 再重算比一遍, 查两段依赖表取并有没有漏失效);
    perf 的 10 个页面和 WPT `html/rendering`、`css/css-lists` 等 8 个目录里每三个取一个共 1997 个页面, 0 处不同. 故意弄坏来验这个测试:
    把「位不全成立的跳过」去掉, 10 个页面上报 645 处不同; 依赖表只查文档自己那段, 增量那几轮报出不同).
  解析按来源分两种模式
  (`ParseMode`): UA 来源的表多认属性表里的 UA 专用关键字 ([data-model.md](data-model.md)「属性表」), 别的来源不认. 带 `var()` 的值记着自己的模式,
  替换后照它再解析; 换掉一张表的文字 (`set_sheet_text`) 照这张表的来源. 影子模式里 acss 拿到的必须是 blitz 给
  stylo 的同一份 UA 文字, 两边才只差在引擎上.
- 还没有: 命中列表去重存表、三层缓存、bloom filter、伪元素、动画、`@container`、`@scope`、`@starting-style`.
