# 发过的版本

发过的每一版. 怎么发见 AGENTS.md「协作规则」. 「blitz 要接」= 对外类型或签名变了, blitz 升到这一版时要跟着改.
「提交」是发布用的那个提交. 新发一版就在表尾加一行, 发版提交 (`git log -- Cargo.toml`) 的正文写同样的内容.

| 版本 | 日期 | 提交 | 改了什么 | blitz 要接 |
| --- | --- | --- | --- | --- |
| 0.0.1 | 2026-11-18 | `3481b6c` | 第一次发版 (阶段 2 验收之后) | |
| 0.0.2 | 2026-11-19 | `1b2f73f` | 伪元素样式、字体量度、`@scope`、带类型的自定义属性 | |
| 0.0.3 | 2026-11-19 | `2586181` | `value_source` (值来自哪条规则、哪条声明) | 否 |
| 0.0.4 | 2026-11-19 | `1f85164` | 间隙装饰、`text-box` / `text-spacing` / `initial-letter` | 是: `FontMetrics` 多了 `line_spacing` |
| 0.0.5 | 2026-11-19 | `802e32a` | 增量重算 (阶段 4 前四片)、层叠结果缓存和祖先过滤、性能 | |
| 0.0.6 | 2026-11-19 | `0000795` | 动画和过渡 (插值、`@keyframes`、时钟、事件)、`calc-size()` | 是: `ValueSource::Animation`、`SizeOf::CalcSize` |
| 0.0.7 | 2026-11-20 | `0f185d6` | 增量提速 (相似元素共用命中列表等)、每帧动画快路、动画和过渡的修正、`progress()` / `random()` | 否 |
| 0.0.8 | 2026-11-20 | `7d35abd` | `::before` / `::after` 的动画和过渡、自定义属性分层和 `var()` 替换缓存、选择器匹配提速、不渲染的元素取消动画 | 是: `AnimationEvent::pseudo` |
| 0.0.9 | 2026-11-21 | `844599d` | `@container` 全程 (宿主给容器尺寸、`containers_changed`)、`cq*` 单位、改动清单 (`StyleChange` / `take_changes`)、`original_display`、`calc()` 的范围夹在 `ComputedLp` 里、`effective_zoom()`、`-webkit-box` (`Inside::WebkitBox`)、XML 文档里的元素、增量提速、`text-decoration-inset: auto` 插值 | 是 |
| 0.0.10 | 2026-11-21 | `ba7b0e8` | `rgb()` / `rgba()` 透明度照 Chrome (逗号写法存 n/255、写最短小数)、`CalcSize::size_free()`、`vi` / `vb` 跟书写方向、书写方向和父盒子不同的 `inline` 变 `inline-block` (`ParentBox`) | 否 (blitz 要用新加的 `CalcSize::size_free()`) |
| 0.0.11 | 2026-11-22 | `85c2fff` | getComputedStyle 由 acss 答要用的 `ComputedTransform::used_css`、`:heading()` 的 `headingoffset` / `headingreset`、`var()` 环照 css-values-5、`attr()` 污点照每次替换、`display` 和书写模式的兼容值、容器查询里的 `sibling-index()` 等 20 多处修正 | 是: `used_css`, `ComputedAngle::Deg` 改成 `f64` |
| 0.0.12 | 2026-11-23 | `cd11542` | blitz 去掉 stylo 要用的接口: CSSOM 走规则路径、`@import` 由宿主取 (`pending_imports` / `set_import_sheet`, 带 origin-clean)、`font_faces`、`style_attr_*` 和 `parse_color` 自由函数、`anonymous_style`、`sheet_disabled`、`SheetStats::declarations`、`rule_path_readable`; getComputedStyle 补六个属性 (`position-area`、`position-try-*`、`-webkit-mask-position-x` / `-y`、`-webkit-text-security`、`-webkit-border-image`; webref 例外多 5 条) | 是: `set_import_sheet` 多一个参数, `mask_position` 没了 |
| 0.0.13 | 2026-11-23 | `57aa709` | `prefers-reduced-transparency` 跟 `Device.reduced_transparency` | 是: `Device` 多一个字段 |
| 0.0.14 | 2026-11-23 | `635c320` | `@counter-style` 描述符查值、`:has()` 候选往锚走的步记进 `:has()` 的预算、媒体类型转义写回、字符串里转义碰到结尾丢掉、没有元素的地方不收 `sibling-index()`、`:lang()` 和默认命名空间的序列化 | 否 |
| 0.0.15 | 2026-11-23 | `0340e4f` | `Device.accent` (系统强调色, `AccentColor` 跟随它, `AccentColorText` 按对比度取黑或白) | 是: `Device` 多一个字段 |
| 0.0.16 | 2026-11-24 | `606e9f8` | UA 样式表进程里只解析、索引一次, 各文档共用 | 是: `Shared::new` 改收多张表的文字, `Engine::shared_sheets()` |
| 0.0.17 | 2026-11-24 | `be9929a` | 只有视口大小变了时按翻转的媒体查询下的规则和用了视口或容器单位的元素重算 (以前整页重算), 视口单位做阈值的 `@container` 仍整页重算; 只改声明时复用命中列表; 声明块 `css_text` 的简写表只建一次; `anchor()` / `anchor-size()`; 声明块按名字查不走 SipHash 等解析提速 | 是: `Engine::set_device` 返回 `bool` (生效的规则是不是可能变了), blitz 据此决定要不要重读 `@font-face` |
| 0.0.18 | 2026-11-24 | `d7c7920` | SVG 呈现属性按 SVG 的规则解析 (`Engine::set_presentation_attributes`: 不带单位的长度和角度、`d` 的路径数据、`transform` 的 SVG 写法); 只有片段的 `url(#x)` 计算值保持原文 (含首尾空格的); 线性渐变计算值省掉朝下的角度; 级联只走设了的长写; 计算值 `offset-rotate: auto` 带角度; `anchor-name` 等 13 个长写 | 是: blitz 改用 `set_presentation_attributes` 交 SVG 元素的呈现属性 |
| 0.0.19 | 2026-11-25 | `9f2944e` | `:dir(ltr)` / `:dir(rtl)` 照 HTML 的 directionality (`dir`、`<bdi>`、`<input type=tel>`), `dir=auto` 问新的 `Host::auto_direction`; `dir` 和 `type` 变了、宿主报 `Engine::direction_changed` 时失效 | 是: 宿主实现 `Host::auto_direction` (默认 `None` 当 `ltr`), 文字变了报 `direction_changed` |
| 0.0.20 | 2026-11-26 | `4cab6ca` | UA 样式表的选择器认 `:-moz-table-border-nonzero` (HTML 对 `table` 的 `border` 属性「不是 0」的要求), blitz UA 表里有边框的表格和单元格的规则不再被丢掉 | 否: 接口不变, blitz 钉到这一版后 `<table border>` 有边框 |
| 0.0.21 | 2026-11-27 | `151996c` | 宿主给的环境变量 (`Engine::set_environment`, `env()` 先问宿主再用内置表, 只重算读过 `env()` 的元素); `app-region` (别名 `-webkit-app-region`, webref 例外多 1 条); `engine.rs`、`cascade.rs`、`substitute.rs` 按职责拆成子模块 (行为不变) | 是: blitz 透出 `set_environment`, 读 `app_region()` 的计算值 |
| 0.0.22 | 2026-12-01 | `5817061` | 动画和过渡的时间、事件的 `elapsedTime` 用双精度 (100ms 报 0.1, 不再是 0.10000000149), 照 Chrome 按秒算; 一帧里的事件按预定时间排, 同时刻过渡在先; `animationcancel` 报取消那一刻的活动时间 (WPT `event-dispatch.tentative.html`) | 是: `Seconds` 和 `Time::seconds` 改成 `f64`; blitz 钉到这一版, 事件的 `elapsed` 才是双精度、按预定时间排 |
| 0.0.23 | 2026-12-02 | `bc2b3b6` | 重算提速 (VSCodium 在 Dopame 里启动时页面线程的重算从约 200 ms 一次降到几毫秒): 整页重算算完和旧的一样就留旧的 `Arc` (伪元素也是), 自定义属性表内容没变时留旧的 `Arc`、一次重算里同一对表只比一次 (`CUSTOM_MAP_MEMO`); `add_sheet_with` (`SheetSetup`: 基地址、`@scope` 的根、启停) 加表时一起给, 不再整页重算、重建索引, 三个 setter 给的值没变时什么都不做; `ComputedStyle::same_with` 公开 | 是: blitz 改用 `add_sheet_with` 加 `<style>` / `<link>` 的表, 比较样式画没画变用 `same_with` |
| 0.0.24 | 2026-12-02 | `f260e14` | `:nth-child(… of S)` / `:nth-last-child(… of S)` 不再让任何 DOM 改动都整页重算: `S` 用到的键改了, 标改动的元素的父的所有孩子 (新的依赖角色「下标」和父上的 `CHILD_NTH_OF_*` 标记); VS Code 工作台页上改 class / 悬停 / 插一棵子树的重算从约 20–35 ms 降到 0.2–0.7 ms. 判断「只有不继承的值变了」时自定义属性表也按 `CustomMemo` 比, 主题变量一变不再每个有孩子的元素展开两份表 | 否: 接口不变, blitz 钉到这一版就行 |
| 0.1.0 | 2026-12-07 | `v0.1.0` | Shadow DOM 样式表按树隔离, 支持 `:host` 和 `::slotted()`; 修正 slot 分配变化后的重算和被拒 CSSOM 插入的原子性; 重算比较样式组时只比一次, 同时补强回归测试 | 是: `SheetSetup::tree`、`Engine::set_sheet_tree`、`Engine::set_shadow_child` 和 `Host::shadow_child` |
| 0.1.1 | 2026-12-07 | `v0.1.1` | 压缩可选 atom 和元素的 `:has()` 锚点存储, 缩短初始样式缓存的锁持有时间 | 否 |
| 0.1.2 | 2026-12-14 | `v0.1.2` | build 和 dev 依赖的 serde 从被撤回 (yank) 的 1.0.229 改钉 1.0.230, 依赖它的 crate 才能解析; 代码没变 | 否 |
| 0.1.3 | 2026-12-14 | `v0.1.3` | 加、删、改带 `@keyframes` 的表 (和 CSSOM 改 `@keyframes`) 不再整页重算, 只重算 `animation-name` 用到这些名字的元素, 追加的 `@keyframes` 也不再让规则索引重建 (Trilium 打开集合时加一张表 8.5 ms → 0.7 ms); `animation-timeline` 不是 `auto` 的动画 (`scroll()`、`view()`、`none`、命名时间线) 不再按文档时钟跑, 以前时长 `auto` 的滚动动画一开始就停在最后一帧 (Trilium 的滚动条手柄贴在底上) | 否: 接口不变, acrender 钉到这一版就行 |
| 0.1.4 | 2026-12-14 | `v0.1.4` | 滚动驱动的动画真正跑起来: `scroll()`、`view()`、命名的 `scroll-timeline` / `view-timeline` 和 `timeline-scope`, 视图时间线的范围 (cover、contain、entry、exit 和两个 crossing) 和 `view-timeline-inset`; 新属性 `scroll-timeline*`、`view-timeline*`; `animation-duration` 的计算值保留 `auto`; `::before` / `::after` 是否生成时尺寸容器查询照常求值 (以前一律不成立) | 是: 宿主实现 `Host::scroll_geometry` 和 `Host::box_in_scroller` (有默认值, 不实现就没有滚动时间线), 每帧排版后调 `Engine::timelines_changed`, 返回 true 再算一次样式 |
| 0.1.5 | 2026-12-15 | `v0.1.5` | 简写 `view-timeline` 也设 `view-timeline-inset` (每项「名字 [轴 \|\| inset]」), 照规范和 webref 的语法; webref 的长写表没列 inset, 例外文件加了一条 | 否: 接口不变, acrender 钉到这一版就行 |
| 0.1.6 | 2026-12-21 | `v0.1.6` | 尺寸容器 (`container-type: size` / `inline-size`) 不再算作 `position: fixed` 的包含块; 算出来的长度超过 Blink 的 CSS 长度上限时饱和到上限 (`calc(infinity * 1px)` 不再让整页画不出来); 删掉父节点时不再逐层重标已脱离的子树 (O(n²) → 线性); `color-gamut` 和 `dynamic-range` 媒体查询跟随设备, 以前固定为 srgb 和 standard | 是: `Device` 多了 `color_gamut` (`ColorGamut`: srgb < p3 < rec2020) 和 `high_dynamic_range`, 用 `..Default::default()` 构造的宿主不用改; 想让查询跟随屏幕就填这两项 |
| 0.1.9 | 2026-12-23 | `v0.1.9` | SVG 不再经 usvg 要用的接口: 元素在另一个父亲下的样式 (`Engine::style_under`, `<use>` 复制出来的内容按它继承, 选择器不越过复制的根), 另一个文档里的元素的样式 (`Engine::style_elsewhere`), 读到第一个错误为止的路径, 渐变算出来的插值色彩空间 (`ComputedGradient::interpolation()`), `dominant-baseline` / `alignment-baseline` 的 SVG 1.1 旧关键字, SVG 属性里的 `blur(3)` 和 `hue-rotate(45)` 无效, `-webkit-clip-path`; `@position-try` 只留规范列出的属性; `@font-face` 的 `oblique 0` 没有单位时无效; 一条路径可以有 1,048,576 个命令 (以前 65,536). `v0.1.7` 和 `v0.1.8` 打了标签但没有发到 crates.io, 它们的内容都在这一版 | 否: 只加接口, acrender 0.2.0 用它们画 SVG |
