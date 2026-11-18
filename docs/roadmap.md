# 路线

按顺序做, 一个阶段的「算完」都由 [verification.md](verification.md) 里的裁判说了算. 不估时间.

| 阶段 | 做什么 | 算完 |
| --- | --- | --- |
| 0 开仓库 | 仓库、AGENTS.md、架构、验证方法 | 本仓库推到 Gitea |
| 1 裁判先行 | stylo 版 acdert 的 WPT `css/` 基线; 和 Chrome 比的工具 (截图 + 逐属性 diff); 性能基线; 第一版记分板 | 记分板上有 stylo 版的全部数字 |
| 2 接入 | acss 的元素表、原子、对账 ([host-interface.md](host-interface.md)); blitz-dom 在每个改动点报通知, 样式仍由 stylo 算 | WPT `css/` 整轮跑下来对账的差异数是 0; WPT 结果和阶段 1 的基线一致 |
| 3 静态页面 | 属性表和生成、值类型、解析、样式表、选择器、规则索引、命中列表、层叠、计算值; 能整页算一遍; blitz-dom 的影子模式 | 影子模式下和 stylo 逐属性比, 静态页面没有差异 (列出的除外); 样式表、声明、选择器的模糊测试 |
| 4 增量 | 失效 (含 `:has()`)、单条规则插删、缓存、影响范围、`@container` | 「增量 = 整页重算」的模糊测试; 影子模式下改 DOM 后和 stylo 没有差异; 插规则、改 class、插节点的基准不比 stylo 差 |
| 5 动画 | CSS 动画、过渡和事件 | WPT `css/css-animations`、`css/css-transitions` 不低于 stylo; 动画页面每帧样式时间不比 stylo 差 |
| 6 切换 | 使用方 (taffy 的转换、parley、blitz-paint、`getComputedStyle`) 换成读 acss 的类型, 去掉 stylo 和 stylo_taffy | [毕业标准](verification.md#毕业标准) 全部满足 |

阶段 2 原来的打算是「在 blitz-dom 里抽一层样式接口, 下面先接 stylo」. 改成接入加影子模式 (2026-11-17 的设计): 使用方读的是 stylo 的类型, 约 205 个属性,
抽一层就要先写一套 stylo 类型到中间类型的转换, 换引擎时再扔掉. 影子模式不动使用方就能在真实页面上比两个引擎, 到阶段 6 两边的值已经一样,
那时出的差异只可能来自使用方的转换.

## 现在

阶段 3 (阶段 2 完成于 2026-11-18, 数字在 `results/stage2/acceptance.json`). 到 2026-11-19 凌晨做了 (acss 推到了 `5622867`, 0.0.1 发到了 cargo 源 ac; 之后的提交都在本地, 看 `git log origin/main..`):

- 选择器 (`src/selectors/`, 含 `@namespace` 和带前缀的选择器), 两个从 WPT 抽出来的裁判.
- 属性表 364 个长写、72 个简写 (见 [data-model.md](data-model.md)「现在表里有的」), webref 的 758 个属性里有 437 个, 例外 5 条. 2026-11-18 晚到 19 日凌晨加的: `filter`、`clip-path` 和形状、
  51 个 `-webkit-` 旧名、关键字属性一批、多栏和滚动吸附等带值的一批、字体的尾巴和简写 `font-variant`、`border-image-*`、简写 `grid-template` / `grid` / `text-wrap`、`container-*`、逻辑圆角、
  `image-set()`、带类型的 `attr()` (含 attr 污染规则)、`ex` / `ch` 这类单位问宿主要字体量度、注册的自定义属性按类型算计算值、`offset-*`.
- 样式表、媒体查询、`@supports`、`@layer`、嵌套规则、`@scope`、规则索引、层叠 (含 `revert-layer`、`revert-rule`、`var()` 替换出的全局关键字)、伪元素的样式 (`::before` / `::after` / `::selection` 预先算,
  其余六种按需算)、计算值、整页重算 (见 [cascade.md](cascade.md)).
- 裁判 (数字在 `results/stage3/`, 每一批提交前过 `scripts/judge/gate.sh`, 逐个调用比, 没有回退才提交): WPT 解析类调用 14301 / 22757 过、计算值类 10796 / 12873 过 (2026-11-18 晚是 10922 / 19231 和 9292 / 11225)
  (没过的大多是还没做的功能: 锚点定位、相对颜色、`palette-mix()`、css-gaps 的列表写法、`sibling-index()`、容器单位…), 另有 970 次的期望值是测试现场从引擎自己读出来再拼的 (单列, 969 过);
  `@property` 语法 226 / 242; 模糊测试三个目标 (冒烟版每次 `cargo test` 跑, cargo-fuzz 版在 `.234` 上长跑, 2026-11-19 换到最新代码重启).
- 影子模式 (blitz `main` 本地, [host-interface.md](host-interface.md)「影子模式」): 每次重算都比元素和 `::before` / `::after` / `::selection`; 总数行还报「没比到的」(stylo 的值不是初始值而 acss 表里没有的属性) 和被丢掉的规则数.
  - 页面集 (10 页加探针页, `pages21`, acss `e863490`、blitz `f134f5c1e`): 13 个文档、1477 个元素、36.84 万个值, 比了 71 个伪元素; 不同的 3698 个全在下表的类里
    (`transform-origin` 的 z 1548、`outline-width` 1536、字体族名引号 603、`flow-start` 11), **说不清的 0, 没比到的属性 0, 跳过的伪元素选择器 0**. 解析时丢掉的声明 (加了调试日志能列出来)
    只剩 UA 表里的 `-moz-min-font-size-ratio`; 上一轮 `pages19` 还有 10 条逻辑圆角 (Mantine 在用), 之后做了 (`26b858d`).
  - WPT 抽样 (432 个测试, `shadow-sample16`, acss `18fe84c`、blitz `4f89175b3`): 527 个文档、257 万个值, 说不清的 85 个 (同一处多次重算重复计, 去重后 49 条), 在 10 个测试里, 都是下表按测试名列的 (`:has()` 改 DOM 后 33 条、`:lang()` 3、动画和过渡 12、`scripting` 1); 没比到的只剩
    四个 `corner-*-shape` 和 `-moz-min-font-size-ratio`.
  - `css-nesting` (`shadow-nesting3`, 60 个文档、15 万个值): 说不清的 0 (做完嵌套规则当晚第一轮是 5 个文件 92 个, 其中 4 类是 acss 的错, `ee3cf6e` 修了).
  - `css-cascade` (`shadow-cascade3`, 257 个文档、404 万个值): 说不清的 202 个在 18 个文件里, 全是动画 / 过渡中的值、`<noscript>`、stylo 改 layer 后没重算 (`layer-cssom-insert-after-style.html`, stylo 自己这几个子测试不过)、
    13 万条规则那个压力测试. `@scope` 的对照要注意一件事: 影子模式给 acss 的是 stylo 解析后再写出来的规则, 而 servo 模式的 stylo 默认不解析 `@scope` (开关 `layout.css.at-scope.enabled` 关着),
    所以 `shadow-cascade4` 里「`scope-*` 没有差异」是空的 (两边都没拿到规则). blitz `f134f5c1e` 起影子模式会打开这个开关. 真对照是 `shadow-cascade5` (acss `e863490`): 623 万个值, 说不清的 353 个在 28 个文件里:
    原来那 16 个文件, 加 12 个 `scope-*`: 没写起点的 `@scope` 的根 (下表, `scope-implicit*`、`scope-declarations`)、stylo 的样式共享和失效 (`scope-style-sharing-001` / `-002`、`scope-invalidation`、`scope-insert-rule`,
    acss 的值等于测试期望)、动画 (`scope-name-defining-rules`)、Shadow DOM (`scope-part`、`scope-shadow-sharing`, 不在功能范围)、和一处 acss 的错: 嵌套的 `@scope` 起点该是相对的 (`scope-nesting.html`, `3dd9bd8` 修了, 复跑 `shadow-cascade6` 的结果补在这里).
    `shadow-nesting4`: 18 万个值, 说不清的 0.
  - 整个 `css/` (`shadow-css5`, 35222 个测试, acss `a7b1fee`, 即加伪元素比较和大部分新属性之后、`grid` 简写等之前): 53495 个文档、1209 万个元素、27.2 亿个值 (`shadow-css4` 是 14.25 亿), 比了 38.9 万个伪元素.
    说不清的 107.7 万个值在 2546 个测试里 (名字带动画 / 过渡的 617 个). 按 (属性, acss 的值, stylo 的值) 归类, 头部几类都是那之后补上的: `ch` / `ex` 要字体量度 (562 个文件)、简写 `grid` / `grid-template`
    (520)、简写 `font-variant`、`image-set()`、`content: attr(不存在的属性)` (acss 的错: 该是空串)、`border-style: none` 的子元素 `inherit` 宽度 (acss 的错: 计算值不该清零)、`<mark>` 的系统色 (列进下表).
    最新代码的整轮 (`shadow-css6`) 2026-11-19 凌晨在跑, 结果补在这里.

还没做 (阶段 3 算完之前): 用户挑的页面集; 要加 webref 例外所以先问用户的三处 (简写 `font-synthesis`、`border` 重置 `border-image-*`、旧简写 `page-break-*`); `corner-*-shape`、`mask-border-*`、
`palette-mix()`、`sibling-index()`、容器单位、css-gaps 的列表写法、`math-depth`、`light-dark()` 里放图; 注册属性的初始值归一和 `<transform-list>`; 嵌套规则和 `@scope` 的 CSSOM. 锚点定位、动画和过渡的值、`@container` 在后面的阶段.

阶段 1 的数字都在 `results/stage1/` 和记分板上. 还欠的 (`results/stage1/scoreboard.json` 的 `pending`): 用户挑的页面集、acde-dopame 桌面进页面集.
阶段 1 的基线是在删 `web/` 之前的版本上跑的 (`.234` 上 `~/acde-test/acss-base`: acdert `352c012`、blitz `96e852f`、acdebin-dbg `0a0ac4c6`).

### 阶段 2 的验收 (2026-11-18)

`.234` 上 WPT `css/` 整轮 (35222 个文件) 跑了四遍, 同一个宿主 (acdev `47138168`), 8 个 worker:

| 轮 | 通过的子测试 |
| --- | --- |
| 不带 acss (`head-css`) | 81580 |
| 不带 acss, 第二遍 (`head-css-2`) | 81366 |
| 带 acss, 不对账 (`acss-css-hooked`) | 81532 |
| 带 acss, 每次重算前对账 (`acss-css`) | 80950 |

- **对账差异为 0**: 77.4 万次对账、比了 8093 万个元素, 差异 0, 被拒的通知 0; 日志里没有一行 `acss audit:` 警告, 没有丢行, 35222 个测试的窗口里都收到了总数行.
  对账那轮有 41 个测试崩了或卡住 (不带 acss 的两遍各 34、39 个, 大多不是同一批), 那些页面写不出总数, 但差异的警告是当场写的, 一行也没有.
- **结果一致**: 不带 acss 的两遍之间就有 998 个文件结果不同 (多是 reftest 的截图). 不对账那轮和两遍基线都不同、又不在这 998 个里的有 478 个; 如果只是噪声,
  预期是 998 的一半左右 (每个不稳的测试各轮随机翻), 对得上. 这 478 个里 462 个是 reftest, 变好 206、变坏 231; 16 个 testharness 是零散的卡住和动画插值
  子测试数的浮动, 基线两遍之间也有. 所以看不出系统性的变化; 反过来说, 比噪声小的变化这个办法看不出来.
- 对账那轮少了 730 个子测试, 全在 71 个动画插值的测试里 (用时差不多翻倍), 是对账拖慢了对时间敏感的测试, 所以结果一致看不对账那轮 (事先定的规则).

接入的改动在 blitz `main`: `16ec32579`、`11eee89a8` (这一轮验的), 之后 `ed43b5600`、`d3f448241` 跟着 acss 的接口加了属性值和状态位.
2026-11-18 晚用户同意后: acss 0.0.1 发到了 cargo 源 ac, blitz `main` 推到了 `85036510a` (含锁文件里的 acss). libacde 的特性
`acss = ["blitz-dom/acss"]`、子模块指到 `85036510a`、锁文件和 `docs/graphics/vendor.md` 的说明在本地提交 `d1ba47f`, 还没推 (推要用户同意).

### 阶段 3: 影子模式里列出的差异

验收要求「静态页面上和 stylo 没有差异, 列出的除外」. 下面每条都有证据说明是 stylo 那边的特点或影子模式这条路的副作用, acss 照 WPT / Chrome 做;
影子模式能自动认出来的有原因名 (blitz `acss_sync/shadow.rs`), 认不出来的写明怎么查.

| 差异 | 原因名 | 证据 |
| --- | --- | --- |
| 字号差零点零几 px (`h3` 18.72 对 18.7188), 跟着字号走的 `em` 长度也差 | `stylo-font-quantize` | stylo 把字号压到 10 位有效二进制位 (`values/specified/font.rs` 的 `quantize_font_size`, 照 Firefox); Chrome 给 18.72px. 只在这个元素自己的字号恰好差这么多时归这一类, px 值相对差不超过 1/512 |
| `text-align` 的 `-webkit-center` 对 `-moz-center` (`<center>`、`align=center`) | `stylo-moz-spelling` | Chrome 的写法是 `-webkit-*`; blitz 测试 `shadow_mode_on_legacy_centering` |
| 作者写的 `text-align: -webkit-center`, acss 是 `start` | `stylo-moz-from-author` | stylo 序列化表时把它写成 `-moz-center`, acss 照 Chrome 不收作者的 `-moz-*`. 只在影子模式出现 (换掉 stylo 后 acss 读原文); 同一个测试 |
| `:lang()` 不匹配 | 没有, 按测试名查 | blitz 上 `css3-selectors-lang-001.html` / `-015.html` 失败 (stylo 50px / 400px), acss 的值等于 WPT 期望 |
| `:has()` 改了 DOM 或焦点后的样式 | 没有, 按测试名查 | stylo 的增量失效漏了: blitz 上 `has-side-effect.html`「Matches after #blocks_match removed」、`is-where-pseudo-containing-hard-pseudo-and-never-matching.html` 的 subject3 / subject4、`has-focus-display-change.html` 失败, acss 的值就是这些子测试期望的值 (acss 现在整页重算, 没有失效这一步) |
| `@media (scripting)` 里的规则 (`noscript` 的 `display`) | 没有 | servo 模式的 stylo 没有 `scripting` 这个媒体特性 (只在 `gecko/media_features.rs`), 规则整条不生效; acss 照规范当脚本开着 (acde 跑脚本), 和 Chrome 一样 `display: none` |
| 对齐的 `flex-start` 算成 `flow-start` | `wpt-flow-start` | WPT `css-align/parsing/*-computed.html` 期望 `flow-start`, stylo 留着 `flex-start`. 换使用方时排版那层要认 `flow-start` |
| 字体族名带不带引号 (`"PingFang SC"` 对 `PingFang SC`) | `stylo-keeps-quotes` | WPT `font-family-computed.html` 期望能写成标识符的不加引号, stylo 留着原来的引号 |
| `outline-style: none` 时 `outline-width` 是 `0px` (stylo 留着写的宽度) | `stylo-outline-width` | css-ui-4: 计算值在 `outline-style` 是 `none` 时为 0; WPT `css-ui/inheritance.html` 特意设 `outline-style: dotted` 来避开 0, 和 Chrome 一样 |
| `transform-origin` 的 z 是 0 时 stylo 也写出来 (`50% 50% 0px` 对 `50% 50%`) | `stylo-origin-depth` | WPT `css-transforms/parsing/transform-origin-computed.html` 期望两个值的写法 (`20px 150px`), z 不是 0 时才有第三个 (`-1px 300px 5px`). blitz 本地提交 `e11b21273` (随 acss 0.0.2 生效) |
| 一个轴会滚动时另一个轴的 `overflow: clip` (stylo 算成 `hidden`, acss 留着 `clip`) | `stylo-clip-to-hidden` | WPT `css-overflow/parsing/overflow-computed.html` 期望 `clip hidden`、`auto clip` 原样 (只有 `visible` 变 `auto`); wpt.fyi 上 Chrome 这 6 条都过, Firefox 和 Safari 和 stylo 一样给 `hidden`. 只在 stylo 的另一个轴是 `hidden` / `scroll` / `auto` 时归这一类 |
| `<mark>` 的背景 (系统色 `Mark`): acss `rgb(255, 255, 0)`, stylo `rgb(255, 235, 59)` | `stylo-system-colour` | 系统色的取值由 UA 定; servo 模式的 stylo 色表里是 `#ffeb3b`, acss 是 `#ffff00`, 和 Chrome 一样 (`.234` 上钉住的 Chrome 157 实测: `<mark>` 的背景和 `Mark` 都是 `rgb(255, 255, 0)`). 整轮 `css/` 里 46 个文件, 只有这一对 |
| `display: none` 的元素 (`<head>`、`<script>`) 上 stylo 有 `::selection` 样式, acss 没有 | 不计 (blitz `579a2b662`) | stylo 对所有元素预先算 `::selection`; acss 不给不显示的元素算伪元素样式, 对渲染没有影响 |
| 没写起点的 `@scope` 的根 | 没有, 按测试名查 (`scope-implicit*`、`scope-declarations`) | servo 模式的 stylo 不知道样式表是哪个 `<style>` 的 (`implicit_scope_root` 返回 `None`), 把文档根当根 (`shadow-cascade5` 里 `<html>` 拿到了作用域里的声明), WPT `scope-implicit.html` 在 blitz 上 11 个子测试 9 个不过; acss 照规范用 `<style>` 的父元素. blitz 测试 `shadow_mode_implicit_scope_is_a_listed_difference` |
| 动画、过渡中的值 | 没有 | 阶段 5 才做 (`revert-val-009.html`、`continue-css-transition-transform.html` 这类) |

这几轮的经过: `shadow-sample4` (acss `8dda107`) 199.4 万个值、3783 个不同 (字号量化 3529、SVG 78、`background` 简写 87、其余列出的 89);
补了背景、`@namespace`、`@property`、网址解析、列表和几处修正之后到 `shadow-sample9` 的 70 个 (都是上表按测试名列的). `ch` 单位那 1 处
(`overflow-wrap-anywhere-inline-003`) 2026-11-19 做了 (`Host::font_metrics`, blitz 那边和 stylo 用同一套量法).

### 宿主

2026-11-18 运行时从 acdev 的 `acdert/` 拆成了独立仓库 libacde, blitz 是它的子模块. 新布局的测试环境在 `.234` 的 `~/acde-test/acss-lib`
(`libacde`、`acdev`、`acss` 并排; `build.sh` 编两份: `acdev/target` 是上游原样带 `--locked`, `acdev/target-acss` 加 `--features libacde/acss`;
acss 的包和索引条目拷进了那台机器的 cargo 缓存, 没有搬令牌), WPT 状态在 `~/acde-test/acss-lib-wpt` (`run.sh plain|hooked|shadow`, wptserve 18500).
2026-11-18 在 acdev `14b4f85f` 上验过: 两份都编得过, acdev 的锁文件不用改; 静态页面两份都能启动, 带 acss 的那份影子对比在跑.
**WPT 和页面集在新布局上还跑不了, 不是 acss 的原因**: 这一版的驱动问 `webs` 得不到回答 (两份都一样), 单应用启动器也不起应用的后端
(测试应用的页面是后端发的, 运行时报 `acde.backend: this app has no backend`). 所以影子模式的整轮对比仍然在下面这个钉住的旧版本上跑,
等上游把 dev 通道和后端接回来再换到新布局.

阶段 2 钉在 acdev `47138168` 上 (用户 2026-11-17 定在 acdev 的新版本上做; 这是能跑 WPT 的最后一版). acde-dom 和页面胶水在这一版取回成了
`acdert/js` 打进运行时 (`8ddf5f29`、`47138168`); 之后的 `32ac183d` 用单应用启动器换掉了管理中枢, 提交里说在系统的管理器接手之前桌面、dev 通道和
WPT 都暂时没有, 所以更新的版本跑不了 WPT. `.234` 上: `~/acde-test/acdev-head` (这一版, 不带 acss, 当参照, 不在里面重编)、`~/acde-test/acss-stage2`
(同一版加 blitz 的改动, 带 acss), WPT 状态分别在 `~/acde-test/acdev-head-wpt` (wptserve 18300) 和 `~/acde-test/acss-stage2-wpt` (18400).

这一版要的绕法, 只在测试机的副本里:

- acdev 的 `Cargo.lock` 没跟上 blitz 子模块 (锁里还是 acgpu, blitz `c9047cf` 要 detour-gpu), `--locked` 编不过; 测试机上不带 `--locked` 编.
- 管理中枢 `broker.js` 用 `ACDE_APP` 借删 `web/` 之前的 acde-host `dist` (acdert `352c012` 就是删之前那一版, `acdert/js` 从同一份源码取回).
- `.234` 上没有 cargo 源的 token, `acss-stage2` 建的时候 acss 也还没发布: 它里面 blitz 的 `acss` 依赖改成指向 `~/acde-test/acss-src` 的路径
  (边改 acss 边测也要这样, 发布的 0.0.1 是固定的).
