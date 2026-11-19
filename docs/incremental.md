# 增量: 失效、遍历、动画、影响范围

东西变了之后只重算受影响的元素. 一个元素怎么算见 [cascade.md](cascade.md); 元素表和宿主的通知见 [host-interface.md](host-interface.md).

验收的说法只有一句: **增量算出来的和整页从头算的一样** ([verification.md](verification.md)). 这一篇里所有的「只重算这些」都是优化, 拿这一句当裁判.

## 现在的做法 (2026-11-19, 阶段 4 第一片)

上面是完整的设计; 第一片先做「标记 + 只走脏路径 + 值没变就停」, 失效用保守的规则, 精确的依赖表、快照、`:has()` 后面再做. 裁判是模糊测试
`incremental` ([stability.md](stability.md)「现在的模糊测试」): 每次重算后和一个从头算的新引擎逐元素比.

- **标记** (2026-11-20 起, 没有样式、父也没有样式或是 `display: none` 的元素不标: 它在不显示的子树里, 那棵子树以后显示出来时整个重算): 每个元素一个 `restyle` 字节: 重算自己 (`RESTYLE_SELF`)、重算子树 (`RESTYLE_SUBTREE`)、后代里有要重算的 (`RESTYLE_DESCENDANTS`, 标的时候沿祖先往上设,
  碰到已经有的就停). 元素离开文档时标记和样式一起清掉 (不然留下的「后代有脏的」会挡住以后往上设).
- **什么变了标什么**:

| 变了什么 | 标记 |
| --- | --- |
| 内联样式 (`set_inline_style`、`set_inline_property`、`remove_inline_property`)、呈现提示 | 这个元素「重算自己」 |
| class、id、属性、状态 | 查依赖表 (第二片, 见下): 变了的键在规则里当最右一段用 → 这个元素「重算自己」; 当祖先用 (后面跟后代或子组合符) → 「重算子树」; 当前面的兄弟用 (后面跟 `+` / `~`) → 后面的兄弟「重算子树」. 后两种 (2026-11-19 晚起) 只在这个元素满足那一段别的要求时才标: 依赖表对每个键记下用到它的每一段要的 class / id / 状态位 / 标签 (`:is()` / `:where()` 只有一个单段参数时也算进去), 拿元素现在的样子去比, 这次变了的键当满足 (`.peer:hover ~ .x`, 一个不是 `.peer` 的元素悬停不标后面的兄弟). 属性变了总「重算自己」 (`attr()` 读它); `lang` 变了且有 `:lang()` 规则 → 「重算子树」 |
| 文字孩子数 (`:empty`) | 这个元素「重算子树」; 有规则用了 `+` / `~` (含 `:is()` 这类的参数、嵌套的 `&`、`@scope` 的边界) 时, 后面的兄弟也「重算子树」 (个数见下) |
| 插入、删除孩子 (第四片, 2026-11-19 晚改成看父上的标记) | 新插的子树「重算子树」. 匹配时在父元素上留标记 (只多不少): 孩子求过 `:nth-*` / `*-of-type` → 改动时父的所有孩子都标; 求过 `:first-` / `:last-` / `:only-child` → 只标首末变了的那个 (插在最前 / 删了第一个时后面那个, 插在最后 / 删了最后一个时前面那个); 从孩子往前走过 `+` / `~` → 从改动点后面那个孩子起按兄弟范围标. 那一段在最右 (自己) 时标「重算自己」, 在左边的段时标「重算子树」. 父上没有标记就不标兄弟 (以前是表里有这种规则就全标); 样式或存下的伪元素样式用了 `sibling-index()` / `sibling-count()` 的孩子「重算自己」. 父元素空不空真的变了 (插了第一个 / 删了最后一个孩子, 也没有文字) 且有 `:empty` 规则时, 父元素按 class 那行处理 |
| 样式表增删、换文字、改 media、禁用 (第三片) | 换文字 (2026-11-19 晚起) 只对前后缀以外删掉的和插进来的规则做下面这些 ([cascade.md](cascade.md)「整表换文字」). 旧的规则 (删掉的、换掉之前的、翻转之前生效的): 当时就按每条规则最右一段的键找元素, 有这个键的「重算自己」, 没键的 (`*`、`:hover`) 整棵树; 新的规则: 记下来, 到重算时对有这个键的元素用整条选择器确认, 命中的才「重算自己」 (这时的 DOM 就是要算的那份). 键挑的是这一段的 id / class / 属性名 / 标签里当前文档中元素最少的那个 (先数一遍文档; 数过的结果留到下一次 id / class / 属性或文档里的元素变了才重数 (2026-11-20), 数错只影响挑哪个键, 不影响对错; 一样多时 id > class > 属性名 > 标签): `.x.c12` 在 1800 个 `.x`、没有 `.c12` 的页面上一个元素都不碰. 要确认的元素数 × 选择器数超过 `CONFIRM_WORK` (20 万) 时不确认, 整棵树重算 (确认比整页重算还贵). 旧规则不能等到重算时确认: 同一周期里后来的 DOM 改动可能让它不再匹配, 而依赖表里已经没有它, 那个元素就漏了. 表里有 `@layer`、`@property`, 或最右一段是嵌套的 `&` 时整页重算; 嵌套和 `@scope` 里的规则不确认, 只按键标. 一次重算前攒的新规则批次超过 `PENDING_SHEET_CHANGES` (64) 也整页重算 |
| 视口、配色、基础网址、`@property` 注册、`@scope` 的根、文档元素换了 | 整页重算 (和以前一样) |
| 有规则用了 `:nth-child(… of S)` (同样含参数、嵌套和 `@scope` 里的) | 上面所有 DOM 改动都退回整页重算 |
| 有规则用了 `:has()` (第五片, 2026-11-19 晚改成按锚) | 见下「`:has()`」: 改了的键在某个 `:has()` 的参数里出现过, 或者是插删孩子、文字孩子数这种结构改动时, 从改动的元素往上 (参数里有 `+` / `~` 时再加每层前面的兄弟, 插删孩子时还有父的所有孩子) 找匹配时记过的锚, 只有这次改动可能影响的那些 `:has()` 的锚按它的角色标: 主语上的「重算自己」、左边的段上的「重算子树」、兄弟方向的标后面的兄弟. `:has()` 在哪一段、在嵌套规则的父选择器或 `@scope` 的边界里都走这条路, 不再整页重算 |

  建元素 (还没进文档) 什么都不标.
- **依赖表** (第二片, `src/selectors/deps.rs`, 建规则索引时一起建): 每条规则的每段选择器按它右边的组合符分角色: 最右一段「自己」、后面跟后代 / 子组合符的「子树」、
  后面跟 `+` / `~` 的「兄弟」; `:is()` / `:where()` / `:not()` / `:nth-child(of)` 的参数里最右一段继承外面那段的角色, 别的段按自己右边的组合符. 嵌套规则的父选择器和
  `@scope` 的边界不细分, 三种角色都记 (保守). 每种角色记 class、id、属性名、状态位的集合. 兄弟的范围: 规则里有 `~` 时是后面所有兄弟; 只有 `+` 时是
  最长那串连续 `+` 的个数 (`.a + .b + .c` 是 2), 只标后面这么多个兄弟.
