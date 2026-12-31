# 稳定性: 上限、出错怎么办、模糊测试

目标: 任何输入 (CSS 文字、DOM 改动的序列、设备参数) 都不崩、不卡、内存不无限涨. 崩分两种: panic 只结束这个 web, abort (栈溢出、内存耗尽) 带掉整个
运行时. 所以栈和内存比 panic 更要紧.

## lint 拦得住的和拦不住的

`Cargo.toml` 的 `[lints]` 拦: `unsafe`、`unwrap`、`expect`、`panic!`、`todo!`、`unimplemented!`、`unreachable!`、下标访问. 拦不住、要靠设计防的:

| 风险 | 做法 |
| --- | --- |
| 栈溢出 | 不按输入的深度递归: 遍历沿元素表的链接走或用显式栈 (堆上), 匹配 / `var()` 用显式栈 (堆上), 解析和 `calc()` 递归但嵌套有上限 (`PARSE_NESTING`). 新写的递归函数在评审里要说出它的深度上界是哪个常数 |
| 整数溢出、除零 | 计数和下标的运算用饱和或带检查的; 除法先判零. clippy 的 `arithmetic_side_effects` 没有常开, 要不要常开先打开试过再定 |
| `RefCell` 重复借用 | `Engine` 的方法拿 `&mut self`, 借给宿主的回调只拿宿主的 `&`. 内部的几处 `RefCell` (层叠里的解析缓存、`:nth-child()` 这类的缓存、问过的容器、`value_source` 的追踪) 只用 `try_borrow_mut`, 借不到时不 panic, 走退路 (不用缓存、不记) |
| 浮点 NaN / 无穷传给排版和绘制 | 计算值里不出现: NaN 算作 0, 无穷钳到最大的有限值, 在算出计算值的地方统一做 |
| 平方级以上的时间 | 匹配有步数预算 (见下「匹配的步数怎么数」); 别的几处见表下 |
| 内存一直涨 | 每张会涨的表有回收或上限, 见下「会涨的表」 |
| 依赖里的 panic | cssparser 是久经考验的分词器; 它的嵌套上限我们显式设 (`Parser::set_nested_block_limit`, 它的缺省是 75). 新依赖加之前看它的 panic 和 `unsafe` |

防平方级的几处 (每处有一个钉住它的测试). 说「线性」的测试用 `src/tests/growth.rs` 的 `assert_linear`: 同一件事在规模 n 和 4n 各跑一遍, 大的不许超过小的 8 倍
(线性约 4 倍, 平方级约 16 倍), 不写死秒数, 所以和机器快慢、调试还是发布构建无关. 量的是线程占的 CPU 时间 (`rustix`, 只在测试里依赖):
机器忙的时候墙上时间会把长的那次拉得更长, 倍数反而不准. 超了就再量, 两边各取最快的, 最多六轮. 有固定上限的用 `assert_within`, 也是取最快的一次:

- `&` 不展开. 例外: 依赖表给 `:has()` 记键时把参数里的 `&` 换成父选择器的键, 每个父规则在一张依赖表 (和每个 `:has()` 的那份) 里只展开一次, 按 `Nest` 的地址记着,
  所以是线性的; 判断 `:has()` 的参数离不离开锚的子树 (`reaches_outside_parent_in`) 时同样每个父规则只看一次. 测试 `nesting_selectors_in_has_expand_each_parent_once`:
  40 层、每层四个 `&` 的嵌套规则, 每个父规则不记着的话 60 秒建不完, 记着 0.06 秒.
- `:nth-child()` 的下标、`:lang()`、`:heading()` 的结果在一次重算 (或一次选择器 API 调用) 里有缓存 (`NthCache`).
- 经字体相对单位成的环 (`cascade::custom::unit_cycles`, [cascade.md](cascade.md)): 建图、找环上的点 (两遍可达性, 显式栈)、重解时查「这个名字在不在环上」(哈希集合)
  都是线性的. 测试 `a_long_font_size_cycle_through_custom_properties_stays_linear`: `font-size` 经 60000 个自定义属性的链到 `1em`, 不线性时 13 秒.
- 计算值时按量纲合并 `calc()` 的子树 (`calc::simplify_computed`) 在每一层对子树求一次量纲, 是「节点数 × 树深」, 节点数有上限 `CALC_NODES` (4096), 递归深度也拿它截.
- 失效的候选太多就退成整棵子树.
- 解析声明块时重复的属性 (`all` 一次展开成几百个长属性): 解析期用 `BlockBuilder` 只给旧位置打空, 读完一次压实, 是线性的 (每次从数组中间删掉旧的、
  整块重建索引的话是「重复次数 × 块大小」). 测试 `repeated_declarations_parse_in_linear_time`: `all: inherit; color: red; --x: 1` 重复 750 遍和 3000 遍
  (平方级时 3000 遍要 106.8 秒); 模糊测试找到的那个输入在 `tests/data/fuzz/incremental-repeated-declarations-timeout.bin`.

## 上限

初值. 每个值在模糊测试和页面集上验证过后可以调, 调的时候在提交正文写原因. 常量都在 `limits` 模块 (`src/limits.rs`), 下表每行写出常量名;
写「没有常量」的是由类型的宽度管着的. 「当无效」指照规范当这条声明 / 规则 / 值无效处理, 其余照常. 记不记日志见下「出错怎么办」.

