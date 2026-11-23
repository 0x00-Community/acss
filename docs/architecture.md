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

- **一个进程里几十个文档同时活着**: 桌面是一张网页, 每个窗口一个 web (acdert `docs/runtime/architecture.md`「进程与线程」). 并行在文档之间,
  不在一棵树里面.
- **页面多是应用界面**: React / Vue 这类框架, CSS-in-JS 不停插规则, hover、焦点、过渡和动画多, 树改得频繁, 每次改动小. 所以「插一条规则」
  「加一个 class」「插一个节点」「动画走一帧」这四件事的代价要和改动的大小成正比, 不和文档的大小成正比.
- **一个文档出错不能带掉别的**: 段错误和 abort (栈溢出也是 abort) 带掉整个运行时, panic 只结束这个 web. 现在 acdert 用 `catch_unwind` 兜住样式计算
  (`src/render/mod.rs`), 出错就丢一帧再 `repair_after_panic`; acss 的目标是用不到这层兜底.
- **桌面连着跑几天几周**: 不回收的表 (字符串、规则、缓存) 都会涨, 每张表要有回收的办法或上限.

## 从硬规矩推出来的做法

AGENTS.md 的硬规矩 (不写 `unsafe`、不 panic、不许下标访问、输入有上限) 决定了下面四条, 所有模块都照这个写:

1. **编号代替指针.** 规则、选择器、声明块、命中列表、元素都放在按编号取的表里, 互相用带类型的 `u32` 编号引用. 取不到是 `None`, 不是崩
   (怎么处理见 [stability.md](stability.md)「出错怎么办」). stylo 里靠裸指针和地址当键的地方 (规则树、选择器、缓存的键) 都换成编号.
2. **不按输入的深度递归.** 元素表存了父、首子、末子、前后兄弟的链接, 遍历子树不用栈 (有子走子, 没子走后兄弟, 再没有就往上找);
   选择器匹配、`var()` 替换、`calc()` 求值用显式栈; 解析的嵌套层数有上限. 允许的递归只有深度是常数的那种.
3. **每个文档一个 `Engine`, 进程里没有可变的全局状态.** 没有全局原子表、全局开关 (stylo 的 pref 是进程级的原子量)、线程局部变量、全局锁.
   共享的只有建好就不变的数据.
4. **出错是数据, 不是控制流.** 坏的 CSS 照规范丢掉那一条; 超了上限当无效值; 内部不变量坏了 (编号取不到) 记日志、把文档标成「下次整页重算」,
   这一帧用旧样式.

## 一次重算怎么走