- **遍历** (`restyle_marked`): 从文档元素先序走, 只进有标记或被父逼着重算的元素. 一个元素重算后和旧的计算值比 (`ComputedStyle` 的 `==`), 一样就留旧的 `Arc`;
  孩子要不要跟着算: 自己「重算子树」→ 孩子全算; 值变了 → 孩子「重算自己」; 自己是 `display: contents` → 孩子「重算自己」 (孩子的 `parent_display`
  穿过它看更上面的); 文档元素的值变了 → 整棵树都算 (`rem`、`rlh`、根的字体量度); 之前没有样式或是 `display: none`、现在有了 → 子树全算.
  碰到 `display: none` 的元素 (不管它自己这次算没算) 不往下走, 把后代的样式和标记清掉. 伪元素的样式跟着元素一起重算.
- **数字** (Mac, release, 3605 个元素的页: 600 个 `<li>` 在一个 `<ul>` 里, 加 600 个 `<div>`; 每种改动 30 次取中位数): 改前每次都整页重算约 26 ms. 改后: 一个元素的内联样式 0.027 ms;
  一个 `<li>` 的 class 或 `:hover` 0.059 ms; 页面里有 `.card + .card` 这种兄弟规则时第一片是 8.8 ms (它后面的约 300 个兄弟和它们的子树都重算). 第二片 (依赖表) 之后,
  同一页加上 `.card + .card` 和 `.card:hover + .card`: 改 class (`.on`, 只当祖先用) 0.060 ms, `:hover` (当前面的兄弟用, `+` 只有一个) 0.064 ms, 内联样式 0.028 ms.
  第三片: 插一张只有一条规则的表: `.on .x` 0.13 ms (没有元素在 `.on` 里, 确认后一个都不标), `li:hover` 0.03 ms; 删掉它们分别是 17 ms 和 4.3 ms (按键标了 1800 个 `.x`、600 个 `li`).
  (上面这些是阶段 4 第一片到第三片时在 Mac 上的数; 当时对照的 stylo 是在 Mac 上单测的一次, 已由下面的同机对比替代.)
- **和 stylo 同机对比** (2026-11-19, `.243`: 16 线程, 单线程钉在一个核上 (`taskset -c 6`); stylo 0.22.0 (blitz `70f353da2` 加对比用的测试, 默认
  `StyleThreading::Sequential`), 两边都是默认的 release 配置, rustc 1.99.1). 同一份 HTML 两边都用 html5ever 解析, UA 表都是 blitz 的 `default.css`, 视口 800×600.
  页: 上面的合成页 (3605 个元素) 和冻结的 Wikipedia (6503)、Stripe (3025)、Tailwind (2202)、MDN (5052, 显示的只有 355). 每页两边先打印元素数、表数、挑中的元素和标签,
  两边一致才算. 操作: (a) 往最后一张 `<style>` 插一条什么都不命中的规则; (b) 插一条命中「个数最接近 600 的标签」的规则 (`outline-color`, 合成页 `div` 600 个,
  Wikipedia `li` 754、Stripe `path` 390、Tailwind `span` 575、MDN `span` 324), 读回一个元素的值确认生效; stylo 用 `insertRule`, acss 没有单条插规则的接口, 测两种:
  加一张一条规则的表 (`add_sheet`)、给那张表换上追加了一条的文字 (`set_sheet_text`); (c) 文档顺序后一半里第一个有 class 且有样式的元素, 把 class 清空 / 还原
  (另测一个 `display: none` 里的); (d) 同一个元素 `:hover` 开 / 关; (e) 在它前面插入 / 删掉一棵 100 个元素的子树 (`div` 里 99 个 `span.x`, 建节点不计时);
  (f) 整页重算 (stylo 给根 `restyle_subtree`, acss `rebuild` 后 `restyle`). 计时 = 改动的调用 + 样式那一步 (stylo `resolve_stylist`, 里面有它的失效和规则表重建;
  acss `restyle`, 它的标记在改动的调用里), 不含排版. 每种 101 次 (先空跑 5 次), 两个方向分开计, 撤销不计时; 每页改前的 acss、改后的 acss、stylo 交替跑, 整套跑 3 遍,
  取 3 遍中位数的中位数, 一遍之内 p10–p90 多在中位数 ±5% 里. stylo 每次采样前多跑了一遍不计时的排版, acss 没有, 这对 acss 有利, 比值在 0.8–1.0 的只算「没显出更快」.
  第一次比 (acss `896e115`) 时 `:has()` 和宽的标记让改动变成上千个元素的重算 (Stripe `:hover` 2580 个、Wikipedia 插删子树 5535 个、MDN 每种 355 个 = 全部),
  `set_sheet_text` 按整张表失效. 那以后 `main` 本身也变了: `4b9e327` 起有 `@keyframes` 的表一改就整页重算 (`Targets::add_rules`), Stripe 最后那张表有 4 个 `@keyframes`,
  所以 Stripe 的 `set_sheet_text` 从 2.5 ms 变成每次整页重算 (下表「改前」的 41 ms). 测法上: 两种插规则 (加表 / 换文字) 原来在同一个循环里交替, 加表的采样跟在两次整页重算后面,
  比值不可信; 现在分成两个循环.
  下表 (2026-11-19 夜, `.243` 空闲, 负载 0.5–1.0): 改前 = `main` `8f274eb`, 改后 = `:has()` 按锚失效、依赖表按「别的要求」过滤、父上的结构标记、换文字按差量失效
  四处改动之后 (测的是 `8f274eb` 上的那一版, 提交 `4f07e05`, 后来 rebase 到 `5ae8b8f`, 改动本身没变). 单位 ms, `改前 → 改后 / stylo (改后比 stylo)`, 括号里大于 1 是 acss 慢:

  | 操作 | 合成页 | Wikipedia | Stripe | Tailwind | MDN |
  | --- | --- | --- | --- | --- | --- |
  | (a) 插不命中的规则, acss `add_sheet` | 0.325 → 0.311 / 0.060 (5.2) | 0.819 → 0.897 / 1.32 (0.68) | 0.314 → 0.311 / 1.42 (0.22) | 0.401 → 0.401 / 1.63 (0.25) | 0.182 → 0.179 / 0.159 (1.1) |
  | (a) 同上, acss `set_sheet_text` | 6.95 → 0.339 / 0.060 (5.6) | 2.59 → 0.901 / 1.32 (0.68) | 42.8 → 0.611 / 1.42 (0.43) | 2.82 → 0.421 / 1.63 (0.26) | 3.11 → 0.300 / 0.159 (1.9) |
  | (b) 插命中约 600 个的规则, acss `add_sheet` | 2.50 → 2.52 / 0.934 (2.7) | 10.9 → 11.8 / 3.76 (3.1) | 5.16 → 5.68 / 4.48 (1.3) | 9.17 → 9.71 / 4.18 (2.3) | 0.525 → 0.608 / 0.167 (3.6) |
  | (b) 同上, acss `set_sheet_text` | 6.96 → 2.55 / 0.934 (2.7) | 11.7 → 11.8 / 3.76 (3.1) | 41.2 → 6.08 / 4.48 (1.4) | 9.99 → 9.72 / 4.18 (2.3) | 3.20 → 0.766 / 0.167 (4.6) |
  | (c) 清空 class | 0.021 → 0.021 / 0.016 (1.3) | 0.010 → 0.010 / 0.022 (0.46) | 0.044 → 0.045 / 0.358 (0.13) | 0.078 → 0.078 / 4.39 (0.02) | 2.09 → 0.008 / 0.005 (1.6) |
  | (c) 清空 class, `display: none` 里的元素 | — | 0.003 → 0.003 / 0.017 (0.19) | 0.003 → 0.003 / 0.171 (0.02) | 0.002 → 0.002 / 0.032 (0.06) | 2.08 → 0.043 / 0.0002 |
  | (d) `:hover` 开 | 0.031 → 0.001 / 0.010 (0.05) | 0.018 → 0.010 / 0.017 (0.59) | 39.2 → 0.048 / 0.166 (0.29) | 9.04 → 0.119 / 0.058 (2.0) | 2.08 → 0.007 / 0.0007 (10) |
  | (d) `:hover` 关 | 0.031 → 0.001 / 0.011 (0.05) | 0.018 → 0.010 / 0.017 (0.59) | 39.2 → 0.048 / 0.166 (0.29) | 8.95 → 0.093 / 0.111 (0.84) | 2.08 → 0.007 / 0.0007 (10) |
  | (e) 插 100 个元素的子树 | 0.145 → 0.117 / 0.104 (1.1) | 26.1 → 0.209 / 0.134 (1.6) | 37.2 → 0.313 / 0.455 (0.69) | 29.1 → 1.64 / 5.35 (0.31) | 2.27 → 0.227 / 1.02 (0.22) |
  | (e) 删掉它 | 0.047 → 0.006 / 0.015 (0.43) | 25.9 → 0.012 / 0.044 (0.28) | 37.0 → 0.063 / 0.272 (0.23) | 28.7 → 1.26 / 0.868 (1.4) | 2.05 → 0.002 / 0.006 (0.36) |
  | (f) 整页重算 | 3.97 → 3.95 / 2.32 (1.7) | 25.9 → 26.5 / 19.0 (1.4) | 31.5 → 32.7 / 36.9 (0.89) | 24.8 → 25.6 / 18.5 (1.4) | 2.11 → 2.17 / 1.20 (1.8) |

  重算的元素数 (`restyle_stats`, 改前 → 改后, 括号里是 stylo 样式指针变了的): Stripe `:hover` 2580 → 3 (11), 插删子树 2680 / 2580 → 105 / 5 (21 / 11); Wikipedia 插删子树
  5635 / 5535 → 101 / 1 (5 / 1); MDN 改 class 和 `:hover` 355 → 1, 插删子树 455 / 355 → 100 / 0 (353 / 0); Tailwind `:hover` 318 → 2 (2), 插删子树 2172 / 2072 → 251 / 151
  (523 / 1); 合成页 `:hover` 2 → 0, 删子树 3 → 0; 换文字追加一条不命中的规则: 合成页 3604 → 0, Stripe 2580 (整页) → 0, MDN 223 → 0. **验收还没过**, 剩下的:
  - **工作量一样时每个元素更慢** (最大的一项): 改 class (合成页 1 / 1)、命中约 600 个的规则 (1200 / 1200、1282 / 1282、576 / 577)、整页重算 (Stripe 除外), acss 慢 1.3–3.6 倍;
    Tailwind 的 `:hover` 两边都重算 2 个, acss 0.119 对 0.058. 改后比改前在插规则和整页重算上慢了 1–10% (Wikipedia 插命中多的规则 10.9 → 11.8), 原因还没测 (可能是规则索引多建的
    依赖数据, 也可能是匹配时多记的锚和父上的标记).
  - **插规则的固定开销**: 每次改表都整个重建规则索引 (含 UA 表), 合成页上 `add_sheet` 一条不命中的规则是 stylo 的 5 倍.
  - **没有工作的改动的固定开销**: MDN 上 `display: none` 里的改 class 0.043 ms (不重算元素), stylo 0.0002; MDN 的 `:hover` 重算 1 个 (stylo 0 个).
  - Tailwind 删子树还标 151 个 (stylo 1 个): 父上有兄弟组合符的标记, 从删的位置往后的兄弟按「子树」全标.
  - 没加 `insert_rule` / `delete_rule`: blitz-dom 的 CSSOM 现在走 stylo, 影子模式整张同步给 acss, 还没有调用方; acss 的顶层规则列表和 CSSOM 的下标也不一一对应 (`@namespace`、丢掉的规则).