| 什么 | 上限 | 超了怎么办 |
| --- | --- | --- |
| 解析时块的嵌套 (花括号、圆括号、函数; 规则的嵌套也在内; `PARSE_NESTING`, 传给 cssparser 的 `set_nested_block_limit`) | 64 层 | 这一块当解析失败 |
| 规则树的总深度: 表的顶层到最深的规则, `@import` 的每一层算一层, 和块的嵌套合在一起数 (`PARSE_NESTING`) | 64 | 进得了树的路只有三条, 都按剩下的预算解析: 整表解析 (64)、`insert_rule` (64 减插入位置的路径长, 用完了返回 `CssomError::Limit`)、`set_import_sheet` (64 减这条 `@import` 的路径长, 用完了当加载失败). 所以 `@import` 链 16 层、每层再嵌 60 层块, 总深度也到不了 64 以上 (单元测试 `deep_import_chains_with_deep_blocks_stay_within_one_nesting_budget`). 层叠的遍历 (`Walk::rules`) 和原子表的清扫 (`Stylist::atoms`) 另外自己数深度, 超过 64 不往下走, 防万一 |
| 一条 `@container` 里逗号分开的条件个数 (`PARSE_NESTING`); 求值时套着的 `@container` 层数 (同) | 64; 64 | 这条 `@container` 当无效; 更深的当不成立 |
| `@import` 的深度 (`IMPORT_DEPTH`) | 16; 链上已有的网址 (表自己的、上面每层 `@import` 的) 不列进 `pending_imports`, 环因此断开 | 更深的 / 成环的不列出、不加载, 这条 `@import` 不生效 |
| 每个文档的样式表数 (`SHEETS`) | 65,535 | 新的表不加: `add_sheet` 返回 `None` |
| 每个文档进规则索引的样式规则数, 共享的 UA 规则也算 (`RULES`); 每个文档的 `@keyframes` 数、`@position-try` 数 (同) | 1,048,576 | 超出的规则不进索引, 不生效 (CSSOM 里照样在); 超出的 `@keyframes`、`@position-try` 不生效 |
| 每个文档样式表源码的总字节 (`SHEET_BYTES`): `add_sheet` 记原文长度, `insert_rule` 和 `@import` 记加进来的; CSSOM 就地改 (`setProperty`、`cssText`、`selectorText`、`keyText`、`name`) 先按给的文字长度查放不放得下, 改完按规则序列化的前后差记账 | 256 MiB | `add_sheet` 返回 `None`、`set_sheet_text` 返回 `false`、`@import` 来的表当加载失败; CSSOM 的插入和就地改返回 `CssomError::Limit` |
| layer 名的个数 (`LAYERS`) | 65,535 | 不再建新的 layer, 超出的 layer 块里的规则算进它的父 layer |
| 进程共享的 UA 样式表里的 `@media` 块 (每块占一位, 位图是一个 `u64`, 没有常量; 见 [cascade.md](cascade.md)「UA 样式表」) | 64 | 不共享: 每个文档自己解析、自己建索引, 结果一样, 只是慢; 建 `Shared` 时记一条警告. UA 表里有 `@import`、`@media` 里有 `@property` / `@keyframes`、表数或字节超了上面每个文档的上限时也一样 |
| 进程里缓存的初始样式 (每个 `Device` 和标准字体族一份, `INITIAL_STYLES`) | 8 | 最早的那份丢掉, 再要时重算 (锁坏了照常用里面的数据, 不 panic) |
| 一次重算里记下的自定义属性表比较结果 (`CUSTOM_MAP_MEMO`, 每条是一对表的 `Arc` 和结果, 见 [incremental.md](incremental.md)「遍历」) | 1024 | 满了之后的比较照常做, 只是不再记 |
| 一条复杂选择器的组件数 (每个简单选择器算一个, `:is()` 这类里面的也算进外面那条; `SELECTOR_COMPONENTS`) | 8192 (WPT `css3-modsel-170b/c/d.xml` 一个复合选择器里有 2049 个, 浏览器都认. 匹配用显式的栈, 不随组件数递归; 每测一个组件记一步, 所以匹配的工作量不随这个上限变) | 这条规则当无效 |
| 选择器里函数的嵌套 (`:is()`、`:not()`、`:has()`…; `SELECTOR_NESTING`) | 16 层 | 这条规则当无效 |
| 一次选择器匹配的步数 (`MATCH_STEPS`; 怎么数见下「匹配的步数怎么数」) | 200,000 | 当不匹配, 记一条警告 |
| 一个元素收集规则时所有选择器匹配的总步数 (`ELEMENT_MATCH_STEPS`) | 20,000,000 | 之后的候选规则都当不匹配, 记一条警告 |
| 一个匹配上下文里 `:has()` 往里找的总步数 (`HAS_STEPS`; 收集规则时每个元素一个上下文, 选择器 API 和确认新样式表时每次调用一个) | 20,000,000 | 之后的 `:has()` 当不匹配, 记一条警告 |
| 长度的计算值, 在设备像素里 (`LENGTH`, Blink 的 `kMaxValueForCssLength` 33554429 在 f32 里; 除以 `Device::dppx` 是 CSS px) | ±33,554,428 | 饱和: `calc(infinity * 1px)`、`1e9px` 算成这个值 (`ComputedLp::saturated`, 在 `LengthPercentage::compute` 里). 排版的盒子因此不会大到 f32 装不下: 两条无穷的边框加起来曾是无穷大, 页面整个画不出来. WPT 只要求大于 1e6 |
| 特异性的每一位 (`u16`, 没有常量) | 65,535 | 饱和 |
| 一个声明块里的自定义属性数 (`BLOCK_CUSTOM_PROPERTIES`) | 65,535 | 超出的声明丢掉 |
| 每个文档的注册 (`REGISTRATIONS`): `@property` 和 `register_property` 各数各的 | 各 65,535 | 超出的 `@property` 不生效, `register_property` 返回 `RegisterError::TooMany` |
| 注册的语法字符串 (`SYNTAX_BYTES`、`SYNTAX_COMPONENTS`) | 4096 字节、64 项 | 这个注册无效 |
| 逗号分开的列表 (`BACKGROUND_LAYERS`): `background-*`、`mask-*`、`transition-*`、`animation-*` 这些按层的列表和简写的层数, `image-set()` 的选项数, `cross-fade()` 的图数 | 1024 | 这条声明当无效 |
| 一个渐变的色标和中间点数 (`GRADIENT_STOPS`) | 1024 | 这个渐变无效 |
| 一张样式表的 `@namespace` 前缀 (`NAMESPACES`) | 1024 | 超出的 `@namespace` 不生效 |
| `symbols()` 里的符号数 (`LIST_SYMBOLS`) | 1024 | 这个值无效 |
| `color-scheme` 的名字数 (`COLOR_SCHEMES`) | 1024 | 这条声明当无效 |
| `cursor` 的图数 (`CURSOR_IMAGES`) | 1024 | 这条声明当无效 |
| `stroke-dasharray` 的项数 (`DASHES`) | 1024 | 这条声明当无效 |
| `stroke-dasharray` 插值时重复到的项数 (两边项数的最小公倍数, `INTERPOLATED_DASHES`) | 1024 | 这一对不能插值, 按离散处理 |
| 间隔装饰列表 (`column-rule-*`、`row-rule-*`、`rule` 这些) 里的值的个数, `repeat()` 里的也算 (`GAP_LIST_VALUES`) | 1024 | 这条声明当无效 |
| 间隔装饰列表 `repeat()` 的次数 (`GAP_REPEAT`; acss 只在插值时展开, 展开后的长度受 `ANIMATED_LIST_ITEMS` 管; 上限也给按次数展开的使用方) | 10,000 | 钳到上限 (解析时的整数和算出来的 `calc()` 都钳) |
| 边框裁剪 (`border-*-clip`) 列表里的长度和 `fr` 的个数 (`BORDER_CLIP_VALUES`) | 1024 | 这条声明当无效 |
| `transform` 的函数个数 (`TRANSFORM_FUNCTIONS`) | 1024 | 这条声明当无效 |
| 动画算出的 `transform`: `add` 拼接后的函数个数 (`TRANSFORM_FUNCTIONS`); 等参考框的矩阵混合 (`ComputedFunction::Mix`) 的嵌套层数 (`TRANSFORM_MIX_DEPTH`) 和连同嵌套的函数总数 (`TRANSFORM_MIX_FUNCTIONS`) | 1024; 16 层; 4096 | 这一对值不能插值 (照离散处理) |
| `linear()` 缓动函数的点数 (`LINEAR_STOPS`) | 1024 | 这条声明当无效 |
| `box-shadow`、`text-shadow` 的阴影个数 (`SHADOWS`); `filter`、`backdrop-filter` 的函数个数 (`FILTERS`) | 各 1024 | 这条声明当无效 |
| 动画 `add` 把阴影列表、滤镜列表接起来后的个数 (`SHADOWS`、`FILTERS`) | 各 1024 | 合不了, 照关键帧的值 |
| `will-change` 的项数 (`WILL_CHANGE`) | 1024 | 这条声明当无效 |
| `position-try-fallbacks` (和简写 `position-try`) 的项数 (`POSITION_TRY_FALLBACKS`) | 1024 | 这条声明当无效 |
| 名字列表的项数 (`NAME_LIST`): `anchor-name`、`anchor-scope`、`timeline-scope`、`scroll-timeline-name` / `-axis`、`view-timeline-name` / `-axis` / `-inset`, 简写 `scroll-timeline`、`view-timeline` 的项数 | 1024 | 这条声明当无效 |
| `font-feature-settings`、`font-variation-settings` 的项数, `font-variant-alternates` 里的名字数 (`FONT_SETTINGS`) | 各 1024 | 这条声明当无效 |
| `content` 的项数 (替代文字另算, 也是 1024)、`quotes` 的对数、计数器属性里的计数器个数 (`CONTENT_ITEMS`) | 各 1024 | 这条声明当无效 |
| `d` 和 `path()` 的一条路径里的命令数 (`PATH_COMMANDS`; 地图、描图会把几十万个命令写在一条路径里) | 1,048,576 | 这条声明当无效 |
| `polygon()` 的点数, `shape()` 的命令数 (`SHAPE_ITEMS`) | 各 65,536 | 这条声明当无效 |
| 一个网格轨道列表的项数 (轨道、线名组、`repeat()` 里的都算)、`grid-template-areas` 的行数和格数 (`GRID_TRACKS`) | 4096 | 这条声明当无效 |
| 一组网格线名的个数 (`GRID_LINE_NAMES`) | 1024 | 这条声明当无效 |
| 网格 `repeat()` 的次数 (`GRID_REPEAT`) | 10,000 | 钳到上限 |
| 计数器写出来的字数 (`COUNTER_TEXT`; `symbolic` 和 `additive` 的字数随数值线性长, `pad` 由页面写) | 120 | 用 `fallback` 的样式写 |
| `@counter-style` 的 `extends` 和 `fallback` 链 (`COUNTER_STYLE_CHAIN`) | 256 | 到头用 `decimal` |
| 整数值 (`z-index`、`order`…; `i32`, 没有常量) | `i32` 的范围 | 饱和 |
| 一条 `@keyframes` 的关键帧数 (`KEYFRAMES`, 每个关键帧块的每个偏移算一个) | 4096 | 放不下的关键帧块忽略 (整块不要); CSSOM `appendRule` 返回 `CssomError::Limit` |
| `animation_keyframes` 一次给出的文字 (`KEYFRAMES_TEXT`) | 16 MB | 一帧都不给 |
| 一个关键帧块的选择器数 (`KEYFRAME_SELECTORS`) | 1024 | 这个关键帧块当无效 |
| `var()` 替换后一个值的长度 (`VAR_VALUE`) | 2 MiB | 这个值在计算时无效 |
| `attr()` 取到的属性值长度 (`VAR_VALUE`) | 2 MiB | 当属性不存在 (用后备或无效) |
| 宿主给的环境变量: 个数 (`ENVIRONMENT_VARIABLES`); 一个值的长度 (`VAR_VALUE`) | 256; 2 MiB | `set_environment` 不收, 返回 `false`, 原来的值不变 |
| 注册的自定义属性按类型算出的值 (`VAR_VALUE`; 匹配开销和算出的长度计入下面每元素的 `var()` 预算) | 单个 2 MiB | 这个属性在计算值时无效 (回到继承值或初始值) |
| 一个元素一次层叠里 `var()` 替换的总长度, 含按需求值时停下重来读过的字节 (`VAR_ELEMENT`); 按注册的语法查值的工作量 (值的长度 × 语法的项数)、`attr(… type(<语法>))` 的语法匹配、`if()` 读过的条件和比较也记在这里 | 16 MiB | 之后的替换都无效; 查不起的值在计算时无效 |
| 一条 `@function` 的参数个数 (`FUNCTION_PARAMETERS`); 规则体里连着写的一段声明的条数 (`FUNCTION_DECLARATIONS`) | 1024; 1024 | 这条规则当无效; 后面的声明忽略 |
| 函数调用、局部变量和默认值互相套着求值的深度 (`FUNCTION_NESTING`; 每进一层记 1 加上调用写在几层括号里) | 768 | 这个值在计算值时无效 |
| 一个元素上函数体里 `@container` 条件的求值步数: 和选择器匹配的步数一样数 (`ELEMENT_MATCH_STEPS`), 所有调用合在一起; 同一条条件只求一次 | 见「匹配」 | 之后的条件当不成立 |
| 找「经字体单位的环」时顺着函数体读过的声明和文字 (`FUNCTION_READING`, 一个元素每趟) | 1 Mi 步 | 剩下的引用当没有 (那个环认不出, 按普通值算) |
| 函数调用的次数: 每次记 `FUNCTION_CALL` 步加上函数体的块数和参数个数, 读过的声明和文字按长度记, 停下重来时外层整个值再记一遍, 都从 `VAR_ELEMENT` 里扣 | 256 步一次 | 之后的替换都无效 |
| 一个 `@container` 条件求值一次里样式查询读和替换的字节 (`STYLE_QUERY`; 每个节点另记 `STYLE_QUERY_STEP` 字节, 花掉的每这么多字节折成匹配的一步) | 1 MiB; 64 | 剩下的部分是「不知道」 |
| 注册的自定义属性插值时重新按语法匹配两头的开销 (值的长度 × 语法的项数, 两头相加; `VAR_ELEMENT`) | 16 MiB | 这一对不能插值, 按离散处理 |
| 注册的自定义属性插值出来的值的长度 (`VAR_VALUE`) | 2 MiB | 这一对不能插值, 按离散处理 |
| `var()` 替换出 `revert` / `revert-layer` 后重新挑声明的次数 (`VAR_REVERTS`) | 每个元素的每个属性 16 次 (自定义属性: 每个元素 16 轮) | 这个属性当 `unset` (自定义属性: 无效) |
| 一个元素一次层叠里重新挑声明扫过的声明数 (`VAR_REVERT_STEPS`) | 1,000,000 | 之后再要重新挑的属性当 `unset` |
| 有效缩放, 即一路上 `zoom` 的乘积 (`ZOOM_LEAST`、`ZOOM_MOST`; 和 Chrome 相同, 再乘长度时不会到无穷大) | 1e-6 到 1e6 | 取边上的值, 子元素从它往下乘 |
| 自定义属性的环 | 找到就是 | 环上的全部在计算时无效 (规范) |
| 一个 `calc()` 的节点数 (`CALC_NODES`) | 4096 | 这条声明当无效 |
| `calc-size()` 基准里套 `calc-size()` 的层数 (`CALC_SIZE_NESTING`) | 16 | 这条声明当无效 |
| 插值前把 `calc-size()` 的基准代进计算式 (`size` 每出现一次就复制一份基准) 和插值的结果: 节点数 (`CALC_NODES`)、树的深度 (`CALC_SIZE_DEPTH`) | 4096、256 | 先量再复制, 超了这一对不能插值 (当离散) |
| 一条声明里 `random()` 的个数 (`RANDOM_FUNCTIONS`; 解析时给每个 `random()` 补上 `ua-属性-序号` 这样的键, 文字会变长); 补完的文字长度 (`VAR_VALUE`, 自定义属性和 `if()` 的条件还不超过元素剩下的 `VAR_ELEMENT`, 补完的长度从里面扣, 放不下的扣 `VAR_VALUE`). 边补边算, 放不下就停, 不先分配 | 1024; 2 MiB | 这条声明当无效 |
| 一个颜色里还没算出来的插值, 或一个 `font-palette` 里的 `palette-mix()` (`COLOR_INTERPOLATIONS`; 有 `currentcolor` 的颜色插值后是一棵树, 动画叠动画会越长越大) | 64 | 这一对值不能插值, 当离散 |
| 插值时一个列表展开后的项数 (`ANIMATED_LIST_ITEMS`): 可重复列表补到两边项数的最小公倍数, 间隔装饰列表先展开整数次的 `repeat()` | 10,000 | 这一对值不能插值, 当离散 |
| 每个元素同时跑的 CSS 动画 (`ANIMATIONS_PER_ELEMENT`; 这一行和下面两行按动画状态算, 元素和它的 `::before`、`::after` 各一份, 所以一个元素连同伪元素最多三倍) | 256 | `animation-name` 里多出来的不跑 |
| 每个元素上脚本的动画 (`ANIMATIONS_PER_ELEMENT`, 同样按元素和伪元素各一份) | 256 | `set_animation` 返回假, 记一条警告 |
| 每个元素上 SVG 动画的效果 (`ANIMATIONS_PER_ELEMENT`; 每项按三次层叠加上合成的遍数记进 `ANIMATION_WORK`, 和这个元素的别的动画共用) | 256 | 多出来的不起作用, 记一条警告 |
| 每个元素同时跑的过渡 (`TRANSITIONS_PER_ELEMENT`) | 1024 | 多出来的不开始 |
| 一个元素一次重算里动画采样的工作量 (`ANIMATION_WORK`), 记账见表下 | 2^20 (约 256 次关键帧层叠) | 这一帧剩下的动画不出值 (状态照留), 记一条警告; 没采样的动画的缓存清掉 |
| 等宿主取走的动画 / 过渡事件 (`ANIMATION_EVENTS`) | 4096 | 丢新的, 记一条警告 (宿主取走之前只记一次) |
| 一次重算前攒着等确认的新样式表批次 (`PENDING_SHEET_CHANGES`) | 64 | 整页重算 |
| 新样式表在重算时确认的工作量: 有键的元素数 × 选择器数 (`CONFIRM_WORK`) | 200,000 | 不确认, 整棵树重算 |
| 一个元素上记的 `:has()` 锚 (`HAS_ANCHOR_LISTS`, 见 [incremental.md](incremental.md)「`:has()`」) | 64 | 先丢掉已经不在表里的, 还满就合成一笔「哪个都算」 (只会多标) |
| 插删一棵子树时, 为判断哪些 `:has()` 受影响去看这棵子树的元素总数 (`HAS_INVALIDATION_WORK`, 每次插删) | 65,536 | 用完之后剩下的 `:has()` 都当受影响 (只会多标) |
| 依赖表里一段选择器的「别的要求」(class / id / 标签的个数, `DEP_NEED_ITEMS`, 见 [incremental.md](incremental.md)「什么变了标什么」) | 32 | 后面的不记 (要求少了, 只会多标); 同样的一段只存一份 |
| 依赖表里一个键 (祖先 / 兄弟角色) 下不同的「别的要求」(`DEP_NEEDS_PER_KEY`) | 64 | 这个键退成「有就标」 |
| 一次重算前记下的「从哪开始走」的元素 (`MARKED_STARTS`, 见 [incremental.md](incremental.md)「从标了的元素开始」) | 128 | 不再记, 这次从文档元素走 |
| 一次重算前记下的「孩子还没标」的父元素 (`QUEUED_PARENTS`, 见 [incremental.md](incremental.md)「插删不按孩子数付钱」) | 4096 | 当场把记下的都标掉, 从头再记 |
| 自定义属性表的层数 (`CUSTOM_LAYERS`, 每层是一个元素自己写的条目, 上面是父的表) | 8 | 下一次写入先压平成一张没有父的表 (查找最多走 9 层) |
| `take_restyled` 两次之间记下的重算过样式的元素数 (`RESTYLED`) | 4096 | 当全部元素都重算过 (`Restyled::All`) |
| 层叠结果缓存的项数 (`CASCADE_CACHE`, 一次重算之内) | 4096 | 整个清空, 接着缓存 |
| 命中列表共用的项数 (`SHARING_CACHE`, 一次重算之内; 每个父的计算值一组, 一组 `SHARING_PER_PARENT` 个) 和比祖先的层数 (`SHARING_ANCESTRY`) | 4096、8、32 | 满了整个清空 (记「这组特征出现过」的表同样按 4096 清空) / 挤掉一组里最早的 / 比不完就不共用 |
| `var()` 替换后解析结果的缓存项数 (`PARSE_CACHE`, 同一个数也管替换前文字的去重表) 和单项文字长度 (`PARSE_CACHE_TEXT`); 跨重算保留, 设备或注册变了清空 | 4096 项, 4096 字节 | 项满了清空; 太长的不进缓存, 照常解析 |
| `var()` 替换结果的缓存 ([cascade.md](cascade.md)「缓存」; 和上一行同一个缓存, 同样跨重算保留): 项数 (`SUBSTITUTION_CACHE`)、同一条声明的变体数 (`SUBSTITUTION_VARIANTS`)、一项记的自定义属性名数 (`SUBSTITUTION_LOOKUPS`); 替换后的文字长度同 `PARSE_CACHE_TEXT` | 4096、8、32; 4096 字节 | 项满了清空 / 挤掉这条声明最早的变体 / 名字太多或文字太长的不进缓存, 照常替换 |
| 选择器 API (`matches`、`query_all` 这些) 的解析缓存 (`SELECTOR_CACHE`) | 256 条 | 挤掉最早放进去的 |
| 祖先过滤沿父链走的层数 (`ANCESTOR_FILTER_DEPTH`) | 4096 | 这个元素不用过滤, 照常逐条匹配 |
| 一次重算里记住的祖先过滤器个数 (`ANCESTOR_FILTER_MEMO`) | 65,536 | 清空, 接着记 |
| 一个元素从里到外经过的 slot 层数 (`NESTED_SLOTS`) | 256 | 更外层影子树的 `::slotted()` 规则不配它 |
| 一个元素的 `part` 名字个数加它外面各层宿主 `exportparts` 的条数 (`PART_NAMES`) | 1024 | 后面的不算 |
| 一个 `part` 或 `exportparts` 属性的长度 (`PART_TEXT`) | 65,536 字节 | 当作没写 |
| 有 `::part()` 规则时一个元素外面的影子树层数 (`PART_TREES`) | 128 | `::part()` 规则不配它 |
| `@container` 的轮数 (一帧里样式 → 排版的来回, `CONTAINER_ROUNDS`, 对外是 `Engine::CONTAINER_ROUNDS`; 轮是宿主跑的, acss 给这个数) | 8 | 宿主停下, 用最后一轮的结果, 记日志; 下一次重算照样看到新的尺寸 (见下「`@container` 的轮」) |
| 记下的容器 (`WATCHED_CONTAINERS`: `restyle` 里问过尺寸或滚动状态、`containers_changed` 要重新问的) | 65,536 | 不再记新的容器 (已经记下的照常更新); 没记下的容器变了不会让它的内容重算, 直到下一次整页重算 |
| 一次重算攒着等宿主取走的改动 (`STYLE_CHANGES`, `take_changes`) | 1,048,576 | 不再往清单里加, `take_changes` 返回的第二项是 `false`: 宿主当整页都变了 (blitz 把所有盒子标成要重新排版) |
| 文档层的原子数 (`DOCUMENT_ATOMS`) | 16,777,216 | 新字符串不变成原子 (`Atom::OVERFLOW`), 带它的选择器不匹配, 记一条警告 (每个文档一次) |
| `audit` 结果里留的差异例子 (`AUDIT_EXAMPLES`) | 64 | 之后的差异只计数 (`mismatches`、`by_field`), 不留例子 |