```
宿主的改动通知 ─┐                       ┌─ 设备变了 / 字体到了 / 时钟
                ▼                       ▼
        元素表 (含快照)        样式表 → 规则索引 + 依赖表
                │                       │
                └──────► 失效: 算出哪些元素要重新匹配 / 只重新层叠 / 只换动画值
                                │
                         遍历 (只走标脏的路径, 先序, 无栈)
                                │ 每个元素:
          收集命中的规则 → 命中列表 (去重存表, 编号是缓存键)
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

一个 crate `acss`, 加一个过程宏 crate `acss-derive` (给值类型派生解析、序列化、插值). 模块之间只经公开项往来. 「stylo 里」一栏是学设计时去读的
地方, 不是拷的来源.

| 模块 | 做什么 | 细节 | stylo 里 |
| --- | --- | --- | --- |
| `table` | 带类型编号的表 (槽位复用)、位集 | [data-model.md](data-model.md) | (没有, stylo 用指针) |
| `atom` | 原子: 标签、id、class、属性名变成 `u32`; 三层 (编译期、进程共享、文档) | [data-model.md](data-model.md) | `string_cache`、`stylo_atoms` |
| `properties` | 属性表 (唯一来源) 和由它生成的: 属性编号、声明的枚举、分发、元数据; 简写的展开和序列化 | [data-model.md](data-model.md) | `properties/` |
| `values` | 指定值和计算值的类型: 长度、颜色、`calc()`、渐变、变换…; 解析、计算、序列化、插值 | [data-model.md](data-model.md) | `values/` |
| `parser` | 在 cssparser 的分词之上解析规则和声明; 出错的条目照规范丢掉 | [cascade.md](cascade.md) | `parser.rs`、`stylesheets/rule_parser.rs` |
| `stylesheets` | 样式表和规则树; 单条规则的插删改; 整表换文字时按规则对比出差量 | [cascade.md](cascade.md) | `stylesheets/`、`stylesheet_set.rs` |
| `selectors` | 选择器的解析、表示、匹配 (显式栈), 祖先 bloom filter, `:has()` | [cascade.md](cascade.md) | `selectors` crate、`bloom.rs` |
| `index` | 规则索引: 按最右一段的 id / class / 属性名 / 标签分桶, 条目能删; 条件 (`@media`…)、layer、出现顺序 | [cascade.md](cascade.md) | `stylist.rs`、`selector_map.rs` |
| `matching` | 给一个元素收集命中的规则, 排序, 得到命中列表 | [cascade.md](cascade.md) | `rule_collector.rs`、`rule_tree/` |
| `cascade` | 把命中的声明按优先级应用, `var()` 替换, 算出计算值; 按元素修正 (blockify 之类) | [cascade.md](cascade.md) | `properties/cascade.rs`、`custom_properties.rs`、`style_adjuster.rs` |
| `style` | 计算值的存放: 按组拆, 组之间 `Arc` 共享, 改的时候才复制 | [data-model.md](data-model.md) | 生成的 `ComputedValues` |
| `cache` | 层叠结果缓存、兄弟共享 | [cascade.md](cascade.md) | `sharing/`、`rule_cache.rs` |
| `tree` | 元素表: 每个元素样式要用的那份数据 (链接、标签、id、class、状态、样式数据), class / id 到元素的倒排表, 快照 | [host-interface.md](host-interface.md)、[incremental.md](incremental.md) | `data.rs` 加宿主实现的 `TElement` |
| `invalidation` | 依赖表 (每个 class / id / 属性 / 状态被哪些选择器用到); 规则变了、DOM 变了、条件翻转了, 各算出要重算的元素 | [incremental.md](incremental.md) | `invalidation/` |
| `traversal` | 单线程、无栈、只走标脏的路径 | [incremental.md](incremental.md) | `traversal.rs`、`driver.rs`、`matching.rs` |
| `damage` | 新旧计算值比较, 得出影响范围 | [incremental.md](incremental.md) | `servo/restyle_damage.rs` |
| `animation` | CSS 动画和过渡: 状态、采样、事件; 动画值盖在计算值上 | [incremental.md](incremental.md) | `servo/animation.rs`、`values/animated/` |
| `media` | 设备、媒体查询、容器查询的求值 | [incremental.md](incremental.md) | `device/`、`queries/`、`stylesheets/container_rule.rs` |
| `query` | 给 `getComputedStyle`、DevTools (命中的规则)、`CSS.supports`、`matchMedia`、`querySelector` 的查询 | [host-interface.md](host-interface.md) | `servo/`、`dom_apis.rs` 和 blitz-dom 的 `resolved_style.rs` |
| `engine` | 对外的入口, 上面这些的编排 | [host-interface.md](host-interface.md) | `stylist.rs`、`context.rs` |
| `limits` | 所有上限的常量, 一处定义 | [stability.md](stability.md) | (散在各处) |

## 和 stylo 的对应

照 stylo 的: 属性表驱动生成代码; 指定值 → 计算值两层类型; 计算值按组拆、组之间共享; 层叠的顺序 (先算一小批别的属性依赖的属性, 再算其余,
同一属性先见到的赢); 规则按最右一段分桶加祖先 bloom filter; 快照 + 依赖表的失效; 重算提示分「重新匹配」和「只重新层叠」; 新旧值比较出影响范围.

不照 stylo 的, 每条都是我们的提议 (AGENTS.md「我们的提议」), 右边是证明它值得的裁判 (做法见 [verification.md](verification.md)):

| 机制 | stylo | acss | 为什么 | 用什么证明 |
| --- | --- | --- | --- | --- |
| 元素数据 | 宿主实现几十个方法的 trait, 存快照、脏标记、选择器标记 | acss 自己存元素表, 宿主只报改动 | 快照和标记是最容易错的部分, 放在我们测得到的地方; 兄弟链接让兄弟选择器每步 O(1) (blitz-dom 现在每步扫父节点的子节点列表); 能脱离 blitz 做模糊测试 | 「增量 = 整页重算」的模糊测试; WPT 跑的时候对账差异数为 0; 插节点的基准比 stylo 版快 |
| 命中的规则 | 规则树: 手写引用计数的裸指针、无锁回收 | 命中列表去重存表, 编号当缓存键 | 不用 `unsafe` 得到同样的 O(1) 缓存键; 列表很短, 去重比逐层查树省 | 固定页面集上每帧样式时间和内存不比 stylo 版差 |
| 规则的增删 | 插删一条规则, 这个来源的全部规则重建索引; 之后把所有已有样式的元素过一遍 | 索引的条目能单条插删; 用 class / id 的倒排表直接找到受影响的元素, 再用整条选择器确认 | CSS-in-JS 是主要负载 | 「M 条规则的页面上每帧插一条」的基准, 时间不随 M 和元素数涨 |
| 动画 | 每帧把动画值做成声明块, 换进规则树, 整个元素重新层叠 (有时两遍) | 动画值直接盖在计算值上; 只在盖不得的属性上走层叠 | 动画和过渡多 | 动画页面上每帧样式时间比 stylo 版少; WPT `css-animations`、`css-transitions` 不低于 stylo 版 |
| 原子 | 进程级的表, 4096 个带锁的桶, 引用计数是原子量 | 每个文档一张表, `u32`, 清扫回收 | 几十个文档在不同线程上会抢同一把桶锁和同一个计数 | 多文档同时跑时每帧样式时间不随文档数涨 |
| 并行 | rayon 池 + 各处的原子量、锁、`Send` 包装 | 单线程 | 并行在文档之间 | (同上) |
| 开关 | 进程级的 pref, 每建一个文档重写一次 | 没有运行时开关; 支持什么由属性表和代码定 | 全局可变状态 | (没有可测的, 是规矩) |

## 线程和共享

- 一个文档的 `Engine` 同一时刻只有一个线程在用. acdert 里是两个线程 (JS 线程和出帧线程 `acde-render`) 轮流拿同一把 `Mutex<Engine>`, 从不同时
  (`src/render/mod.rs`). 所以 `Engine` 要 `Send`, 不用 `Sync`; 里面不用 `Rc`、不用线程局部变量.
- 进程里共享的是 `Arc<Shared>`: UA 样式表解析好的表、编译好的规则索引和依赖表、它们用到的原子 (进程共享层). 建一次, 之后只读, 没有锁
  (2026-11-24 起; 索引对任何 `Device` 都成立, 不按设备缓存, 见 [cascade.md](cascade.md)「UA 样式表」). 属性的初始值另有进程级的一次性
  解析 (acss `b1f7aca`).
  几个线程上的文档读同一份共享的声明块, 引用计数在线程间来回: chat 页 1 / 4 / 8 个线程各开一个文档反复加载、重算, 每个线程上的整页重算
  44 / 51 / 106 微秒, 共享前 80 / 86 / 143 (M3 Pro, 5 个性能核, 负载 5 左右). 随线程数涨的那部分前后一样 (1 → 8 线程都是 +62 微秒左右), 是机器的, 不是抢计数.
  编译期就定下的 (属性表、关键字、HTML / SVG 的标签名和属性名的原子) 是常量.
- 交给宿主的计算值是 `Arc<ComputedStyle>`, 不可变, `Send + Sync`: 绘制缓存可以留着它, 拿指针相等当「没变」的快速判断.
- stylo 0.22 在 blitz-dom 里也是顺序遍历 (`StyleThreading::Sequential` 是缺省, acdert 没改), 它的 rayon 池不会被建; 但它的进程级状态都在:
  pref、UA 层叠数据缓存的全局 `Mutex`、原子表.

## 依赖

加依赖要说理由 (AGENTS.md). 现在定的:

| crate | 用在哪 | 理由 |
| --- | --- | --- |
| cssparser (MPL-2.0, 作为依赖用、不改) | 分词, 块的嵌套 | 照 CSS Syntax 规范分词, 久经考验; 分词之上全是我们的. 它的嵌套上限我们显式设 ([stability.md](stability.md)) |
| log | 诊断 | AGENTS.md 的规矩 |
| toml、serde (只在 build.rs 和测试) | 读属性表 | 表是数据文件, 构建和「和 webref 对」的测试读同一份 |
| syn、quote、proc-macro2 (只在 `acss-derive`) | 派生宏 | 值类型的解析、序列化、插值按字段生成, 手写容易漏 |

不用 Servo 的 selectors crate (提议, 等用户确认). 2026-11-17 读它的源码: 匹配按选择器的段数递归, `:has()` 的子树匹配和过滤器按 DOM 深度递归, 都没有
上限, 栈溢出我们拦不住; 表示靠 servo_arc (51 处 `unsafe`) 和地址当缓存键; 它要宿主实现的 trait 和「acss 自己存元素表」对不上. 用它的好处是现成、
久经考验.

哈希表先用标准库的, 换实现 (hashbrown、别的哈希函数) 等性能基线有了按数字定.

## 功能范围

属性做到「解析、算出计算值、序列化」三样都对, 就能过 WPT 里对应的测试, 不管 blitz 排版和绘制用不用得上. 所以属性的范围是 Chrome 支持的那些,
先做 blitz 读的约 205 个和 stylo servo 模式有的 298 个 (保证不变坏), 再补 servo 模式没有的 (`accent-color`、`field-sizing`、`scrollbar-gutter`、
`content-visibility`…). 记分板上有「webref 的 822 个属性里做了多少」这个数.

| 范围 | 做 | 不做 (解析成合法但不生效, 或不解析) |
| --- | --- | --- |
| at 规则 | `@media` (含范围写法、`prefers-reduced-motion`、`prefers-reduced-transparency`、`prefers-color-scheme`、`prefers-contrast`)、`@supports`、`@layer`、`@import`、`@font-face`、`@keyframes`、`@property`、`@container` (尺寸查询; 样式查询在后)、`@namespace`、`@counter-style`、`@starting-style`、`@scope` (后两个排在后面) | `@page`、`@position-try`、`@view-transition`、`@font-feature-values`、`@font-palette-values`: 解析后忽略 |
| 嵌套 | CSS Nesting (`&`、嵌套的 at 规则) | |
| 选择器 | Selectors 4: `:is()`、`:where()`、`:not()`、`:has()`、`:nth-child(of)`、结构类、状态类 (宿主给状态位)、`:lang()`、`:dir()`、`:focus-visible`、`:focus-within`、`:target`、表单状态; 伪元素 `::before`、`::after`、`::marker`、`::placeholder`、`::selection`、`::first-letter`、`::first-line`、`::backdrop`、`::file-selector-button` | `:visited` 永不命中 (链接都是 `:link`, 和现在一样); `:host`、`::slotted()`、`::part()` 能解析, 永不命中 |
| 值 | `var()`、`env()`、`attr()` (字符串)、`calc()` 和全部数学函数、Color 4 / 5 (`color()`、`lab`、`oklch`、`color-mix()`、`light-dark()`、相对颜色)、逻辑属性和书写模式 | 带类型的 `attr()` |
| 文档模式 | 标准模式 | 怪异模式 (宿主现在也只有标准模式) |
| Shadow DOM | | 宿主没有. 规则的优先级里给「所在的树」留了位, 以后加不用改存放 |
| 其他 | | 打印 / 分页媒体, 锚点定位 |