- **之后的性能改动** (2026-11-20, `.243` 负载 1.5–4.7, 同样的测法, 改前 = `17fa032`): 匹配时不再每次给属性名分配小写串和回溯栈、整数键的表换成快的哈希;
  文档里各键的计数缓存到 DOM 变了才重数. 整页重算 合成页 4.11 → 3.08 (stylo 2.31)、Wikipedia 28.2 → 26.7 (21.2)、MDN 2.35 → 2.08 (1.23)、Tailwind 28.0 → 27.6 (20.9);
  插不命中的规则 (`add_sheet`) 合成页 0.326 → 0.173 (0.059)、Wikipedia 0.795 → 0.226 (1.35)、MDN 0.180 → 0.063 (0.160); 插命中约 600 个的规则 合成页 2.54 → 2.07 (0.93),
  别的页没变. 另外 `display: none` 里的元素不再标记 (MDN 那项 0.043 → 0.0008 ms, Mac 上测的, 不在这一轮里). 剩下的主要是同样多的元素每个还慢 1.3–1.7 倍 (插命中多的规则 2–3 倍).
  stylo 在 `display: none` 里的改动和不影响任何规则的 `:hover` 上几乎不做事 (0.0002–0.0007 ms). 原始输出不在仓库里 (`.243` 的 `~/acde-test/cmp1119/`, 本机 `_local/acss-cmp-1119/`).
- **跑法** (代码在仓库里): acss 一侧是忽略的测试 `tests/bench_restyle.rs`, stylo 一侧是 blitz 的补丁 `scripts/bench/blitz-restyle-bench.patch` (对 blitz `70f353da2`,
  加 `packages/blitz-dom/src/cmp_bench.rs`; 补丁里给 fontique 开了 `fontconfig-dlopen`, 因为 `.243` 没有 pkg-config). 合成页用 `python3 scripts/bench/synthetic.py > synthetic.html` 生成,
  四个真实网页是冻结的副本 (不进仓库, 在上面的目录里). 两边都要 blitz 的 UA 表 (`packages/blitz-dom/assets/default.css`).
  ```
  # acss, 每个要比的提交一个构建目录
  CARGO_TARGET_DIR=<目录> cargo test --release --test bench_restyle --no-run
  # 单跑一页: UA_SHEET=<default.css> BENCH_PAGES="<a.html> <b.html>" BENCH_RUNS=101 cargo test --release --test bench_restyle -- --ignored --nocapture
  #   (BENCH_OPS="full hover" 只跑列出的: class hidden hover rule-nothing rule-600 subtree full; 剖析时用)
  # blitz (放在 libacde 的 vendor/blitz 下, acde-scene 要 libacde 的工作区; 不能连 ac 源时先在能连的机器上 cargo vendor)
  git apply <acss>/scripts/bench/blitz-restyle-bench.patch && CARGO_TARGET_DIR=<目录> cargo test --release -p blitz-dom --lib --no-run
  # 交替跑、钉核、记负载; 再取中位数
  ACSS_TARGETS="before:<目录1> after:<目录2>" BLITZ_TARGET=<目录> PAGES_DIR=<页面目录> UA_SHEET=<default.css> OUT=<输出> scripts/bench/run.sh
  python3 scripts/bench/agg.py <输出> before,after
  ```
  每页先看两边打印的 `META` 行 (元素数、表数、挑中的元素和标签) 一致, `PROBE` 行确认插的规则生效了.

## 重算提示

每个元素上有一个提示, 说它下次遍历要做什么, 从重到轻:

