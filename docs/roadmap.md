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

阶段 3 (阶段 2 完成于 2026-11-18, 数字在 `results/stage2/acceptance.json`). 已经做了 (都只在本地, 没推):

- 选择器 (`src/selectors/`), 两个从 WPT 抽出来的裁判.
- 属性表第一批 (23 个属性, 每种层叠机制一个) 和生成的代码、值类型 (`calc()`、长度、颜色 Color 4/5…)、声明块 (`el.style` 的读写).
  裁判: webref 对照 (`tests/webref.rs`), WPT 的解析类调用 (`tests/wpt_values.rs`, 表中属性 3005 / 5931 过, 没过的全在还没做的功能上).
- 样式表、媒体查询、`@supports`、`@layer`、规则索引、层叠、计算值、整页重算 (见 [cascade.md](cascade.md)「现在的实现」).

下一步: 用 WPT 的计算值类调用 (`test_computed_value` 这些, 16165 次) 当裁判 B (每个测试文件用 html5ever 读进来, 它自己的样式表也喂给 acss); 然后在 blitz
里接影子模式 (`.234` 上跑); 再按 blitz 读的约 205 个属性扩表.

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

接入的改动在 blitz `main` (本地, 没推): `16ec32579`、`11eee89a8` (这一轮验的), 之后 `ed43b5600`、`d3f448241` 跟着 acss 的接口加了属性值和状态位.
acdert 要加特性 `acss = ["blitz-dom/acss"]`, 等 blitz 推上去、子模块指过去再提交. 推和发布要用户同意 (2026-11-18 用户说暂时不发布、不推).

### 宿主

阶段 2 钉在 acdev `47138168` 上 (用户 2026-11-17 定在 acdev 的新版本上做; 这是能跑 WPT 的最后一版). acde-dom 和页面胶水在这一版取回成了
`acdert/js` 打进运行时 (`8ddf5f29`、`47138168`); 之后的 `32ac183d` 用单应用启动器换掉了管理中枢, 提交里说在系统的管理器接手之前桌面、dev 通道和
WPT 都暂时没有, 所以更新的版本跑不了 WPT. `.234` 上: `~/acde-test/acdev-head` (这一版, 不带 acss, 当参照, 不在里面重编)、`~/acde-test/acss-stage2`
(同一版加 blitz 的改动, 带 acss), WPT 状态分别在 `~/acde-test/acdev-head-wpt` (wptserve 18300) 和 `~/acde-test/acss-stage2-wpt` (18400).

这一版要的绕法, 只在测试机的副本里:

- acdev 的 `Cargo.lock` 没跟上 blitz 子模块 (锁里还是 acgpu, blitz `c9047cf` 要 detour-gpu), `--locked` 编不过; 测试机上不带 `--locked` 编.
- 管理中枢 `broker.js` 用 `ACDE_APP` 借删 `web/` 之前的 acde-host `dist` (acdert `352c012` 就是删之前那一版, `acdert/js` 从同一份源码取回).
- acss 还没发到 cargo 源 ac, `.234` 上也没有源的 token: `acss-stage2` 里 blitz 的 `acss` 依赖改成指向 `~/acde-test/acss-src` 的路径.
