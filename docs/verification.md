# 验证

用户不读代码. 对不对由我们改不了的裁判说了算, 汇报的是裁判给的数字和截图, 不是对代码的描述.

## 裁判

| 裁判 | 测什么 | 给用户看的 |
| --- | --- | --- |
| **WPT** 的 `css/` (浏览器厂商写的几千个测试, 钉住提交) | 规范行为 | 通过数, 和 stylo 版 acdert、Chrome 并排 |
| **Chrome** | 真实页面看起来对不对 | 同一页面左右两张截图和差异图; 每个元素逐属性比 `getComputedStyle` 的差异数 |
| **stylo** (迁移期间) | 换引擎有没有变坏 | 影子模式 ([host-interface.md](host-interface.md)「影子模式」): 同一个 blitz-dom 上两个引擎逐元素逐属性比, 差异数 |
| **性能** | 快不快 | 每帧样式计算的毫秒数 (acdert 的 `perf::frame` 日志 `resolve=`)、内存, 和 stylo 版在同一批页面、同一台机器上比 |
| **增量 = 整页重算** | 改动之后只重算一部分, 结果对不对 | 模糊测试: 随机的改动序列, 每步比增量的结果和从头算的结果, 跑了多久、差异几次 ([stability.md](stability.md)「模糊测试」) |
| **对账** | acss 的元素表和 blitz-dom 的 DOM 是不是一致 | WPT 整轮跑下来的差异数 ([host-interface.md](host-interface.md)「对账和重建」) |
| **webref** (W3C 的规范数据) | 属性表对不对、全不全 | 和它不一致的条数; 它的 822 个属性里我们做了多少 ([data-model.md](data-model.md)「属性表」) |
| **稳定性** | 会不会崩、卡、内存涨 | 模糊测试跑了多久、崩了几次 (目标见 [stability.md](stability.md)); 同一组操作重复几万轮后的内存; 真实桌面连续跑几天的崩溃数 |

- WPT 用 acdert 现成的设施 (`scripts/wpt/`, 说明在 acdert `docs/dev/testing.md`): acdebin-dbg 编进 acss 的那一版, `wpt.sh run --dirs css`.
- 参照不用自己跑 (用户定 2026-11-17): WPT 钉在 wpt.fyi 四家都有结果的 `a17acfbc8a`, `wpt.sh fyi` 导入 Chrome、Firefox、Safari、Servo 的结果.
  Servo (stylo servo 模式) 是只测样式的那些测试的 stylo 基线, Firefox (stylo gecko 模式) 是 stylo 功能全开的水平. reftest 主要看排版, 用 acdert
  CI 的 `baseline` (stylo 0.22 版跑的全量, 生成期望文件时本来就跑) 当基线.
- 2026-11-17 的数 (`css/` 里路径带 parsing / inheritance / computed / cascade / selectors / variables 的 testharness, 2198 个文件):
  Chrome 90.8%, Safari 87.9%, Firefox 87.3%, Servo 73.6% (子测试通过率).
- 页面集分两份: 固定的一份 (acde-dopame 桌面和上面的应用, acde-demo 的应用), 和**用户挑的一份**: 我们事先没见过, 没法提前针对它调.
- 对比工具 (截图、逐属性 diff、计时) 在写引擎之前做好, 先拿 stylo 版跑出基线.

## 防糊弄

- 期望文件、跳过列表、页面集的每处改动, 在提交正文和汇报里逐条列出. 「跳过 / 预期失败」的总数只降不升, 要升先问用户.
- 汇报里每个「做完了」都附上证据 (命令和输出、截图); 没跑的写「未验证」.
- 定期请独立的审查方 (另一个模型, 或者 Akira) 看代码, 只给代码, 不给我们的结论.

## 记分板

一页网页 (claude.ai artifact), 每个阶段更新一次: 上面几个裁判的数字, 加截图对比. 用户只看这一页.

## 毕业标准

草案, 等用户定. 全部满足才算能替换 stylo:

- WPT `css/` 通过数不低于 stylo 版 acdert.
- 固定页面集和用户挑的页面, 和 Chrome 的截图看不出差别 (差别逐条列出并说明).
- 同一批页面上, 每帧样式计算的时间和内存都不比 stylo 版差.
- 模糊测试连续跑 24 小时不崩; 用户的真实桌面跑在 acss 上连续一周不崩.
