# 增量: 失效、遍历、动画、影响范围

东西变了之后只重算受影响的元素. 一个元素怎么算见 [cascade.md](cascade.md); 元素表和宿主的通知见 [host-interface.md](host-interface.md).

验收的说法只有一句: **增量算出来的和整页从头算的一样** ([verification.md](verification.md)). 这一篇里所有的「只重算这些」都是优化, 拿这一句当裁判.
裁判是模糊测试 `incremental` ([stability.md](stability.md)「模糊测试」): 每次重算后和一个从头算的新引擎逐元素比.

失效有两档: 能说清影响到哪些元素的, 给这些元素打标记, 重算时只走标了的路径; 说不清的 (或者确认比重算还贵的), 整页重算 (引擎的 `dirty`).
宁可多标, 不能漏标.

## 重算提示

每个元素一个 `restyle` 字节 (`src/tree.rs`), 说它下次重算要做什么:

| 位 | 意思 | 重算时 |
| --- | --- | --- |
| `RESTYLE_SUBTREE` | 重算子树 | 自己和所有后代重新收集规则、层叠 |
| `RESTYLE_SELF` | 重算自己 | 重新收集规则、层叠 |
| `RESTYLE_DECLARATIONS` | 只换了自己的声明块 (内联样式、呈现提示) | 重新层叠; 能复用时用旧的命中列表 (条件见 [cascade.md](cascade.md)「命中列表」) |
| `RESTYLE_APPENDED` | 追加的规则确认命中了它 | 重新层叠; 能复用时用旧的命中列表, 只补匹配追加的规则 (同上) |
| `RESTYLE_ANIMATIONS` | 只是时钟走了 | 动画的快路 (见「每帧的快路」) |
| `RESTYLE_DESCENDANTS` | 后代里有要重算的 | 只往下走 |

标的时候沿祖先往上设「后代里有要重算的」, 碰到已经有的就停. 下面这些不标:

- 已经要整页重算.
- 建了还没进文档的元素.
- 不显示的元素: 自己没有样式, 父也没有样式或是 `display: none`. 它在不显示的子树里, 那棵子树以后显示出来时整个重算.

元素离开文档时标记和样式一起清掉 (不然留下的「后代里有要重算的」会挡住以后往上设).

## 失效

三类事情会让样式变: 规则变了, DOM 变了, 环境变了.

### 什么变了标什么

| 变了什么 | 标记 |
| --- | --- |
| 内联样式 (`set_inline_style`、`set_inline_property`、`remove_inline_property`)、呈现提示 (`set_hints`) | 这个元素 `RESTYLE_DECLARATIONS` |
| class、id、属性、状态 | 查依赖表 (见「依赖表」): 变了的键在规则里当最右一段用 → 这个元素「重算自己」; 当祖先用 (后面跟后代或子组合符) → 「重算子树」; 当前面的兄弟用 (后面跟 `+` / `~`) → 后面的兄弟「重算子树」. 细节见「DOM 变了」 |
| HTML `<input>` 的 `type` | 另外这个元素 `RESTYLE_DECLARATIONS`: 层叠的修正看它是哪种控件 ([cascade.md](cascade.md)「修正」) |
| 文字孩子数 (`set_text_children`, `:empty`) | 这个元素「重算子树」; 有规则用了 `+` / `~` (含 `:is()` 这类的参数、嵌套的 `&`、`@scope` 的边界) 时, 后面的兄弟也「重算子树」 (个数见「依赖表」) |
| 插入、删除孩子 | 新插的子树「重算子树」; 别的孩子按父上的结构标记标 (见「DOM 变了」) |
| 样式表增删、换文字、改 media、禁用, CSSOM 改规则 | 旧规则当时按键标, 新规则重算时确认 (见「规则变了」) |
| 有 `:has()` 规则时的上面这些 DOM 改动 | 另外按锚标 (见「`:has()`」) |
| 容器的尺寸、滚动状态 (`containers_changed`) | 变了的容器「重算子树」 ([host-interface.md](host-interface.md)「`@container`」) |
| 样式查询问到的东西 | 建索引时把所有 `@container` 条件用到的东西并成一份 (`Needs`: 哪些自定义属性、属性名、字体、颜色、视口、兄弟序号). 元素的新旧样式在这几样上不同时, 它的孩子和伪元素在同一次重算里重新匹配; 条件里 `attr()` 读的属性变了, 这个元素「重算子树」; `env()` 或用了字体度量的条件在环境或字体变了时整页重算 |
| 能用的字体变了 (`font_metrics_changed`) | 用了字体度量的元素「重算声明」, 见下「环境变了」 |
| 只有视口大小变了 (`set_device`) | 翻转的媒体查询下的规则照「样式表增删」那行失效; 用了视口或容器单位的元素「重算声明」, 见下「环境变了」 |
| 设备的别的项 (`set_device`)、基础网址、注册的自定义属性变了 (`@property` 或脚本; 影子树里的表也算, 注册对整个文档生效. 每次重算前和上一次的注册表比, 内容一样就不算变)、`@scope` 的根、文档元素换了、`random()` 的种子 (给的值和现在的一样时什么都不做) | 整页重算 |
| `:nth-child(… of S)` / `:nth-last-child(… of S)` 的 `S` 用到的东西 | 改动的元素的父的所有孩子, 见「`:nth-child(… of S)`」 |
| 有规则的 `:has()` 的参数够到锚的子树外面 (见「`:has()`」) | 上面所有 DOM 改动都整页重算 |

不显示的元素 (自己没有样式, 父也没有样式或是 `display: none`) 的 class、id、属性、状态变了, 不查依赖表 (它自己、它的兄弟和后代都不会被标), 只看 `:has()` 的锚.

### 依赖表

`src/selectors/deps.rs`, 建规则索引时一起建. 每条规则的每段选择器按它右边的组合符分角色: 最右一段「自己」、后面跟后代 / 子组合符的「子树」、
后面跟 `+` / `~` 的「兄弟」; `:is()` / `:where()` / `:not()` / `:nth-child(of)` 的参数里最右一段继承外面那段的角色, 别的段按自己右边的组合符.
`:nth-child(… of S)` 的 `S` 另外再记一遍第四种角色「下标」(见「`:nth-child(… of S)`」). 嵌套规则的父选择器和 `@scope` 的边界不细分, 四种角色都记 (保守). 每种角色记 class、id、属性名、状态位的集合. 兄弟的范围: 规则里有 `~` 时是后面所有兄弟; 只有 `+` 时是
最长那串连续 `+` 的个数 (`.a + .b + .c` 是 2), 只标后面这么多个兄弟.

**别的要求.** 对每个键, 依赖表还记下用到它的每一段要的 class / id / 状态位 / 标签 (个数上限 `DEP_NEED_ITEMS`, [stability.md](stability.md)「上限」):

- `:is()` / `:where()` 只有一个参数时, 它最右一段的要求也算进去: 元素要匹配 `:is(.a b)` 就得匹配 `b` (MDN 的 `:is(.content-section a):hover`).
- `:is()` / `:where()` / `:not()` 参数里最右一段记的要求再加上外面那一段的: `.menu__tab-button:is([aria-expanded=true], :hover)` 里的 `:hover` 要求元素有 `menu__tab-button`.

标「子树」和「兄弟」时拿元素现在的样子去比这些要求, 这次变了的键当满足: `.peer:hover ~ .x`, 一个不是 `.peer` 的元素悬停不标后面的兄弟.
状态当最右一段用时也这样比: `a:hover` 不标悬停的 `div` (宿主给悬停的元素和它所有祖先都设 `:hover`, 不比的话祖先链上有一条 `x:hover` 规则就每个都重算).
class、id 当最右一段用时有就标, 不比要求: 要给每条规则的最右一段记要求, 重建索引会慢一截, 而改 class 的元素多半真要重算.

### 规则变了

样式表增删 (`add_sheet`、`remove_sheet`)、换文字 (`set_sheet_text`)、改 media、禁用, 和 CSSOM 改规则, 都分成旧的规则和新的规则两半处理.
换文字只处理前后缀以外删掉的和插进来的规则 (差量, 见 [cascade.md](cascade.md)「样式表」).

- **旧的规则** (删掉的、换掉之前的、翻转之前生效的): 当时就按每条规则最右一段的键找元素, 有这个键的「重算自己」; 没键的 (`*`、`:hover`) 整棵树.
  旧规则不能等到重算时确认: 同一周期里后来的 DOM 改动可能让它不再匹配, 而依赖表里已经没有它, 那个元素就漏了.
- **新的规则**: 记下来, 到重算时 (`apply_pending_sheets`) 对有这个键的元素用整条选择器确认, 命中的标 `RESTYLE_APPENDED`. 这时的 DOM 就是要算的那份.
  CSS-in-JS 常见的顺序是先插规则、再给元素加这个 class: 插规则时还没有元素有这个 class, 什么都不用做.
- **挑键**: 挑这一段的 id / class / 属性名 / 标签里当前文档中元素最少的那个; 一样多时 id > class > 属性名 > 标签. 元素数和每个键在哪些元素上记在一张表里
  (`KeyCounts`), 下一次 id / class / 属性或文档里的元素变了才重数; 找元素直接查这张表, 不走整个文档. 数错只影响挑哪个键, 不影响对错.
  `.x.c12` 在 1800 个 `.x`、没有 `.c12` 的页面上一个元素都不碰.
- **整页重算的情况**: 要确认的元素数 × 选择器数超过 `CONFIRM_WORK` (20 万) (确认比整页重算还贵); 一次重算前攒的新规则批次超过 `PENDING_SHEET_CHANGES` (64);
  改动里有 `@layer`, 或最右一段是嵌套的 `&` (`Targets::add_rules`). 嵌套和 `@scope` 里的规则不确认, 只按键标.
- **`@keyframes`**: `Targets` 只记下改动里 (含条件块里的) `@keyframes` 的名字. 新旧两半都当场把存下的样式或伪元素样式的 `animation-name` 里有这些名字的元素标
  「重算自己」(`Engine::restyle_keyframes_users`); 不能标 `RESTYLE_ANIMATIONS`: 那条路上没在跑动画的元素直接留旧样式, 先写了 `animation-name`、
  后到的 `@keyframes` 就起不来. 重算时动画按名字找回原来的那个 (开始时间不变), 关键帧换成现在赢的那条 (见下「跑着的 CSS 动画」).
  CSSOM 改 `@keyframes` 里面 (`appendRule`、`deleteRule`、改关键帧的声明或 `keyText`、改名) 也一样, 改名时新旧两个名字都标.
  裁判是模糊测试 `incremental` 带动画的那一半 (参照每次整页重算); 拿故意改坏的版本 (不标这些元素) 试过, 种子 1–6 全报错.

stylo 里没有键到元素的表: 插一条规则后它把所有已有样式的元素过一遍, 没有 id / class / 标签可筛的选择器 (`*`、`[data-x]`、`:hover`) 直接整个文档重算.

### DOM 变了

宿主的通知到的时候当场标 (没有快照, 不等到重算). 元素进出文档、id / class / 属性变了时, 上面那张键到元素的表在下一次要用时重数.

- **class、id、状态**: 按「依赖表」.
- **属性**: 选择器里用了这个属性名的照「依赖表」查. 另外只在这个元素的样式或存下的伪元素样式读过 `attr()` (层叠时记 `Uses::ATTR`) 时「重算自己」,
  所以宿主改 class 时连带报的 `class` 属性改动不会让元素多重算一次. `lang` 变了且有 `:lang()` 规则 → 「重算子树」; `dir` (和 `<input>` 的 `type`: `type=tel` 定方向) 变了且有 `:dir()` 规则、
  `headingoffset` / `headingreset` 变了且有 `:heading()` 规则也一样. 宿主报 `direction_changed(node)` (元素 `dir=auto` 的文字方向可能变了) 当作这个元素的
  `dir` 属性变了处理.
- **插入、删除孩子**: 新插的子树「重算子树」. 别的孩子看父元素上匹配时留下的标记 (`child_flags`, 只多不少; [cascade.md](cascade.md)「选择器」):

  | 孩子在匹配时求过 | 改动时标 |
  | --- | --- |
  | `:nth-*`、`*-of-type` (`CHILD_POSITION_*`) | 父的所有孩子 |
  | `:nth-child(… of S)` (`CHILD_NTH_OF_*`) | 不看插删 (上一行已经标了所有孩子); 只给「下标」角色的改动用, 见「`:nth-child(… of S)`」 |
  | `:first-` / `:last-` / `:only-child` (`CHILD_EDGE_*`) | 首末变了的那个: 插在最前 / 删了第一个时后面那个, 插在最后 / 删了最后一个时前面那个 |
  | 从孩子往前走过 `+` / `~` (`CHILD_SIBLINGS_*`) | 从改动点后面那个孩子起, 按兄弟范围 |
  | 样式或伪元素样式用了 `sibling-index()` / `sibling-count()` (`CHILD_SIBLING_USES`) | 用了的那些孩子「重算自己」 |

  每种标记分两位: 那一段在最右 (自己) 时标「重算自己」, 在左边的段时标「重算子树」. 父上没有标记就不标兄弟.
  父元素空不空真的变了 (插了第一个 / 删了最后一个孩子, 也没有文字) 且有 `:empty` 规则时, 父元素按 class 那样处理.
- **插删不按孩子数付钱**: 找用了兄弟位置的孩子只在父有 `CHILD_SIBLING_USES` 时过孩子; 找兄弟方向的 `:has()` 锚只在父有 `CHILD_ANCHORS` 时过,
  也只收有锚记录的 (见「`:has()`」). 不这样的话往一个父下逐个加 n 个孩子是 O(n²)
  (WPT `css/selectors/invalidation/has-complexity.html` 在运行时里卡死; 这个测试在 acss 的测试 DOM 里: 每次过两遍孩子时 2.5 万个约 6 s, 现在 9 ms).
  测试 `appending_children_rechecks_only_children_that_use_sibling_positions` (去掉打标记那一步就报错).
  要标「父的所有孩子」或「后面所有兄弟」 (规则里有 `~`) 时也不当场走: 父元素记进一张表 (`Engine::queued`, 每个父只记一次, `CHILDREN_QUEUED`),
  孩子的位置变了的另打 `CHILDREN_MOVED`, 「从这个孩子起」的打在那个孩子上 (`FROM_HERE_ON_*`), 重算开始时每个父只走一遍孩子 (`mark_queued`).
  父和孩子上的这些位只多不少: 打了 `FROM_HERE_ON_*` 的孩子被移到别的父下, 最多让那边多标.
  不这样的话, 带 `:nth-child()` 或 `~` 的列表清空再填 n 个孩子要标 n² 次. 测试 `a_list_whose_items_look_at_their_places_is_emptied_and_filled_in_linear_time`.