`ANIMATION_WORK` 的记账: 每个动画记「关键帧数 + 1」, 扫属性记「关键帧数 × 声明过的长写数」, 关键帧里的自定义属性声明每条记一步 (去重之前就记),
每算一个关键帧样式 (一次层叠) 记 `ANIMATION_KEYFRAME_STYLE_COST`, 每轮累加的动画再按属性数每个记 `ANIMATION_ACCUMULATION_COST`. 自定义属性的去重和「哪些关键帧写了它」用按名字的哈希表, 每个名字只看写了它的关键帧,
元素的动画结果是按名字的有序表, 所以都是线性的 (测试 `many_custom_properties_in_many_keyframes_stay_linear`: 64 个关键帧 × 3000 个自定义属性, debug 0.94 秒,
不线性时 14.2 秒). 每帧的快路里缓存的关键帧样式 (命中的也照样记账) 只留最近一次采样记过账的, 所以每个元素存的也不超过这个数
([incremental.md](incremental.md)「每帧的快路」).

`limits` 里另有几个常量不是上限, 是阈值或记账的单位:

| 常量 | 值 | 用处 |
| --- | --- | --- |
| `ATOM_SWEEP_FLOOR` | 4096 | 文档层的原子数到 max(上次清扫后剩下的数, 4096) 的两倍时, 下一次 `restyle` (`maintain`) 先清扫 |
| `FACTS_LINEAR` | 16 | 拿元素去比依赖表的要求时, class 列表和变了的 class / id 超过这个数就先排序再二分查 (见下「表的哈希」那段) |
| `MATCH_BYTES_PER_STEP` | 64 | 匹配时属性选择器的值、`:lang()` 的范围每这么多字节多记一步 (见下「匹配的步数怎么数」) |
| `ANIMATION_KEYFRAME_STYLE_COST` | 4096 | 算一个关键帧样式在 `ANIMATION_WORK` 里记的步数 |
| `ANIMATION_ACCUMULATION_COST` | 128 | `iterationComposite: accumulate` 时算一个属性在 `ANIMATION_WORK` 里记的步数 (轮数再多也只加倍 53 次) |

