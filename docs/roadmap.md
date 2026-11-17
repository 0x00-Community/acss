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

阶段 2 钉在 acdev `47138168` 上 (用户 2026-11-17 定在 acdev 的新版本上做; 这是能跑 WPT 的最后一版). acde-dom 和页面胶水在这一版取回成了
`acdert/js` 打进运行时 (`8ddf5f29`、`47138168`); 之后的 `32ac183d` 用单应用启动器换掉了管理中枢, 提交里说在系统的管理器接手之前桌面、dev 通道和
WPT 都暂时没有, 所以更新的版本跑不了 WPT. `.234` 上: `~/acde-test/acdev-head` (这一版, 不带 acss, 当参照, 不在里面重编)、`~/acde-test/acss-stage2`
(同一版加 blitz 的改动, 带 acss), WPT 状态分别在 `~/acde-test/acdev-head-wpt` (wptserve 18300) 和 `~/acde-test/acss-stage2-wpt` (18400).

这一版要的绕法, 只在测试机的副本里:

- acdev 的 `Cargo.lock` 没跟上 blitz 子模块 (锁里还是 acgpu, blitz `c9047cf` 要 detour-gpu), `--locked` 编不过; 测试机上不带 `--locked` 编.
- 管理中枢 `broker.js` 用 `ACDE_APP` 借删 `web/` 之前的 acde-host `dist` (acdert `352c012` 就是删之前那一版, `acdert/js` 从同一份源码取回).
- acss 还没发到 cargo 源 ac, `.234` 上也没有源的 token: `acss-stage2` 里 blitz 的 `acss` 依赖改成指向 `~/acde-test/acss-src` 的路径.

### 阶段 2 的进度

接入的改动在 blitz `main` (`16ec32579`, 本地, 没推): blitz-dom 的特性 `acss` (默认关) 在每个 DOM 改动点通知 acss (建、插、摘、销毁、深拷贝、
属性、文字、状态位、`repair_after_panic` 之后重建), 每次 `resolve` 先让 acss 做它的事; 环境变量 `ACSS_AUDIT=1` 时先对账, 差异和每个文档的总数写进日志,
WPT 用 `--log-grep` 收 (acdev `ca73b8ce`). acdert 要加特性 `acss = ["blitz-dom/acss"]`, 等 blitz 推上去、子模块指过去再提交.

不在阶段 2 里的通知: 内联样式 (`set_inline_style` …)、呈现提示、样式表和 CSSOM 的改动. 它们在阶段 3 才有接收的一方, 现在报了也没人用.

验证 (`.234`, 432 个测试: 235 个只测样式的加 `dom/nodes`、`html/syntax`、`domparsing`、`html/semantics/forms` 的抽样):

| 轮 | 对账 | 和不带 acss 的比 |
| --- | --- | --- |
| 第一轮 | 530 个文档 1825 次, 比了 28638 个元素, 2 处差异: 被摘出文档的聚焦按钮的状态位 (blitz 直接 `blur`, 没走 `snapshot_node_and`) | testharness 一样 (2266 个子测试通过), 1 个 reftest 变 |
| 修了以后 | 559 个文档 2328 次, 比了 85815 个元素, 0 处差异, 0 次被拒的通知 | testharness 一样, 2 个 reftest 变 |

四轮 (不带 acss、带 acss 对账两轮、带 acss 不对账) 之间来回变的 reftest 共 4 个, 两轮都带 acss 的之间也在变, 是跑测本身不稳. 用时都是 653 秒左右.

还差的 (阶段 2 的「算完」): `css/` 整轮对账差异为 0、结果和同一版不带 acss 的一致. 排在 `.234` 上: 先跑这一版不带 acss 的两轮 (`head-css`、
`head-css-2`, 两轮之间来回变的就是噪声的范围), 再重编带 acss 的版本, 跑对账的一轮 (`acss-css`) 和接着 acss 但不对账的一轮 (`acss-css-hooked`).
这几轮用的是 acss `c522f59`、blitz `11eee89a8` (`~/acde-test/acss-src`、`acss-stage2` 里的副本); 跑完之前不往 `.234` 同步新的代码.
对账每帧走一遍整棵树, 会让大页面变慢甚至超时, 所以「结果一致」看 `acss-css-hooked`, 差异数看 `acss-css`. 差异数为 0 要同时满足: 日志里没有
`acss audit:` 警告行; 每个跑过的页面都有一行总数 (运行时崩了、卡住或被杀的页面不会写总数, 要单独列出来); `log.jsonl` 里没有丢行的记录.
