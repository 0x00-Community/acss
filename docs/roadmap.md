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

2026-11-21 (0.0.9 发了, acss `844599d`, blitz `dd309044e`, libacde `d1db84e3`; 之后的本地提交等下一版): 阶段 3 的工作做完, 剩下的小项列在本节末尾; 阶段 4 验收还差三小项; 阶段 5 验收过了; 阶段 6 在做.

- **阶段 4 (增量)**: 五片都在 `main` (标记 + 值截断、依赖表、样式表按规则主语、插删节点、`:has()`), 说明在 [incremental.md](incremental.md)「现在的做法」;
  `@container` 2026-11-21 随阶段 6 接通. 裁判 `restyle_incremental` (冒烟版每次 `cargo test`, cargo-fuzz 版在 `.234` 长跑) 拿一个关掉所有捷径的引擎从头算来比, 现在也核对改动清单.
  和 stylo 同机比 (`.243`, 单核 `taskset -c 6`, 三边交替 3 遍取中位数, 数字在 incremental.md「数字」的 2026-11-21 一条; acss / stylo 的倍数, 大于 1 是 acss 慢):
  插一条命中约 600 个元素的规则 Wikipedia 0.66、Stripe 0.36、MDN 0.20、合成页 0.80, **Tailwind 1.12**; 改一个元素的 class 合成页 0.54、MDN 0.78; 整页重算 Wikipedia 0.92、MDN 1.00 (区间重叠, 算持平);
  删子树 Tailwind 0.40; `:hover` Tailwind 0.75, MDN 上不碰规则的 `:hover` 0.57. 还差三小项: Tailwind 插规则 (改动清单和 `@container` 给每个重算的元素加的开销)、
  MDN 改整张表的文字 1.03 (整张重新切词, stylo 的 `insertRule` 只解析一条)、MDN 在 `display: none` 里改 class 0.0004 对 0.0002 ms (宿主报两次, `:has()` 每次往上找锚).
  删表和在中间插表仍整个重建规则索引. 0.0.8 时的数字 (插规则 1.20–1.77、改 class 1.32–1.47、整页 1.10–1.36) 在 incremental.md 2026-11-20 晚那一条.
- **阶段 5 (动画)**: 插值、`@keyframes`、时钟、跑着的动画和过渡、事件、`::before` / `::after` 上的动画都做了, 关键帧里的自定义属性 2026-11-21 进了层叠.
  验收两半都过了 (2026-11-20 晚, acss 0.0.8): 宿主里 WPT `css-animations` stylo 580 / acss 604、`css-transitions` 1908 / 1913 ([verification.md](verification.md) 阶段 5 运行时一节;
  阶段 6 的树上开 `ACSS_ANSWER` 是 609 / 1936); 每帧样式时间跑着的动画和过渡五页都比 stylo 快 (0.06–0.40 倍), 全页过渡开始那一帧 Wikipedia 0.96 (之前 1.08).
  0.0.9 候选 (2026-11-21) 是 613 / 1936, 修了 `text-decoration-inset` 的 `auto` 插值之后 635 / 1939 ([verification.md](verification.md)「0.0.9 候选在运行时里」);
  acss 还少过的: `animation-iteration-event-001` 的时机、自定义属性的过渡; `::marker` 上的动画没做.
- **阶段 6 要带上的**: `background-clip: text` (含 `-webkit-` 别名) 和 `-webkit-text-fill-color` acss 已经解析、算计算值, 但 stylo (servo 模式) 不认,
  blitz-paint 读的是 stylo 的值, 所以画不出来 (acdemo 游戏厅 kart-royale 的倒计时、标题, server-survival 的标题; 2026-11-19 另一个会话报的,
  用户同意做). blitz-paint 换成读 acss 之后: `clip` 是 `text` 的盒子不画背景矩形, 背景层用这个盒子自己和后代行内文字的字形做遮罩;
  字形填色用 `-webkit-text-fill-color`, 边框和装饰线仍用 `color`. 验收和 Chrome 截图比.
