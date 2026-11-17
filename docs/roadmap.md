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

阶段 2 (阶段 1 完成于 2026-11-17, 用户同日说「我们先开始做吧」).

阶段 1 的数字都在 `results/stage1/` 和记分板上: 只测样式的 WPT (stylo 版 acdert 29.3%, Servo 73.4%, Chrome 91.4%)、`css/` 全量两轮、
和 Chrome 逐属性比 (acde-demo 的 10 个应用)、性能. 还欠的 (`results/stage1/scoreboard.json` 的 `pending`): 用户挑的页面集、acde-dopame 桌面进页面集.
这些不挡阶段 2, 有了就补进记分板.

阶段 1 的基线是在删 `web/` 之前的版本上跑的 (`.234` 上 `~/acde-test/acss-base`: acdert `352c012`、blitz `96e852f`、acdebin-dbg `0a0ac4c6`).

### 宿主

阶段 2 在 acdev 的最新版本上做 (用户 2026-11-17 定). 查的是 acdev `47138168`: acde-dom 和页面胶水取回成了 `acdert/js`, 打进运行时
(`8ddf5f29`、`47138168`), 能编也能跑 WPT. 在 `.234` 上 (`~/acde-test/acdev-head`, release; WPT 状态在 `~/acde-test/acdev-head-wpt`, wptserve
18300) 抽 195 个只测样式的文件和 40 个 reftest 和阶段 1 的基线比: 195 个结果一样 (子测试都是 1218/3618 通过), reftest 39 个一样, 1 个由 FAIL
变 PASS (`/css/css-text/overflow-wrap/overflow-wrap-anywhere-inline-003.tentative.html`).

还要三处只在测试机副本里的绕法, 都是 acdev 那边的事, 还没报给 Lang Tan:

- acdev 的 `Cargo.lock` 没跟上 blitz 子模块 (锁里还是 acgpu, blitz `c9047cf` 要 detour-gpu), `--locked` 编不过; 测试机上不带 `--locked` 编.
- 管理中枢 `broker.js` 没取回, 运行时起不来没有它; 用 `ACDE_APP` 借删之前的 acde-host `dist` (acdert `352c012` 就是删之前那一版, `acdert/js` 从同一份源码取回).
- acdert 的 `scripts/wpt` 还依赖 `acde` (`acde/driver`), 测试机上把它的 `node_modules/acde` 链到 acdev 的 `npm/`.

阶段 2 的改动落在 blitz fork (`AC/blitz`, acdev 的 `acdert/vendor/blitz`) 和 acss 自己. 换了宿主版本, 「WPT 结果和阶段 1 一致」比的是同一个宿主版本上
接 acss 前后两轮, 不是和 `352c012` 比; 那一轮新基线在接入的第一个改动之前跑.
