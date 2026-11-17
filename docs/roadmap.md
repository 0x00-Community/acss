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

阶段 1 (阶段 0 完成于 2026-11-17).

| 阶段 1 的项 | 状态 (2026-11-17) |
| --- | --- |
| 只测样式的 WPT 基线 | 有了: stylo 版 acdert 29.3%, Servo 73.4%, Chrome 91.4% ([verification.md](verification.md)) |
| `css/` 全量基线 (含 reftest) | 在 .234 上跑 (`~/acde-test/acss-base`, 标签 `stylo-css`) |
| 和 Chrome 比的工具 (截图 + 逐属性) | 没做 |
| 性能基线 | 没做. acdert 的 `perf::frame` 日志里 `resolve=` 是样式 + 建盒 + 排版的总和, 量样式要用 blitz-dom 的 `log-phase-times` 里 `style` 那一段 |
| 记分板 | 没做 |

宿主的现状会卡住后面的阶段: acdert 在 2026-11-17 并进了 `AC/acdev`, 它的 `web/` (acde-dom 等) 在 `91e7dd1` 删了, 取代方案未定, 所以 acdert 的最新
版本编不过. 基线用的是删之前的版本. 阶段 2 (接进 blitz-dom) 和之后在 WPT 上验收都要一个能编、能跑 JS 的宿主.
