# 架构

acss 只管样式: 解析样式表, 匹配选择器, 层叠, 算出计算值, DOM 或样式表变了只重算受影响的元素, 推进 CSS 动画和过渡. DOM 的存储、排版、绘制归宿主
(blitz-dom). acss 不依赖 blitz、taffy、parley.

这一篇是总览. 细节分五篇, 每篇能单独读:

| 主题 | 文件 |
| --- | --- |
| 宿主 (blitz-dom) 调什么、提供什么, 计算值类型归谁, 怎么对账 | [host-interface.md](host-interface.md) |
| 编号和表、原子、属性表、值类型、声明块、计算值的存放、自定义属性 | [data-model.md](data-model.md) |
| 样式表、规则索引、选择器、命中列表、层叠、缓存 | [cascade.md](cascade.md) |
| 失效、遍历、`@container`、动画和过渡、影响范围 | [incremental.md](incremental.md) |
| 上限、出错怎么办、模糊测试目标 | [stability.md](stability.md) |

## 我们的场景

和 stylo 的场景 (浏览器里一个大页面, 多核并行算) 不一样的地方, 设计照这些来:

- **一个进程里几十个文档同时活着**: 桌面是一张网页, 每个窗口一个 web (libacde `docs/runtime/architecture.md`「进程与线程」). 并行在文档之间,
  不在一棵树里面.
- **页面多是应用界面**: React / Vue 这类框架, CSS-in-JS 不停插规则, hover、焦点、过渡和动画多, 树改得频繁, 每次改动小. 所以「插一条规则」
  「加一个 class」「插一个节点」「动画走一帧」这四件事的代价要和改动的大小成正比, 不和文档的大小成正比.
- **一个文档出错不能带掉别的**: 段错误和 abort (栈溢出也是 abort) 带掉整个运行时, panic 只结束这个 web. libacde 用 `catch_unwind` 兜住样式计算
  (`src/render/mod.rs`), 出错就丢一帧再 `repair_after_panic`; acss 的目标是用不到这层兜底.
- **桌面连着跑几天几周**: 不回收的表 (字符串、规则、缓存) 都会涨, 每张表要有回收的办法或上限.

## 从硬规矩推出来的做法

AGENTS.md 的硬规矩 (不写 `unsafe`、不 panic、不许下标访问、输入有上限) 决定了下面四条, 所有模块都照这个写:

1. **编号代替指针.** 规则、选择器、声明块、元素都放在按编号取的表里, 互相用带类型的 `u32` 编号引用. 取不到是 `None`, 不是崩
   (怎么处理见 [stability.md](stability.md)「出错怎么办」). stylo 里靠裸指针和地址当键的地方 (规则树、选择器、缓存的键) 都换成编号.
2. **不按输入的深度递归.** 元素表存了父、首子、末子、前后兄弟的链接, 走一棵子树 (`tree.rs` 的 `Subtree`) 不用栈 (有子走子, 没子走后兄弟, 再没有就往上找);
   重算的遍历 (`engine/restyle.rs` 的 `restyle_from`) 用堆上的显式栈;
   选择器匹配、`var()` 替换用显式栈; 解析和 `calc()` 的树是递归的, 嵌套层数有上限 (`PARSE_NESTING`). 允许的递归只有深度有常数上限的那种.
3. **每个文档一个 `Engine`, 文档之间不共享可变状态.** 没有全局原子表、全局开关、线程局部变量. 进程级的只有三样, 都是建好就不再变或者有上限的:
   `Shared` (UA 样式表, 建一次之后只读, 见下「线程和共享」)、按 `Device` 缓存的初始样式 (`engine/compute.rs` 的 `initial_style`, 一把 `Mutex`,
   条数上限 `limits::INITIAL_STYLES`)、哈希的种子 (`hash.rs`, 进程启动时定一次, `ACSS_HASH_SEED` 能钉住).
4. **出错是数据, 不是控制流.** 坏的 CSS 照规范丢掉那一条; 超了上限当无效值; 内部不变量坏了 (编号取不到) 记日志、把文档标成「下次整页重算」,
   这一帧用旧样式.

## 一次重算怎么走

```
宿主的改动通知 ─┐                       ┌─ 设备变了 / 时钟
  (到了当场标)   ▼                       ▼
              元素表           样式表 → 规则索引 + 依赖表
                │                       │
                └──────► 失效: 算出哪些元素要重新匹配 / 只重新层叠 / 只换动画值
                                │
                         遍历 (只走标脏的路径, 先序, 显式栈)
                                │ 每个元素:
          收集命中的规则 → 命中列表 (每个元素存一份; 它加父样式是层叠缓存的键)
                                │
          层叠: 自定义属性和先算的属性 → 其余属性 → 修正 → 动画值盖上去
                                │
          和旧计算值比 → 影响范围 + 给孩子的提示
                                ▼
        改动清单 (元素, 旧样式, 新样式, 影响范围) ──► 宿主: 建盒、排版、绘制
                                ▲
        排版后容器尺寸变了且 @container 的结果翻转 ──► 再来一轮 (有轮数上限)
```