- **阶段 6 (切换)**: 2026-11-20 开始, 先建裁判. 每个使用方读哪些属性 (去重 183 个 CSS 长写, acss 都算了, 34 个形状不同; 「形状」只有 taffy 那 72 个由裁判验过)、taffy 这条缝盖住多少、切换的顺序都在
  [host-interface.md](host-interface.md)「阶段 6: 使用方读什么」. blitz 加了 `acss_taffy` (acss 到 taffy 的转换) 和影子模式里排版的裁判 (两边建 taffy 的样式逐字段比):
  页面集 A、B 共 2.0 万个元素和伪元素、323 万个字段, 转换自己的差 0. 之后 acss 补了 `calc()` 的使用值夹取和有效缩放 (`8b75e8a`、`c1a4972`, 要发 0.0.9), blitz 加了第一个
  切换 `ACSS_LAYOUT=1` (taffy 的样式来自 acss, 默认构建不变): 22 页里 20 页盒子完全一样, 13 页像素没有稳定的差; 大的差在 Stripe (容器单位, stylo 不认)、
  GitHub / Wikipedia (stylo 的字号量化, 亚像素), 小的几处没查出, 数字在 host-interface.md「切到 acss 的排版」.
  第三轮 (2026-11-21): `@container` 和容器单位接通 (宿主给容器尺寸, 排版后重新求查询, 有上限和回环检测), 排版标记跟 acss 的改动清单走, blitz 把作者表的原文交给 acss;
  Stripe 轮播项的 `flex-basis` 和 Chrome 一样 (327.324px). WPT `css/` 整轮 `ACSS_LAYOUT=1` 对不带 acss: 两遍都一样的子测试 +415 −86, 参照测试 (去掉绘制噪声) +56 −44,
  原因分类在 host-interface.md「切到 acss 的排版」; 包含块那一类已修.
  第四轮 (2026-11-21, 0.0.9 之后): acss_taffy 能排竖排 (`writing-mode` 特性, libacde 的 `acss` 特性带上它)、不依赖基准的 `calc-size()` 当长度,
  带 acss 的构建里 `ACSS_LAYOUT` 默认打开 (`0` 关). 同一个构建开关关对开: 子测试 +312 −14, 重跑确认真的少过的 20 条都有名字 (子网格 9 最多);
  默认构建对开了的: +3392 −49.
  第五轮 (2026-11-22, 0.0.11): getComputedStyle (C) 换成 acss 答, 带 acss 的构建里默认打开 (动画值和事件跟着换); 数字和剩下的少过的
  在 host-interface.md「切换的顺序」第 2 条. 为它修了 acss 的 20 多处 (`display` 的兼容值、`:heading()` 的 `headingoffset`、`var()` 环、`attr()` 污点、
  f64 的角度、容器查询里的 `sibling-index()` …). 下一步: parley (B2).

以下是阶段 3 的记录 (阶段 2 完成于 2026-11-18, 数字在 `results/stage2/acceptance.json`). acss 0.0.2 2026-11-19 发到 cargo 源 ac (用户同意), blitz 依赖 0.0.2, libacde 的子模块指到 blitz `c9f00ba9a` (`b22dc49`);
之后的 acss 和 blitz 提交也都推了 (blitz `main` 到 `50080ef14`, libacde `dee1686` 的子模块指到它; acss 0.0.2 之后的修正要等下一次发版 blitz 才用得上). 做到了:

- 选择器 (`src/selectors/`, 含 `@namespace` 和带前缀的选择器), 两个从 WPT 抽出来的裁判.
- 属性表 380 个长写、86 个简写 (见 [data-model.md](data-model.md)「现在表里有的」), webref 的 758 个属性里有 467 个, 例外 10 条 (2026-11-19 用户同意加的三处: `border` 重置 `border-image-*`、
  简写 `font-synthesis`、旧简写 `page-break-*`, 共 5 条; 同一天用户也同意了 `animation` 重置 `animation-range-*` 这条, 它顶替了已经失效的旧条目, 条数不变; 晚上又同意了三条: `white-space` 设 `white-space-trim`、`mask` 重置 `mask-border-*` (不含 mode)、
  简写 `text-box`, 现在共 13 条). 2026-11-19 白天加的: `corner-*-shape`、`mask-border-*`、`math-depth`、`flex-wrap: balance` 和 `flex-line-count`、相对颜色、`alpha()`、
  `contrast-color()`、`palette-mix()`、`sibling-index()` / `sibling-count()`、`light-dark()` 里放图和 `image(<颜色> | <网址>)`、注册属性的 `<image>` / `<transform-*>` 和算好的初始值;
  晚上: `scroll()` / `view()` 时间线、`animation-range-*` 和简写 `animation-range`、带命名空间的 `attr()`、`ident()`、`url()` 的请求修饰符、`white-space-trim`, 修了
  表格上的 `-webkit-*` 对齐、字号关键字表 (照 WPT 和 Chrome 的整数表).
- 样式表、媒体查询、`@supports` (含 `at-rule()`, `selector()` 照规范比样式规则严)、`@layer`、嵌套规则、`@scope`、规则索引、层叠 (含 `revert-layer`、`revert-rule`、`var()` 替换出的全局关键字)、
  伪元素的样式 (`::before` / `::after` 预先算, 其余按需算; `::selection` 2026-11-23 起也按需算)、计算值、整页重算 (见 [cascade.md](cascade.md)).
- 裁判 (数字在 `results/stage3/`, 每一批提交前过 `scripts/judge/gate.sh`, 逐个调用比, 没有回退才提交): WPT 解析类调用 16734 / 23774 过、计算值类 13044 / 13265 过 (加了行内排版、文字间距和节奏一批之后; 之前 16273 / 23308 和 12837 / 13055), 另有 970 次的期望值是测试现场
  从引擎自己读出来再拼的 (单列, 969 过); 2026-11-19 凌晨是 14301 / 22757 和 10796 / 12873, 白天 16025 / 23111 和 12695 / 12951. 没过的解析类里 6664 次是锚点定位 (`anchor()`、`anchor-size()`, 在后面的阶段), 其余主要是
  `color-layers()` (试验中). `@property` 语法 242 / 242. 模糊测试三个目标 (冒烟版每次 `cargo test` 跑, cargo-fuzz 版在 `.234` 上长跑).
