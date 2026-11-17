# 路线

按顺序做, 一个阶段的「算完」都由 [verification.md](verification.md) 里的裁判说了算. 不估时间.

| 阶段 | 做什么 | 算完 |
| --- | --- | --- |
| 0 开仓库 | 仓库、AGENTS.md、架构、验证方法 | 本仓库推到 Gitea |
| 1 裁判先行 | stylo 版 acdert 的 WPT `css/` 基线; 和 Chrome 比的工具 (截图 + 逐属性 diff); 性能基线; 第一版记分板 | 记分板上有 stylo 版的全部数字 |
| 2 接口层 | blitz-dom 里抽出自己的样式接口, 下面接着 stylo | WPT 结果和阶段 1 的基线一致 |
| 3 静态页面 | 属性表和生成、值类型、解析、样式表、选择器、规则索引、层叠、计算值; 能整页算一遍 | 和 stylo 逐属性比, 静态页面没有差异 (列出的除外) |
| 4 增量 | 失效 (含 `:has()`)、共享、影响范围; 增量插删规则 | 改 DOM 后的结果和整页重算一致; 性能不比 stylo 差 |
| 5 动画 | CSS 动画、过渡和事件 | WPT `css/css-animations`、`css/css-transitions` 不低于 stylo |
| 6 切换 | blitz-dom 换成 acss, 去掉 stylo 和 stylo_taffy | [毕业标准](verification.md#毕业标准) 全部满足 |

## 现在

阶段 1 (阶段 0 完成于 2026-11-17).