| 提示 | 做什么 |
| --- | --- |
| 重新匹配子树 | 自己和所有后代重新收集规则、层叠 |
| 重新匹配自己 | 重新收集规则; 命中列表的编号没变且别的输入也没变就到此为止 |
| 重新层叠子树 / 自己 | 样式来源不变, 重新层叠 (父的值变了、内联样式变了、视口变了…) |
| 换动画值 | 基础样式不变, 只重新盖动画值 |

元素有提示时, 它的每个祖先标「后代里有脏的」. 遍历只走有这个标记的路径.

## 失效

三类事情会让样式变: 规则变了, DOM 变了, 环境变了. 前两类最后都落到同一个操作上:

> **给一条选择器和一个范围, 找出范围里它管得到的元素.**
> 先按选择器最右一段的键缩小候选: 有 id 或 class 的, 查倒排表 (class / id → 文档里有它的元素), 再筛出在范围里的; 没有的, 无栈地走一遍范围,
> 按标签或属性名筛. 然后对每个候选用整条选择器确认. 确认了的标「重新匹配自己」.

倒排表是 acss 自己存元素表才有的 ([host-interface.md](host-interface.md)「元素表」), 每次 class / id 变、元素进出文档时更新. stylo 没有它: 插一条规则后
它把所有已有样式的元素过一遍, 没有 id / class / 标签可筛的选择器 (`*`、`[data-x]`、`:hover`) 直接整个文档重算.

候选多到一定数量 (和范围的大小比), 不逐个确认了, 直接把范围标「重新匹配子树」. 阈值按基准定.

### 规则变了

| 变了什么 | 怎么失效 |
| --- | --- |
| 插入一条样式规则 | 对它的每条选择器做上面的操作, 范围是整个文档. CSS-in-JS 常见的顺序是先插规则、再给元素加这个 class: 倒排表里还没有元素, 什么都不用做 |
| 删除一条样式规则 | 同上. 另外见下「同一个周期里又删规则又改 DOM」 |
| 规则的声明变了 | 换了新的声明块; 对它的选择器做上面的操作 |
| `@media` 的结果翻转, 表被禁用 / 启用, 表的 media 变了 | 等于这个块 (这张表) 里的规则全部插入或删除 |
| 一次变了很多规则 (新加载一张大表) | 超过阈值就整个文档「重新匹配子树」 |
| `@keyframes` 变了 | 用了这个名字的动画重建; 这些元素「换动画值」 |
| `@property`、layer 的先后变了 | 整个文档「重新匹配子树」 (少见) |
| `@font-face` 变了 | 走「字体变了」 |

### DOM 变了

宿主的通知到的时候, acss 在元素的**快照**里记下改之前的样子 (一次重算周期里第一次改时记): 旧的状态位、旧的 class 列表、旧的 id、
被选择器用到的那些属性的旧值. 重算开始时, 对每个有快照的元素算出变了哪些键 (多了少了哪个 class、id、哪个属性、哪个状态位), 拿每个键去查**依赖表**.

依赖表在编译样式表时建: 每个 class / id / 属性名 / 状态位 → 用到它的 (选择器, 用在第几段, 是不是在 `:is()` / `:not()` 这类的参数里).
规则插删时依赖表跟着增删.

| 这个键用在选择器的哪 | 怎么失效 |
| --- | --- |
| 最右一段 (`.a.active`) | 这个元素「重新匹配自己」 |
| 左边的段, 后面是后代或子组合符 (`.dark .btn`, `body` 加了 `dark`) | 对这条选择器做「找出管得到的元素」, 范围是这个元素的子树 (或孩子) |
| 左边的段, 后面是兄弟组合符 (`.a ~ .b`) | 同上, 范围是后面的兄弟 (和它们的子树, 如果再往右还有后代组合符) |
| `:has()` 的参数里 | 见下 |

用快照是为了能问「改之前这条选择器匹配吗」: 改前改后都不匹配的依赖直接跳过. 问的时候路上碰到的每个元素 (不只是这一个) 都按它的快照看.

**同一个周期里又删规则又改 DOM.** 例: 元素去掉了 class `a`, 规则 `.a {…}` 也删了, 然后才重算. 规则那条路按现在的状态找, 这个元素已经没有 `a`,
找不到; 如果删规则时把它的依赖也删了, DOM 那条路查 `a` 也查不到, 元素就留着指向已删声明块的命中列表. 所以**删掉的规则的依赖留到这次失效算完
才拿掉**: DOM 那条路照常查到它, 用「改之前匹配吗」确认, 标上重新匹配. 整张表被删、`@media` 翻转成假同理. 「增量」模糊测试的操作序列里规则的
增删和 DOM 的改动是混着来的, 查的就是这种.

**孩子的增删、移动、文字的有无.** 看父元素上匹配时留下的标记 ([cascade.md](cascade.md)「选择器」):

| 父上的标记 | 增删孩子时 |
| --- | --- |
| 没有 | 只算新来的子树. 删除什么都不用算 |
| 有人看首 / 末 | 原来的和现在的首 / 末孩子「重新匹配子树」 |
| 有人看后面的兄弟 (`+`、`~`) | 改动位置之后的兄弟「重新匹配子树」 |
| 有人数兄弟 (`:nth-child()` 这类) | 所有孩子「重新匹配子树」 |
| 有人看空不空 (`:empty`) | 父「重新匹配自己」 (空和不空之间变了才算) |

现在的 blitz-dom 不看这些标记, 每次插入、删除、移动、改文字都把父的整个子树重算.

**`:has()`.** (现在的做法, 2026-11-19 晚.) 匹配 (重算时收集规则, 和新规则的确认) 每求一次 `:has()`, 就在求它的元素 (锚) 上记一笔:
是哪个 `:has()` (用参数列表的地址当键) 和写着它的那一段的角色 (最右一段「自己」, 左边的段按它右边的组合符是「子树」或「兄弟」; `:is()` 这类的参数里最右一段
继承外面的角色; 嵌套规则的 `&` 和 `@scope` 的边界里算三种都有). 记下的不清掉 (只多不少, 保守), 一个元素最多记 `HAS_ANCHOR_LISTS` (64) 个,
满了先丢掉现在的表里已经没有的, 还满就合成一笔「哪个都算」. 没被求过 `:has()` 的元素不用管: 它那一段别的部分不匹配, `:has()` 怎么变都不影响; 别的部分
后来匹配上了, 是因为它自己的键变了, 走的是普通的依赖表.
依赖表给每个 `:has()` 记: 参数里所有的 class / id / 属性名 / 状态位 (和 `:lang()`)、参数里有没有看结构的东西 (`+` / `~`、`:first-child` 这类、`:empty`、
`:nth-*`)、和参数里每个相对选择器最右一段要求的 class / id / 状态位. 一个元素改了某个键: 先看所有 `:has()` 的键的并集, 不在里面就完; 在的话从它往上走
(兄弟方向时加每层前面的兄弟), 碰到有记录的锚, 只看参数里出现了这个键的那些 `:has()`. 插删一棵子树: 看参数里有结构的, 或者这棵子树里有元素满足
某个相对选择器最右一段的要求的 (新来的元素才可能让 `:has()` 变真, 删掉的才可能让它变假; 别的元素的祖先没变). 文字孩子数变了: 只看参数里有结构的.
命中的锚按角色标. 表里找不到的键 (那条规则已经不在了) 不算, 除非依赖表因为嵌套太深漏记了某些 `:has()`, 那时都算.
stylo 的做法是另建一张「相对选择器的失效表」, 改动时拿改动的元素的特征去查, 再沿祖先确认; 我们用匹配时留下的锚代替那张表, 走的祖先只看有记录的.

