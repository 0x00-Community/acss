# 路线

按顺序做, 一个阶段的「算完」都由 [verification.md](verification.md) 里的裁判说了算. 不估时间.

| 阶段 | 做什么 | 算完 |
| --- | --- | --- |
| 0 开仓库 | 仓库、AGENTS.md、架构、验证方法 | 本仓库推到 Gitea |
| 1 裁判先行 | stylo 版运行时的 WPT `css/` 基线; 和 Chrome 比的工具 (截图 + 逐属性 diff); 性能基线; 第一版记分板 | 记分板上有 stylo 版的全部数字 |
| 2 接入 | acss 的元素表、原子、对账 ([host-interface.md](host-interface.md)); blitz-dom 在每个改动点报通知, 样式仍由 stylo 算 | WPT `css/` 整轮跑下来对账的差异数是 0; WPT 结果和阶段 1 的基线一致 |
| 3 静态页面 | 属性表和生成、值类型、解析、样式表、选择器、规则索引、命中列表、层叠、计算值; 能整页算一遍; blitz-dom 的影子模式 | 影子模式下和 stylo 逐属性比, 静态页面没有差异 (列出的除外); 样式表、声明、选择器的模糊测试 |
| 4 增量 | 失效 (含 `:has()`)、单条规则插删、缓存、影响范围、`@container` | 「增量 = 整页重算」的模糊测试; 影子模式下改 DOM 后和 stylo 没有差异; 插规则、改 class、插节点的基准不比 stylo 差 |
| 5 动画 | CSS 动画、过渡和事件 | WPT `css/css-animations`、`css/css-transitions` 不低于 stylo; 动画页面每帧样式时间不比 stylo 差 |
| 6 切换 | 使用方 (taffy 的转换、parley、blitz-paint、`getComputedStyle`) 换成读 acss 的类型, 去掉 stylo 和 stylo_taffy | [毕业标准](verification.md#毕业标准) 全部满足 |

阶段 2 到 5 的裁判里的「stylo 版」和影子模式只在切换前存在: 阶段 6 之后 blitz 里没有 stylo, 影子模式也删了. 那几个阶段的验收数字留在
`results/stage*/` 和 git 历史里.

## 现在

- **阶段 0 到 6 都做完了.** blitz 里不再有 stylo, 宿主的每个使用方都读 acss, 宿主怎么接的见 [host-interface.md](host-interface.md)「阶段 6」.
- **在做的是 [毕业标准](verification.md#毕业标准)**: 四条都满足才算替换完成, 每条怎么量写在那一节.
- **已知没做的**: 各写在自己的主题里, 这里不重复.
  - 增量: [incremental.md](incremental.md)「还没做」.
  - 层叠、缓存、伪元素: [cascade.md](cascade.md).
  - 属性和值: [data-model.md](data-model.md).
  - 不在范围内的 (Shadow DOM、怪异模式、`:visited` 等): [architecture.md](architecture.md)「功能范围」.
- **基准**: 插规则、改 class、整页重算对 stylo 版的倍数见 [incremental.md](incremental.md)「数字」. stylo 已经删了, 以后对照用
  测试机上留着的纯 stylo 版运行时 (做法见 [verification.md](verification.md)).