## 模块

一个 crate `acss`. 属性表 (`properties/longhands.toml`、`shorthands.toml`) 由 `build.rs` 生成属性的编号、枚举和分发代码; 值类型的解析、
序列化、插值是手写的 (重复的样板用 `macro_rules!`), 没有过程宏. 模块之间只经公开项往来. 「stylo 里」一栏是学设计时去读的地方, 不是拷的来源.

| 模块 | 做什么 | 细节 | stylo 里 |
| --- | --- | --- | --- |
| `engine` (`engine.rs`、`engine/`) | 对外的入口 `Engine` / `Shared`: 元素的改动通知、样式表的增删、重算和改动清单、查询; `engine/dom.rs` 元素表跟着 DOM 改, `engine/invalidate.rs` 按改动标要重算的元素, `engine/compute.rs` 一个元素的层叠 (含伪元素、按需算的样式) 和层叠缓存, `engine/restyle.rs` 重算的遍历和改动清单, `engine/audit.rs` 对账和重建, `engine/running.rs` 跑着的动画和过渡, `engine/animate.rs` 采样, `engine/cssom.rs` 规则路径的 CSSOM | [host-interface.md](host-interface.md) | `stylist.rs`、`context.rs` |
| `tree` | 元素表: 每个元素样式要用的数据 (链接、标签、id、class、状态、样式), 命中列表表 | [host-interface.md](host-interface.md)、[incremental.md](incremental.md) | `data.rs` 加宿主实现的 `TElement` |
| `atom` | 原子: 标签、id、class、属性名变成 `u32`; 文档一张表, 共享的 UA 那层冻住 | [data-model.md](data-model.md) | `string_cache`、`stylo_atoms` |
| `stylesheets` | 样式表和规则的解析 (`@media`、`@supports`、`@container`、`@keyframes`、`@font-face`、`@counter-style`…), 单条规则的插删改, 规则路径的 CSSOM | [cascade.md](cascade.md) | `stylesheets/`、`stylesheet_set.rs` |
| `font_rules` | `@font-feature-values` 和 `@font-palette-values`: 名字换成 OpenType 特性和颜色 | [cascade.md](cascade.md) | `font_feature_values/`、`font_palette_values_rule.rs` |
| `counters` | 计数器样式: 把一个数写成文字 (预定义的和 `@counter-style` 的) | [cascade.md](cascade.md) | `counter_style/` |
| `selectors` | 选择器的解析、匹配 (显式栈)、序列化; 依赖表 (`deps.rs`, 失效用); `:has()` | [cascade.md](cascade.md)、[incremental.md](incremental.md) | `selectors` crate、`invalidation/` |
| `stylist` | 一个文档的样式表集合、规则索引 (按最右一段分桶, 条件、layer、出现顺序)、祖先过滤、相似元素共用的缓存 | [cascade.md](cascade.md) | `stylist.rs`、`selector_map.rs`、`bloom.rs`、`sharing/` |
| `cascade` | 把命中的声明按优先级应用, `var()` 替换, 算出计算值, 按元素修正 (blockify 之类) | [cascade.md](cascade.md) | `properties/cascade.rs`、`custom_properties.rs`、`style_adjuster.rs` |
| `properties` | 属性表生成的代码、声明块 (`block.rs`)、简写的展开和序列化 (`shorthand.rs`)、自定义属性和注册 (`custom.rs`、`registry.rs`)、`var()` / `attr()` 替换 (`substitute.rs`; 只有 `var()` 的值的替换计划在 `substitute/plan.rs`, 一个元素上待求的自定义属性按依赖求值在 `substitute/customs.rs`)、影响范围 `Affects` | [data-model.md](data-model.md) | `properties/` |
| `values` | 指定值和计算值的类型: 长度、颜色 (`values/color/`)、`calc()`、渐变、变换…; 解析、计算、序列化; 插值在 `values/animate/`; `Device` | [data-model.md](data-model.md) | `values/`、`values/animated/` |
| `style` | 计算值的存放 `ComputedStyle`: 按组拆, 组之间 `Arc` 共享, 改的时候才复制 | [data-model.md](data-model.md) | 生成的 `ComputedValues` |
| `container` | `@container` 的求值和容器单位 | [incremental.md](incremental.md) | `stylesheets/container_rule.rs` |
| `animation` | 对外的动画类型: 关键帧、采样、事件 | [incremental.md](incremental.md) | `servo/animation.rs` |
| `source` | 值从哪条规则、哪条声明来 (`value_source`), 给 DevTools 和裁判 | [host-interface.md](host-interface.md) | (DevTools 的规则视图) |
| `cssom` | 不用 `Engine` 的 CSSOM 函数: 行内样式文字的读改 (`style_attr_*`)、`parse_color`、`CSS.supports` | [host-interface.md](host-interface.md) | `servo/`、`dom_apis.rs` |
| `limits` | 所有上限的常量, 一处定义 | [stability.md](stability.md) | (散在各处) |
| `hash`、`text` | 热路径用的哈希表 (`FastMap`, 不用 SipHash); 不切词先判断文字里有没有某个函数或分隔符的扫描 | | |