### `:nth-child(… of S)`

`:nth-child(An+B of S)` / `:nth-last-child(An+B of S)` 在元素 E 上的结果看 E 前面 (后面) 的兄弟里有几个匹配 `S`. 兄弟 Y 匹不匹配 `S` 变了,
Y 的所有兄弟的下标都可能变; Y 自己的样式不一定变. 做法和 Blink、stylo 一样: 改动的元素按「下标」角色命中时, 标它的父的所有孩子.

- **依赖表**: `S` 照常按外面那段的角色记一遍 (E 自己也得匹配 `S`), 再按「下标」角色 (`ROLE_NTH`) 记一遍. 这一遍里 `S` 的最右一段, 和从它只经过 `+` / `~`
  够到的段, 都是「下标」: 这些段测的是 E 的兄弟; 经过后代 / 子组合符够到的段照常是「子树」 (那个元素的子树装着整串兄弟). 这一遍的「别的要求」只要那一段自己的,
  不带 `:nth-child()` 所在那一段的 (`.foo:nth-child(1 of .a)` 里改 `.a` 的兄弟不必有 `foo`). 嵌套规则的父选择器、`@scope` 的边界照样四种角色都记.
- **父上的标记**: 匹配时求过 `:nth-child(… of S)` 的元素给父打 `CHILD_NTH_OF_SELF` (那一段在最右) 或 `CHILD_NTH_OF_SUBTREE` (在左边的段), 和 `CHILD_POSITION_*` 一样只多不少.
  按「下标」角色标时, 父没有这两位就什么都不标 (没有孩子求过它); 有就按位标所有孩子「重算自己」或「重算子树」.
- **不是键的输入**: `S` 里的 `:lang()` / `:dir()` / `:heading()` 读的属性变了, 照「下标」角色多标; `S` 里有 `:empty` 时, 文字孩子数变了 (`invalidate_around`)
  也标; `S` 里的 `:has()` 求值时角色带着「下标」位, 锚按这一位标它的兄弟 (见「`:has()`」); `S` 里看位置的 (`:first-child`、`:nth-child()`) 只随插删变, 插删已经标了所有孩子.
- **`:has()` 里的**: 参数里的 `:nth-child(… of S)` 在锚的子树里面时 (改动的元素和数到的兄弟都在锚下面) 照常按锚失效; 它在锚的兄弟那一层 (`:has(~ :nth-child(1 of .a))`,
  数到的兄弟可能在锚前面), 或者 `S` 带后代 / 子组合符 (可以够到锚的祖先) 时算够到锚的子树外面.

测试在 `src/tests/nth_of.rs`, 每个都断言没走整页重算. 真实网页上的裁判是忽略的测试 `mutations_match_full_restyles` (`tests/bench_restyle.rs`, 和基准同样的 `UA_SHEET`、`BENCH_PAGES`):
加一张 `of S` 的探针表, 对 40 个元素改 class、悬停、切 `hidden`、插删子树, 每一步所有元素都要和另一个引擎的整页重算一样.

### `:has()`

匹配 (重算时收集规则, 和新规则的确认) 每求一次 `:has()`, 就在求它的元素 (锚) 上记一笔: 是哪个 `:has()` (用参数列表的地址当键) 和写着它的那一段的角色
(最右一段「自己」, 左边的段按它右边的组合符是「子树」或「兄弟」; `:is()` 这类的参数里最右一段继承外面的角色; 嵌套规则的 `&` 和 `@scope` 的边界里算三种都有).
记下的不清掉 (只多不少, 保守), 一个元素最多记 `HAS_ANCHOR_LISTS` (64) 个, 满了先丢掉现在的表里已经没有的, 还满就合成一笔「哪个都算」.
没被求过 `:has()` 的元素不用管: 它那一段别的部分不匹配, `:has()` 怎么变都不影响; 别的部分后来匹配上了, 是因为它自己的键变了, 走的是普通的依赖表.

依赖表给每个 `:has()` 记: 参数里所有的 class / id / 属性名 / 状态位 (和 `:lang()`、`:dir()`、`:heading()`: 它们读的祖先属性 `lang`、`dir`、`headingoffset`、`headingreset`
变了也算碰到)、参数里有没有看结构的东西 (`+` / `~`、`:first-child` 这类、`:empty`、`:nth-*`)、和参数里每个相对选择器最右一段要求的 class / id / 状态位.

- **一个元素改了某个键**: 先看所有 `:has()` 的键的并集, 不在里面就完; 在的话从它往上走 (兄弟方向时加每层前面的兄弟), 碰到有记录的锚,
  只看参数里出现了这个键的那些 `:has()`. 往上走时只收有记录的元素, 一个都没有就不再往下比.
- **插删一棵子树**: 看参数里有结构的, 或者这棵子树里有元素满足某个相对选择器最右一段的要求的 (新来的元素才可能让 `:has()` 变真, 删掉的才可能让它变假;
  别的元素的祖先没变).
- **文字孩子数变了**: 只看参数里有结构的.

命中的锚按角色标: 主语上的「重算自己」、左边的段上的「重算子树」、兄弟方向的标后面的兄弟、`:nth-child(… of S)` 的 `S` 里的 (「下标」) 照那一节标父的所有孩子. 表里找不到的键 (那条规则已经不在了) 不算, 除非依赖表因为嵌套太深
漏记了某些 `:has()`, 那时都算. `:has()` 在哪一段、在嵌套规则的父选择器或 `@scope` 的边界里都走这条路.

**兄弟方向的锚.** 父的孩子标记多一位 `CHILD_ANCHORS`: 「有孩子在匹配时记过锚」(记锚时给锚的父打上; 带着锚的记录插到别的父下时也给新父打上: 插进来的元素
总会被重算、重新记锚, 这一步是防漏的). 往上找锚时, 某一层的前面兄弟只在那一层的父有 `CHILD_ANCHORS` 时才看; 插删孩子时参数有 `+` / `~` 的 `:has()`
也只在有这一位时把父的孩子当候选锚. 这一位只加不清 (多了只是多看几眼, 不会漏). 测试 `an_anchor_moved_to_a_new_parent_still_sees_new_siblings`.

**嵌套规则里的 `&`.** `:has()` 的参数里的 `&` 按父选择器展开记键: `.a { :has(&) { … } }` 记 `a`, `dd:hover { dt:has(~ &) { … } }` 记悬停位
(WPT `css-nesting/invalidation-003.html`、`selectors/invalidation/has-with-nesting-parent-containing-hover.html`).

**参数够到锚的子树外面时整页重算** (`SelectorList::reaches_outside_parent_in`). 算「够到外面」的只有三种:

- 参数里的 `:is()` / `:where()` / `:not()` 里的选择器带后代 / 子组合符 (上面可以够到锚的祖先): `:has(#d:not(.p + .c ~ .d .e))` 里的 `.d` 可以是锚的祖先,
  `.p + .c` 可以是锚的祖先的兄弟; `&` 的父选择器带组合符也算.
- 带兄弟组合符, 而它所在的那一段本身就在锚的兄弟那一层: `:has(~ :is(.a ~ .b))` 的 `.a` 可以是锚自己或锚前面的兄弟.
- `:nth-child(… of S)` 在锚的兄弟那一层, 或者 `S` 照上面两条算够到外面 (见「`:nth-child(… of S)`」).

这时改动可能在锚的祖先、祖先的兄弟上, 也可能要标锚后面的兄弟, 「从改动的元素往上找锚」找不全 (WPT `not-pseudo-containing-complex-in-has.html`).
锚下面的兄弟链 (`:has(:is(.peer ~ *))`, 页面集 B 冻结的页里唯一一处这类写法, Tailwind 的 `peer`) 两头都在锚的子树里, 照常按锚失效
(测试 `has_with_sibling_combinators_inside_the_anchor_stays_incremental` 也断言没走整页重算).

stylo 的做法是另建一张「相对选择器的失效表」, 改动时拿改动的元素的特征去查, 再沿祖先确认; 我们用匹配时留下的锚代替那张表, 走的祖先只看有记录的.

### 环境变了

设备 (`set_device`: 视口、`dppx`、配色、偏好、打印、指针、强调色、页面支持的配色方案) 除视口大小以外有一处不同就整页重算, 规则索引也重建 (媒体查询要重新求值).

只有视口大小变了时 (拖窗口边改大小时每帧都是这样):

- `Stylist::media_flip_targets` 拿新旧设备逐个求决定哪些规则生效的媒体列表: 启用的表的 media、`@import` 的 media、生效的规则里
  (含嵌套和 `@supports` / `@layer` / `@scope` / `@container` / `@starting-style` 里) 的 `@media`.
- 翻转的那块规则照「样式表增删」处理: 关掉的按键当场标「重算自己」, 打开的记下来到重算时确认; 有翻转就重建规则索引 (索引按设备只收生效的规则).
  记得住的命中列表带着索引的代数, 重建后不再复用.
- 翻转的块里有 `Targets` 说不清的规则 (`@layer`、只靠 `&` 的嵌套)、嵌套超过上限、或者生效的 `@container`
  的条件里用了视口或容器单位 (`@container (width >= 50vw)`: 容器尺寸没变条件也会翻转, 而容器查询只在容器尺寸变了时重新求) 时, 整页重算.
- 样式或存下的伪元素样式带 `Uses::VIEWPORT` 或 `Uses::CONTAINER` (容器单位找不到容器时按视口算, 标记不分这两种) 的元素标「重算声明」
  (`RESTYLE_DECLARATIONS`, 同内联样式: 命中列表照用, 重新层叠, 继承的值变了孩子跟着算).
- `set_device` 返回生效的规则是不是可能变了 (视口以外的项变了, 或有媒体查询翻转, 连只装着 `@font-face` 的 `@media` 也算), 宿主据此决定要不要重新读 `font_faces`.

时光页 (`perf1124/pages/shiguang`, M3 Pro, 运行时 headless, 驱动改视口尺寸 40 步) 每步的样式 18–20 ms → 0.13–0.17 ms, 一帧 19–22 ms → 1.4–1.6 ms (中位数).
测试 `resizing_restyles_only_what_uses_the_viewport`、`resizing_follows_media_of_sheets_imports_and_nested_rules`、
`a_flipped_media_query_with_rules_targets_cannot_name_restyles_the_page`、`a_resize_reevaluates_container_queries_with_viewport_thresholds`、
`a_flipped_media_block_before_viewport_rules_keeps_their_order`.

宿主的环境变量变了 (`set_environment` 返回 `true`) 时, 样式或存下的伪元素样式带 `Uses::ENV` (层叠时读过 `env()`, 不论读到的是宿主给的还是内置的) 的元素标
「重算声明」; 替换结果的缓存 (`ParseCache`) 整个清掉, 因为它只按 `var()` 的取值判断能不能复用.

能用的字体变了 (网页字体到了、换了、撤了) 时宿主调 `Engine::font_metrics_changed()`: 样式或存下的伪元素样式带 `Uses::METRICS`
(层叠时问过 `Host::font_metrics`: `ex` / `ch` / `cap` / `ic` 和它们的 `r` 版本, `line-height: normal` 时的 `lh` / `rlh`, `font-size-adjust: from-font`)
的元素标「重算声明」, 别的元素不动. 测试 `sizes_of_a_font_follow_when_its_metrics_change`.

根字号、配色方案变了还不按 `ComputedStyle::uses` 挑元素 (配色等走整页重算).

容器的尺寸见 [host-interface.md](host-interface.md)「`@container`」.

## 遍历

`restyle()`: 先 `maintain` (对账等, 见 [host-interface.md](host-interface.md)); 要整页重算就整页算; 不然先确认攒下的新规则 (见「规则变了」), 确认时又成了整页重算就整页算,
否则走标了的路径 (`restyle_marked`). 最后丢掉 `before_change` 和不在渲染的元素的动画状态.

**走法.** 先序, 用一个栈, 栈里每项是 (元素, 父逼它做的 `Force`). 只进有标记或被父逼着重算的元素: 往下走时只把这样的孩子压栈.
一个元素要做的是父逼的和自己标记的里重的那个: 「重算子树」→ `Subtree`; 「重算自己」、`RESTYLE_DECLARATIONS`、`RESTYLE_APPENDED` → `Cascade`;
只有 `RESTYLE_ANIMATIONS` → `Animations`. 重算前父没有样式或是 `display: none` 的, 清掉它和它子树的样式, 不往下走.
算完和旧的计算值比 (`ComputedStyle` 的 `==`; 组、自定义属性表、注册表都先比指针, 规则索引重建后注册表的内容没变就留原来的 `Arc`), 一样就留旧的 `Arc`.

孩子要做什么:

| 这个元素 | 孩子 |
| --- | --- |
| 自己「重算子树」或父逼的是 `Subtree` | 全部 `Subtree` |
| 值没变 | 不逼 (孩子自己有标记的照常) |
| 值变了 | `Cascade`: 重新层叠, 复用命中列表 |
| 值变了, 但只有不继承的值变了 | `ParentReset`: 只有用过父的不继承的值的孩子重新层叠 (见「孩子」) |
| `display: contents` | 至少 `Cascade` (孩子看的父盒子 `ParentBox` 穿过它看更上面的) |
| 文档元素的值变了 | `Subtree` (`rem`、`rlh`、根的字体量度) |
| 之前没有样式或是 `display: none`, 或者容器相关的值变了 | `Subtree` |
| 现在是 `display: none` | 清掉后代的样式和标记, 不往下走 |

伪元素的样式跟着元素一起重算 (`compute_pseudos`), 算完和旧的一样也留旧的 `Arc` (`keep_unchanged_pseudos`). 一次重算里层叠结果缓存和兄弟下标的缓存只在这一遍里有效.

