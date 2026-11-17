# 架构

acss 只管样式. 树归 blitz-dom: blitz-dom 实现 acss 的树接口 (读父子兄弟、标签、属性、元素状态, 存每个元素的样式数据), 拿 acss 的计算值交给
taffy 排版、blitz-paint 绘制. acss 不依赖 blitz.

## 我们的场景

和 stylo 的场景 (浏览器里一个大页面) 不一样的地方, 设计照这些来:

- **一个进程里几十个文档同时活着**: 桌面是一张网页, 每个窗口一个 web, 每个 web 一条 JS 线程 (acdert `docs/runtime/architecture.md`
  「进程与线程」). 并行在文档之间, 不在一棵树里面.
- **页面多是应用界面**: React / Vue 这类框架, CSS-in-JS 不停插规则, hover、焦点、过渡和动画多, 树改得频繁, 每次改动小.
- **一个文档出错不能带掉别的**: 段错误和 abort 带掉整个运行时, panic 只结束这个 web. 现在 acdert 用 `catch_unwind` 兜住样式计算
  (`src/render/mod.rs` 的 `engine.resolved()`), 出错就丢一帧; acss 的目标是用不到这层兜底.

## 线程

每个文档在自己的线程上单线程算样式, 不建全局线程池, 不加全局锁 (stylo 的并行遍历走全进程一个带锁的 rayon 池, 所以 blitz-dom 现在缺省就是
`StyleThreading::Sequential`). 进程里共享的只有建好就不变的数据, 用 `Arc`, 建一次: UA 样式表编译好的规则索引、atom 表、属性的初始值.

## 模块

先定的划分, 做的时候按实际调整, 改了就改这张表. 「stylo 里」一栏是学设计时去读的地方, 不是拷的来源.

| 模块 | 做什么 | stylo 里 |
| --- | --- | --- |
| `properties` | 属性表 (唯一来源) 和由它生成的: 每个属性的解析、计算、继承、动画插值、序列化; 简写的展开 | `properties/` (`longhands.toml`、`shorthands.toml`、`*.mako.rs`) |
| `values` | 指定值 (specified) 和计算值 (computed) 的类型: 长度、颜色、`calc()`、渐变、变换… | `values/` |
| `parser` | 在 cssparser 的分词之上解析规则和声明; 出错的条目照规范丢掉 | `parser.rs`、`stylesheets/rule_parser.rs` |
| `stylesheets` | 样式表和规则: `@media`、`@supports`、`@layer`、`@container`、`@import`、`@font-face`、`@keyframes`; 增量插删规则 | `stylesheets/`、`stylesheet_set.rs` |
| `selectors` | 选择器的解析和匹配, 包括 `:has()`、`:is()` / `:where()`、伪元素; 祖先 bloom filter 快速排除后代选择器 | `selectors` crate、`bloom.rs`、`selector_parser.rs` |
| `rules` | 编译好的规则索引: 按最右一段的 id / class / 标签 / 属性分桶; 层叠顺序 (来源、`!important`、layer、特异性、出现顺序) | `stylist.rs`、`selector_map.rs`、`rule_collector.rs`、`rule_tree/` |
| `cascade` | 把命中的声明按顺序应用, `var()` 替换, 算出计算值; 按元素修正 (`display` 的 blockify 之类) | `properties/cascade.rs`、`custom_properties.rs`、`style_adjuster.rs` |
| `style` | 计算值的存放: 按组拆 (可继承的、不继承的), 组之间 `Arc` 共享, 改的时候才复制 | `properties/` 生成的 `ComputedValues` 和 style struct |
| `sharing` | 规则和状态都一样的兄弟 / 表兄弟元素直接复用计算值 | `sharing/`、`rule_cache.rs` |
| `invalidation` | 编译样式表时记下每个 class / id / 属性 / 状态被哪些选择器用到; DOM 变了按它算出要重算的范围 (只算自己、算子树、算后面的兄弟), `:has()` 往左找锚 | `invalidation/element/` |
| `damage` | 新旧计算值比较, 得出影响的是排版、只是绘制, 还是都不影响 | `servo/restyle_damage.rs`、`matching.rs` |
| `animation` | CSS 动画和过渡: 当前值、只更新动画值不重跑层叠、事件 (`animationstart` / `transitionend`…) | `servo/animation.rs` |
| `traversal` | 单线程遍历, 只走标脏的子树 | `traversal.rs`、`driver.rs` |
| `computed_style` | 给 `getComputedStyle`、DevTools、`CSS.supports` 的查询接口 | `servo/` 和 blitz-dom 的 `resolved_style.rs` |

依赖:

- **cssparser** (crates.io, Servo 的分词器, MPL-2.0, 作为依赖用、不改): 照 CSS Syntax 规范分词. 分词之上全是我们的.
- **selectors**: 提议自己写, 不用 Servo 的 selectors crate (MPL-2.0), 等用户确认. 理由: 匹配、bloom filter 和失效紧耦合, 要按我们的
  树接口和失效设计来; 用户定的是实现自己写. 用 crate 的好处是现成、久经考验, 坏处是失效要迁就它的内部结构.

## 属性表

一张表是唯一来源, 写在仓库里, 构建时生成代码 (build.rs 或 proc-macro, 不用 Python). 每个属性一条: 名字、语法 (值的类型)、初始值、是否继承、
动画类型、影响什么 (排版 / 绘制 / 都不)、所属组、规范链接. 初版的名字、语法、初始值、是否继承、动画类型打算从 W3C 的规范数据 (webref 的
`@webref/css`; 内容和许可证还没核实, 做属性表时先查) 生成; 影响什么和所属组是我们的设计, 手写.

## 上限

| 什么 | 上限 | 超了怎么办 |
| --- | --- | --- |
| (做到对应模块时填) | | |

## 接到 blitz-dom

blitz-dom 里用 stylo 类型的地方: 38 个文件 423 处, stylo_taffy 343 处, blitz-paint 12 个文件 (2026-11-17 数的). 先在 blitz-dom 抽出
一层自己的样式接口, 下面接着 stylo, 确认行为不变 (WPT 结果一致); 然后同一层下面换成 acss. acss 的计算值直接做成 taffy 和 blitz-paint 用的
类型, stylo_taffy 这层转换去掉.