## 和 stylo 的对应

照 stylo 的: 属性表驱动生成代码; 指定值 → 计算值两层类型; 计算值按组拆、组之间共享; 层叠的顺序 (先算一小批别的属性依赖的属性, 再算其余,
同一属性先见到的赢); 规则按最右一段分桶加祖先过滤; 依赖表的失效 (stylo 存快照, acss 在通知到时当场标); 重算提示分「重新匹配」和「只重新层叠」; 新旧值比较出影响范围.

不照 stylo 的几处, 右边是证明它值得的裁判 (做法见 [verification.md](verification.md)):

| 机制 | stylo | acss | 为什么 | 用什么证明 |
| --- | --- | --- | --- | --- |
| 元素数据 | 宿主实现几十个方法的 trait, 存快照、脏标记、选择器标记 | acss 自己存元素表, 宿主只报改动 | 快照和标记是最容易错的部分, 放在我们测得到的地方; 兄弟链接让兄弟选择器每步 O(1); 能脱离 blitz 做模糊测试 | 「增量 = 整页重算」的模糊测试; 插节点的基准比 stylo 版快 |
| 命中的规则 | 规则树: 手写引用计数的裸指针、无锁回收 | 每个元素存自己的命中列表 (`tree.rs` 的 `MatchTable`); 层叠缓存以命中列表加父样式为键 | 不用 `unsafe`; 列表很短, 直接比列表比维护一棵共享的树省 | 固定页面集上每帧样式时间和内存不比 stylo 版差 |
| 规则的增删 | 插删一条规则, 这个来源的全部规则重建索引; 之后把所有已有样式的元素过一遍 | 追加到最后一张作者表的规则直接进索引 (CSS-in-JS 的 `insertRule` 多是这种), 别的增删整个重建索引; 受影响的元素按规则的主语 (class / id / 标签) 找, 不过全部元素 (见 [incremental.md](incremental.md)「规则变了」) | CSS-in-JS 是主要负载 | 「M 条规则的页面上每帧插一条」的基准 |
| 动画 | 每帧把动画值做成声明块, 换进规则树, 整个元素重新层叠 (有时两遍) | 动画值直接盖在计算值上; 只在盖不得的属性上走层叠 | 动画和过渡多 | 动画页面上每帧样式时间比 stylo 版少; WPT `css-animations`、`css-transitions` 不低于 stylo 版 |
| 原子 | 进程级的表, 4096 个带锁的桶, 引用计数是原子量 | 每个文档一张表, `u32`, 清扫回收 | 几十个文档在不同线程上会抢同一把桶锁和同一个计数 | 多文档同时跑时每帧样式时间不随文档数涨 |
| 并行 | rayon 池 + 各处的原子量、锁、`Send` 包装 | 单线程 | 并行在文档之间 | (同上) |
| 开关 | 进程级的 pref, 每建一个文档重写一次 | 没有运行时开关; 支持什么由属性表和代码定 | 全局可变状态 | (没有可测的, 是规矩) |
| 选择器 | Servo 的 `selectors` crate | 自己写解析和匹配 | 它的匹配按选择器的段数递归, `:has()` 的子树匹配和过滤器按 DOM 深度递归, 都没有上限, 栈溢出拦不住; 表示靠 servo_arc (`unsafe`) 和地址当缓存键; 它要宿主实现的 trait 和「acss 自己存元素表」对不上 | WPT `css/selectors` |

这些对 stylo 版的数字是切换前在同一台机器上量的 (stylo 已经删了), 现在的数在 [incremental.md](incremental.md)「数字」.

## 线程和共享

- 一个文档的 `Engine` 同一时刻只有一个线程在用. libacde 里是两个线程 (JS 线程和出帧线程 `acde-render`) 轮流拿同一把 `Mutex<Engine>`, 从不同时
  (`src/render/mod.rs`). 所以 `Engine` 要 `Send`, 不用 `Sync`; 里面不用 `Rc`、不用线程局部变量.