**整页重算也留旧的 `Arc`.** 整页重算 (`recompute_all`) 先把每个元素的旧样式取出来, 每个元素算完同样和旧的比, 一样就放回旧的 `Arc` (伪元素同上).
孩子继承的是父的这个 `Arc`, 所以孩子的自定义属性表和组又和旧的是同一个指针, 比较走指针的快路. 不这样的话, 父换了新 `Arc`、孩子的表的父层指针就和旧的不同,
`CustomMap` 的 `==` 只能把两边整条链展开比内容: VS Code 的工作台根上有七百多个 `--vscode-*` 变量, 每次整页重算每个元素都展开两张七百多项的表,
比较占了整页重算的九成以上 (macOS 上采样, 每次约 200 ms). 测试 `a_full_recompute_that_changes_nothing_keeps_every_style`.

**自定义属性表: 先认旧的, 比较记下来.** 两条遍历里每个元素算完, 新样式的 `custom` 和旧的指针不同、内容相同时换回旧的 `Arc` (`keep_unchanged_custom`),
孩子就继承旧的指针. 内容真的变了时 (工作台根上的类一换, 主题变量跟着换), 每个后代的表都是「新的父表」对「旧的父表」, 同一对指针要比几百次:
一次重算里 `CustomMemo` 按 (旧表指针, 新表指针) 记下比较结果 (连同两个 `Arc`, 免得指针被释放后重用), 同一对只展开比一次,
上限 `CUSTOM_MAP_MEMO` ([stability.md](stability.md)「上限」), 重算结束清空. `ComputedStyle::same_with` 让比较整份样式时自定义属性表走这条路,
判断「只有不继承的值变了」(`only_reset_values_differ`, 决定孩子要不要重新层叠) 也走这条路.
测试 `an_element_whose_variables_did_not_change_keeps_its_custom_property_map`、`a_root_variable_change_compares_each_pair_of_maps_once`.

**从标了的元素开始.** 标记时把新标上的元素 (之前没有「后代里有要重算的」以外的标记的) 记进一张表, 最多 `MARKED_STARTS` (128) 个
([stability.md](stability.md)「上限」), 多了这次就从文档元素走. 重算时表里只剩一个 (还在文档里、还有标记的) 元素, 就只从它起照上面的规矩往下走;
有好几个时从文档元素走: 一次重算里出的动画和过渡事件要按树的顺序 (宿主按 `take_events()` 的顺序发给 JS), 从几个起点各走一遍就不是了.
不这样的话, 合成页 600 个 `<li>` 在一个 `<ul>` 里, 改一个 `<li>` 的 class 要看 600 个兄弟.
从表里的元素起走时, 它祖先上的「后代里有要重算的」不清 (清了会把别的后代还要的那份也清掉), 只多不少: 留着的那些下一次从文档元素走时清掉, 只多走几步.

## 动画和过渡

状态归 acss: 每个有动画的 (元素, 伪元素) 一份, 里面是 CSS 动画的列表和过渡的列表, 各自的开始时间、播放状态、关键帧. 时钟由宿主给 (`set_time`), acss 不读时钟.
事件进队列, 宿主取走发给 JS. 元素离开文档或 `display` 变 `none` 时结束它的动画, 出 cancel.

分两层: 插值 (给两个值和进度, 算出中间的值, 不留状态; [verification.md](verification.md) 的插值裁判直接调它) 和跑着的动画 (状态、时钟、事件、每帧怎么算).

### 插值

入口是 `Engine::sample_animation` (`src/engine/animate.rs`): 在元素现在的样式上采样一个效果 (属性、起止关键帧、各自的合成方式、是 CSS 动画 / Web Animations /
过渡、进度), 返回要读的属性的计算值. `@keyframes` 的规则和名字表见 [cascade.md](cascade.md) (`Engine::keyframes(name)`).

- **SVG 动画的效果** (`src/engine/svg_effects.rs`): 每次采样最先做, 结果是 CSS 动画的下层; 每个值的样式按 (属性, 文字) 存着, 基础样式重算时清掉, 每次采样后只留用到的.
- **层叠里的动画层**: CSS 动画在作者和行内的普通声明之上、所有 `!important` 之下 (`LEVEL_ANIMATION`); 来源算作者, `revert` 照作者的退, `revert-layer` 退到它下面的
  行内和作者层. 过渡在最上面, 连 `!important` 也盖 (`cascade::Animated` 的 `over_important`).
- **关键帧的值走真正的层叠**: 关键帧 `属性: 值` 做成一个声明块, 放进动画层, 对这个元素整个重新层叠一次 (`AnimationLayer::Declarations`, 不进层叠结果缓存).
  简写展开、`var()`、`inherit` / `revert`、`em`、逻辑属性换物理属性、层叠后的修正都和平常一样, 所以裁判那边「设成内联样式再读」的期望值和这边在不插值的地方
  自然一致. `Neutral` 关键帧就是元素现在的样式.
- **动画值进层叠**: 插值 (或离散翻转) 出来的是计算值, 不是声明. 层叠的输入多一项「已经算好的动画值」(`cascade::Animated`: 哪些物理长写 + 放着它们的组;
  `AnimationLayer::Computed`): 层叠到这些长写时直接拷动画值, 不再看声明, 除非赢的声明是 `!important` 而这是 CSS 动画 / Web Animations. 先算的那批长写
  (`font-size`、书写方向这些) 在先算的那一轮里换, 所以同一元素上的 `em`、`currentcolor` 这类跟着动画值算 (测试 `animate_cascade`). 采样最后对元素用这份
  动画值重新层叠一次 (不进层叠结果缓存), 读要的属性.
- **插值**: 特征 `Animated` (`src/values/animate/mod.rs`) 挂在**指定值的类型**上, 输入输出是它的计算值: 值的范围 (非负、整数) 属于指定值的类型 (`Padding` 非负,
  `Margin` 不限, 计算值都是同一种长度百分比), 所以夹到范围里的事在这里做. 三种做法 `Procedure`: 插值 (进度可以在 0 到 1 之外)、`add`、`accumulate`.
  不能插值 (类型不配、`auto` 对长度这种) 返回错, 由调用方按做法当离散处理. 属性表里 `animation = "interpolate"` 的长写由 `build.rs` 生成分派
  (`properties::animate`); 还没写插值的类型用 `discrete_for_now!` 列着 (能搜到, 不是默认实现), 现在只有 `OverflowClipMargin` (见下「字体和一组零散的数值类型」).
  底下一层是计算值上的 `Lerp` (`src/values/animate/mod.rs`): 数 (按范围夹; 在 f64 里算, 超出 f32 的夹到最大的有限数, 照 Chrome 和 Firefox,
  `font-variation-settings-interpolation.html` 的进度 3.40282e+38; 只有 NaN 不能插值)、整数 (插值后四舍五入, .5 往正无穷)、长度百分比、颜色, 和套着它们的
  `auto` / `normal` 这类外壳 (两边同一种才插, 否则不能插值). 用它们拼成的指定值类型: `margin`、`padding`、尺寸、`gap`、圆角、`opacity`、`font-size`、
  `line-height`、`z-index`、边框宽度和 `outline-offset` (混合以后在层叠的最后照计算值的规则对齐设备像素, 和整数只差几个 f32 舍入误差的算那个整数, 不往下掉一格; `outline-offset` 按绝对值对齐、保留符号)、`zoom` (0 当 1) ….
- **长度和百分比**照 Chrome (WPT 的期望就是这样): 两边都是纯 px 或纯 % 时结果还是纯的; 有一边带 % 时结果一直带 % 项 (哪怕是 `0%`), px 项为 0 时去掉:
  `16px` → `0%` 在 0 处是 `calc(0% + 16px)`, 在 1 处是 `0%`. 结果有 px 又有 % 时不夹范围 (`calc()` 在用的时候才夹).
- **颜色**: 两边都是旧写法 (`rgb()`、`hsl()`、`hwb()`、名字、十六进制) 时在 sRGB 里插、结果还是 `rgb()`, 否则在 Oklab 里插、结果是 `oklab()` (亮度夹到 0 到 1).
  预乘透明度插值, 先把透明度夹到 0 到 1 再除回去 (所以透明 → 绿 在 1.5 处是 `rgb(0, 192, 0)`), 透明度为 0 时三个分量也是 0. 有一边是 `currentcolor` 这种
  到用的时候才知道的颜色时, 计算值是 `ComputedColor::Interpolated` (两头和进度), 解析成用的值时再插; `add` / `accumulate` 是分量相加.
- **列表和位置** (`src/values/animate/lists.rs`): 背景按层的列表 (`background-size`、`background-position-x/-y`, 简写 `background-position` 按两个长写各插各的)
  是可重复列表: 两边项数不同时先各自循环补到最小公倍数项 (css-values-4), 再逐项插; `add` / `accumulate` 也这样配对. 每项: `background-size` 两边同是 `cover`
  或 `contain` 才行, 两个长度时逐个分量插 (`auto` 只配 `auto`); 位置的计算值是长度百分比 (右、下已换成 `calc(100% - …)`), 直接插, 逻辑的 `x-start` 这类
  两边同边才插. `object-position`、`perspective-origin`、`offset-position`、`offset-anchor` (`normal`、`auto` 只配自己)、`transform-origin` (x、y 和 z)、
  `border-spacing` 逐分量插. 间隔装饰的 `column-rule-width/-color`、`row-rule-width/-color` 照 css-gaps-1「Interpolation of list values」:
  整数次的 `repeat()` 先展开 (结果也是展开的); 没有 `repeat(auto, …)` 时整个当可重复列表; 两边都有时, 它前面和后面展开后的项数要各自相等, 逐项插,
  `repeat(auto, …)` 里面的当可重复列表; 只有一边有时不能插值. 宽度插值后照边框宽度的规则对齐设备像素. 展开和补齐后的项数有上限 (`ANIMATED_LIST_ITEMS`,
  [stability.md](stability.md)「上限」), 超了这一对当离散. 遮罩的位置 (`-webkit-mask-position-x` / `-y`, 照 Chrome 拆成两个长写, 简写 `mask-position`
  按两个长写各插各的, 和 `background-position` 一样) 和 `mask-size` 也是可重复列表 (照规范和 webref).
- **形状** (`src/values/animate/shapes.rs`, `clip-path`、`shape-outside`、`offset-path`、`border-shape`、`object-view-box`、`d`、`corner-*-shape`):
  照 css-shapes-1「Interpolation of Basic Shapes」「Interpolating shape()」. 参考框要一样 (只写框、没有形状的不插), 形状函数要同一种. `inset()`
  (`xywh()`、`rect()` 计算值已是 `inset()`, 所以三种互相能插) 逐边插, 圆角缺的当 0; `circle()` / `ellipse()` 的半径两边都是长度才插 (关键字和省掉的
  `closest-side` 都不插), 省掉的 `at` 当 `center` (`offset-path` 里省掉的位置跟 `offset-position` 走, 所以只一边有时不插); `polygon()` 要顶点数和填充规则
  一样, `round` 缺的当 0. 半径插值后夹到非负 (只有百分比的也夹). `path()` 对 `path()`: 命令个数和种类 (不分大小写) 一样才插, 两边先换成绝对命令再逐个数插,
  结果是绝对命令; `path()` 对 `shape()`: 路径先换成等价的 `shape()` (第一个 `M` 是 `from`, 小写命令是 `by`, 大写是 `to`, `Q` 是一个控制点的 `curve`,
  `T` 是没控制点的 `smooth`), 再照 `shape()` 插, 结果是 `shape()`. `shape()` 逐条命令: 同一种命令、同是 `by` 或 `to`、控制点个数一样; 控制点的锚点
  (省掉的按命令的默认算, `<position>` 算 `origin`) 要一样; 圆弧省掉的第二个半径当第一个, 省掉的 `rotate` 当 0; `cw` / `large` 两边不同时进度在 0 到 1 之间是
  `cw` / `large`, 0 及以下是起值的, 1 及以上是终值的. `ray()` 要大小和 `contain` 一样, `at` 两边都有或都没有, 角度插. `border-shape` 一边一个形状、
  一边两个时, 一个的那边当两个一样的 (框也要配上), 结果两个一样时并成一个. `corner-*-shape` 照 css-borders-4「Interpolating corner shapes」: 参数换成
  0 到 1 的「半角」值插, 夹到 0 到 1 再换回来 (0 是 `-infinity`, 1 是 `infinity`); 规范没定义 `add`, 返回错 (按原值). `add` 对别的形状是逐个数相加.
  还不插的: 长度是 `calc()` 树 (不是 px 加 %) 的、位置是逻辑边的、角度不是 `deg` 的, 都当离散. 为了 `path()` 对 `shape()` 时分得出 `by` / `to`,
  `shape-outside` 的计算值留原样的相对命令, 序列化时才换成绝对命令 ([data-model.md](data-model.md)「属性表」里基本形状的那段).
- **做法的规矩** (按物理长写一个个来): 表里不能动画的 (`none`): CSS 动画和 Web Animations 不碰, 留元素现在的值; 过渡不开始, 直接是终值.
  插值失败的 (离散): 动画在进度 0.5 处从起值翻到终值; 过渡只有 `allow-discrete` 时这样翻, 否则不开始、直接是终值. `add` / `accumulate`: 先把关键帧的值和元素现在的值
  按那种做法合起来, 再插值; 合不了的照原值. 中性关键帧本身就是元素现在的值, 不管它标的是哪种做法都不再和现在的值合.
- **三个关键字属性的特别规矩** (照 WPT 的期望, 和 css-display-4 / css-contain-2 的说法一致): `visibility` 有一边是 `visible` 时算能插值 (过渡也开始),
  进度在 0 和 1 之间都是 `visible`, 到 0 以下 / 1 以上是起值 / 终值; 两边都不是 `visible` (`collapse` ↔ `hidden`) 照离散. `display` 和 `content-visibility`
  有一边是 `none` / `hidden` 时, 效果进行中 (0 和 1 之间) 取不是 `none` / `hidden` 的那边; 过渡要 `allow-discrete` 才开始, `display` 的过渡更进一步:
  `none` → `block` 一开始就是 `block`, `block` → `none` 到 1 才变 `none`.
  `overlay` 照 `display` 的规矩, `none` 那边让 `auto` (css-position-4).
