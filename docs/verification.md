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
- **只测样式的那批** (`scripts/judge/wpt-style.ts` 定的, 能重跑): `css/` 里路径带 parsing / inheritance / computed / cascade / selectors / variables 的
  testharness, 2340 个文件. 分母是五家出现过的子测试的并集 (53009 个), 所以各家的百分比能直接比. 2026-11-17:

  | 谁 | 过的子测试 | 占并集 |
  | --- | --- | --- |
  | Chrome | 48468 | 91.4% |
  | Safari | 46833 | 88.3% |
  | Firefox (stylo gecko 模式) | 46422 | 87.6% |
  | Servo (stylo servo 模式) | 38886 | 73.4% |
  | **stylo 版 acdert** | 15506 | **29.3%** |

  stylo 版 acdert 是删 `web/` 之前最后一个能编的版本 (acdert `352c012`、blitz `96e852f`、acdebin-dbg `0a0ac4c6`, release, .234, 依赖按当天解析),
  2338 个文件跑了 155 秒, 231 个文件没跑完 (ERROR 198、TIMEOUT 21、HANG 12). 结果在 .234 的 `~/acde-test/acss-base/wpt-state/results/stylo-style`.
- **同一个引擎 (stylo, servo 模式; 两边的版本没有逐一核对), 在 Servo 里 73.4%, 在 acdert 里 29.3% (只跑了一遍). 差的 44 个百分点不在样式引擎, 在 JS 和样式引擎之间的那层** (acde-dom 的 CSSOM, 用 JS 写的,
  随 `web/` 删了). Servo 过、acdert 不过的 27340 个子测试里: 11803 个是 `getComputedStyle()` 返回的对象上没有属性名 (`'color' in style` 是假);
  6914 个是 `el.style.x = 非法值` 也收下; 3767 个是 `el.style.x` 读回来不是规范化的写法; 2014 个是整个文件出错或超时; 1081 个是选择器和
  `insertRule` 的校验; 只有 176 个是计算值本身不对; 其余 1585 个没归类. 所以这个裁判量的是
  「acss 加上接它的那层」: `el.style`、`getComputedStyle`、CSSOM 的读写都要直接落到 acss 上 ([host-interface.md](host-interface.md)「样式表和 CSSOM」),
  不能在 JS 里再实现一遍.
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

- WPT `css/` 通过数不低于 stylo 版 acdert. 只测样式的那批例外: stylo 版 acdert 的 29.3% 是被已经删掉的 JS 那层拖低的, 当不了及格线,
  这一批的线是不低于 Servo (38886 个子测试).
- 固定页面集和用户挑的页面, 和 Chrome 的截图看不出差别 (差别逐条列出并说明).
- 同一批页面上, 每帧样式计算的时间和内存都不比 stylo 版差.
- 模糊测试连续跑 24 小时不崩; 用户的真实桌面跑在 acss 上连续一周不崩.