### 匹配的步数怎么数

每测一个简单选择器记一步, 所以匹配的总工作量和选择器多长无关:

- 复合选择器里的每个简单选择器测一次记一步, 测到第一个不成立的就停, 后面的不记. `:is()`、`:not()`、`:where()`、`:has()`、`:nth-child(… of S)`、`&`
  的参数里的每个也一样, 伪类自己也算一个 (`:not(.z, .y)` 是三步, `:where(.a, .z)` 在 `.a` 成立后停, 两步).
- 沿组合符走一步 (父、祖先、前面的兄弟)、`:nth-child(of S)` 数一个兄弟、`:first-of-type` 这类看一个兄弟、`:lang()` 往上找一层、`@scope` 试一个根或查一次界限、
  算一次 `&`, 各记一步.
- 一次测试的开销会随选择器里的文字变长的, 按长度多记: 属性选择器的值每 64 字节 (`MATCH_BYTES_PER_STEP`) 多一步; `:lang()` 每比一个语言范围一步, 范围每 64 字节再多一步;
  `:heading()` 每个级别一步, 算 `headingoffset` 时沿祖先每走一个元素一步. 别的测试是常数加上元素自己的数据 (class 的个数、属性值的长度), 后者归 DOM 的大小管 (见下「没有上限的」).