### 环境变了

| 变了什么 | 怎么失效 |
| --- | --- |
| 视口大小 | `@media` 重新求值 (翻转的走「规则变了」); 计算值上有「用了视口单位」标记的元素「重新层叠自己」 |
| 根元素的字号 | 有「用了根字号单位」标记的元素「重新层叠自己」 |
| 配色方案、设备像素比、偏好 | `@media` 重新求值; 配色方案另外让根「重新层叠子树」 (`light-dark()`、系统颜色) |
| 字体装好了 (`fonts_changed`) | 有「用了字体度量单位」标记的元素「重新层叠自己」 |
| 容器的尺寸 | [host-interface.md](host-interface.md)「`@container`」 |

这几种都要把所有元素的标记看一遍, 是 O(元素数) 的位测试; 层叠结果缓存整个清空.

## 遍历

从文档根开始, 先序, 无栈 (靠元素表的链接), 只走「后代里有脏的」的路径. 进一个元素把它的哈希加进祖先 bloom filter, 出来时减掉. 每个有提示的元素:

1. 按提示: 重新收集规则得到命中列表, 或沿用原来的.
2. 层叠 (先问层叠结果缓存).
3. 有动画或过渡的: 更新动画状态, 盖上动画值 (见下).
4. 伪元素: 有规则可能命中的那些 (`::before`、`::after`、`::marker`…) 各自收集、层叠, 父是这个元素.
5. 和旧的计算值比: 一样 (同一个 `Arc`, 或逐组相等) 就留着旧的 `Arc`, 不进改动清单. 不一样: 算影响范围, 进改动清单.
6. 给孩子提示:

| 这个元素的变化 | 孩子 |
| --- | --- |
| 没变 | 不动 (孩子自己有提示的照常) |
| 继承的组或自定义属性的表变了 | 「重新层叠自己」 (一层层往下传, 传到没变的地方为止) |
| 只有不继承的组变了 | 只有「显式继承了不继承的属性」的孩子「重新层叠自己」 |
| `display` 变成 `none` | 丢掉整个子树的样式和动画, 不往下走 |
| `display` 从 `none` 变成别的 | 子树「重新匹配子树」 (之前没算过) |

遍历结束时清掉快照和这次用过的缓存 (兄弟下标、`:has()` 结果).

## 动画和过渡

状态归 acss: 每个有动画的 (元素, 伪元素) 一份 (`::before`、`::after` 也能有动画, 事件里要带是哪个伪元素; 放在元素表旁边的一张表里),
里面是 CSS 动画的列表和过渡的列表, 各自的开始时间、播放状态、关键帧. 时钟由宿主在
`restyle(now)` 里给, acss 不读时钟. 现在这些是 blitz-dom 拿 stylo 的公开字段自己拼的 (状态推进、事件、取消后的第二遍遍历), 都收进来.
以后 Web Animations API (`el.animate()`) 也进这里: 动画多一个来源 (CSS 动画 / 过渡 / 脚本), 现在 JS 侧是每帧改内联样式.

**基础样式.** 有动画或过渡的元素多存一份没盖动画值的计算值 (基础样式), 连同「哪些属性是 `!important` 的声明赢的」. 过渡要拿它比新旧;
盖动画值要从它出发.

**盖动画值.** 每帧采样出一组 (属性, 插值后的计算值), 然后:

- **直接盖**: 从基础样式出发, 被动画碰到的组复制一份, 把值写进去. 不收集规则, 不走层叠. CSS 动画不盖 `!important` 赢的属性; 过渡都盖.
- **能直接盖的条件**: 这一帧动的属性都有属性表里的「能直接盖」标记. 没有这个标记的是: 别的属性的计算依赖它的 (字号和字体、行高、书写模式、
  方向、配色方案), 修正要读的 (`display`、`position`、`float`、溢出), 以及自定义属性. 透明度、变换、颜色、尺寸、阴影这些都能直接盖.
- **不能直接盖时**: 这个元素重新层叠, 动画值作为层叠里的一层参加 (CSS 动画在作者的普通声明之上、`!important` 之下, 过渡在最上面), 给的是已经算好
  的值, 不是声明.
- 盖的是继承的属性 (比如 `color`) 时, 孩子照「遍历」里的规则重新层叠.

stylo 没有直接盖这条路: 它每帧把动画值做成声明块, 换进规则树的动画那一层, 整个元素重新层叠.

**关键帧的值**相对于基础样式算 (`em`、`var()`、`inherit` 都要用它), 按 (动画, 基础样式是哪一个 `Arc`) 缓存; 基础样式变了重算. (stylo 是建动画时算
一次, 之后基础样式变了不更新.)

**过渡.** 元素的基础样式从旧变到新时, 如果它的 `transition-*` 不是初始值或者有在跑的过渡: 对 `transition-property` 里的每个属性比新旧, 照规范开始、
反向、取消. 改之前的样式 = 旧的基础样式 + 当时的动画值. `@starting-style` (元素第一次有样式时的起点) 排在后面做.

**事件.** animationstart / iteration / end / cancel 和 transitionrun / start / end / cancel 进一个队列, 宿主取走发给 JS. 队列有上限. 元素离开文档或
`display` 变 `none` 时结束它的动画, 记 cancel.

### 现在做到的 (2026-11-19, 阶段 5 第一步)

只有采样 (`Engine::sample_animation`, `src/engine/animate.rs`) 和 `@keyframes` 的规则与名字表 (`Engine::keyframes(name)`, 见 [cascade.md](cascade.md)「`@keyframes`」),
没有时钟、状态和事件. 含 `@keyframes` 的表变了现在是整页重算 (上面表里「用了这个名字的动画重建」等有了动画状态再做).

- **层叠里的动画层**: 作者和行内的普通声明之上、所有 `!important` 之下 (`LEVEL_ANIMATION`); 来源算作者, `revert` 照作者的退, `revert-layer` 退到它下面的行内和作者层.
  过渡层 (在最上面) 等做过渡时加.
- **关键帧的值走真正的层叠**: 关键帧 `属性: 值` 做成一个声明块, 放进动画层, 对这个元素整个重新层叠一次 (`compute_with`, 不进层叠结果缓存). 简写展开、`var()`、
  `inherit` / `revert`、`em`、逻辑属性换物理属性、层叠后的修正都和平常一样, 所以裁判那边「设成内联样式再读」的期望值和这边在不插值的地方自然一致.
  `Neutral` 关键帧就是元素现在的样式. 这条路就是上面「不能直接盖时」的那条, 以后直接盖是它的捷径.
- **插值**: 特征 `Animated` (`src/values/animate.rs`) 挂在**指定值的类型**上, 输入输出是它的计算值: 值的范围 (非负、整数) 属于指定值的类型 (`Padding` 非负,
  `Margin` 不限, 计算值都是同一种长度百分比), 所以夹到范围里的事在这里做. 三种做法 `Procedure`: 插值 (进度可以在 0 到 1 之外)、`add`、`accumulate`.
  不能插值 (类型不配、`auto` 对长度这种) 返回错, 由调用方按做法当离散处理. 属性表里 `animation = "interpolate"` 的长写由 `build.rs` 生成分派
  (`properties::animate`); 还没写插值的类型用 `discrete_for_now!` 列着 (能搜到, 不是默认实现), 现在还剩 1 个.
  底下一层是计算值上的 `Lerp` (`src/values/animate/mod.rs`): 数 (按范围夹)、整数 (插值后四舍五入, .5 往正无穷)、长度百分比、颜色, 和套着它们的
  `auto` / `normal` 这类外壳 (两边同一种才插, 否则不能插值). 第一批 (2026-11-19) 接上了数、长度百分比、颜色和用它们拼成的 36 种指定值类型
  (`margin`、`padding`、尺寸、`gap`、圆角、`opacity`、`font-size`、`line-height`、`z-index`、边框宽度 (插值后照计算值的规则对齐设备像素)、`zoom` (0 当 1) …).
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
  [stability.md](stability.md)「上限」), 超了这一对当离散. `mask-position` (`MaskPositions`) 和 `mask-size` 的插值写好了, 但属性表里它们是
  `animation = "discrete"` (规范和 webref 是可重复列表), 表没改前不插.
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
  [stability.md](stability.md)「上限」), 超了这一对当离散. `mask-position` (`MaskPositions`) 和 `mask-size` 同上
  (属性表原来写的是离散, 2026-11-19 照规范和 webref 改成可重复列表).