- 影子模式 (blitz `main`, [host-interface.md](host-interface.md)「影子模式」): 每次重算都比元素和 `::before` / `::after` / `::selection`; 总数行还报「没比到的」(stylo 的值不是初始值而 acss 表里没有的属性) 和被丢掉的规则数.
  - 页面集 A (10 页加探针页, `pages28`, acss `b0ce297`、blitz `5ac62da15`): 13 个文档、847 个元素、22.6 万个值, 比了 71 个伪元素; 不同的 2302 个全在下表的类里, **说不清的 0, 没比到的属性 0**
    (`pages23` 时是 1482 个元素, 后来 blitz 跳过样式没变的元素, 同一页数得少了).
  - 页面集 B (12 个公开网站, 我们挑的, 见 `scripts/judge/pages-b.tsv`; `scripts/judge/freeze-web.ts` 冻结成静态页, Chrome 157 那一步在 `.234` 的 `out-b/chrome`): `pagesB6`, 14 个文档、
    12696 个元素、325 万个值、517 个伪元素, 不同的 39847 个, 没比到的属性 0; 说不清的 1586 个 (第一轮 `pagesB3` 是 4994). acss 0.0.3 加了 `value_source` 之后 (`pagesB7`, 2026-11-19,
    blitz `798b65ebf` 的原因 `stylo-media-query`): 同样的 325 万个值, **说不清的 36 个**; 认出来的 1550 个全来自带 `prefers-reduced-motion` 的 `@media` (servo 模式的 stylo 没有这个特性, 当未知处理, 不匹配). 中间查出并修了的 acss 的错: 字体族名里的通用族名单词、
    表格上的 `-webkit-center`、`font-size: small` (Wikipedia, 14.22px 对 Chrome 13px); 宿主的错: `align` 映射到 `text-align` 的元素 (HN)、stylo 不认 `:lang()` (Stripe).
    剩下的说不清的抽样都在下表的类里: `prefers-reduced-motion`、`@container`、动画在跑的元素, 还有 stylo 字号量化带出来的 `em` 长度 (Stripe 的 `gap` acss 13.824px, Chrome 一样, stylo 13.8167px);
    剩下的 36 个: 动画在跑的元素 (acss 报初始值)、stylo 对 `vw` / `ch` 长度的取整、`cqi` 经 `var()` 进来的宽度 (stylo 不认容器单位).
  - WPT 抽样 (432 个测试, `shadow-sample18`, 同一版): 558 个文档、590 万个值, 说不清的 82 个在 8 个测试里 (同一处多次重算重复计), 都是下表按测试名列的 (`:has()` 改 DOM 后、`:lang()`、动画和过渡).
  - `css-cascade` (`shadow-cascade7`, 同一版): 625 万个值, 说不清的 327 个在 25 个文件里: 动画 / 过渡中的值 (`revert-val-*`、`important-prop`、`at-*-content-003` 这类名字不带动画的也是)、
    没写起点的 `@scope` 的根、Shadow DOM (`scope-part`、`scope-shadow-sharing`, 不在功能范围)、stylo 改 layer / scope 后没重算 (acss 的值等于测试期望).
    `@scope` 的对照要注意: 影子模式给 acss 的是 stylo 解析后再写出来的规则, servo 模式的 stylo 默认不解析 `@scope`, blitz `f134f5c1e` 起影子模式打开它的开关, 之前的「没有差异」是空的.
  - 整个 `css/` (`shadow-css6`, 35222 个测试, acss `e863490`): 57401 个文档、1250 万个元素、30.7 亿个值, 比了 39.3 万个伪元素. 说不清的 121.6 万个值在 1375 个测试里 (名字带动画 / 过渡的 655 个).
    按 (属性, acss 的值, stylo 的值) 和「stylo 是绿 / acss 是红」两种办法分类, 查出 acss 自己的错 (都修了, 有单元测试): `var()` 的名字没解转义、`--` 当成了名字、`var()` 后备值里顶层的 `!` / `;`、
    `@supports` 的 `at-rule()` 和 `selector()` 的严格规则、`@media {}`、等宽字体下 `em` / `%` 字号 (Chrome 157 实测核对过)、根元素的 `text-align: match-parent`、`outline-offset` 不取整、
    `flex-wrap: balance`. 剩下的: 动画和过渡、`:has()` / `:lang()`、`:open` (宿主漏报, blitz `788dd473d` 修了)、下表列出的 stylo 的特点、系统色 (平台不同, 按测试名列)、
    `attr()` 带命名空间 (没做). 最新代码的整轮 (`shadow-css7`, acss `e256985`, 不含 corner-shape 之后的提交) 结果补在这里.