- `:has()` 里面: 每个参数记一步再加它里面组合符的个数 (没有候选时也记, 不然 `:has(> a, > a, …)` 这样上千个参数的列表放在一个没有孩子的元素上, 每次测试的开销跟着选择器的长度涨却一步不记)、
  每个候选、候选上测的每个简单选择器、候选沿组合符往锚走的每一步, 都记进 `:has()` 的预算, 不记进单次匹配的预算. 不然 `:has(.x)` 在 20 万个元素以上的子树里会当不匹配,
  `:not(:has(.x))` 跟着翻成匹配 (单元测试 `has_over_a_large_subtree_is_not_cut_by_the_per_match_budget`); `main:has(div div span)` 下面 5 万个 `span` 每个往上走两三步就超了 20 万,
  WPT `selectors/invalidation/has-complexity.html` 会答错 (单元测试 `has_candidates_walking_to_the_anchor_are_not_cut_by_the_per_match_budget`). 一个元素的总工作量是元素预算加 `:has()` 预算.
- `@container`: 规则的选择器匹配之后求它的容器条件, 记进同一次匹配和元素的预算: 每一层 `@container` 按它的条件个数记 (`@container a (…), b (…)` 记 2 步),
  找容器时往上走一个祖先记一步, 宿主问到的每个容器每个元素只记一次 (按元素去重的表, 不是每条规则一项). 预算用完时这个条件是「不知道」, 规则当不匹配.
  样式查询另有一份预算 (`STYLE_QUERY`, 每个条件每次求值一份, 花掉的折成步数记进上面两份): 每个节点、每段要读或要换的文字在做之前先记, `and` / `or` 有了结果就停.
  比较两段文字也按长度记 (同一个 `Arc` 不用比). `attr()` 读到的文字先从预算里扣, 不够时预算归零; `var()` / `inherit()` 的值放不进预算时不复制就当无效
  (单元测试 `values_too_long_to_read_again_and_again_are_not`).
  单元测试 `container_queries_are_charged_to_the_match_budget`: 3000 层深的元素、3000 条 `@container x (…), y (…), c (…)` (`x`、`y` 找不到, 每条要走 3 × 3000 层),
  不记步时要走 2700 万层、每条都匹配, 记步时走到元素的预算 (2000 万步) 就停, 后面的规则不匹配.
- 用完时: 那一次匹配当不匹配; 元素的总预算用完后剩下的候选规则都当不匹配; `:has()` 的预算用完后这个上下文里剩下的 `:has()` 都当不匹配, 别的选择器照常.

预算的大小按这个单位定: 真实的选择器每沿组合符走一步大约要一到两次测试. `tests.rs` 的 `nested_scopes` 里 29 层嵌套的 `@scope (:scope)` 要 125,000–140,000 步
(只数组合符时是 85,000–100,000), `:has(.x)` 每个候选 2 步; `MATCH_STEPS` 20 万给正常页面留出余量. 最坏的情况是一个元素测 2000 万次简单选择器
(外加 `:has()` 里 2000 万次).

数字: 单元测试 `selector_limits::a_hostile_sheet_stays_within_the_budgets` 那一页: 30 个 `div.h` 兄弟后面 2 个带 id 的 `p.leaf`; 20 条
`.h:not(.h) ~ F ~ F ~ F ~ F ~ F ~ F ~ .leaf`, `F` 是 `.h:not(:has(> a, > a, …))` (参数填满组件上限, 元素没有孩子); 110 条 `L ~ F ~ F ~ F ~ F ~ F ~ F ~ S`
(每段是组件上限的 1/8, `L` 最后一个是 `:not(.h)`, 所以每条都在回溯里走满预算); 40 条 `.anchor:has(…)` (参数是一个组件上限长的复合选择器, 在 3000 个孩子上逐个不成立).
组件上限 8192 时整页重算在测试机 B 上 release 0.68 秒、debug 4.9 秒. 只按组合符记步的话, 同一类页 (没有前 20 条、4 个 `p.leaf`) 组件上限 1024 时整页 12.9 秒,
8192 时一个 `p.leaf` 就 38 秒. `:has()` 的参数单独量 (30 个 `div.h` 后面一个 `p.leaf`, 110 条上面那种 `F` 链, Mac, release): 参数不记步时组件上限 8192 要 1.65 秒,
记步后 0.19 秒 (多出来的是建规则索引, 跟样式表的大小走). 单元测试 `every_simple_selector_test_is_one_step` 钉住上面每种测试记几步 (`:has(> a, > b ~ c, > d)` 在没有孩子的元素上记 4 步),
`the_match_budgets_trip_at_their_limits` 钉住正好用完单次匹配 / 元素的预算时还匹配、多一步就不匹配.

记步的开销 (测试机 B, `tests/bench_restyle.rs` 的整页重算 (`BENCH_OPS=full`), 51 次取中位数, 钉在 6 号核, 不记步的版本、记步的版本、不记步的同一个二进制再跑一份 (看噪声)
交替跑 9 遍取中位数, 负载 1.3–4.2, 单位 ms, 合成页 / Wikipedia / Stripe / Tailwind / MDN): 2.278 → 2.267 (−0.5%) / 22.40 → 22.26 (−0.6%) / 25.56 → 25.75 (+0.7%) /
18.28 → 18.06 (−1.2%) / 1.631 → 1.627 (−0.2%); 同一个二进制两份之间差 −1.5% 到 +1.0%. 写法对数字的影响比记步本身大: `give_up` 标 `#[cold]`、每个测试当场记
(不按复合选择器攒着一起记); 换成那几种写法在合成页上慢 1.8% 到 3.4%. `start_element` 只重置元素的预算, 不重置单次预算 (收集规则时每个元素本来就是新的上下文;
多重置一次合成页慢 3.6%).

没有上限的: DOM 的深度和元素数 (遍历不递归: 沿链接走或用堆上的显式栈, 内存和元素数成正比, 这是宿主的事); 自定义属性引用链的长度 (显式栈, 受上面总长度的限制).

### `@container` 的轮

样式要排版的结果, 排版又要样式 ([host-interface.md](host-interface.md)「`@container`」), 一帧里可能来回几次. 规范靠尺寸包含收敛: 尺寸容器的大小不取决于它的内容,
内容按容器的大小选了规则以后, 容器不会因此变大变小. 宿主的排版守这一条时, 第二轮就不会再变.