- **做法的规矩** (按物理长写一个个来): 表里不能动画的 (`none`): CSS 动画和 Web Animations 不碰, 留元素现在的值; 过渡不开始, 直接是终值.
  插值失败的 (离散): 动画在进度 0.5 处从起值翻到终值; 过渡只有 `allow-discrete` 时这样翻, 否则不开始、直接是终值. `add` / `accumulate`: 先把关键帧的值和元素现在的值
  按那种做法合起来, 再插值; 合不了的照原值. 中性关键帧本身就是元素现在的值, 不管它标的是哪种做法都不再和现在的值合.
- **三个关键字属性的特别规矩** (照 WPT 的期望, 和 css-display-4 / css-contain-2 的说法一致): `visibility` 有一边是 `visible` 时算能插值 (过渡也开始),
  进度在 0 和 1 之间都是 `visible`, 到 0 以下 / 1 以上是起值 / 终值; 两边都不是 `visible` (`collapse` ↔ `hidden`) 照离散. `display` 和 `content-visibility`
  有一边是 `none` / `hidden` 时, 效果进行中 (0 和 1 之间) 取不是 `none` / `hidden` 的那边; 过渡要 `allow-discrete` 才开始, `display` 的过渡更进一步:
  `none` → `block` 一开始就是 `block`, `block` → `none` 到 1 才变 `none`.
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
- **字体和一组零散的数值类型** (`src/values/animate/fonts.rs`, 2026-11-19): `font-weight` 先插值或相加再夹到 1 到 1000 (所以 500 加 500 是 1000);
  `font-width` 非负; `font-style` 照 css-fonts-4 把 `normal` 当 `oblique 0deg`、不带角度的 `oblique` 当 14deg, 结果夹到 ±90deg, 是 0 时写回 `normal`,
  进度正好 0 或 1 时原样给两端 (保住 `oblique` 不带角度的写法), `italic` 和别的不能插值; `font-size-adjust` 同一种度量的数非负插值, `none`、`from-font`、
  度量不同的不能插值; `font-variation-settings` 计算值已按标签排好去重, 两边标签集合一样就逐个标签插值和相加, 否则不能插值. `aspect-ratio` 两边 `auto` 一样、
  比值都不退化 (没有 0 和无穷) 时在 log 里插, 结果写成 `r / 1`; 比值不能相加 (css-values-4), `add` / `accumulate` 的结果是底下的值.
  `border-image-slice` / `-width` / `-outset` (和 `mask-border-*`) 四条边逐边插, 每边两头都是数、都是长度百分比或都是 `auto` 才行, 非负,
  `slice` 的 `fill` 要一样. `contain-intrinsic-*` 的 `auto` 要一样、都有长度; `text-size-adjust` 百分比非负; `math-depth` 整数;
  `initial-letter` 大小 (至少 1) 和行数 (整数, 至少 1) 插, `drop` / `raise` / 不写要一样; `initial-letter-wrap`、`baseline-shift`、`text-decoration-inset`
  (两个值都插) 是长度百分比, 关键字两边一样才行; `hyphenate-limit-chars` 三个位置逐个插整数, `auto` 要对 `auto`, 结果非负 (和计算值一样);
  `fit-tolerance` 非负长度百分比; `border-*-clip` 两个列表一样长、每项同是长度百分比或同是 `fr` 才逐项插, 否则不能插值 (不补齐长度, 所以不用上限).
  还没做的: `text-decoration-inset: auto` 对长度 (WPT 要 `auto` 先变成一个和字体有关的长度, 期望里那个长度是脚本读出来的, 裁判里是 `NaN`);
  `overflow-clip-margin` 还在 `discrete_for_now!`: 规范 (css-overflow-4: `<visual-box>` 一样时按计算值插值) 和属性表说插, Firefox 也插 (0.3 处 `36.9px`),
  Safari 不认这个属性, 但 `overflow-no-interpolation.html` 照 Chrome 要求不插,
  这 42 条现在过, 插了就倒退, 等定下来再说.
- **网格轨道** (`src/values/animate/grid.rs`): `grid-template-columns/-rows`. 规范 (css-grid-2 的属性表和 7.2.3.3「Interpolation/Combination of repeat()」):
  两边轨道数 (一个 `repeat()` 算一项) 相等时逐项 by computed value type, 否则离散; 对应的 `repeat()` 要第一个参数相同、里面的轨道数相同, 否则离散.
  照浏览器 (三家都全过 WPT 的 `grid-template-*-interpolation/-composition.html`) 多出来的几条: 插不了的那一个轨道 (`1fr` 对 `auto`、长度对 `fr`、
  `minmax()` 里的一头) 自己在 0.5 处翻 (`add` / `accumulate` 取关键帧的), 别的轨道照插, 所以整个属性算能插值、过渡会开始; 线名整个跟着翻
  (进度 0.5 之前用起值的, 之后用终值的, `add` 取关键帧的), 结构照那一边; `repeat(auto-fill/auto-fit)` 即使两边一样也离散 (WPT 要这样; 照规范的字面
  第一个参数相同就该能插). `subgrid`、`none` 对轨道列表离散. 能插的: 长度百分比、`fr`、`fit-content()` 和 `minmax()` 的两头, 都不小于 0.
  递归只到 `repeat()` 里一层 (解析不收嵌套的 `repeat()`), 结果不比输入长, 不用新上限.
  `grid-auto-columns/-rows` (规范: 长度一样时逐项 by computed value type) 要求每一项都能插, 有一项不能就整个离散: WPT 的 `grid-no-interpolation.html`
  要 `auto` → `123px` 不插值 (过渡不开始), 三家都过, Firefox 是把这两个属性整个当离散的. 这两个属性只有单元测试和这一条 WPT.
  裁判里 `grid-template-*` 读的是排版后的值 (不判), 验证是本地临时让裁判照计算值比 (不提交): 这两个属性的 3200 个子测试 (含 `grid-lanes/`) 改前 2304 过、改后全过.
  `counter-reset` / `counter-increment` / `counter-set` 还是离散: webref (css-lists-3) 写 by computed value type, 但 WPT 的
  `css-lists-no-interpolation.html` 要 `add 5` → `add 123` 不插值, 三家浏览器都过; `reversed(foo) 5` → `reversed(foo) 123` 也要不插值
  (Firefox 过, Chrome 和 Safari 不认 `reversed()`). Firefox 的属性表把三个计数器属性都当离散. 先跟浏览器.