- **阴影、滤镜、虚线** (`src/values/animate/shadows.rs`): `box-shadow` / `text-shadow` 逐个阴影插 (颜色照上面, 偏移和 `spread` 不限, 模糊不小于 0),
  短的一边补透明、长度全 0 的阴影, `inset` 和有没有 `spread` 照另一边那个; 同一位置一边 `inset` 一边不是就整个离散. `add` 是把两个列表接起来 (底下的在前),
  `accumulate` 和插值一样逐个配对相加. `filter` / `backdrop-filter` 照 filter-effects-1: 一样位置的函数要同种, 短的一边用另一边函数的初始值
  (`blur(0)`、`hue-rotate(0deg)`、`brightness` / `contrast` / `opacity` / `saturate` 是 1、其余是 0、`drop-shadow` 是透明的 0 阴影) 补齐; 有 `url()` 就离散;
  插值后 `grayscale` / `invert` / `opacity` / `sepia` 夹到 0 到 1, 其余不小于 0. `add` 是接列表, `accumulate` 逐个函数相加 (初始值是 1 的那几种是 a + b − 1),
  加出来的值不夹, 留给后面的插值夹 (WPT 的期望就是这样). `hue-rotate` 只插算成 `deg` 的. `stroke-dasharray` 两边重复到项数的最小公倍数再逐项插 (不小于 0),
  公倍数超过 `INTERPOLATED_DASHES` 就离散; `none` 对列表离散; 照 SVG 2 不能 `add` / `accumulate`. `stroke-dashoffset` 是长度百分比; `clip` 的 `rect()` 逐边插,
  两边对应的边要么都是 `auto` 要么都是长度; `scrollbar-color` 两个颜色各插, `auto` 对颜色离散. `add` 拼出来的阴影和滤镜列表也受解析时的 1024 个上限.
  没有 WPT 用例、只有单元测试的: 阴影的 `accumulate` (css-backgrounds-3 写的是 by computed value, 补空白阴影后逐个相加; `add` 接列表是照 WPT)、
  `scrollbar-color` (css-scrollbars-1: by computed value)、`stroke-dasharray` 的 `accumulate`. `stroke-dasharray` 不能 `add` / `accumulate` 照 SVG 2 和 WPT;
  fill-stroke-3 草案写的是 repeatable list (照它是能相加的), 两边不一致, 先跟浏览器.