blitz 用的 taffy 没有尺寸包含 (`contain: size` 和 `container-type` 都不让盒子的固有尺寸忽略内容), 所以一个宽度跟着内容走的容器 (行内块、浮动、
按内容定宽的弹性项) 可以来回翻: 宽过 100px 时内容变窄, 窄了条件又不成立. blitz 的做法 (`acss_sync/relayout.rs`): 每轮排完记下所有尺寸容器的尺寸,
回到这一帧排过的某一组时停 (记一次「回环」), 否则最多 `CONTAINER_ROUNDS` (8) 轮; 停下时用最后一轮的排版, 下一帧不会重新开始 (没有新的改动就不重新排版).
blitz-dom 的测试 `a_container_its_contents_size_stops_looping` 钉住这个例子两轮就停. Chrome 在这个例子里给容器 0 宽 (尺寸包含), 我们给内容的宽,
这是 taffy 缺尺寸包含的差别, 要在 taffy 里补.

### 时间线的采样

`timelines_changed` 每次只看按滚动跑的动画 (每个元素至多 `ANIMATIONS_PER_ELEMENT` 个), 一个动画的工作量: 找来源往上走祖先, `timeline-scope` 在后代里找声明的元素,
两种走法的步数都以元素数为上限, 不递归; 同一次调用里每个滚动容器的几何只问宿主一次, 每个 (作用域元素, 名字) 的后代搜索只做一次. 宿主一帧最多调两次
([host-interface.md](host-interface.md)「滚动和视图时间线」). 动画改了自己的滚动容器或主体的大小时进度和排版可以互相推着变, 宿主每帧只多排一轮,
剩下的变化等下一帧, 不自己要帧, 所以不会转个不停.

## 会涨的表

| 表 | 怎么不无限涨 |
| --- | --- |
| 文档层的原子 | 清扫 ([data-model.md](data-model.md)「原子」), 时机见上 `ATOM_SWEEP_FLOOR`; 总数有上限 `DOCUMENT_ATOMS` |
| 元素表、命中列表的旁表 (`MatchTable`) | 跟着宿主的建、删; 旁表项在元素样式清掉、离开文档时忘掉 |
| 规则、选择器、声明块 | 跟着样式表删; 总数有上限 (`SHEETS`、`RULES`、`SHEET_BYTES`) |
| 层叠结果缓存、命中列表共用的缓存、祖先过滤器的记忆 | 只活一次重算, 期间有项数上限 (上表) |
| `var()` 的解析缓存和替换结果缓存 | 跨重算保留, 项数有上限 (上表), 满了清空; 设备或注册变了清空 |
| 选择器 API 的解析缓存 | `SELECTOR_CACHE` 条, 满了挤掉最早放进去的 |
| `:nth-child()` / `:lang()` / `:heading()` 的缓存 (`NthCache`) | 每次重算、每次选择器 API 调用前清空 |
| 动画状态、元素继承的动画值记录 | 元素离开文档、元素或伪元素不再渲染 (`display: none`; 伪元素 `content` 是 `none` 或不再生成) 或动画结束时删 |
| 改之前的样式 (过渡用) | 每次重算结束清空 |
| 容器的记录 (`containers_changed` 要重新问的容器和上次问到的) | 离开文档或没有样式的在 `containers_changed` 里删, 整页重算时清空重记; 总数有上限 (上表 `WATCHED_CONTAINERS`). 元素不再是容器时留到下一次整页重算, 多问一次, 不影响结果 |
| 改动清单 (`take_changes`) | 宿主每次重算后取走; 不取时到上限 `STYLE_CHANGES` 停止增长 |
| 动画事件 | 宿主取走; 不取时到上限 `ANIMATION_EVENTS` 停止增长 |

长跑的裁判: 固定页面集反复做同一组操作 (开关菜单、切路由、滚列表) 几万轮, 各表的大小和进程内存要走平 ([verification.md](verification.md)「裁判」).

**表的哈希**: 键是整数或整数组合的表 (原子编号、节点编号、依赖表的「别的要求」、各种缓存) 用 `src/hash.rs` 的快哈希
(每步把状态循环左移再异或进一个字, 乘一个奇数常数). 起始状态是每个进程第一次用到时从标准库的 `RandomState` 取的随机数 (最低位置 1, 所以不会是 0),
存在建表的 `FastBuild` 里, 算哈希时不读全局. 种子固定时单个字的键仍然一个对一个 (异或常数再乘奇数是一一映射), 多个字的键撞不撞取决于种子.
种子要随机, 因为原子按出现的先后编号, 页面能决定编号: 起始状态固定的话, 依赖表这类键由样式表决定的表可以离线算好一组全撞的键, 查找退化成线性.
键是页面给的字符串的表 (自定义属性名、`var()` 替换后的文字) 用标准库的 SipHash. 依赖表的条目数没有单独的上限: 每个「别的要求」来自源码里的一段复合选择器,
总数受每个文档的规则数和源码字节数的上限 (`RULES`、`SHEET_BYTES`) 管着; 一段的要求最多 `DEP_NEED_ITEMS` 项, 一个键下最多 `DEP_NEEDS_PER_KEY` 种.

种子随进程变, 所以表的遍历顺序也随进程变: 模糊测试报出的种子换一个进程不一定能复现. 环境变量 `ACSS_HASH_SEED` (十进制 u64) 给了就用它当种子 (同样最低位置 1),
不给仍是随机的; 长跑的模糊测试每轮记下自己设的值, 复现时带同一个值. 这个变量只影响表的布局, 不影响算出的样式 (不影响样式是模糊测试和裁判本来就要保证的).

拿元素去比这些要求时 (依赖表的 `reach`、`:has()` 改子树时看子树里有没有元素满足相对选择器最右一段), 元素的 class 列表和这次变了的 class / id
超过 `FACTS_LINEAR` (16) 个就先排好序、再二分查 (每次 `reach` 排一次). 逐个线性找的话, 一个元素有几万个 class 时, 64 种要求 × 每种 32 项 × 几万个 class,
每次改动上亿次比较, 不在任何预算里 (测试 `many_classes_times_many_needs_stay_fast`: 20 万个 class、64 种 32 项的要求, release 下 30 次 `reach` 0.11 s,
线性找时 2.1 s).

## 出错怎么办

| 出了什么 | 怎么办 |
| --- | --- |
| 坏的 CSS | 照规范: 丢那条声明 / 那条规则 / 那个值. 只在 debug 级别记 (`log::debug!`; 页面的事, 太多) |
| 超了上限 | 照上表「超了怎么办」. 解析时的上限 (当无效的那些) 和坏的 CSS 一样不另记. 运行时记 `log::warn!` 的: 匹配预算用完 (收集规则时每个元素一条, 选择器 API 每次调用一条)、动画工作量用完 (每个元素每帧一条)、表数或字节数超了被拒 (每次一条)、事件队列满 (宿主取走之前一条)、原子表满 (每个文档一条)、UA 表不能共享 (建 `Shared` 时一条). 缓存满了清空、退成整页重算这类不记 |
| 宿主的调用不合法 (过期的 `NodeId`、把元素插到自己的后代下面、重复 `create`) | 返回错误, 不改任何状态. 改动通知先检查后动手 |
| 内部不变量坏了 (编号取不到、表之间对不上) | 这是我们的错. `log::error!` 记下是哪张表; 这个元素这一帧留着旧样式; 把文档标成「要重建」(`needs_rebuild()`), 下次 `restyle` (或宿主调 `maintain`) 先 `rebuild` 再整页重算 ([host-interface.md](host-interface.md)「对账和重建」). 不 panic |
| 宿主 panic 过 | libacde (`src/render/engine.rs`) 接住 panic 后调 blitz-dom 的 `repair_after_panic`, 它修好 DOM 的链接后调 acss 的 `rebuild` |

「内部不变量坏了」在单元测试里要变成失败, 不能被软着陆盖住: 单元测试构建 (`cfg(test)`) 里记下不变量坏了的那一处 (`mark_broken`) 直接 panic
(`tests::invariant_broken`).

## 模糊测试