- 进程里共享的是 `Arc<Shared>`: UA 样式表解析好的表、编译好的规则索引和依赖表、它们用到的原子. 建一次, 之后只读, 没有锁. 索引对任何 `Device`
  都成立, 不按设备缓存 (见 [cascade.md](cascade.md)「UA 样式表」).
  几个线程上的文档读同一份共享的声明块, 引用计数在线程间来回: chat 页 1 / 4 / 8 个线程各开一个文档反复加载、重算, 每个线程上的整页重算
  44 / 51 / 106 微秒, 不共享时 80 / 86 / 143 (M3 Pro, 5 个性能核, 负载 5 左右). 随线程数涨的那部分两种做法一样 (1 → 8 线程都是 +62 微秒左右),
  是机器的, 不是抢计数.
- 交给宿主的计算值是 `Arc<ComputedStyle>`, 不可变, `Send + Sync`: 绘制缓存可以留着它, 拿指针相等当「没变」的快速判断.

## 依赖

加依赖要说理由 (AGENTS.md). 现在的:

| crate | 用在哪 | 理由 |
| --- | --- | --- |
| cssparser (MPL-2.0, 作为依赖用、不改) | 分词, 块的嵌套 | 照 CSS Syntax 规范分词, 久经考验; 分词之上全是我们的. 它的嵌套上限我们显式设 ([stability.md](stability.md)) |
| url | `url()` 照 WHATWG URL 规则对样式表或文档的地址解析 | 和 blitz-dom 用同一个 crate, 算出的地址和宿主逐字节一样 |
| log | 诊断 | AGENTS.md 的规矩 |
| toml、serde (只在 build.rs 和测试) | 读属性表 | 表是数据文件, 构建和「和 webref 对」的测试读同一份 |
| serde_json、html5ever (只在测试) | 读 webref 的 `css.json`; 把 WPT 的 HTML 夹具装进测试用的 DOM | 裁判的输入 |

哈希表默认用标准库的; 热路径上 (层叠、规则索引、匹配、依赖表) 用 `hash` 的 `FastMap`.

## 功能范围

属性做到「解析、算出计算值、序列化」三样都对, 就能过 WPT 里对应的测试, 不管 blitz 排版和绘制用不用得上. 所以属性的范围是 Chrome 支持的那些.
记分板上有「webref 的属性里做了多少」这个数.

| 范围 | 做 | 不做 (解析成合法但不生效, 或不解析) |
| --- | --- | --- |
| at 规则 | `@media` (含范围写法、`prefers-reduced-motion`、`prefers-reduced-transparency`、`prefers-color-scheme`、`prefers-contrast`)、`@supports`、`@layer`、`@import`、`@font-face`、`@keyframes`、`@property`、`@container` (尺寸查询、样式查询 `style(…)`、滚动状态查询 `scroll-state(…)`)、`@namespace`、`@counter-style`、`@scope`; `@starting-style`、`@position-try` | `@page`、`@view-transition`、`@font-feature-values`、`@font-palette-values`: 解析后忽略 |
| 嵌套 | CSS Nesting (`&`、嵌套的 at 规则) | |
| 选择器 | Selectors 4: `:is()`、`:where()`、`:not()`、`:has()`、`:nth-child(of)`、结构类、状态类 (宿主给状态位)、`:lang()`、`:dir()`、`:focus-visible`、`:focus-within`、`:target`、表单状态; 伪元素 `::before`、`::after`、`::marker`、`::placeholder`、`::selection`、`::first-letter`、`::first-line`、`::backdrop`、`::file-selector-button`; 影子树里的 `:host`、`:host()`、`:host-context()`、`::slotted()`、`::part()` (带 `exportparts`) | `:visited` 永不命中 (链接都是 `:link`) |
| 值 | `var()`、`env()`、`attr()` (字符串)、`calc()` 和全部数学函数、Color 4 / 5 (`color()`、`lab`、`oklch`、`color-mix()`、`light-dark()`、相对颜色)、逻辑属性和书写模式、`anchor()` / `anchor-size()`、`position-area` 和 `@position-try` 这类锚点定位的值 (锚点的位置由宿主答) | 带类型的 `attr()` |
| 文档模式 | 标准模式; 怪异模式里和样式有关的 (class 和 id 的大小写、`:hover` / `:active`、不带单位的长度、不带 `#` 的颜色、关键字字号, 见 [host-interface.md](host-interface.md)「怪异模式」) | 怪异模式的排版 (表格、百分比高度、行高), 归宿主 |
| Shadow DOM | 样式的封装: 影子树的表只管自己的树和宿主, 文档的规则进不去, 层叠按树的内外排 (见 [cascade.md](cascade.md)「Shadow DOM」) | 影子树里的 `@keyframes` 名字、`@font-face`、`@property` 不分树 (全文档一份) |
| 其他 | | 打印 / 分页媒体 |