整个 `css/` 再跑一轮 (`shadow-css9`, acss 0.0.3、blitz `798b65ebf`, 2026-11-19): 有说不清的值的测试从 1184 个降到 1064 个 (名字不带动画 / 过渡的 645 → 625); 和 `shadow-css8` 比,
修好 113 个、新出 13 个 (还没逐个看). 认成 `stylo-media-query` 的只有 16 个值 (`(color)`、`not (monochrome)`、`(color-gamut: …)` 这类, stylo 没有或不认的媒体特性, 也还没逐个核对).
比的值的总数 (25.6 亿对 31.5 亿) 不一样, 不能直接比说不清的值的个数.
再一轮 (`shadow-css10`, 同一版 acss, blitz `bde6b4a43` 加了三类原因: 在跑的动画 `stylo-animating`、`zoom` 下 stylo 多除一次 `stylo-zoom`、系统色表 `system-colour-table`):
说不清的值 1,011,663 → 86,201, 有说不清的值的测试 1064 → 315 (名字不带动画的 252). 认成在跑的动画的 92 万个值.

还没做 (阶段 3 算完之前): `box-shadow` 拆成长写、`link-parameters`、`shape-inside` (原因见 [data-model.md](data-model.md)「第二批补的属性」);
`image()` 的其他写法 (WPT 不测, 浏览器没做)、
嵌套规则和 `@scope` 的 CSSOM. 锚点定位、动画和过渡的值、`@container` 和容器单位在后面的阶段.