目标在 `fuzz/` (cargo-fuzz, 要 nightly), 每个都是「不 panic、不超时、内存不超」加各自的性质. 性质写在 `tests/fuzz_props/` 一处 (`mod.rs`, 增量、自定义属性表、
`var()` 替换各一个文件), `fuzz/fuzz_targets/` 里的目标只是一行调用, 稳定版的冒烟版 `tests/fuzz_smoke.rs` 也调它们.

| 目标 | 输入 | 性质 |
| --- | --- | --- |
| `stylesheet` | 任意字节当 CSS, 加到一棵 11 个元素的小树上 | 不 panic; 重算后每个元素每个数值属性的计算值里没有 `NaN` / `inf` |
| `declaration` | `名字:值` | 不 panic; `set_property` 收下的值读回来不超过 64 + 24 × 值的字节数, 读回来的再设一遍不变; `cssText` 解析回来再序列化不变; 当内联样式算出的计算值里没有 `NaN` / `inf` |
| `selector` | 任意选择器文字 (含 `scope`、`&`、`\` 的跳过) | 不 panic; 序列化后再解析不变; `matches()` 和 `querySelectorAll` 对每个元素的结论一致 |
| `restyle_incremental` | 字节当操作序列, 见下 | 每次重算后增量的结果 = 参照的结果; 改动清单和样式的变化对得上 |
| `custom_map` (`tests/fuzz_props/custom_map.rs`) | 字节当操作序列: 每步挑一张已有的表 (多半是最新那张, 好让链超过 `CUSTOM_LAYERS` 走到压平), 在它上面加一层, 再随机写 / 删 `--a`–`--d` (值有空串和「明确无效」); 像层叠那样, 这层什么都没加就直接用父的表 | 每次写删后每个名字的查找、删掉时返回的旧值都和一张平的 `BTreeMap` 模型一样; 一层完了 `to_map()`、`is_empty()` 和模型一样, 和父的表相等当且仅当模型和父的模型相等; `adds_nothing_to(父)` 时模型必须等于父的模型 (压平后的空层被当成「什么都没加」、元素拿到父的表的那类错, 这个目标和 `tests.rs` 的层叠用例都抓得到) |
| `substitution` (`tests/fuzz_props/substitution.rs`) | 字节当一棵 6 到 17 个元素的树 (class、`data-a` / `data-n`、命名空间 `urn:x` 里的同名属性)、一两张表 (`@namespace`、注册 (继承 / 不继承、有无初始值、`<length>` / `<color>` / `<number>` / `*`)、`@layer`, 自定义属性的值有 `em`、`attr()`、`inherit()`、`var()` 链、退路、全局关键字; 长写有 `image-set(var())`、`ident()` 带 `em` 和 `sibling-index()`、`attr()` 退路、逻辑属性、简写)、几条内联样式, 再最多 8 步改属性 | 每次重算后, 带捷径 (有 `var()` 替换缓存) 的引擎和 `set_shortcuts(false)` 的引擎, 每个元素的全部长写和这几个自定义属性一样 |

设计里另有一个「放大」目标 (`var()` 互相引用、`calc()` 嵌套、`&` 嵌套、`:has()` / `:nth-child()` 套在一起, 查时间和内存在界内), 没有做成单独的目标:
这类输入由上面「防平方级的几处」和「匹配的步数怎么数」的单元测试钉住, 各目标的超时和内存上限也管着.

`declaration` 的名字检查: 性质里「计算值没有 `NaN` / `inf`」要放过作者起的名字 (`color-scheme: NaN` 是合法的). 哪些长写的值里可以有作者起的名字在
`tests/fuzz_props/named.rs`; `tests/webref.rs` 的 `fuzz_named_longhands_follow_the_spec_grammar` 从 webref 的语法推出同一个集合 (值的语法里递归引用到 `<custom-ident>`、
`<dashed-ident>`、`<string>`、`<ident>` 或文字定义的名字类型 `<family-name>` 等的长写) 并要求两边一样, 所以清单不会漏.

这几个性质钉住的序列化规矩 (详细的在 [cascade.md](cascade.md)): 自定义属性的值和 `:is()` 里留原文的项没闭合时 (`max({...`、`url(`、结尾的 `\`、没结束的字符串和注释)
存的时候按分词器补全闭合, 写出来再读回去一样; 自定义属性的值只认结尾的 `!important`, 中间的 `!` 是值的一部分; `setProperty` 的值里有顶层的 `;` 或结尾的 `!important` 时不收.

### `restyle_incremental`

`tests/fuzz_props/incremental.rs` (cargo 不许 bin 叫 `incremental`, 和它的构建目录重名, 所以目标叫 `restyle_incremental`, 函数叫 `incremental`).
它是增量重算的裁判, 靠 acss 自己存元素表: 不用 blitz, 一个进程里每秒能跑几千串操作. 它查的正是最难靠人看出来的那类错 (漏失效).

- **输入**: 字节当操作序列: 先建 8 到 17 个元素的树和两张表, 再最多 200 步: 建 / 插 / 删 / 移元素, 改 class / id / 属性 / 状态 / 文字孩子数 / 内联样式 / 呈现提示,
  插 / 删 / 换 / 改 media / 禁用样式表, 改视口和配色; 随机时刻重算. 规则的词汇有组合符、`:nth-child(of S)` (`S` 里有 class、属性、状态、`:has()`、`:empty`、`:lang()`、`:dir()`、兄弟和后代组合符、`&`, 也放在 `:is()`、`:has()` 里)、`:has()`、`:empty`、状态、`@media` / `@layer` / `@supports`、
  `var()`、`inherit`、`display: none` / `contents`、`rem` / `lh` / `sibling-index()`.
- **三种文档** (第一个字节除以 3 的余数): 一种只在最右一段放 `:has()`; 一种 `:has()` 放在哪都行 (`:is(.c:has(.b) *)`、`:not(:has(> .a))`、`:has(~ .d)`、`:has(.a + .b)`
  也在词汇里); 这两种都不生成嵌套规则、`@scope` 和 `@layer`, 不然整页重算的退路太多, 增量的路径练得少. 剩下一种什么都生成.
  不这样分的时候, 让 `:has()` 的锚点不标记的变异版本也能过.
- **不带动画的输入**: 每次重算后, 文档里每个元素和它的 `::before` / `::after` / `::selection` 的全部长写和三个自定义属性 = 一个新引擎从头喂同一份文档算出的;
  再随机挑一个元素比 `style_of_undisplayed`、`::marker` (`pseudo_style_of`) 和 `value_source`. 从头算的引擎关掉所有捷径 (`set_shortcuts(false)`: 不用层叠结果缓存、
  不用祖先过滤器、不按键挑候选规则, 每个元素试所有规则), 这样捷径本身的错也比得出来. 每次重算后还查 `take_changes`: 清单没超、每个元素只报一次、
  报的影响和新旧样式的差别对得上.
- **带动画的输入** (第一个字节的第二位是 1): 词汇多了 `@keyframes` (直接写、在 `@media` / `@layer` 里; 关键帧块里有 `animation-timing-function` / `animation-composition`、
  `!important`、缺 0% / 100% 的中性两头)、`animation-*` / `transition-*` 声明 (时长 0、负延迟、次数 `infinite` / 0 / 小数、方向、填充、暂停和恢复、`allow-discrete`、
  `transition-property` 列表和 `all`)、拨钟的一步 (`set_time` 往前 0 / 16 / 100 / 250 / 700 / 1000 / 4000 毫秒, 或往回 300 毫秒). 表里另有 1–2 条 `::before` / `::after` 规则:
  第一条声明是 `content: 'x'` / `none` / `normal` 或 `display: none` / `block`, 后面跟 0–2 条动画声明, 所以伪元素的动画和过渡、伪元素不再生成或不再渲染时的取消都在比的范围里.
  从头算的引擎没有历史 (开始时间、改之前的样式), 参照换成另一个引擎: 收到一模一样的调用和时间, 但每次重算前 `set_shortcuts(false)`, 每次都关掉捷径整页重算.
  每次重算后比全部元素 (含伪元素), 外加 `needs_tick()` 和两边取走的事件 (排序后逐个比). 量过一次: 种子 1 的 400 串里 157 串结束时有在动画或过渡的伪元素样式,
  两边比过的伪元素事件共 1514 个.
  带动画的输入还声明滚动和视图时间线 (`overflow`、`position: relative`、`scroll-padding`、`scroll-timeline` / `view-timeline` / `view-timeline-inset`、
  `timeline-scope`、`animation-timeline` 的 `scroll()` / `view()` / 名字、`animation-range`), 宿主答滚动几何 (根元素一开始就能滚, 每个元素有一个盒子),
  另有两步: 改某个元素 (一半是根) 的滚动几何和盒子再问 `timelines_changed`, 和只问 `timelines_changed` (一帧); 两个引擎答的必须一样.
  量过一次: 种子 1 的 400 串里问了 2059 次, 204 次进度变了.
- **表单控件的输入** (第一个字节是 0xfc 或更大): 元素是 `input` / `button` / `div`, 改的属性是 `type` 和 `class`, 声明多半是 `appearance`、padding、边框、背景
  (含 `revert` / `revert-layer`)、`color-scheme`、`accent-color`, 设备那一步还改 `Device::page_color_schemes`. 参照照第二位的规矩 (从头算或整页重算).
  第一个字节又是奇数时另加文档设置 (上面三种文档里是哪种看第二个字节): 设备那一步改 `Device::fonts` 和标准字体族, 声明一半是相对的字号、`display`、不带单位的长度和不带 `#` 的颜色, 元素有 `select` / `textarea`,
  状态有链接, class、id 和选择器的大小写不同; 三份里两份是怪异模式 (另一份里那些值不合法、大小写不同的不匹配).
  所有输入都另比 `has_author_background()`、`has_author_border()`、`author_margins()`、`uses_dark_scheme()`, 它们变了改动清单至少报重画.
- **统计和复现**: `INC_STATS=1` 打出增量引擎走整页和走标记的次数、在动画的元素和伪元素、时间线采样变了几次 (`ANIM`、`PSEUDO`、`TIMELINES`、`STATS` 行). 冒烟版报错时把输入写到
  `target/incremental-failure.bin`, `INC_REPLAY=<路径>` 跑 `incremental_replay` 重放.

两个引擎走同一段代码、和走哪条路无关的错, 两边错得一样, 差分比不出来, 只能靠单元测试 (比如过渡那次层叠丢掉 CSS 动画的值). 过渡开始不开始按元素、
按值判断, 和这次重算是增量还是整页无关 (规矩见 [incremental.md](incremental.md)「跑着的 CSS 动画」).

**变异检查**: 裁判抓不抓得到错, 拿故意改坏的版本试 (冒烟版, 每个变异跑几个种子各 400 串, 报出差异就停; 括号里是报出来的种子; 未变异时都过). 抓得到的:

- 漏标: `set_state` 不标脏 (3 秒内报, 元素的 `font-size` 19.2px 对从头算的 16px); `set_time` 不标有动画的元素、整页重算前不存改之前的样式 (带动画的, 1 秒内报).
- `:has()` 按锚失效: 锚只「重算自己」、不标兄弟方向的锚、匹配时不记角色、参数键的过滤一律不命中、子树的过滤一律不命中 (种子 1); 不走前面的兄弟、
  参数里的结构一律当没有 (种子 3). 新规则确认时不记锚冒烟版抓不到, 单元测试 `has_invalidation::anchors_confirmed_by_a_new_rule_are_remembered` 抓到.
- 依赖表的「别的要求」: 一律不满足 (种子 1)、改了的 class 不当满足 (种子 2)、把多个选择器的 `:is()` 当一段摊平 (种子 4, 要词汇里有 `:is(:is(.b, .c):hover *)`).
- 父上的结构标记: 第一段的兄弟步不记 (种子 4)、左边的段的兄弟步不记 (种子 1)、`*-of-type` 不记 (种子 5)、首末类不记 (种子 1)、首末变了的孩子不标 (种子 1)、
  下标类的角色一律当「自己」和「有下标标记就不看首末标记」 (要词汇里有 `:is(:nth-child(2n) *)`、`:is(:first-child *)`).
- 伪元素的动画: 每帧的快路上有状态的伪元素不重新盖动画值、直接留上次的样式 (种子 1–5 全报); 伪元素不看 `Uses::PARENT_RESET` (种子 3、5).
- 时间线: `timelines_changed` 进度变了不标元素 (种子 1–6 全报). 加了时间线的词汇以后重跑过 `set_time` 不标、整页重算前不存改之前的样式 (种子 1–3 全报).
- 文档设置 (`incremental_with_document_settings_equals_the_references`): 怪异模式 `:hover` 隐含的链接不进依赖表、控件的种类不进层叠缓存的键、字号设置变了当成只改视口 (种子 1)、
  标准字体族变了不重算 (种子 2).
- `var()` 替换缓存 (`substitution` 的冒烟版 `cached_substitution_equals_uncached`, 种子 1–8 各 400 串): 验证一律通过 (种子 1)、不比 taint (种子 8)、
  `attr()` / `inherit()` / `ident()` 当不读元素 (各在种子 1). 键里去掉长写抓不到 (长写声明各有自己的 `Arc`, 这一位只是防守); 预算抓不到 (要 16 MiB 的值),
  由单元测试 `substitution_cache::an_entry_needs_the_budget_it_cost` 抓; `tests.rs` 的 `substitution_cache` 一组对上面每种变异 (还有超过名字上限也缓存、内联样式也缓存)
  各有一个会失败的.

冒烟版的输入分布一变, 以前抓得到的变异会变得抓不到, 所以改了生成输入的代码或上面这几处失效的代码, 都要重跑这一组.

### 怎么跑

- **冒烟版**: `tests/fuzz_smoke.rs` 用固定种子从一堆 CSS 记号里随机拼输入, 每次 `cargo test` 都跑 (`FUZZ_SEED`、`FUZZ_ITERATIONS` 可调). 默认: `declarations` 4000 次、
  `stylesheets` 1500、`selectors` 6000、`custom_maps_match_a_flat_model` 2000、`cached_substitution_equals_uncached` 300、增量的不带动画的
  (`incremental_equals_from_scratch`) 和带动画的 (`incremental_with_animations_equals_the_full_restyle_reference`)、表单控件的 (`incremental_with_form_controls_equals_the_references`)、文档设置的 (`incremental_with_document_settings_equals_the_references`)
  各 60 串 (调试构建约 12 秒, 并行跑).
- **找到过的输入**: cargo-fuzz 报出的输入修好后放进 `tests/data/fuzz/` 或写进 `cases_found_by_cargo_fuzz`, 冒烟版每次重放 (超时的输入要在 5 秒内跑完, 最多试三次).
- **每晚**: `.github/workflows/fuzz.yml` 在 GitHub 的机器上对 `new` 跑每个目标两小时, 语料留到下一晚接着用; 改了目标或性质的推送各跑五分钟.
  失败的输入在那次运行的附件 `fuzz-<目标>` 里, 日志第一行有提交号和 `ACSS_HASH_SEED`. GitHub 只按默认分支上的那份文件排定时.
- **长跑**: 24 小时不崩是毕业标准之一 ([verification.md](verification.md)「毕业标准」). 在测试机 A 上检出要测的提交, `nice -n 19 cargo +nightly fuzz build --release`,
  再对每个目标 `nice -n 19 cargo +nightly fuzz run --release <目标> -- -max_total_time=86400 -rss_limit_mb=4096 -timeout=30 -max_len=4096` (单个输入超过 30 秒或 4 GiB 算失败).
  失败的输入在检出的 `fuzz/artifacts/<目标>/`. 种子照上面「表的哈希」那段固定.