- **自定义属性** (`src/values/animate/custom.rs`, 引擎里是 `sample_custom`): 关键帧照样走整个层叠, 所以注册了的属性的关键帧值是对着元素算好的计算值
  (`em`、`var()` 都已代进去, 存的是规范化的字符串). 没注册的和注册成 `*` 的离散 (0.5 处翻; 过渡只有 `allow-discrete` 时翻, 否则直接是终值, 照 css-transitions-2).
  注册了的照 css-properties-values-api-1「Animation behavior of custom properties」按语法插: 两边的计算值重新解析, 先找各自第一个匹配上的语法分支,
  两边要是同一个分支, 然后 `<length>`、`<length-percentage>` 用长度百分比的插值, `<number>`、`<percentage>`、`<angle>` (`deg`)、`<time>` (`s`) 不限范围,
  `<resolution>` (`dppx`) 不小于 0, `<integer>` 四舍五入, `<color>` 照上面的颜色; `+` / `#` 列表项数一样就逐项, 否则离散. `add` / `accumulate` 是逐项相加,
  合不了的照关键帧的值. 其余离散: 关键字分支、`<custom-ident>`、`<string>`、`<url>`、`<image>`, 还有 `<transform-function>` / `<transform-list>`
  (等变换那组的插值进来再接). 重新匹配语法的开销和插出来的长度有上限 (见 [stability.md](stability.md)「上限」), 超了离散. 两头的颜色里还留着 `currentcolor`
  (注册的初始值写了它, 计算值就是原文) 时对着元素的 `color` 解析. 结果写进元素自己的自定义属性表 (注册成不继承的写进 `custom_own`);
  同一个元素上用 `var()` 引用它的属性和孩子继承的值都还没跟着变.
- **动画值进层叠**: 插值 (或离散翻转) 出来的是计算值, 不是声明. 层叠的输入多一项「已经算好的动画值」(`cascade::Animated`: 哪些物理长写 + 放着它们的组):
  层叠到这些长写时直接拷动画值, 不再看声明, 除非赢的声明是 `!important` 而这是 CSS 动画 / Web Animations (过渡在最上面, `!important` 也盖).
  先算的那批长写 (`font-size`、书写方向这些) 在先算的那一轮里换, 所以同一元素上的 `em`、`currentcolor` 这类跟着动画值算 (测试
  `animate_cascade`). 采样最后对元素用这份动画值重新层叠一次 (不进层叠结果缓存), 读要的属性. 孩子跟着重算要等真正跑起来的动画 (状态和时钟).
- **`calc-size()` 和 `interpolate-size`** (`src/values/calc_size.rs`, `src/values/animate/sizing.rs`, css-sizing-4 第 7 节): 尺寸属性的
  `calc-size(基准, 计算式)` 计算值里留着基准和化简过的计算式 (`size` 是计算式里的一个长度节点), 排版时由宿主算 ([host-interface.md](host-interface.md)).
  插值: 两边有一个是 `calc-size()`, 或者 `interpolate-size: allow-keywords` 下一边是尺寸关键字、一边是长度百分比时, 关键字当 `calc-size(关键字, size)`,
  长度百分比当 `calc-size(any, 值)`; 两边先「为插值准备」(嵌套的基准摊平, 把里面的计算式代进 `size`; 长度基准换成 `any` 并代进去; 带百分比的基准换成
  `100%`, 百分比改写成 `size` 的倍数再代进去), 基准一样或有一边是 `any` 才能插, 计算式是 `a × (1 − p) + b × p` (`add` / `accumulate` 是 `a + b`),
  照计算值的规矩化简, 所以和期望里写的 `calc-size(auto, -6px + size * 1.3)` 读成计算值后一样. 不同的关键字之间还是离散. `interpolate-size` 取变化后的样式上的值
  (采样时取终值那一侧的样式, 跑着的动画取元素的样式). `flex-basis: content` 同样能升成 `calc-size(content, size)`.
- 插值后的值直接写进元素现在样式的副本, 读要的属性. 依赖它的别的值 (动画 `font-size` 时的 `em`) 还没跟着重算.
- **缓动函数** (`src/values/easing.rs`, 给以后的时钟用, 还没接进引擎): `ComputedEasing::apply(输入进度, before 标志)` 照 css-easing-2 算输出进度,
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
- **变换** (2026-11-19, `src/values/animate/transforms.rs`): `translate`、`scale`、`rotate` 一边是 `none` 时换成单位值 (`0px`、`1`、`0deg`) 再插, 两边都是 `none`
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
- 变换这一组没做的: `rotate` 和 `rotate3d()` 的轴是零向量时不能插值 (照离散);
  WPT 里 `scale` / `rotate` 的 48 条 `progress()` 是解析还不支持. `transform` 的子测试裁判全都不判 (解析值要排版), 靠单元测试.

### 跑着的 CSS 动画 (2026-11-19, `src/engine/running.rs`)

- **时钟**: 宿主 `set_time(毫秒)` 给文档时间轴的「现在」(不是有限数、没变或比现在早的都不管: 文档时间轴只往前走, 和 HTML 里给动画帧的单调时钟一样;
  倒回去会让已经跑完、丢掉了的过渡和动画状态对不上那个时刻, 所以不当成「跳到那个时刻」, 测试 `the_timeline_does_not_go_back`); 变了就把有动画的元素都标「重算自己」. acss 不读时钟.
  `needs_tick()`: 有没暂停、还没进结束阶段的动画或还没跑完的过渡时为真, 宿主据此出下一帧. 事件还没做.
- **状态**: 每个元素一份 (现在只有元素, 伪元素的动画还没接), 放在元素表旁边的表里 (`Engine.running`). 元素算完普通样式 (基础样式, 可以来自层叠结果缓存) 之后
  看它的 `animation-name`: 名字有对得上的 `@keyframes` 的, 照名字找回上次的那个动画 (保住开始时间), 新的从「现在」开始; 名字没了就停.
  `animation-*` 其余的列表照规范按下标循环取. `animation-play-state: paused` 时记下暂停的时刻, 恢复时开始时间往后挪暂停的时长.
  每个元素最多 `ANIMATIONS_PER_ELEMENT` (256) 个; 一个元素一次重算里采样动画的工作量也有上限 (`ANIMATION_WORK`, 关键帧扫描和每次关键帧层叠都记账,
  见 [stability.md](stability.md)「上限」), 用完了这一帧后面的动画不出值 (测试 `many_animations_with_many_keyframes_stay_within_the_work_budget`). 一次重算结束时, 不在文档里或者没有样式 (自己或祖先 `display: none`) 的元素的状态丢掉.
- **时间到进度**: 照 Web Animations 的时间模型: 本地时间 = 现在 (暂停了就是暂停时刻) − 开始时间; 延迟、阶段 (之前 / 进行中 / 之后)、
  `animation-fill-mode`、迭代次数 (含 `infinite` 和 0)、时长 0、方向 (`alternate` 按迭代奇偶) 算出迭代内进度. CSS 动画整体的缓动是线性的,
  缓动用在关键帧之间: 每个属性只看声明了它的关键帧 (属性各自的关键帧), 缺 0% / 100% 的补成元素现在的值 (中性), 进度落在哪一段就用那一段起点关键帧的
  `animation-timing-function` (没写就用元素的), 「之前」阶段给缓动的 before flag. 进度在 0 以下 / 1 以上用头两个 / 末两个关键帧外推.