阶段 5 的裁判先建好了 (2026-11-19, 见 [verification.md](verification.md)「阶段 5 的裁判」): WPT 里 336 个文件 2432 次插值类调用, 57646 条子测试, 判 41154 条, 过 0
(采样入口还是桩); 自检读回起止值 6268 / 7199 一样. 提议的入口是 `Engine::sample_animation`.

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
| 字号差零点零几 px (`h3` 18.72 对 18.7188), 跟着字号走的 `em` 长度也差 | `stylo-font-quantize` | stylo 把字号压到 10 位有效二进制位 (`values/specified/font.rs` 的 `quantize_font_size`, 照 Firefox); Chrome 给 18.72px. 只在这个元素自己的字号恰好差这么多时归这一类, px 值相对差不超过 1/512; `calc()` 这类值里的 px 数也算 (`calc(100% - 27.44px)` 对 `27.4375px`), 其余数字要一样 (blitz `a16a0a72d`); 有 `zoom` 时 stylo 存的是放大后的字号, 量化的是 acss 字号 × 有效 zoom (zoom 1.3: 16px 读回 16.0096px, blitz `4456d6048`) |
| `text-align` 的 `-webkit-center` 对 `-moz-center` (`<center>`、`align=center`) | `stylo-moz-spelling` | Chrome 的写法是 `-webkit-*`; blitz 测试 `shadow_mode_on_legacy_centering` |
| 作者写的 `text-align: -webkit-center`, acss 是 `start` | `stylo-moz-from-author` | stylo 序列化表时把它写成 `-moz-center`, acss 照 Chrome 不收作者的 `-moz-*`. 只在影子模式出现 (换掉 stylo 后 acss 读原文); 同一个测试 |
| `:lang()` 不匹配 (blitz `d1e55ec21` 起不再是差异) | 没有 | blitz 给 stylo 的 `:lang()` 恒为假, `css3-selectors-lang-001.html` / `-015.html` 失败, 页面集 B 的 Stripe (`<html lang="en-US">`) 标题字号 stylo 44px、acss 和 Chrome 48px. `d1e55ec21` 在 blitz 里照 HTML 的「元素的语言」和 RFC 4647 扩展过滤实现了, 测试 `lang_matches_in_both_engines`; `50080ef14` 去掉了拿宿主的界面语言 (libacde 缺省 zh-Hans) 兜底, 和 acss 一样只看 `lang` / `xml:lang`. 两边都还没接 `<meta http-equiv="content-language">` 和 HTTP 头 |
| `:has()` 改了 DOM 或焦点后的样式 | `stylo-missed-invalidation` (blitz `4df9fd192` 起自动认, 见下面那行; 之前按测试名查) | stylo 的增量失效漏了: blitz 上 `has-side-effect.html`「Matches after #blocks_match removed」、`is-where-pseudo-containing-hard-pseudo-and-never-matching.html` 的 subject3 / subject4、`has-focus-display-change.html` 失败, acss 的值就是这些子测试期望的值 (acss 现在整页重算, 没有失效这一步). `shadow-css15` (2026-11-20) 里同一类的还有 `selectors/invalidation/` 下 27 个文件 (`has-*`、`*-in-has.html`、`first-child-last-child`、`insert-sibling-001`–`004`、`nth-child-of-in-is`、`nth-last-child-of-in-is`), 和 `cssom/getComputedStyle-mutations.html` (删掉兄弟、清空文字后 stylo 还是 22px, acss 17px / 23px 和子测试期望一样)、`tree-counting/sibling-function-invalidation.html`、`css-cascade/scope-insert-rule`、`scope-invalidation`、`layer-cssom-insert-after-style` (`insertRule` 之后) |
| `@media (scripting)` 里的规则 (`noscript` 的 `display`) | 没有 | servo 模式的 stylo 没有 `scripting` 这个媒体特性 (只在 `gecko/media_features.rs`), 规则整条不生效; acss 照规范当脚本开着 (acde 跑脚本), 和 Chrome 一样 `display: none` |
| 对齐的 `flex-start` 算成 `flow-start` | `wpt-flow-start` | WPT `css-align/parsing/*-computed.html` 期望 `flow-start`, stylo 留着 `flex-start`. 换使用方时排版那层要认 `flow-start` |
| 字体族名带不带引号 (`"PingFang SC"` 对 `PingFang SC`) | `stylo-keeps-quotes` | WPT `font-family-computed.html` 期望能写成标识符的不加引号, stylo 留着原来的引号 |
| `outline-style: none` 时 `outline-width` 是 `0px` (stylo 留着写的宽度) | `stylo-outline-width` | **2026-11-21 改正: 是 acss 错了.** 现行 css-ui-4 的计算值是「按边框宽度对齐的绝对长度」, 不再在 `none` 时为 0 (那是 css-ui-3); Chrome 157 / 158 也留着写的宽度 (默认 `3px`, `outline: 4px none` 是 `4px`), 页面集 A / B 的 Chrome 裁判里 acss 因此多出 813 / 19418 处差异. acss `outline-width` 不再归零 (边框宽度在 `none` / `hidden` 时仍归零), 这一类在影子模式里不会再出现 |
| `transform-origin` 的 z 是 0 时 stylo 也写出来 (`50% 50% 0px` 对 `50% 50%`) | `stylo-origin-depth` | WPT `css-transforms/parsing/transform-origin-computed.html` 期望两个值的写法 (`20px 150px`), z 不是 0 时才有第三个 (`-1px 300px 5px`). blitz 本地提交 `e11b21273` (随 acss 0.0.2 生效) |
| 一个轴会滚动时另一个轴的 `overflow: clip` (stylo 算成 `hidden`, acss 留着 `clip`) | `stylo-clip-to-hidden` | WPT `css-overflow/parsing/overflow-computed.html` 期望 `clip hidden`、`auto clip` 原样 (只有 `visible` 变 `auto`); wpt.fyi 上 Chrome 这 6 条都过, Firefox 和 Safari 和 stylo 一样给 `hidden`. 只在 stylo 的另一个轴是 `hidden` / `scroll` / `auto` 时归这一类 |
| `<mark>` 的背景 (系统色 `Mark`): acss `rgb(255, 255, 0)`, stylo `rgb(255, 235, 59)` | `stylo-system-colour` | 系统色的取值由 UA 定; servo 模式的 stylo 色表里是 `#ffeb3b`, acss 是 `#ffff00`, 和 Chrome 一样 (`.234` 上钉住的 Chrome 157 实测: `<mark>` 的背景和 `Mark` 都是 `rgb(255, 255, 0)`). 整轮 `css/` 里 46 个文件, 只有这一对 |
| `display: none` 的元素 (`<head>`、`<script>`) 上 stylo 有 `::selection` 样式, acss 没有 | 不计 (blitz `579a2b662`) | stylo 对所有元素预先算 `::selection`; acss 不给不显示的元素算伪元素样式, 对渲染没有影响 |
| 没写起点的 `@scope` 的根 | `stylo-implicit-scope` (blitz `4456d6048` 起自动认, 见下面那行; 之前按测试名查) | servo 模式的 stylo 不知道样式表是哪个 `<style>` 的 (`implicit_scope_root` 返回 `None`), 把文档根当根 (`shadow-cascade5` 里 `<html>` 拿到了作用域里的声明), WPT `scope-implicit.html` 在 blitz 上 11 个子测试 9 个不过; acss 照规范用 `<style>` 的父元素. blitz 测试 `shadow_mode_implicit_scope_is_a_listed_difference`. `css-cascade/duplicate-stylesheets.html` 的最后两个子测试也是这件事 (子树外的 `<span>` stylo 红, acss 和期望一样是黑) |
| 别的系统色 (`Canvas` 在深色里 acss `rgb(18, 18, 18)`、stylo `rgb(30, 30, 30)`; 过时的 `ThreeDShadow` 这类 acss `rgb(118, 118, 118)`、stylo `rgb(169, 169, 169)`) | 没有, 按测试名查 (`css-color/deprecated-sameas-*`、`system-color-*`、`dark-color-scheme/*`、`backdrop-inherit-computed`) | 系统色的取值由 UA 定, 也随平台不同: acss 的表照 macOS 上的 Chrome (`ButtonBorder` `#767676`、`Highlight` `#b5d5ff`); `.234` 上 Linux 的 Chrome 157 实测 `Canvas` 深色是 `rgb(18, 18, 18)` (和 acss 一样), `ButtonBorder` 是黑色 (和 acss 不同). stylo 的色表是它自己的 |
| `outline-color: auto` 且 `outline-style: auto` 时 acss 留着 `auto`, stylo 算成颜色 | `stylo-outline-auto` | css-ui-4, WPT `css-ui/parsing/outline-color-computed.html` 期望 `auto`; stylo 没有 `auto` 这个颜色值. blitz `c9f00ba9a` |
| `<noscript>` 在 acss 里 `display: none`, stylo 里不是 | `stylo-no-scripting` | 和上面 `@media (scripting)` 那条是同一件事, 能自动认出来的就是 UA 表给 `<noscript>` 的这条. blitz `c9f00ba9a` |
| 线宽 (`border-*-width`、`outline-width`、`column-rule-width`) 和 `outline-offset` 差不到 1px, acss 是整数 | `stylo-line-width-rounding` | css-values-4「snap as a border width」: acss 先把长度按设备像素向下取整 (不到 1 个设备像素的算 1 个); stylo 先存成 1/60px 的单位 (2.999px 变成 3px) 再取整, `outline-offset` 不取整. WPT `border-width-rounding.tentative.html` (2.999px 期望 2px)、`outline-offset-rounding.tentative.html` (CSSWG 决议: `outline-offset` 和 `outline-width` 一样取整). blitz `1bea9b9b6` |
| 很大的数的写法 (`3.40282e+38` 对 `3.40282e38`) | `stylo-exponent` | acss 和 Chrome (以及 JavaScript 的数) 一样写 `e+38`. blitz `1bea9b9b6` |
| 同一个值只差最后几位 (`color-mix()` 在 oklab 里: acss `-0.00404578`、stylo `-0.00404582`; 白色 acss `-0.0000000000000004996`、stylo `5.96046e-8`) | `float-noise` | 两边的单精度运算顺序不同; 钉住的 Chrome 157 自己又是另一个数 (`-0.00404751`、`0.0000455678`). 只在去掉数字后写法相同、每个数相差不超过 1e-5 (大于 1 的按相对) 时归这一类. blitz `d55873a7e`、`08ede183e` |
| `@media (prefers-reduced-motion: …)` 里的规则 (多是 `transition-*`、`animation-*`、`will-change`、`scroll-behavior: smooth`) | 没有 | servo 模式的 stylo 没有这个媒体特性, 查询整条不成立; acss 照规范 (`Device::reduced_motion` 默认关) 让 `no-preference` 成立, 和 Chrome 一样 (页面集 B 的 Stripe 按钮 `transition-property` Chrome 是 `background-color, color, outline-color, border`, Bootstrap 根元素 `scroll-behavior: smooth`). 要自动认出来得知道值来自哪条规则, acss 现在没有这个接口 |
| `@container` 里的规则 | 没有 | servo 模式的 stylo 没有 `@container`; acss 有 (容器的尺寸由宿主给). 页面集 B 的 Stripe 轮播项 `flex-shrink` acss 和 Chrome 是 0, stylo 是 1 |
| 动画在跑的元素上的 `transform` / `opacity` (stylo 给的是关键帧的值) | 没有 | acss 的动画在阶段 5; 页面集 B 日志里抽到的例子 (React 的跑马灯 `translateX(0%)`、`translateX(200%)` 这类) 都是挂着动画的元素, 没有逐个核对全部 (日志只写前 40 个例子) |
| `font-size: xxx-large` (acss 48px, stylo 39px) | 没有, 按测试名查 (`font-size-xxx-large.html`、`letter-spacing/*`) | `.234` 上钉住的 Chrome 157 实测 48px, 和 acss 一样 |
| 动画、过渡中的值 | 没有 | 阶段 5 才做 (`revert-val-009.html`、`continue-css-transition-transform.html` 这类) |
| 竖排 (`writing-mode: vertical-*`) 时盒子的物理属性 (尺寸、`margin` / `padding` / `border-*` / `inset` 四边) 两个轴对调 | `stylo-vertical-writing` | servo 模式的 stylo 没有 `writing-mode` (`longhands.toml` 里 `servo_pref = "layout.writing-mode.enabled"`, 影子模式记在 stylo_lacks), 逻辑属性一律按 horizontal-tb 换成物理属性. 只在 acss 是竖排、且这个属性所在逻辑组的每个逻辑属性: acss 在它换到的物理边上的值都等于 stylo 在 horizontal-tb (用 stylo 的 direction) 换到的那条边上的值时归这一类; 只有一个值碰巧等于另一轴 (`auto` 对 `auto`) 不算. blitz `a16a0a72d`; `classify-1` 2133 个值 / 102 个文件 |
| 内联样式里 stylo 不认的声明 (`calc-size()`、`subgrid`、`anchor-center`、`cqw` …) | `stylo-dropped-inline` | 样式表是 stylo 序列化后给 acss 的, 内联样式是 `style` 属性原文, 所以 stylo 丢掉的声明只有内联的 acss 看得到. 只在 acss 的值直接来自内联、且 stylo 解析出的内联声明块里没有这个长写 (也没有同组的流相对属性) 时归这一类. acss 该不该收由 WPT 解析裁判 (`parsing/*-valid.html` / `*-invalid.html`) 管. 7497 / 339 |
| `lh` / `rlh` / `cap` / `rcap` 长度 stylo 算成 `0px` | `stylo-line-units` | servo 模式 stylo `device/servo.rs` 的 `calc_line_height` 对 `line-height: normal` 返回 0 (源码注释 TODO), `lh` 跟着是 0; `cap` 取 blitz 量的字体度量, 量不到时是 0. 只在 stylo 的值正好是 `0px`、acss 用的声明 (规则的值或 stylo 解析出的内联声明) 里有带这些单位的数时归这一类. WPT `css-values/lh-unit-*`、`cap-unit-001.html`. 134 / 39 |
| `transition-property` / `will-change` 里的别名 (`font-stretch`, stylo 写成 `font-width`) | `stylo-alias-name` | 计算值是写下的名字 (WPT `transition-property-computed.html` 连不认识的名字都原样留着), Chrome 留别名; stylo 换成自己表里的正式名. 只在不同的名字按 stylo 自己的属性表是 stylo 那个名字的别名时归这一类. 1823 / 3 |
| `stretch` 对 `-webkit-fill-available` (`width` / `height` / `min-*` / `max-*`) | `stylo-fill-available` | `-webkit-fill-available` 是 `stretch` 的旧名, 钉住的 Chrome 157 在 `.234` 上读出 `stretch` ([data-model.md](data-model.md)); stylo 留着自己的关键字. 279 / 10 |
| 内联的 `display: -webkit-box` / `-webkit-inline-box`, stylo 是 `flow-root` / `inline-block` | `blitz-webkit-box` | 不是 stylo 本身: blitz 的 `webkit_compat.rs` 在 stylo 解析前改写了它们 (servo 模式 stylo 不认), acss 读 `style` 原文. 只在 acss 没有行数截断 (`max-lines`、`continue` 都是初始值) 时归这一类: 竖排加截断时 css-overflow-4 要 `flow-root` (WPT `webkit-box-computed.html`), acss 没有 `-webkit-box-orient` 判断不了. 10 / 5 |
| 子元素上的 `justify-items: legacy X` (stylo 是 `normal`) | `stylo-legacy-items` | css-align-3: `legacy` (和不写时的 `normal`) 在父元素是 `legacy X` 时算成父元素的值, WPT `justify-items-legacy-001.html`、`css-align/inheritance.html`. 只在 acss 的值以 `legacy ` 开头、等于 acss 里父元素的值、stylo 是 `normal`、元素自己没声明或只写了 `legacy` 时归这一类. 12 / 5 |
| `contain` 的写法 (`content` 对 `layout style paint`, `inline-size layout style paint` 的顺序) | `contain-synonyms` | WPT `contain-computed.html`: `style layout paint` 算成 `content`, `size style layout paint` 算成 `strict`, `inline-size layout style paint` 原样; stylo 写展开后的、换了顺序. 只在展开 `content` / `strict` 后关键字集合相同时归这一类. 37 / 6 |
| MathML `math-depth` 下的 `font-size` / `line-height` | `stylo-math-depth` | servo 模式 stylo 没有 `math-depth` (`servo_pref = "layout.unimplemented"`), `font-size: math` 不按深度缩; acss 照 MathML Core ([data-model.md](data-model.md)). 只在元素或父元素 acss 的 `math-depth` 不是 0 时归这一类; acss 对不对由 WPT `math-script-level-*` 管. 64 / 5 |
| stylo 存着的样式过时 (增量失效漏了, 如 `:has()`) | `stylo-missed-invalidation` | 其余说不清的值, 让 stylo 从根往下把这个元素和祖先重新匹配、层叠一遍 (不读存着的样式, 也不存回去), 新值等于 acss 的就归这一类: 答案是 stylo 自己给的, 遮不住 acss 的错. 不改页面看到的东西 (样式、失效标记、动画都不写, 匹配写进节点的 selector flags 事后放回), 只在影子模式、只对有说不清差异的元素花钱. `classify-1` 里只比过一次的文档上一次也没出现, 选择器 / `:has()` / 失效测试的子测试结果和 `triage-fix1` 一样. blitz `4df9fd192`. 919 / 36 |
| `zoom` 下 stylo 把长度多除一次 zoom | `stylo-zoom` | blitz `bde6b4a43` 起认 (`shadow-css10`); `4456d6048` 起也包括值里面的 px (渐变色标、网格轨道、`perspective()`, WPT `zoom/explicit-inherit/all-length-properties.html`, 钉住的 Chrome 157 和 acss 一样), 和带 stylo `0px` 深度的 `transform-origin`. 只在每个 px 数都是 acss 的 ÷ zoom、其余文字一样时归这一类; 只在子元素有自己的 zoom 又写了 `inherit` 时出现 |
| `zoom` 下的 `line-height`: stylo 的 px 是 acss 的 × 有效 zoom | `stylo-zoom-line-height` | WPT `css-viewport/computedStyle-zoom.html` 期望不放大的值 (acss 的), Chrome 和 Safari 都过. 只在两边都是 px、stylo = acss × stylo 的有效 zoom 时归这一类. blitz `4456d6048`; `classify-2` 151 个值 / 11 个文件 |
| 动画或 `allow-discrete` 过渡中的 `display` (stylo 是声明的值) | `stylo-display-not-animated` | servo 模式的 stylo 不给 `display` 做动画, 关键帧和离散过渡都不做; `ACSS_ANSWER` 下 acss 过 42/42、138/138、25/25, stylo 28、104、8. 只在 acss 有 `animation-name` 或覆盖 `display` 的 `allow-discrete` 过渡 (`transition-behavior` 按 `transition-property` 的长度重复)、且 stylo 的值等于 `value_source` 报的那条声明时归这一类. 1504 / 8 |
| 内联的 `mask-position-x` / `-y` (acss 是初始值 `0% 0%`) | `stylo-mask-position-axis` | Chrome 没有这两个长写, acss 照 Chrome 丢掉. 看的是交给 acss 的 `style` 原文, 不看 stylo 解析出的块 (stylo 把 `mask-position` 简写也展开成这两个). 8 / 1 |
| 没写起点的 `@scope` 漏到了 `<style>` 父元素外面 | `stylo-implicit-scope` | servo 模式的 stylo 不知道表是哪个 `<style>` 的, 把根当文档. 只在 stylo 自己的规则树说胜出的声明 (或 `currentcolor` 跟着的 `color` 的声明) 在没写起点的 `@scope` 里、元素不在那个 `<style>` 的父元素子树里、acss 的值是初始值或继承来的时归这一类. `duplicate-stylesheets.html`: 三家浏览器 17/17, acss 17/17, stylo 16/17; `scope-implicit.html`. 63 / 7 |
| stylo 没化简的带单位乘除 (`calc(1% * 10px * 1s / 1% / 1s)`, acss 是 `10px`) | `stylo-calc-squared` | css-values-4 的带类型运算要化简成一个值, acss 合并了平方单位. 只在 stylo 的 `calc()` 里有两个带单位的数相乘或相除、把单位当符号算出来的量纲正好是 acss 那一个长度或百分比、数值相同时归这一类. 9 / 4 |
| `@supports` 的结果两边不同: stylo 不认的属性或选择器 | 没有, 按测试名查 (`css-fonts/font-synthesis-*`、`at-supports-selector-picker*`、`variable-supports-30` / `-64`、`text-box-trim-line-clamp-001` / `-002`、`marker-font-variant-numeric-normal-ref`) | 影子模式给 acss 的是同一份规则, 差在条件求值: servo 模式的 stylo 没有 `font-synthesis-*` 长写、`line-clamp`, 不认 `selector(::picker(select))`、`selector(::before::marker)` (WPT `tree-abiding-pseudo-elements.html` 期望合法), `@supports not (…)` 里的红色规则因此在 stylo 上生效; acss 的值是测试期望的绿 / 黑. wpt.fyi 上 `font-synthesis-01.html` 三家都过; `at-supports-selector-picker*` Chrome 和 Safari 过、Firefox 不过; `variable-supports-30` / `-64` (`var(1px)` 照规范只查语法, 条件成立) Firefox 过、Chrome 和 Safari 不过. 要自动认得知道 stylo 那边胜出的规则在哪个 `@supports` 里, 影子模式现在只问得到 acss 这边的 (`value_source`) |
| 预定义色彩空间里的相对颜色 (`color(from currentcolor rec2020 r g b)` acss `0.823464`, stylo `0.791977`) | 没有, 按测试名查 (`css-color/relative-currentcolor-*`、`gradient-eval-predefined-color-spaces-ref`) | `rec2020` 的传递函数 acss 照现在的 css-color-4 用 gamma 2.4 (BT.1886, 见 [data-model.md](data-model.md)), stylo 还是 BT.2020 的分段函数; WPT `color-computed-relative-color.html` 期望 `color(from color(srgb 0.25 0.5 0.75) rec2020 r g b)` 是 `color(rec2020 0.420493 0.518024 0.741381)`, 和 acss 一样. `a98-rgb` / `prophoto-rgb` / `hsl` 那几个差在第四位以后 (红色在 `a98-rgb` 里绿和蓝应为 0: acss `-0.00000004`, stylo `-0.00037`), 超出 `float-noise` 的界 |
| `hsl()` / `hwb()` 里有 `none` 时的计算值 (acss `hwb(none 0% 100%)`, stylo `rgb(0, 0, 0)`) | 没有, 按测试名查 (`container-queries/query-style-color.html`) | WPT `color-computed-hwb.html` / `color-computed-hsl.html` 期望带 `none` 的照原函数写回 (`hwb(120 none none)`), stylo 换成了 `rgb()` |
| 根元素的 `display: list-item` (acss `list-item`, stylo `block`) | 没有, 按测试名查 (`css-lists/crashtests/chrome-legacy-propagation-crash.html`) | 根元素 blockify, `list-item` 本来就是块级, 不变; 钉住的 Chrome 157 在 `.234` 上实测根元素读出 `list-item` |
| XML 文档里 `:empty` 和 `xml:id` (`css3-modsel-150` / `-153.xml`、`selectors-empty-001.xml`、`historical-xmlid.xht`) | 没有, 按测试名查 | 只有注释和处理指令的元素 acss 算 `:empty` (测试期望的绿), stylo 不算; `xml:id="a"` stylo 当成了 id, `#a` 命中变红, acss 不命中 (测试名就是「没有 xml:id 支持」). 推测是 blitz 喂给 stylo 的 DOM 事实不同 (没有逐个核对), 两个测试的期望都和 acss 一样 |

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