- **字体和一组零散的数值类型** (`src/values/animate/fonts.rs`): `font-weight` 先插值或相加再夹到 1 到 1000 (所以 500 加 500 是 1000);
  `font-width` 非负; `font-style` 照 css-fonts-4 把 `normal` 当 `oblique 0deg`、不带角度的 `oblique` 当 14deg, 结果夹到 ±90deg, 是 0 时写回 `normal`,
  进度正好 0 或 1 时原样给两端 (保住 `oblique` 不带角度的写法), `italic` 和别的不能插值; `font-size-adjust` 同一种度量的数非负插值, `none`、`from-font`、
  度量不同的不能插值; `font-palette` 见 [cascade.md](cascade.md)「字体的规则」; `font-variation-settings` 计算值已按标签排好去重, 两边标签集合一样就逐个标签插值和相加, 否则不能插值. `aspect-ratio` 两边 `auto` 一样、
  比值都不退化 (没有 0 和无穷) 时在 log 里插, 结果写成 `r / 1`; 比值不能相加 (css-values-4), `add` / `accumulate` 的结果是底下的值.
  `border-image-slice` / `-width` / `-outset` (和 `mask-border-*`) 四条边逐边插, 每边两头都是数、都是长度百分比或都是 `auto` 才行, 非负,
  `slice` 的 `fill` 要一样. `contain-intrinsic-*` 的 `auto` 要一样、都有长度; `text-size-adjust` 百分比非负; `math-depth` 整数;
  `initial-letter` 大小 (至少 1) 和行数 (整数, 至少 1) 插, `drop` / `raise` / 不写要一样; `initial-letter-wrap`、`baseline-shift`、`text-decoration-inset`
  (两个值都插) 是长度百分比, 关键字两边一样才行; `hyphenate-limit-chars` 三个位置逐个插整数, `auto` 要对 `auto`, 结果非负 (和计算值一样);
  `fit-tolerance` 非负长度百分比; `border-*-clip` 两个列表一样长、每项同是长度百分比或同是 `fr` 才逐项插, 否则不能插值 (不补齐长度, 所以不用上限).
  `text-decoration-inset: auto` 对长度 (照 csswg-drafts#13036 的决议和 Chrome): 两边都是 `auto` 时结果还是 `auto` (插值和相加都是);
  只有一边是 `auto` 时, 每次采样都拿元素现在的字号把 `auto` 现算成两头一样的长度 `max(1px, 0.05em)` (`AUTO_INSET_EM` / `AUTO_INSET_MIN_PX`,
  `src/values/text.rs`), 再按长度百分比插, 结果是长度. 规范把 `auto` 的大小留给实现; 这个公式是从 Chrome 160 的 WPT 结果反推的 (字号 10px、16px 给 1px,
  40px 给 2px; stylo 用 0.08em, 16px 给 1.28px, 40px 给 3.2px). 字号从动画上下文 `AnimateContext::font_size` 来, 引擎在采样关键帧动画、跑过渡、
  判过渡能不能开始时用元素当时的计算值设它, 所以字号变了 `auto` 那头跟着变; 过渡被改目标时起点是当时已经插出来的长度, 不再带 `auto`.
  `overflow-clip-margin` 不插 (`discrete_for_now!`): 规范 (css-overflow-4: `<visual-box>` 一样时按计算值插值) 和属性表说插, Firefox 也插 (0.3 处 `36.9px`),
  Safari 不认这个属性, 但 `overflow-no-interpolation.html` 照 Chrome 要求不插, 这 42 条现在过, 插了就倒退, 等定下来再说.
- **网格轨道** (`src/values/animate/grid.rs`): `grid-template-columns/-rows`. 规范 (css-grid-2 的属性表和 7.2.3.3「Interpolation/Combination of repeat()」):
  两边轨道数 (一个 `repeat()` 算一项) 相等时逐项 by computed value type, 否则离散; 对应的 `repeat()` 要第一个参数相同、里面的轨道数相同, 否则离散.
  照浏览器 (三家都全过 WPT 的 `grid-template-*-interpolation/-composition.html`) 多出来的几条: 插不了的那一个轨道 (`1fr` 对 `auto`、长度对 `fr`、
  `minmax()` 里的一头) 自己在 0.5 处翻 (`add` / `accumulate` 取关键帧的), 别的轨道照插, 所以整个属性算能插值、过渡会开始; 线名整个跟着翻
  (进度 0.5 之前用起值的, 之后用终值的, `add` 取关键帧的), 结构照那一边; `repeat(auto-fill/auto-fit)` 即使两边一样也离散 (WPT 要这样; 照规范的字面
  第一个参数相同就该能插). `subgrid`、`none` 对轨道列表离散. 能插的: 长度百分比、`fr`、`fit-content()` 和 `minmax()` 的两头, 都不小于 0.
  递归只到 `repeat()` 里一层 (解析不收嵌套的 `repeat()`), 结果不比输入长, 不用新上限.
  `grid-auto-columns/-rows` (规范: 长度一样时逐项 by computed value type) 要求每一项都能插, 有一项不能就整个离散: WPT 的 `grid-no-interpolation.html`
  要 `auto` → `123px` 不插值 (过渡不开始), 三家都过, Firefox 是把这两个属性整个当离散的. 这两个属性只有单元测试和这一条 WPT.
  裁判里 `grid-template-*` 读的是排版后的值 (不判), 验证是本地临时让裁判照计算值比 (不提交): 这两个属性的 3200 个子测试 (含 `grid-lanes/`) 全过.
  `counter-reset` / `counter-increment` / `counter-set` 还是离散: webref (css-lists-3) 写 by computed value type, 但 WPT 的
  `css-lists-no-interpolation.html` 要 `add 5` → `add 123` 不插值, 三家浏览器都过; `reversed(foo) 5` → `reversed(foo) 123` 也要不插值
  (Firefox 过, Chrome 和 Safari 不认 `reversed()`). Firefox 的属性表把三个计数器属性都当离散. 先跟浏览器.
- **自定义属性** (`src/values/animate/custom.rs`, 引擎里是 `sample_custom`): 关键帧照样走整个层叠, 所以注册了的属性的关键帧值是对着元素算好的计算值
  (`em`、`var()` 都已代进去, 存的是规范化的字符串). 没注册的和注册成 `*` 的离散 (0.5 处翻; 过渡只有 `allow-discrete` 时翻, 否则直接是终值, 照 css-transitions-2).
  注册了的照 css-properties-values-api-1「Animation behavior of custom properties」按语法插: 两边的计算值重新解析, 先找各自第一个匹配上的语法分支,
  两边要是同一个分支, 然后 `<length>`、`<length-percentage>` 用长度百分比的插值, `<number>`、`<percentage>`、`<angle>` (`deg`)、`<time>` (`s`) 不限范围,
  `<resolution>` (`dppx`) 不小于 0, `<integer>` 四舍五入, `<color>` 照上面的颜色; `+` / `#` 列表项数一样就逐项, 否则离散. `add` / `accumulate` 是逐项相加,
  合不了的照关键帧的值. 其余离散: 关键字分支、`<custom-ident>`、`<string>`、`<url>`、`<image>`、`<transform-function>` / `<transform-list>`.
  重新匹配语法的开销和插出来的长度有上限 (见 [stability.md](stability.md)「上限」), 超了离散. 两头的颜色里还留着 `currentcolor`
  (注册的初始值写了它, 计算值就是原文) 时对着元素的 `color` 解析. 结果写进元素自己的自定义属性表 (注册成不继承的写进 `custom_own`).
  CSS 动画里: 关键帧里的自定义属性和长写一样按出现它的关键帧分段 (`running.rs` 的 `apply_keyframes`, 值由 `custom_at` 照上面算), 每个元素的结果
  (后面的动画盖前面的) 做成一个只有自定义属性声明的块, 和动画的长写值一起进层叠 (`AnimationLayer::Both`): 块在动画那一级, 所以作者的 `--x` 被盖、
  `!important` 的不被盖, 同一个元素上 `var()` 引用它的属性和孩子继承的值都跟着变; 块存在状态的 `customs` 里, 过渡另算一次层叠时也带上.
  有自定义属性在动时不走每帧直接盖值的快路. 值是空的 (`--x:;`) 写成 `initial` (明确无效), 因为 `DeclarationBlock::set_property` 收到空串是删.
  WPT `keyframes-unrelated-custom-property`、`variable-animation-from-to` / `-to-only`、`revert-layer-011`、`revert-rule-keyframes` 的 `--x` 那条.
  过渡里: 只有 `transition-property` 点了名的自定义属性才过渡, `all` 不算 (同 Chrome 159); 没注册的和不能插值的要 `allow-discrete`. 每帧的值做成另一个块
  (`Animated::transitioned`), 放在最上面一级 (`LEVEL_TRANSITION`), 所以连 `!important` 的也盖. 正被动画写着的不开始. 孩子用了父亲正在过渡的值、
  自己又有过渡时, 每帧重新开始, Chrome 也是这样. `<transform-function>` 和 `<transform-list>` 照 `transform` 的规矩插值, `add` 时前者逐个函数相加, 后者接在后面.
- **每轮累加** (`TimingChange::accumulates`, 脚本的 `iterationComposite: accumulate`): 第 n 轮时, 每一头的值先加上 n 份这个属性最后一个关键帧的值, 再插值;
  n 份用倍增的办法加 (`animate.rs` 的 `repeated`). 不能相加的属性照旧.
- **`calc-size()` 和 `interpolate-size`** (`src/values/calc_size.rs`, `src/values/animate/sizing.rs`, css-sizing-4 第 7 节): 尺寸属性的
  `calc-size(基准, 计算式)` 计算值里留着基准和化简过的计算式 (`size` 是计算式里的一个长度节点), 排版时由宿主算 ([host-interface.md](host-interface.md)).
  插值: 两边有一个是 `calc-size()`, 或者 `interpolate-size: allow-keywords` 下一边是尺寸关键字、一边是长度百分比时, 关键字当 `calc-size(关键字, size)`,
  长度百分比当 `calc-size(any, 值)`; 两边先「为插值准备」(嵌套的基准摊平, 把里面的计算式代进 `size`; 长度基准换成 `any` 并代进去; 带百分比的基准换成
  `100%`, 百分比改写成 `size` 的倍数再代进去), 基准一样或有一边是 `any` 才能插, 计算式是 `a × (1 − p) + b × p` (`add` / `accumulate` 是 `a + b`),
  照计算值的规矩化简, 所以和期望里写的 `calc-size(auto, -6px + size * 1.3)` 读成计算值后一样. 不同的关键字之间还是离散. `interpolate-size` 取变化后的样式上的值
  (采样时取终值那一侧的样式, 跑着的动画取元素的样式). `flex-basis: content` 同样能升成 `calc-size(content, size)`.
- **缓动函数** (`src/values/easing.rs`, CSS 动画和过渡都用): `ComputedEasing::apply(输入进度, before 标志)` 照 css-easing-2 算输出进度,
  是纯函数. `linear` 原样; `ease` 这几个关键字是规范给的四个数的 `cubic-bezier()`. `cubic-bezier()` 在 0 到 1 里先用牛顿法解 x(t) = 输入
  (最多 8 步, 误差小于 1e-12 且 t 在 0 到 1 里才算解出), 不行就二分 (最多 64 步; x1、x2 在 0 到 1 里, x(t) 单调), 再算 y(t), y 可以出 0 到 1.
  输入在 0 到 1 之外时沿端点的切线外推. 切线取「端点和第一个跟它不重合的控制点」的连线: 规范写的是 x1 > 0 用 P1, 否则 x2 > 0 用 P2, 否则 0;
  但 x1 = 0、y1 ≠ 0 时真正的切线是竖的, 三家浏览器都返回 0 (1 那头同理返回 1), `cubic-bezier-timing-functions-output.html` 的四条就是测这个,
  所以照浏览器; P1、P2 都和 P0 重合 (`cubic-bezier(0, 0, 0, 0)`) 时切线是 P0→P3, 斜率 1, 规范写的是 0, 这里也照几何. `steps()` 照规范的六步
  (含 before 标志: 输入乘步数正好是整数时少一步; 输入 ≥ 0 时不低于 0; 输入 ≤ 1 时不超过跳数), 输入在 0 到 1 之外照样算. `linear()` 的控制点在算计算值时
  已经照规范补齐、改成不降 (`expand_stops`, 位置存的是百分数), 这里只求值: 正好落在点上时取最后一个那样的点 (before 标志在第一个点上取第一个),
  两头外的用最前两个 / 最后两个点外推, 这两个点位置一样时取端点的值. 输入是 NaN 时当 0, 结果是 NaN 时给 0, 无穷照 css-values-4 夹到最大的有限数.
  单元测试的数取自 WPT: `css/css-easing/cubic-bezier-timing-functions-output.html` (外推和竖直切线)、`step-timing-functions-output.html`
  (缓动套缓动, 输入出 0 到 1)、`step-jump-none.html`、`linear-timing-functions-output.html` (含和 `steps(5, jump-start)` 等价的那条)、
  `web-animations/timing-model/time-transformations/transformed-progress.html` (关键字的定义和 before 标志在步的边界上).
- **变换** (`src/values/animate/transforms.rs`): `translate`、`scale`、`rotate` 一边是 `none` 时换成单位值 (`0px`、`1`、`0deg`) 再插, 两边都是 `none`
  才是 `none`. `translate` 三个分量照长度百分比的规则插; `scale` 的 `add` 是相乘, `accumulate` 是 a + b − 1. `rotate`: 两边的轴 (归一化后) 相同、或有一边角度是 0 时
  只插角度, 用非 0 那边的轴 (都是 0 用 z 轴); 否则转成四元数做球面插值, 点积为负时先把一边取反走短的那条路 (规范的伪码没有这一步, `rotate-composition.html`
  里浏览器的结果是这样), `add` / `accumulate` 是四元数相乘. 结果的轴归一化, 只有一个分量不是 0 时照计算值的规则写成 `x` / `y` / `z`. `offset-rotate` 两边 `auto`
  一样才插 (`reverse` 在计算值里已经加成了 180°), `offset-distance` 是长度百分比.
- **`transform`** 照 css-transforms-2: 两个列表补到一样长 (短的那边补对面那个函数的单位函数, `none` 是空列表), 从头逐对比, 同名或同一个原语 (translate / scale /
  rotate3d / skew 这几族) 的照原语插 (两边都是 2D 函数时用 2D 原语); 第一对不配的, 两边剩下的各乘成一个矩阵做矩阵插值, 之后不再逐对. `perspective()` 插的是 1/d
  (`none` 是 0, 插出来 ≤ 0 是 `none`). 矩阵插值把矩阵分解成平移、缩放、斜切、透视、四元数, 各自线性插 (四元数用上面那个球面插值) 再合回去; 分解不了 (奇异、NaN)
  的这一对不能插值. 和规范文字不同的三处, 都照 WPT 的期望 (`transform-interpolation-005.html` 的矩阵在单元测试里逐个对过): 2D 矩阵也用 3D 的分解 (css-transforms-1
  的 2D 分解给不出 `matrix(1, 0, 0, 7, 0, 0)` → `matrix(7, 0, 1, 1, 0, 0)` 的期望); 四元数用 Shepperd 的取法 (规范的取法在转 180° 时丢掉轴分量之间的符号,
  `matrix(-1, 0.5, 2, 3, 4, 5)` 分解再合回不是原样); 合回时的旋转矩阵用标准式 (规范伪码里那个按它自己的列优先约定是转置, 合回来转向反了). `add` 是拼接;
  `accumulate` 和插值一样配对, 参数相加 (缩放 a + b − 1), 矩阵部分是分解后相加、四元数相乘.
- **等参考框的矩阵**: 要乘成矩阵的那部分里有带百分比的平移时, 样式阶段乘不出来, 结果是一个 `ComputedFunction::Mix` (两边剩下的列表、插值的进度或累加), 宿主调
  `ComputedTransform::to_matrix(宽, 高)` 时再乘、再插, 那时分解不了的照离散 (进度 < 0.5 取起点, 累加取后一个). 生成前先用 0×0 的框试分解一次, 不行的当不能插值.
  序列化是用 0×0 的框算出的 `matrix()` / `matrix3d()` (`getComputedStyle` 的 `transform` 本来就由宿主拿排版结果盖). `Mix` 会嵌套 (从插到一半的值再起过渡),
  层数和总函数数有上限, 超了当不能插值 ([stability.md](stability.md)「上限」).
- 变换这一组: `rotate` 和 `rotate3d()` 的轴是零向量时不能插值 (照离散). `transform` 的子测试裁判全都不判 (解析值要排版), 靠单元测试.

stylo 里的动画值是每帧做成声明块, 换进规则树的动画那一层, 整个元素重新层叠; 关键帧的值是建动画时算一次, 之后基础样式变了不更新.
acss 的关键帧值相对于当时的基础样式算 (`em`、`var()`、`inherit` 都要用它), 能直接盖的帧不层叠 (见「每帧的快路」).

### 跑着的 CSS 动画

`src/engine/running.rs`. 状态放在元素表旁边的表里 (`Engine.running`), 键是 (元素, 伪元素) (`running::Key`; 伪元素见下「伪元素」).

- **时钟**: 宿主 `set_time(毫秒)` 给文档时间轴的「现在」, `time()` 读回. 不是有限数、没变或比现在早的都不管: 文档时间轴只往前走, 和 HTML 里给动画帧的
  单调时钟一样; 倒回去会让已经跑完、丢掉了的过渡和动画状态对不上那个时刻, 所以不当成「跳到那个时刻」(测试 `the_timeline_does_not_go_back`).
  变了就把有动画状态的元素都标 `RESTYLE_ANIMATIONS`. acss 不读时钟.
  `needs_tick()`: 有没暂停、还没进结束阶段的动画或还没跑完的过渡时为真, 宿主据此出下一帧.
- **状态**: 元素算完普通样式 (基础样式, 可以来自层叠结果缓存) 之后看它的 `animation-name`: 名字有对得上的 `@keyframes` 的, 照名字找回上次的那个动画
  (保住开始时间), 新的从「现在」开始; 名字没了就停. `animation-*` 其余的列表照规范按下标循环取. `animation-play-state: paused` 时记下暂停的时刻,
  恢复时开始时间往后挪暂停的时长. 每个元素最多 `ANIMATIONS_PER_ELEMENT` (256) 个; 一个元素一次重算里采样动画的工作量也有上限 (`ANIMATION_WORK`,
  关键帧扫描和每次关键帧层叠都记账, 见 [stability.md](stability.md)「上限」), 用完了这一帧后面的动画不出值
  (测试 `many_animations_with_many_keyframes_stay_within_the_work_budget`). 一次重算结束时, 不在文档里或者没有样式 (自己或祖先 `display: none`) 的元素的状态丢掉.
  基础样式是 `display: none` 的元素不跑 CSS 动画.
- **时间线**: `animation-timeline` 是 `auto` 的那一项按文档时钟跑, `none` 的不跑. 别的 (`scroll()`、`view()`、带 `--` 的名字) 按滚动进度跑,
  进度由宿主每帧经 `timelines_changed` 给 ([host-interface.md](host-interface.md)「滚动和视图时间线」). 没有时间线或时间线不活跃时照
  css-animations-2 和 Web Animations, 当前时间未定: 不出值、不出事件, 元素用基础样式 (测试 `src/tests/timelines.rs`). 不能拿文档时钟代替
  (时长多半是 `auto`, 按文档时钟一开始就到了结尾).
  - 来源: `scroll(nearest)` 和 `view()` 沿包含块链往上找 (绝对定位的跳过不定位、不建包含块的祖先, 固定定位的只认建固定包含块的祖先).
    碰到的第一个滚动容器按自己的书写方向定下要的是横还是竖, 然后用第一个在这个方向上能滚的 (`overflow: clip scroll` 只滚一个方向); 都没有是根.
    两者书写方向不同时轴报成 `x` / `y`. `scroll(root)` 是根元素, `scroll(self)` 是元素自己. 滚动容器是 `overflow-x` / `-y` 有一个是 `hidden` / `scroll` / `auto`
    而且 `overflow` 对它起作用的元素: 行内盒、ruby 的盒、表格和它的行、行组、列 (`Display::can_scroll`)、`foreignObject` 以外的 SVG 元素都不是.
    根元素总是 (它滚视口); 根的 `overflow` 两个都是 `visible` / `clip` 时 `<body>` 的 `overflow` 归视口, `<body>` 不算.
  - 带 `--` 的名字从元素自己往上找: 哪个祖先的 `scroll-timeline-name` 或 `view-timeline-name` 有这个名字就用它 (同一个元素两个都有时滚动时间线优先,
    轴和 inset 按名字的下标取, 不够时用最后一个). 走到 `timeline-scope` 列了这个名字 (或 `all`) 的祖先, 或走到顶时, 在那下面找声明这个名字的元素,
    有几个时用文档里最后的那个; 不进同样列了这个名字的内层作用域, 所以作用域里的名字外面看不见, 别的名字全文档可见. 伪元素从它的元素开始找.
    找来源的每一步都在元素表里走, 步数以元素数为上限, 不递归.
  - 进度: 轴按滚动容器的书写方向换成横竖 (`block` 在竖排里是横的, `vertical-rl` 从右起; `inline` 在 `direction: rtl` 里从右起), 从起点那一边量.
    滚动时间线的范围是 0 到最大滚动位置, 最大是 0 时不活跃. 视图时间线按主体在滚动容器里的位置 (行内元素和 SVG 元素也能当主体, 位置由宿主答): inset 缩小滚动视口 (`auto` 取滚动容器那一边的
    `scroll-padding`, 百分比按滚动视口), `cover` 从主体刚露头到刚完全出去, `contain` 是完全在里面的那段 (主体比视口大时是盖满视口的那段),
    `entry` / `exit` 是两头, `entry-crossing` / `exit-crossing` 是主体越过视口尾 / 头的那段, `scroll` 是滚动容器从头到尾; 时间线的整段是 `cover`. `animation-range-start` / `-end`
    在这上面定出动画的那段: `normal` 是整段, 长度百分比从整段的起点量 (百分比按整段长), 范围名带偏移的按那个范围量 (滚动时间线没有范围名, 一律当整段).
  - 关键帧能写在有名字的范围里 (`entry 0%`、`exit -5%`, 偏移可以在 0% 到 100% 外): 按视图时间线把它换成动画那一段里的位置再排序, 结果记在动画上,
    范围变了才重算; 不按视图时间线走的动画没有这些帧 (`KeyframesRule::placed`).
  - 主体在 `position: sticky` 的盒子里 (或自己是) 时, 盒子的位置跟着滚动变. 宿主给没贴住时的位置, 和每一层粘住的盒子的 `StickyRoom`, 从外到里:
    滚动位置到 `until` 为止盒子往回挪 `back` (贴在尾边), 过了 `from` 往前挪 `on` (贴在头边), 中间在原位. 范围的起止由此解出来:
    起点取最早、终点取最晚能让主体到那条边的滚动位置, 所以贴住的时候进度照样往前走, 范围不抖.
  - 时间换成比例: 时长是 `auto` 时一次迭代占那段的 1/迭代次数 (`infinite` 时是 0), 延迟当 0; 脚本给的百分比延迟 (`TimingChange::delay_part`、`end_delay_part`) 直接占那段的一部分, 其余的再照这里分; 时长是时间时把「延迟 + 时长 × 次数 + 结束延迟」缩放成那段的长度
    (总长不是正的有限数时都当 0). 本地时间是滚动位置减去那段的起点, 之后照下面「时间到进度」. 滚动容器在头或尾时阶段的边界算进行中
    (Web Animations 2 的 progress timeline boundary; `cover` 在滚到一半时结束的不算), 没有 `fill` 的动画也停在最后一个关键帧. `animation-play-state: paused` 时留住暂停那一刻在那段里的比例.
    事件照常出, 经过的秒数按缩放换回动画自己的时间 (`auto` 时长时是 0).
  - 时间线换了时动画不重新开始, 照 css-animations-2 和 Chrome: 从滚动换到文档时钟的保住进度, 从文档时钟换到滚动的重新跟着范围走, 暂停的保住进度.
    `animation-timeline: none` 一开始就有的停在 0; 本来有时间线、后来变成 `none` 的没有当前时间.
  - 位置一帧量一次: 帧开头只给已经有位置的动画重新采样 (`placed_timelines_changed`), 新出现的等这一帧排完版 (`timelines_changed`) 才有位置,
    在那之前没有当前时间. 脚本在一个任务里强制重算不挪动它们.
  - 按滚动走的动画跑到头也还作数 (时间线能倒着走): 照样出值, `animations()` 也列着.
  - 按滚动跑的动画不要下一帧 (`needs_tick` 不算它们), `set_time` 也不标只有这种动画的元素.
- **时间到进度**: 照 Web Animations 的时间模型: 本地时间 = 现在 (暂停了就是暂停时刻) − 开始时间; 延迟、阶段 (之前 / 进行中 / 之后)、
  `animation-fill-mode`、迭代次数 (含 `infinite` 和 0)、时长 0、方向 (`alternate` 按迭代奇偶) 算出迭代内进度. CSS 动画整体的缓动是线性的,
  缓动用在关键帧之间: 每个属性只看声明了它的关键帧 (属性各自的关键帧), 缺 0% / 100% 的补成元素现在的值 (中性), 进度落在哪一段就用那一段起点关键帧的
  `animation-timing-function` (没写就用元素的), 「之前」阶段给缓动的 before flag. 进度在 0 以下 / 1 以上用头两个 / 末两个关键帧外推.
- **值**: 每段两头的关键帧样式走层叠 (`AnimationLayer::Declarations`, 同一次里按关键帧记住), 合成 (`animation-composition` 或关键帧自己的) 后,
  用和 `sample_animation` 同一个 `blend` 按属性插值或离散翻转; 几个动画按 `animation-name` 的顺序, 后面的盖前面的; 合成 (`add` / `accumulate`) 和缺的 0% / 100% 的
  下层是前面动画的结果, 没有就是基础样式 (`Stack`). 最后用 `AnimationLayer::Computed` 把动画值放进层叠再算一次元素, 孩子照遍历的规则跟着算 (测试 `running_animations`).
  这样重新层叠出来的样式只记得赢了的声明用到了什么 (`ComputedStyle::uses`: 兄弟个数、视口、字号…), 被动画或过渡盖掉的基础值和关键帧值用到的会丢,
  之后兄弟增删这类改动就不标这个元素, 改之后的样式也就不跟着变; 所以最后的样式的 `uses` 并上基础样式和这次算过的关键帧样式的
  (测试 `a_transitioning_element_still_follows_what_its_values_use`).
- **CSS 过渡** (同一个文件): 元素的「改之前的样式」是它上次存的样式 (含当时的动画和过渡值); 整页重算会先清掉所有样式, 所以之前先把所有元素的旧样式
  另存一份 (`before_change`, 这次重算完丢掉; 改的时候才写上过渡的元素也要它).
  - 规范说改前改后的样式里的动画都「更新到现在的时刻」. 按元素、按值来定, 不看这次重算是怎么引起的:
    每个元素记一个集合 (`derived`): 自己的 CSS 动画和过渡这次给了值的长写, 加上父元素集合里、自己原样继承过来 (能继承, 值和父的一样) 的长写. 这些长写不开始过渡, 下一条说的除外.
  - 改之后的样式从父元素改之后的样式继承, 不是父元素正在过渡的值. 所以声明了过渡的元素, 继承来的长写是哪个祖先在过渡, 就拿那个过渡的终值当自己改之后的值
    (`led_by_transitions` 沿祖先找, 祖先自己的 CSS 动画给了值的不算, `Led::settle` 把终值写进去), 用自己的时长、延迟和缓动过渡过去, 不跟着祖先的中间值走 (Chrome 159 如此, 伪元素也是).
    过渡比祖先先完的, 剩下的时间跟着祖先的中间值, 不再开始一次: 有这种长写的元素没有动画也留着状态, 里面有它改之后的样式. 祖先过渡到一半才写上 `transition` 或才放进来的元素跟着祖先走.
    祖先的过渡开始那一刻值还没变, 孩子也要重算 (`Engine::leads`, `Force::Led` 沿着继承它的元素往下传). 自定义属性和非继承属性上写的 `inherit` 不这样 (前者同 Chrome). 测试
    `what_inherits_from_a_transition_goes_to_its_end_in_its_own_time`、`what_comes_to_a_transition_or_is_told_of_one_midway_follows_it`.
    正在跑的过渡被打断或反向时, 新过渡的起值是旧过渡在「现在」的值 (不是上次存的值).
  - 没有正在跑的过渡的长写, 只有「改之后的样式」比上次重算时的「改之后的样式」变了才开始过渡 (有动画状态的元素在状态里记上次的改之后的样式, 没有的就是上次存的样式).
    不然跟着自己正在过渡的字号走的值 (`width: calc(1em + 1px)`) 在下一次重算时, 改之前 (按过渡中的字号算的) 和改之后 (按目标字号算的) 不一样, 会再起一个过渡,
    起在哪一次重算又看重算是怎么来的 (测试 `values_that_follow_a_transitioning_font_size_start_no_transition_later`). 测试
    `inherited_animated_values_start_no_transitions_whatever_else_changes` (120 帧, 每帧另一个元素改 class / 整页重算, 孩子的颜色一直跟着动画)、
    `a_reversal_in_the_same_frame_as_a_tick_starts_from_the_value_now`.
  - 「改之后的样式」是这次的基础样式加 CSS 动画、不加过渡. 对 `transition-property` 列出的每个长写 (`all` 是所有能动画的; 同一属性写了几次以最后一次为准;
    参数按下标循环取): 已有过渡的终值和新的一样就留着; 时长加延迟不大于 0、前后值一样、或者插不了值又没有 `allow-discrete` (`visibility` 有一边可见算能插)
    的不开始; 新目标等于正在跑的那个的「反向调整后的起值」时照规范缩短 (缩短系数、时长乘系数、负延迟乘系数). 列表里没了的属性取消. 时长是 0 而有延迟的 (`visibility 0s 0.3s`), 延迟里一直是前值.
    没有「改之前的样式」(第一次有样式) 时从起始样式开始 (见下), 没有起始样式就取消所有过渡. 每个元素最多 `TRANSITIONS_PER_ELEMENT` (1024) 个.
  - 采样: 起点之前给起值 (缓动带 before flag), 到了时长就结束 (值就是改之后的样式). 过渡值用同一个 `blend`, 放进层叠时盖 `!important`
    (`cascade::Animated` 的 `over_important` 集合); 这次层叠要连 CSS 动画出了值的那些属性一起放 (动画层在 `!important` 之下), 不然重新层叠会把动画值丢掉
    (测试 `a_running_transition_keeps_the_css_animation_values`).
  - 起始样式 (`starting_style`): 元素没有「改之前的样式」、声明了过渡、又有 `@starting-style` 规则时, 带上这些规则把它再层叠一遍 (不走命中列表的共用和
    动画), 当作「改之前的样式」. 起始样式是 `display: none` 的不过渡. 它继承父元素「改之后的样式」, 不是父元素正在过渡的值: `after_change_style` 沿祖先往上,
    到第一个值里没有动画和过渡的为止, 再往下逐个不带过渡地算, 结果在这一次重算里留着 (`Engine::after_change`), 同一个父元素下的许多元素只算一次. 测试在 `tests/starting.rs`.
  - 容器查询要等布局才知道尺寸, 所以一次样式变化可能重算几轮 (`containers_changed` 之后的那次重算是同一次变化, `Engine::settling`). 第一轮才有样式的元素
    (`Engine::fresh`, 只在页面用到容器查询时记) 在后几轮里仍然没有「改之前的样式」: 前一轮给它开的过渡连同排着的事件一起丢掉, 起始样式按新尺寸重算.
    不然页面一打开, 容器里的元素就会从「还不知道尺寸时的样式」过渡过来.
  - 「不在渲染」照 css-transitions-2 (HTML 的 being rendered, 这里按 `display: none` 算: 自己最后的样式是 `none`, 或者祖先是 `none` 所以没有样式):
    上次不在渲染的元素没有「改之前的样式」, 刚显示出来只从 `@starting-style` 给的起始样式过渡; 这次改之后的样式是 `display: none`、
    又没有还没跑完的 `display` 过渡撑着的, 不开始过渡, 正在跑的都取消 (出 `transitioncancel`, 这次才建的不出 `transitionrun`); `display` 带 `allow-discrete`
    的过渡跑完之前元素还显示, 别的过渡 (淡出的 `opacity`) 照跑, 跑完那次元素不在渲染. 祖先变成 `none` 时孩子没了样式, 状态在重算结束时丢掉, 也出
    `transitioncancel`. `display: contents` 算在渲染 (它自己没有盒, HTML 的字面定义算「把渲染交给孩子」, 但它的值照样继承给孩子, 所以照常过渡;
    浏览器在这点上怎么做还没核对). 测试 `elements_that_are_not_rendered_do_not_transition` (WPT `non-rendered-element-001.html` 的四条)、
    `a_display_transition_keeps_the_fade_out_running`、`hidden_ancestors_and_display_contents`、`display_none_waits_for_the_end_of_an_allow_discrete_transition`.
- **事件** (`take_events()` 取走, `AnimationEvent { node, pseudo, animation, kind, name, elapsed, at }`, `name` 是共享的 `Arc<str>` (同一个动画的事件不各拷一份名字),
  `elapsed` 是秒): 每个动画 / 过渡记住上次采样时的阶段 (和迭代), 这次的阶段变了就照 css-animations-1 / css-transitions-1 的表出事件:
  动画 之前 → 进行中 `animationstart`, 跳过进行中直接到之后 start + end, 进行中迭代变了 `animationiteration` (一次采样最多一个), 进行中 → 之后 `animationend`,
  反着走的也照表; 名字没了、元素 `display: none`、离开文档时, 还在之前 / 进行中的出 `animationcancel` (`elapsed` 是取消那一刻的活动时间, 照 css-animations-1, 由动画上次采样时的延迟和活动时长、现在 (暂停了就是暂停时刻) 算出 (WPT `css/css-animations/event-dispatch.tentative.html` 的 cancel 几条也这样要求); Chrome 在负延迟时给的值和规范不一致, 还没弄清它怎么算; 只有 CSS 动画、
  没有过渡的元素也一样, 测试 `an_animation_alone_is_cancelled_when_its_element_stops_being_rendered`). 过渡: 建出来就 `transitionrun`, 过了延迟
  `transitionstart`, 到时长 `transitionend`, 被取消或被新的过渡顶掉 `transitioncancel`. `run` / `start` 的 `elapsed` 是 max(min(−延迟, 时长), 0),
  `end` 是时长. `elapsed` 照 Chrome 在秒上算 (第 n 次迭代是 n × 时长秒数, 结束是时长秒数 × 次数), 时间按写的数存 f64 (测试
  `elapsed_times_are_the_written_seconds_in_double_precision`). `take_events()` 把队列按预定时间 `at` (scheduled event time: 动画是开始时间 + 延迟 + 经过时间,
  过渡的 run 和 cancel、动画的 cancel 是出事件的那次重算的「现在」, 过渡的 start / end 是起点 + 经过时间; 往回跳的是「现在」; 同一个动画的不早于它上一个事件) 排, 同一时刻过渡在动画之前, 再按入队的顺序 (树的顺序),
  照 css-animations-2 / css-transitions-2 的事件派发 (测试 `events_come_out_by_scheduled_time_with_transitions_first`). 宿主把几次重算取走的攒在一起时用 `AnimationEvent::sort` 再排一次.
  队列最多 `ANIMATION_EVENTS` (4096) 个, 满了丢新的、记一条警告, 宿主取走后恢复 (测试 `animation_events`).
- **每帧的快路**: `set_time` 给有动画状态的元素标「只是时钟走了」(`RESTYLE_ANIMATIONS`). 遍历到一个只有这个标记、父也没逼它重算的元素时 (`Force::Animations`):
  - 基础样式用状态里存的上一次的 (`Running::base`), 不收集规则、不层叠. 别的改动 (DOM、表、父的值) 都会给它标「重算自己」或由父逼着重算, 那时照常算.
  - 关键帧样式按动画存着 (`CssAnimation::keyframe_styles`), 快路上直接用; 正常路上 (基础样式重算了) 先清掉再算. 工作量上限照旧按每次采样记账
    (缓存命中的也记), 所以超上限的情况和不走快路时一样. 每次采样后只留这次用到 (记了账) 的关键帧样式, 这一帧没采样的动画 (没在跑、或排在用完上限的
    那个后面) 整个清掉, 所以一个元素存着的关键帧样式不超过一次采样的上限能算的个数 ([stability.md](stability.md)「上限」的 `ANIMATION_WORK`, 约 256 个).
  - **直接盖**: 这一帧 CSS 动画动的长写都「能直接盖」, 并且都不在「有 `!important` 声明的长写」里时, 结果就是基础样式的副本写上动画值, 不再层叠.
    「有 `!important` 声明的长写」是上一次带动画值层叠时从命中的规则和内联样式里收的 (换成物理长写, 只多不少), 只在快路上用 (快路上命中的规则没变);
    不知道时 (正常路之后快路的第一帧没层叠过) 照常层叠并记下. 过渡: 过渡和 CSS 动画动的长写都「能直接盖」时也直接写, 正常路上也是 (过渡本来就盖
    `!important`, CSS 动画那部分已经是层叠过的结果, 被 `!important` 挡住的值在里面也是挡住后的值). 不能直接盖时, 动画值作为层叠里的一层参加 (见上「插值」).
    原生外观的复选框和单选钮上, 动的长写里有层叠后要重置的 (padding、边框颜色、圆角, 见 [cascade.md](cascade.md)「修正」) 时不直接盖: 重置盖住动画值,
    得走层叠 (`Engine::writes_directly`; 测试 `an_animated_box_of_a_native_control_stays_reset_on_every_frame`).
  - 「能直接盖」是属性表 (`properties/longhands.toml`) 的 `direct = true` (42 个: `opacity`、`transform`、`translate`、`rotate`、`scale`、`transform-origin`、
    `filter`、`backdrop-filter`、`background-color`、`background-position-x` / `-y`、`box-shadow`、`clip-path`、`offset-distance`、`offset-rotate`、
    `stroke-dashoffset` (继承的, 孩子照「孩子」那条重新层叠)、宽高和它们的最小最大值、四个外边距、四个内边距、`top` / `right` / `bottom` / `left`、
    四条边框颜色、四个圆角). 条件: 不先算 (`early`)、不是逻辑属性、按插值动画 (这三条 `build.rs` 查), 并且别的属性的计算和层叠后的修正都不读它
    (这条是人查的: 修正读的是 `display`、`position`、`float`、溢出、`outline-style` / `outline-color`、`text-align`、`justify-items`、伪元素的 `content`,
    源码里也没有别处读这 42 个的值). 颜色、字号、行高、书写方向这些不在里面, 动它们的帧照旧层叠.
  - 伪元素 (按伪元素逐个看): 元素上次不是 `display: none` 时, 上次没有的伪元素样式这次也没有, 不再收集规则 (命中的规则没变, 有没有伪元素也就不变;
    `*, ::before, ::after { … }` 这种表 (Tailwind) 不这样的话每帧每个动的元素多收集两次规则). 上次有的: 元素这一帧的样式和上次是同一个, 或者只有不继承的值变了
    而伪元素 (存着的最后样式, 并上了关键帧样式的 `uses`) 没用过父的不继承的值 (`Uses::PARENT_RESET`, 和下面「孩子」同一条规矩) 时, 自己有动画状态的伪元素
    用状态里的基础样式走元素那一套快路 (不层叠, 能直接盖就直接盖), 没有状态的直接留上次的样式; 否则照常层叠.
    自己没有动画状态、只有伪元素在动的元素被时钟标了时, 存着的样式就是它的基础样式, 不重算、不整理过渡, 只看它的伪元素.
  - 没有在跑的过渡、`transition-*` 也不会开始任何过渡 (按 `transition-property` 的下标循环取时长和延迟, 每一项加起来都不大于 0) 时不整理过渡
    (`declares_transitions`). 不然每帧要把初始值 `all` 展开成全部长写再逐个比新旧, 占动画帧的约 20%.
  - 关掉捷径 (`set_shortcuts(false)`, 模糊测试的参照) 时这些都不走. 模糊测试的动画词表有四条 `!important` 声明 (`opacity`、`width`、
    `margin-inline-start`、`background-color`), 让「`!important` 挡住动画」也在直接盖的路上被比; 词表还有 `opacity: inherit`、`width: inherit`、
    `justify-items: legacy right` / `center` (普通声明、动画声明和关键帧里都有), 管下面「孩子」那条. 拿故意改坏的版本试过裁判: 直接盖不看 `!important`
    在种子 1–8 里有 3 个报错, 孩子不看 `Uses::PARENT_RESET`、不比 `justify-items` 都在前三个种子里报错.
  - 另一个裁判在真实网页上: 忽略的测试 `animation_frames_match_full_restyles` (`tests/bench_restyle.rs`, 和基准同样的 `UA_SHEET`、`BENCH_PAGES`)
    对每页开两个引擎 (一个关掉捷径), 做同样的事: 500 个已有元素和 50 个新元素跑动画 20 帧 (动画元素里每三个有一个的 `::before` 也跑动画)、
    动画元素的父上加删内联样式、停掉一半、`body *` 的过渡开始、10 帧、反向、5 帧、跑完, 每一步比所有元素和伪元素的样式 (组和自定义属性表).
    五个冻结页都一样 (共比了 88.7 万次元素, 每次连三个伪元素); 孩子不看 `Uses::PARENT_RESET` 的坏版本在 Wikipedia 的过渡第 1 帧就报错 (`figcaption` 的背景).
- **孩子** (「遍历」表里「只有不继承的值变了」那一行): 元素的值变了, 但继承的组、`display` (孩子的 `ParentBox`)、`justify-items`
  (初始值 `legacy` 读父的值)、书写方向、有效缩放、自定义属性的表都没变时 (`only_reset_values_differ`), 孩子只有用过父的不继承的值的 (显式 `inherit` 了
  不继承的属性, 层叠时记 `Uses::PARENT_RESET`) 才重新层叠, 别的不动. 动 `transform`、`opacity` 的元素不每帧连带整棵子树.
  只有有孩子的元素才做这次比较 (比较继承的组和自定义属性表有开销, Tailwind 每个元素都有一张 `--tw-*` 的表, 叶子也比的话 Tailwind 上的这项开销是 +23%, 只比有孩子的是 +2.6% 到 +4%).
  关掉捷径时孩子全部重新层叠.
- **伪元素**: `::before` / `::after` 和元素一样跑 CSS 动画和过渡、出事件 (css-animations-1 / css-transitions-1 都写了伪元素; 事件带 `pseudoElement`).
  预先算伪元素样式 (`compute_pseudos`) 时, 层叠出来的就是伪元素的基础样式, 照元素的那一套 (`animate_style`, 键换成 (元素, 伪元素)) 盖动画值,
  存进元素的 `pseudo_styles`, 所以 `pseudo_style` / `pseudo_style_of` / `pseudo_computed_value` 读到的是动画后的值. 关键帧样式、过渡和「不能直接盖」时的层叠
  都对伪元素做 (父是元素自己这次的样式, 所以关键帧里的 `1em`、`100%`、`inherit` 照元素算, WPT `css-animations/inheritance-pseudo-element.html`).
  `::first-letter` 和 `::backdrop` 也这样; `::backdrop` 的样式只在元素的 `overlay` 是 `auto` 时算 (动画帧里 `overlay` 刚变成 `auto` 的也算), 宿主按它决定有没有衬底.
  元素一帧没有伪元素样式时直接跳过 (`compute_pseudos` 开头); `running` 和 `before_change` 用 `FastMap` (键是一两个字).
  - 改之前的样式是上次存的伪元素样式; 整页重算前和元素的一起另存 (`before_change` 的键也是 (元素, 伪元素)).
  - 「值因为从正在过渡的元素继承而变时不开始过渡」: 伪元素的父就是元素, 用元素这次记的 `derived` 和元素这次的样式比. 伪元素没有孩子, 自己不记 `derived`.
  - 不在渲染: 伪元素的 `content` 算出来是 `none` (`content: none`, 或者 `normal` 在 `::before` / `::after` 上算成 `none`) 和 `display: none` 一样算不在渲染:
    CSS 动画取消, 过渡取消、不开始, 这样的样式也不当改之前的样式 (WPT `css-transitions/non-rendered-element-002.html`). 看的是基础样式, 所以动画到
    `display: none` (填充 forwards) 的伪元素结束后状态还留着 (WPT `css-animations/display-none-dont-cancel-pseudo.tentative.html`). 伪元素不再生成
    (命中的规则里没有 `content` 了)、元素 `display: none` 或离开文档时, 重算结束时状态丢掉, 照元素的规矩出 cancel.
  - 事件: `AnimationEvent::pseudo` (元素自己的是 `None`), 宿主用 `Pseudo::selector()` (`"::before"`) 填 `event.pseudoElement`
    ([host-interface.md](host-interface.md)). 同一次重算里元素的事件在前, 然后 `::before`、`::after`; 重算结束时丢状态出的 cancel 顺序不定.
  - 上限: 每份状态各自按 `ANIMATIONS_PER_ELEMENT`、`TRANSITIONS_PER_ELEMENT`、`ANIMATION_WORK` 记 ([stability.md](stability.md)「上限」), 一个元素连同两个伪元素最多三倍.
  - 只做 `::before` / `::after`: `::selection` 也是预先算的, 但它只认少数属性 (css-pseudo-4), 不跑动画; `::marker` 是要的时候才算 (`pseudo_style_of`),
    不存样式, 也就没有状态 (「还没做」).
  - 测试 `pseudo_element_animations` (`src/tests.rs`: `::before` 上的动画按时钟采样、事件带伪元素; `::after` 上的过渡开始、run / start / end; 祖先改 `display`
    时伪元素的过渡 (WPT `pseudo-elements-002.html`); 元素过渡中的继承值不在伪元素上起过渡; `content: none`、删元素、`display: none` 取消;
    动画到 `display: none` 后留着; 快路上没变的伪元素样式原样留着).
- **模糊测试**: 增量重算的裁判 (`tests/fuzz_props/incremental.rs`) 有一半输入带动画 (`@keyframes`、`animation-*`、`transition-*`、拨钟, 也有 `::before` /
  `::after` 上的, 事件也比), 参照是收到同样调用和时间、每次都关掉捷径整页重算的第二个引擎, 见 [stability.md](stability.md)「模糊测试」.

### 脚本的动画

Web Animations 的 JS 接口 (`Animation`、`KeyframeEffect`、时间线、promise 和事件) 归宿主, acss 只管「这一刻这个元素是什么样」
(`src/engine/script.rs`, 调用见 [host-interface.md](host-interface.md)「脚本的动画」). 时间模型是同一份 (`src/engine/timing.rs`), CSS 动画、过渡和脚本的动画都用.

- **按滚动走的** (`set_animation` 的 `ScrollDrive`): 时间线是写明的滚动容器或主体 (`ScrollTimeline`), 时间都是整段的百分比 (`start` 和 `hold` 也是), 上面「时间换成比例」同样管它.
  `aligned` 是开始时间还没定: 跟着范围的起点走 (速度是负的时跟终点), 给过 `start` 或 `hold` 就不再跟, `align_playback` 再让它跟. 滚动只动引擎这一边, 不等页面线程;
  脚本要看位置时用 `scroll_progress` 自己量, 和引擎用的是同一份几何.
- **播放状态** `Playback { start, hold, rate }` 就是 Web Animations 的 start time、hold time 和 playback rate: 有 `hold` 时停在那里, 否则本地时间 =
  (现在 − `start`) × `rate`, 两个都没有是 idle (没有效果). CSS 动画和过渡的开始、`animation-play-state` 的暂停和恢复也写在这里面.
- **脚本建的动画**在 `Engine.scripted`, 键同样是 (元素, 伪元素), 按 id 排 (id 只涨, 就是合成顺序里的「建立的先后」). 每帧由 acss 自己按时钟采样,
  页面线程停住也照走. 效果有没有结束、`finished`、`onfinish` 由宿主按同样的公式算, acss 不通知. 离开文档的元素的留着 (宿主删), 再进来接着放.
- **层次**: 基础样式 → CSS 动画 → 脚本的动画 → 过渡. 前两层在 `!important` 之下, 过渡在上. 每一层的下层是前面各层的结果. 过渡开始不开始看「改之后的样式」,
  其中脚本动画给了值的长写不开始过渡, 脚本动画刚撤掉的那次也不.
- **脚本接管 CSS 动画**: `set_playback` 的 `own_play_state` 为真以后不再跟 `animation-play-state`; `change_timing` 改过的项 (`Overrides`) 盖住对应的 `animation-*`;
  `change_keyframes` 给过关键帧以后不再跟 `@keyframes`. 名字从 `animation-name` 里没了照旧取消.
- **关键帧**: 脚本的关键帧照原样排, 同一个位置的几帧不合并 (0.5 处的前后两帧是跳变); `@keyframes` 里同一位置、同一缓动、同一合成的合成一帧, 排在先出现的那一处; 位置写在有名字的范围里的排在后出现的那一处 (和 Chrome 一样).
  读 CSS 动画的关键帧 (`animation_keyframes`) 时照 css-animations-2 补 0% 和 100%.
  值是把这一帧的声明当动画层算一遍样式得来的计算值 (`em` 按这一帧自己的 `font-size`, `inherit` 看父元素此刻的样式, 伪元素看宿主的), 所以每次读都重算, 跟着样式变.
  缺的属性用没有动画时的值, 并进同一位置上缓动和动画自己的一样、合成是 `replace` 的那一帧; 没有这样的帧才另加一帧, 合成写明 `replace` (Chrome 159 同).
  自定义属性不列 (Chrome 159 同); 选择器有几个偏移的块只算一遍.
- **读值**: `animated_values` 给「这个动画和它下面的各层」在元素上的计算值, `commitStyles()` 用; 不动任何状态. `animated_properties` 是它的关键帧设了哪些长写
  (逻辑的换成物理的) 和自定义属性, 判断「被后面的动画完全盖住」(自动移除) 用.
- 颜色的 `add` 按预乘相加, 中间不夹到 [0, 1]. 给进来的时间是有限的任意数, 比较和截断都写成遇到 NaN 也不 panic 的样子 (测试 `extreme_numbers_are_taken`).

## 影响范围

新旧计算值比较的结果, 告诉宿主要重做到哪一步. 一个级别盖住后面的:

| 级别 | 宿主要做的 |
| --- | --- |
| 重建盒 | 盒树这一块重建 (`display`、`position`、`float`、`content`…) |
| 排版 | 重新排版 |
| 溢出 | 重算滚动范围和变换 |
| 层叠上下文 | 重建绘制顺序 |
| 重画 | 只重画 |
| 无 | 不用做 (比如只有 `cursor` 变了) |

每个属性属于哪一级写在属性表里. 比较是生成的 (`Groups::max_affects`): 先比各组的指针, 不一样的组再逐个属性比, 取最高的级别. 第一次有样式的元素是「重建盒」.
另外几条:

- 只有有效缩放变了 (祖先的 `zoom` 变了, 自己的值都没变) 至少是「排版」: 排版用的长度是计算值乘有效缩放.
- 元素开始或不再给定位的后代当包含块 (`transform`、`offset-path`、`filter`、`perspective`、`transform-style`、`will-change` 这类从初始值变成别的或反过来,
  `ComputedStyle::establishes_fixed_containing_block` / `establishes_absolute_containing_block`) 至少是「排版」(WPT `transform-containing-block-dynamic-1a.html`).
  `transform` 这类本身是「层叠上下文」, 包含块变了的那种情况升成「排版」.
- 块化之前的 `display` (`ComputedStyle::original_display`, 绝对定位、浮动、弹性和网格的项、根元素的 `display` 在计算值里都块化了) 变了是「重建盒」:
  绝对定位的元素的静态位置看它原来是行内的还是块的 (WPT `position-absolute-dynamic-static-position-inline.html`).
- `overflow-x` / `-y` / `-block` / `-inline`、`overflow-wrap`、`will-change` 是「排版」: 滚动容器、断行、包含块都改排版 (Gecko 的属性表和 stylo 也都当排版).
- 作者有没有设背景或边框变了 (`has_author_background` / `has_author_border`, 值可以都没变) 至少是「重画」: 控件在原生的框和 CSS 的边框之间换.
  外边距是不是作者的变了 (`author_margins`) 是「排版」.
- 用的配色方案 (`uses_dark_scheme`) 变了至少是「重画」: 控件按它画, 值可以都没变.
- 自定义属性自己变了不算影响, 用到它的属性变了自然会算进去.

清单 (`take_changes`, [host-interface.md](host-interface.md)「重算和读样式」) 每个变了的元素一项, `::before` / `::after` 各另一项. 裁判是模糊测试 `incremental`:
每次重算后取清单, 元素的那几项必须正好是这次计算值变了的元素 (和重算前存的比), 级别不低于变了的长写里最高的那级, 有效缩放变了时不低于「排版」,
包含块变了时不低于「排版」, 之前没有样式的是「重建盒」.

宿主更细的判断 (比如 blitz-dom 里字体的任何属性变了都重建行内排版) 用改动清单里的新旧样式自己做 ([host-interface.md](host-interface.md)「重算和读样式」).

## 还没做

设计里有、代码里还没有的, 和已知的缺口:

- **失效**
  - 快照: 宿主通知时记下元素改之前的样子 (旧的状态位、class、id、被选择器用到的属性), 好问「改之前这条选择器匹配吗」, 改前改后都不匹配的依赖直接跳过.
    现在只拿元素现在的样子比「别的要求」.
  - `@keyframes` 变了, 用了这个名字的元素只换动画值; 现在这些元素整个重新层叠 (只有它们). 改 `@keyframes` 里面 (CSSOM) 还会丢掉规则索引, 下次重建.
  - 环境变了按 `ComputedStyle::uses` 只重算用到的元素 (根字号、字体度量、配色方案让根「重新层叠子树」); 现在视口大小以外的设备项一变就整页重算 (视口大小见「环境变了」).
    字体装好了、`@font-face` 变了都没有通知 (设计里是让用了字体度量单位的元素重新层叠).
  - 够到锚的子树外面的 `:has()` 精确失效 (像 Blink 那样给这种参数另建失效表); 现在整页重算.
  - `:nth-child(… of S)` 的下标没有缓存: 标了一串兄弟以后每个兄弟各数一遍, 一串 n 个是 O(n²) 次匹配 `S`.
- **滚动和视图时间线**: `::before` / `::after` 上的视图时间线用它的元素的盒子; 右到左内容的滚动位置照宿主从左量起 (CSSOM 的负数 `scrollLeft` 由宿主换);
  时间线的名字不分影子树 (`:host`、`::slotted` 里声明的名字全文档可见).
- **遍历**: 设计里是无栈 (靠元素表的链接), 走的时候维护祖先过滤 (进一个元素把它的哈希加进去, 出来时减掉); 现在用栈,
  祖先过滤在匹配时按元素现建 ([cascade.md](cascade.md)「缓存」).
- **动画**
  - 「有 `!important` 声明的长写」在正常路上还不知道, 所以 CSS 动画在正常路上 (比如开始的那一帧) 照旧层叠.
  - `::marker` 的动画.
  - 脚本的动画: 被改了关键帧的过渡反向时按原来的两端算; 模糊测试还不出脚本的动画.

## 数字

和 stylo 比的数都是对着 stylo 还在 blitz 里时的构建量的 (stylo 0.22.0, servo 模式), 是设计的证据.

**测法.** 测试机 B (16 线程), 单线程钉在一个核上 (`taskset -c 6`); stylo 一侧是 blitz `70f353da2` 加对比用的测试 (`scripts/bench/blitz-restyle-bench.patch`,
默认 `StyleThreading::Sequential`), 两边都是默认的 release 配置. 同一份 HTML 两边都用 html5ever 解析, UA 表都是 blitz 的 `default.css`, 视口 800×600.

- **页**: 合成页 (`scripts/bench/synthetic.py` 生成, 3605 个元素: 600 个 `<li>` 在一个 `<ul>` 里, 加 600 个 `<div>`) 和页面集 B 冻结的 Wikipedia (6503)、
  Stripe (3025)、Tailwind (2202)、MDN (5052, 显示的只有 355). 每页两边先打印 `META` 行 (元素数、表数、挑中的元素和标签), 一致才算; `PROBE` 行确认插的规则生效了.
- **操作**: (a) 往最后一张 `<style>` 插一条什么都不命中的规则; (b) 插一条命中「个数最接近 600 的标签」的规则 (`outline-color`, 合成页 `div` 600 个,
  Wikipedia `li` 754、Stripe `path` 390、Tailwind `span` 575、MDN `span` 324), 读回一个元素的值确认生效. stylo 用 `insertRule`; acss 测三种: CSSOM 的
  `insert_rule` 插在最后一张表末尾 (和 stylo 是同一个操作)、加一张一条规则的表 (`add_sheet`)、给那张表换上追加了一条的文字 (`set_sheet_text`, 要重新分词整张表,
  不是 stylo 那一行的同类操作, 只留作参考); (c) 文档顺序后一半里第一个有 class 且有样式的元素, 把 class 清空 / 还原 (另测一个 `display: none` 里的);
  (d) 同一个元素 `:hover` 开 / 关; (e) 在它前面插入 / 删掉一棵 100 个元素的子树 (`div` 里 99 个 `span.x`, 建节点不计时); (f) 整页重算
  (stylo 给根 `restyle_subtree`, acss `rebuild` 后 `restyle`).
  动画 (时钟从 1000 ms 起每帧走 1000/60 ms, acss `set_time` 加 `restyle`, stylo `resolve_stylist(秒)`): (g) 页面自己的动画 (什么都不加, 只走时钟);
  (h) 在 `body` 末尾加 N 个空 `div` (N = 50、500), 每个跑 `transform` 加 `opacity` 的 1s linear infinite; (i) 同一个动画加到页面上已有的 N 个显示的元素上
  (`body` 里按文档顺序均匀取, MDN 只有 348 个), 这些元素带着自己的子树; (j) 加 `body * { transition: background-color 10s linear, opacity 10s linear }`,
  给 `body` 加 class 让 `body` 里所有元素开始过渡 (这一帧单独计, 「开始」), 之后每轮计 20 帧 (「每帧」), 每轮末去掉 class、拨过 11 s 让它跑完.
  两边都打印同一个元素在第 1、2、30 帧的 `opacity` 和挑中的元素, 一样才算; 断言这几帧的值在变, 免得量的是空转.
- **计时** = 改动的调用 + 样式那一步 (stylo `resolve_stylist`, 里面有它的失效和规则表重建; acss `restyle`, 它的标记在改动的调用里), 不含排版.
  每种 101 次 (先空跑 5 次), 两个方向分开计, 撤销不计时; 每页几个 acss 版本和 stylo 交替跑, 整套跑 3 遍, 取 3 遍中位数的中位数.
  stylo 每次采样前多跑了一遍不计时的排版, acss 没有, 这对 acss 有利, 比值在 0.8–1.0 的只算「没显出更快」.

**2026-11-21** (acss `dfd5fa6` 之后那批 22 个提交, 负载 1.0–1.2, 第一遍里最高 2.2; 跑之前过了 `animation_frames_match_full_restyles`). 单位 ms, `acss / stylo (倍数)`,
倍数大于 1 是 acss 慢:

| 操作 | 合成页 | Wikipedia | Stripe | Tailwind | MDN |
| --- | --- | --- | --- | --- | --- |
| (a) 插不命中的规则, acss `add_sheet` | 0.0016 / 0.0600 (0.03) | 0.0017 / 1.32 (0.00) | 0.0017 / 1.42 (0.00) | 0.0017 / 1.63 (0.00) | 0.0016 / 0.159 (0.01) |
| (a) 同上, acss `set_sheet_text` | 0.0219 / 0.0600 (0.36) | 0.0041 / 1.32 (0.00) | 0.257 / 1.42 (0.18) | 0.0242 / 1.63 (0.01) | 0.117 / 0.159 (0.73) |
| (b) 插命中约 600 个的规则, acss `add_sheet` | 0.764 / 0.955 (0.80) | 2.47 / 3.76 (0.66) | 1.60 / 4.45 (0.36) | 4.67 / 4.16 (1.12) | 0.0340 / 0.167 (0.20) |
| (b) 同上, acss `set_sheet_text` | 0.789 / 0.955 (0.83) | 2.48 / 3.76 (0.66) | 1.98 / 4.45 (0.45) | 4.72 / 4.16 (1.13) | 0.171 / 0.167 (1.03) |
| (c) 清空 class | 0.0088 / 0.0164 (0.54) | 0.0053 / 0.0213 (0.25) | 0.0321 / 0.357 (0.09) | 0.0445 / 4.34 (0.01) | 0.0038 / 0.0049 (0.78) |
| (c) 还原 class | 0.0092 / 0.0172 (0.53) | 0.0055 / 0.0214 (0.26) | 0.0329 / 0.357 (0.09) | 0.0450 / 4.34 (0.01) | 0.0041 / 0.0048 (0.85) |
| (c) 清空 class, `display: none` 里的元素 | — | 0.0003 / 0.0166 (0.02) | 0.0004 / 0.168 (0.00) | 0.0003 / 0.0315 (0.01) | 0.0004 / 0.0002 (2.00) |
| (d) `:hover` 开 | 0.0003 / 0.0108 (0.03) | 0.0005 / 0.0171 (0.03) | 0.0316 / 0.162 (0.20) | 0.0432 / 0.0578 (0.75) | 0.0004 / 0.0007 (0.57) |
| (d) `:hover` 关 | 0.0003 / 0.0108 (0.03) | 0.0005 / 0.0171 (0.03) | 0.0316 / 0.162 (0.19) | 0.0458 / 0.110 (0.42) | 0.0004 / 0.0007 (0.57) |
| (e) 插 100 个元素的子树 | 0.0695 / 0.105 (0.66) | 0.121 / 0.133 (0.91) | 0.128 / 0.445 (0.29) | 0.549 / 5.30 (0.10) | 0.0444 / 1.03 (0.04) |
| (e) 删掉它 | 0.0056 / 0.0151 (0.37) | 0.0081 / 0.0436 (0.19) | 0.0262 / 0.268 (0.10) | 0.343 / 0.866 (0.40) | 0.0026 / 0.0062 (0.42) |
| (f) 整页重算 | 2.33 / 2.33 (1.00) | 17.6 / 19.1 (0.92) | 21.4 / 36.2 (0.59) | 16.0 / 18.4 (0.87) | 1.20 / 1.20 (1.00) |
| (g) 页面自己的动画 | 0.0001 / 0.0002 (0.50) | 0.0020 / 0.0162 (0.12) | 0.0233 / 0.0917 (0.25) | 0.0018 / 0.0166 (0.11) | 0.0001 / 0.0002 (0.50) |
| (h) 50 个新元素 | 0.0752 / 0.359 (0.21) | 0.0690 / 0.199 (0.35) | 0.0932 / 0.414 (0.23) | 0.0706 / 0.353 (0.20) | 0.0663 / 0.249 (0.27) |
| (h) 500 个新元素 | 0.688 / 3.57 (0.19) | 0.644 / 1.91 (0.34) | 0.688 / 11.9 (0.06) | 0.664 / 3.44 (0.19) | 0.656 / 2.51 (0.26) |
| (i) 50 个已有元素 | 0.0850 / 0.953 (0.09) | 0.123 / 0.479 (0.26) | 0.112 / 0.999 (0.11) | 0.101 / 1.04 (0.10) | 0.126 / 0.573 (0.22) |
| (i) 500 个已有元素 | 0.745 / 5.09 (0.15) | 1.08 / 4.77 (0.23) | 1.00 / 8.88 (0.11) | 0.982 / 9.31 (0.11) | 1.00 / 2.60 (0.38) |
| (j) 过渡, 开始那一帧 | 28.2 / 40.6 (0.69) | 55.0 / 57.3 (0.96) | 39.1 / 112.7 (0.35) | 28.9 / 43.2 (0.67) | 2.68 / 3.70 (0.72) |
| (j) 过渡, 每帧 | 6.08 / 37.4 (0.16) | 14.7 / 112.7 (0.13) | 5.01 / 52.6 (0.10) | 4.31 / 38.3 (0.11) | 0.675 / 3.59 (0.19) |

这张表里大于 1 的几格, 后来的复测是这样:

- **2026-11-23 复测** (acss `ed88c8e`, 开始时负载 0.7, 加了 acss 一侧的 `insert_rule`, 和 stylo 是同一个操作): 同一个操作的 84 行里没有一行比 stylo 慢,
  只有 MDN `display: none` 里改 class 两边都是 0.0002 ms (精度以下持平). 插命中约 600 个的规则 Tailwind 0.73、Wikipedia 0.50、Stripe 0.24、MDN 0.22、合成页 0.65;
  整页重算 MDN 0.85、Tailwind 0.76、Wikipedia 0.89、Stripe 0.50、合成页 0.75. Tailwind 插规则靠的是追加规则时复用命中列表 ([cascade.md](cascade.md)「命中列表」);
  MDN 换表文字那一行 (1.03) 比的本来就不是同一个操作.
- 同一天前一轮 (`9eb4126`) 的动画: 过渡开始那一帧 MDN 0.67、Tailwind 0.61、Stripe 0.32, 过渡每帧 0.09–0.18.

**重算的元素数** (`restyle_stats`, 2026-11-19 / 11-20 的两轮, 括号里是 stylo 样式指针变了的): (b) 插命中约 600 个的规则 Wikipedia 582 (1282)、Tailwind 567 (577)、
MDN 2 (2), `outline-color` 不继承, 不连带孩子; (e) 插 / 删子树 Wikipedia 101 / 1 (5 / 1)、MDN 100 / 0 (353 / 0)、Stripe 105 / 5 (21 / 11); Stripe `:hover` 3 (11);
(i) 500 个已有元素每帧 500–562 (896–1340), 不连带动画元素的孩子; (j) 开始那一帧 Wikipedia 5533 (5533).

**只有 `::before` 在动的帧** (`BENCH_OPS=pseudo`, stylo 那边没有这项; 2026-11-20, 负载 1.3–5.1; 括号里是同一轮里同样的元素自己动): 50 个 合成页 0.078 (0.087) /
Wikipedia 0.089 (0.143) / Stripe 0.118 (0.133) / Tailwind 0.082 (0.188) / MDN 0.167 (0.194), 500 个 0.618 (0.736) / 0.682 (1.26) / 0.897 (1.12) / 0.639 (1.93) /
0.916 (1.08). 元素自己不动时不重算它、不连带孩子, 所以不比元素自己动贵.

**快哈希的进程种子** ([stability.md](stability.md)): 哈希从读进来的种子起算的开销, 合成页整页重算 2.03 → 2.10 ms、插规则 0.512 → 0.534, 别的页在 ±2% 里.

**跑法** (acss 一侧, 代码在仓库里): 忽略的测试 `tests/bench_restyle.rs` 的 `restyle_bench`, 打印 `META` / `PROBE` / `RESULT` 行. 页面集 B 的冻结页不进仓库.
UA 表用 blitz 的 `packages/blitz-dom/assets/default.css`.

```
# 每个要比的 acss 提交一个构建目录
CARGO_TARGET_DIR=<目录> cargo test --release --test bench_restyle --no-run
# 跑: 交替跑各个版本, 钉核, 记负载
UA_SHEET=<default.css> BENCH_PAGES="<a.html> <b.html>" BENCH_RUNS=101 taskset -c 6 <目录>/release/deps/bench_restyle-<hash> --ignored --nocapture --test-threads 1 restyle_bench
#   BENCH_OPS="full hover" 只跑列出的: class hidden hover rule-nothing rule-600 subtree full tick anim pseudo transition; 剖析时用
```

`scripts/bench/run.sh` (交替、钉核、记负载) 和 `scripts/bench/agg.py` (取中位数) 是为和 stylo 比写的: `run.sh` 每页都要跑 stylo 那一侧 (`BLITZ_TARGET`),
`agg.py` 只打印有 stylo 值的行, 现在 acss 版本之间比要照上面的命令自己交替跑.