- **值**: 每段两头的关键帧样式走层叠 (`AnimationLayer::Declarations`, 同一次里按关键帧记住), 合成 (`animation-composition` 或关键帧自己的) 后,
  用和 `sample_animation` 同一个 `blend` 按属性插值或离散翻转; 几个动画按 `animation-name` 的顺序, 后面的盖前面的 (合成的下层现在都是基础样式,
  还不是前面动画的结果). 最后用 `AnimationLayer::Computed` 把动画值放进层叠再算一次元素, 孩子照遍历的规则跟着算 (测试 `running_animations`).
  这样重新层叠出来的样式只记得赢了的声明用到了什么 (`ComputedStyle::uses`: 兄弟个数、视口、字号…), 被动画或过渡盖掉的基础值和关键帧值用到的会丢,
  之后兄弟增删这类改动就不标这个元素, 改之后的样式也就不跟着变; 所以最后的样式的 `uses` 并上基础样式和这次算过的关键帧样式的
  (测试 `a_transitioning_element_still_follows_what_its_values_use`).
- **CSS 过渡** (同一个文件): 元素的「改之前的样式」是它上次存的样式 (含当时的动画和过渡值); 整页重算会先清掉所有样式, 所以之前先把所有元素的旧样式
  另存一份 (`before_change`, 这次重算完丢掉; 改的时候才写上过渡的元素也要它). 规范说改前改后的样式里的动画都「更新到现在的时刻」, 并且「值因为从
  正在过渡同一属性的元素继承而变时不开始过渡」. 按元素、按值来定, 不看这次重算是怎么引起的: 每个元素记一个集合 (`derived`): 自己的 CSS 动画和过渡这次给了值的长写,
  加上父元素集合里、自己原样继承过来 (能继承, 值和父的一样) 的长写. 这些长写不开始过渡. 正在跑的过渡被打断或反向时, 新过渡的起值是旧过渡在「现在」的值
  (不是上次存的值). 还有一条: 没有正在跑的过渡的长写, 只有「改之后的样式」比上次重算时的「改之后的样式」变了才开始过渡 (有动画状态的元素在状态里记上次的
  改之后的样式, 没有的就是上次存的样式). 不然跟着自己正在过渡的字号走的值 (`width: calc(1em + 1px)`) 在下一次重算时, 改之前 (按过渡中的字号算的) 和改之后
  (按目标字号算的) 不一样, 会再起一个过渡, 起在哪一次重算又看重算是怎么来的 (测试 `values_that_follow_a_transitioning_font_size_start_no_transition_later`).
  测试 `inherited_animated_values_start_no_transitions_whatever_else_changes` (120 帧, 每帧另一个元素改 class / 整页重算, 孩子的颜色一直跟着动画)、
  `a_reversal_in_the_same_frame_as_a_tick_starts_from_the_value_now`. 「改之后的样式」是这次的基础样式加 CSS 动画、不加过渡. 对 `transition-property` 列出的每个长写 (`all` 是所有能动画的;
  同一属性写了几次以最后一次为准; 参数按下标循环取): 已有过渡的终值和新的一样就留着; 时长加延迟不大于 0、前后值一样、或者插不了值又没有 `allow-discrete`
  (`visibility` 有一边可见算能插) 的不开始; 新目标等于正在跑的那个的「反向调整后的起值」时照规范缩短 (缩短系数、时长乘系数、负延迟乘系数). 列表里没了的属性取消.
  没有「改之前的样式」(第一次有样式) 时取消所有过渡. 每个元素最多 `TRANSITIONS_PER_ELEMENT` (1024) 个. 采样: 起点之前给起值 (缓动带 before flag),
  到了时长就结束 (值就是改之后的样式). 过渡值用同一个 `blend`, 放进层叠时盖 `!important` (`cascade::Animated` 的 `over_important` 集合);
  这次层叠要连 CSS 动画出了值的那些属性一起放 (动画层在 `!important` 之下), 不然重新层叠会把动画值丢掉 (测试 `a_running_transition_keeps_the_css_animation_values`).
  基础样式是 `display: none` 的元素不跑 CSS 动画. 「不在渲染」照 css-transitions-2 (HTML 的 being rendered, 这里按 `display: none` 算: 自己最后的样式是 `none`,
  或者祖先是 `none` 所以没有样式): 上次不在渲染的元素没有「改之前的样式」, 不开始过渡 (刚显示出来的不过渡, 要过渡得等 `@starting-style`); 这次改之后的样式是
  `display: none`、又没有还没跑完的 `display` 过渡撑着的, 不开始过渡, 正在跑的都取消 (出 `transitioncancel`, 这次才建的不出 `transitionrun`);
  `display` 带 `allow-discrete` 的过渡跑完之前元素还显示, 别的过渡 (淡出的 `opacity`) 照跑, 跑完那次元素不在渲染. 祖先变成 `none` 时孩子没了样式,
  状态在重算结束时丢掉, 也出 `transitioncancel`. `display: contents` 算在渲染 (它自己没有盒, HTML 的字面定义算「把渲染交给孩子」, 但它的值照样继承给孩子, 所以照常过渡;
  浏览器在这点上怎么做还没核对). 测试 `elements_that_are_not_rendered_do_not_transition` (WPT `non-rendered-element-001.html` 的四条)、
  `a_display_transition_keeps_the_fade_out_running`、`hidden_ancestors_and_display_contents`、`display_none_waits_for_the_end_of_an_allow_discrete_transition`.
- **事件** (`take_events()` 取走, `AnimationEvent { node, kind, name, elapsed }`, `name` 是共享的 `Arc<str>` (同一个动画的事件不各拷一份名字), `elapsed` 是秒): 每个动画 / 过渡记住上次采样时的阶段 (和迭代),
  这次的阶段变了就照 css-animations-1 / css-transitions-1 的表出事件: 动画 之前 → 进行中 `animationstart`, 跳过进行中直接到之后 start + end,
  进行中迭代变了 `animationiteration` (一次采样最多一个), 进行中 → 之后 `animationend`, 反着走的也照表; 名字没了、元素 `display: none`、离开文档时,
  还在之前 / 进行中的出 `animationcancel` (`elapsed` 是当时的活动时间). 过渡: 建出来就 `transitionrun`, 过了延迟 `transitionstart`, 到时长 `transitionend`,
  被取消或被新的过渡顶掉 `transitioncancel`. `run` / `start` 的 `elapsed` 是 max(min(−延迟, 时长), 0), `end` 是时长. 队列最多 `ANIMATION_EVENTS` (4096) 个,
  满了丢新的、记一条警告, 宿主取走后恢复 (测试 `animation_events`).
- **还没做**: 伪元素的动画、自定义属性的动画值和过渡进层叠 (所以裁判里自定义属性的 CSS 动画和过渡还走 `sample_animation`)、
  合成时下层用前面动画的结果、只盖值不重新层叠的快路.
- **模糊测试** (2026-11-19): 增量重算的裁判 (`tests/fuzz_props/incremental.rs`) 有一半输入带动画 (`@keyframes`、`animation-*`、`transition-*`、拨钟),
  参照是收到同样调用和时间、每次都关掉捷径整页重算的第二个引擎, 见 [stability.md](stability.md)「模糊测试」; 它报出来、还开着的「样式改动是整页一个开关」一类也写在那里.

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

每个属性属于哪一级写在属性表里. 比较是生成的: 先比各组的指针, 不一样的组再逐个属性比, 取最高的级别. 第一次有样式的元素是「重建盒」.
自定义属性自己变了不算影响, 用到它的属性变了自然会算进去.

宿主更细的判断 (比如 blitz-dom 里字体的任何属性变了都重建行内排版) 用改动清单里的新旧样式自己做 ([host-interface.md](host-interface.md)「重算和读样式」).
