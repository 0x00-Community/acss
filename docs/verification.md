# 验证

用户不读代码. 对不对由我们改不了的裁判说了算, 汇报的是裁判给的数字和截图, 不是对代码的描述.

## 裁判

| 裁判 | 测什么 | 给用户看的 |
| --- | --- | --- |
| **WPT** 的 `css/` (浏览器厂商写的几千个测试, 钉住提交) | 规范行为 | 通过数, 和 stylo 版 acdert、Chrome 并排 |
| **Chrome** | 真实页面看起来对不对 | 同一页面左右两张截图和差异图; 每个元素逐属性比 `getComputedStyle` 的差异数 |
| **stylo** (迁移期间) | 换引擎有没有变坏 | 影子模式 ([host-interface.md](host-interface.md)「影子模式」): 同一个 blitz-dom 上两个引擎逐元素逐属性比, 差异数 |
| **性能** | 快不快 | 样式计算的毫秒数 (blitz-dom `log-phase-times` 里 `style` 那一段; acdert 的 `perf::frame` 日志 `resolve=` 是样式、建盒、排版的总和, 不用它)、内存, 和 stylo 版在同一批页面、同一台机器上比 |
| **增量 = 整页重算** | 改动之后只重算一部分, 结果对不对 | 模糊测试: 随机的改动序列, 每步比增量的结果和从头算的结果, 跑了多久、差异几次 ([stability.md](stability.md)「模糊测试」) |
| **对账** | acss 的元素表和 blitz-dom 的 DOM 是不是一致 | WPT 整轮跑下来的差异数 ([host-interface.md](host-interface.md)「对账和重建」) |
| **webref** (W3C 的规范数据) | 属性表对不对、全不全 | 和它不一致的条数; 它的 822 个属性里我们做了多少 ([data-model.md](data-model.md)「属性表」) |
| **稳定性** | 会不会崩、卡、内存涨 | 模糊测试跑了多久、崩了几次 (目标见 [stability.md](stability.md)); 同一组操作重复几万轮后的内存; 真实桌面连续跑几天的崩溃数 |

- WPT 用 libacde 现成的设施 (`scripts/wpt/`, 说明在 libacde `docs/dev/testing.md`): acdev 编进 acss 的那一版 (`--features libacde/acss`), `wpt.sh run --dirs css`.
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
  2026-11-19 用户把第二份的挑法交给了我们 (「别的我觉得都可以」), 于是挑了 12 个公开网站当 B 组 (`scripts/judge/pages-b.tsv`: 维基百科、MDN、GitHub、Hacker News、Bootstrap 示例、
  Tailwind、Rust、React、BBC、Vue、web.dev、Stripe), 各种写法都有 (老式样式表、CSS-in-JS 插进去的规则、Tailwind 的工具类、设计系统的自定义属性). 用户可以换掉或加页面.
  B 组用 `freeze-web.ts` 冻结: 钉住的 Chrome 打开网址, 等一会儿, 去掉脚本, 每张样式表的原文 (CDP 的 `Page.getResourceContent`, 跨域的也拿得到, 不在缓存里的再 `fetch`) 换成 `<style>`
  放回原位, `@import` 展开, 样式表里的 `url()` 改成绝对地址, 脚本插进去的规则从 CSSOM 序列化出来; 输出和 `freeze.ts` 一样 (`index.html`、`_types.json`、`freeze.json`), 页面集的工具直接能跑.
  图片这些不存 (地址改成绝对的), 比样式用不着. 冻结时间记在 `freeze.json`, 网站以后变了就是另一份页面, 要重冻时整组一起.
- 对比工具 (截图、逐属性 diff、计时) 在写引擎之前做好, 先拿 stylo 版跑出基线.

## 工具

都在 `scripts/judge/` (bun; `bun install` 一次, `acdev` 用 `bun link` 出来的那份, 即 acdev 检出的 `npm/`). 被测的运行时用 `--acdert` (acdev 的运行时,
`target/release/acdev`) 和 `--app` (含 `broker.js` 的目录) 两个参数给, 不写死宿主的目录. 结果的摘要 (JSON) 放 `results/<阶段>/`, 进 git; 截图和逐元素的原始数据留在跑的那台机器上.

| 脚本 | 做什么 |
| --- | --- |
| `wpt-style.ts` | 只测样式的那批: 从几份 WPT 结果里挑出那 2340 个文件, 按并集算各家的通过数 |
| `wpt-css.ts` | `css/` 全量: 每种测试的文件数、各状态的个数、通过的子测试; 给两个以上的标签时算哪些测试几轮结果不一样 |
| `freeze.ts` | 把在 acdert 里跑起来的 acde 应用「冻结」成静态页: 序列化 DOM (去掉脚本, 表单的值写回属性), 在页面里把样式表、图片、字体取下来按原路径存盘 |
| `chrome-diff.ts` | 和 Chrome 比. `chrome`: 用钉住的 Chrome 读每个元素的计算值、截图; `acdert`: 对同一批元素在 acdert 里读、截图; `compare`: 逐元素逐属性比, 出差异图 |
| `perf.ts` | 性能基线: 第一次加载的样式时间、改动之后的样式时间、动画页每帧的样式时间、进程内存 |
| `scoreboard.ts` | 从 `results/<阶段>/` 生成记分板页面 |

**不用宿主就能跑的 WPT 裁判** (`tests/`, 在开发机上几秒跑完, 不等测试机):

| 测试 | 读 WPT 的什么 | 怎么判 |
| --- | --- | --- |
| `wpt_selectors.rs` | `dom/nodes/ParentNode-querySelector-All-content.html` 和 `selectors.js` 的 `invalidSelectors`、`validSelectors` | 照 `ParentNode-querySelector-All.html` 的 JS 原样搭四种上下文 (文档、文档里的元素、游离的元素、片段; 特殊元素、克隆、`data-clone`、`#target`), 每条无效的选择器要被拒, 每条有效的在每种上下文里结果要和 `expect` 的 id 一样、顺序一样, 且不含克隆 |

跑法: `WPT_DIR=<钉住的 WPT 检出> cargo test --test wpt_selectors -- --ignored --nocapture` (开发机上是 `~/Code/dopame/_local/wpt`, 和 acdev 钉的是同一个提交
`a17acfbc8a`). WPT 的 HTML 用 html5ever (只在测试里依赖, acdert 用的也是它) 读成测试用的 DOM. 宿主要给的状态位 (`:link` 只给有 `href` 的 `a` / `area`,
`:checked`、`:disabled` / `:enabled` 照 HTML 的规则) 由测试里的宿主算, 这一层是我们写的, 出错时先查它. 这是 WPT 那个测试的移植, 不是它本身: 期望值原样从
WPT 读, 最终的判决仍然是真的 WPT 在宿主上的结果 (阶段 3 接进 blitz 之后). 2026-11-18: 34 条无效的全拒, 793 个有效用例全对. 同一个文件在 stylo 版
acdert 的 WPT 基线里整体超时 (没有逐条的数字).

| `wpt_selector_parsing.rs` | `css/` 下所有调 `test_valid_selector` / `test_valid_forgiving_selector` / `test_invalid_selector` 的文件 (76 个) | 参数是字面量的那些 (618 处; 76 处是变量或拼出来的, 跳过并报数): 无效的要被拒; 有效的要能解析、`selectorText` 等于期望 (或在期望的几个里)、再解析一遍不变. 这个辅助函数还查 `CSS.supports(selector(…))`, 我们还没有 `CSS.supports`, 这一项不判 |

跑法同上 (`--test wpt_selector_parsing`). 2026-11-18: 541 / 618 (第一次 397). 剩下的 77 处: 试验中的 (`*.tentative.html`: `:has-slotted` 19、
`.foo-*` 23) 42 处; 滚动按钮、分栏、`::checkmark` 这几个新伪元素后面能跟什么 22 处; `::part()` 后的媒体 / WebVTT / XR 状态类 8 处; `:dir()` 3 处;
`:host-context()` 2 处.

| `wpt_values.rs` | `css/` 下所有调 `test_valid_value` / `test_invalid_value` / `test_shorthand_value` / `fuzzy_test_valid_color` 这些辅助函数的文件 | 照辅助函数的 JS 原样做: 在一个声明块上 `set_property` 再读回来, 有效的要等于期望 (颜色的模糊比较照 `color-testcommon.js`: 数字差在 epsilon 内、去掉数字后的文字相同) 并且读回的再写一遍不变; 无效的读回要是空串; 简写要把每个长写设成期望的值、且不碰别的长写 |

跑法: 先录调用 `bun scripts/judge/wpt-values.ts <WPT 检出> target/judge/wpt-values.json`, 再 `WPT_VALUES=target/judge/wpt-values.json cargo test --test wpt_values -- --ignored --nocapture`
(加 `WPT_VALUES_SUMMARY=results/stage3/wpt-values.json` 写摘要). 录调用的脚本在 node 的 `vm` 里跑每个测试文件的脚本 (内联的和 `src` 引的, 除了 testharness 和被替换的几个
`*-testcommon.js`), DOM、`CSS`、`getComputedStyle` 是什么都答应的空壳, 辅助函数换成只记参数的版本. 所以循环、模板字符串、数组表驱动的调用都录得到 (2026-11-18: 1425 个文件
42723 次调用, 字面量提取只有约 15.6k); 只有 1 个文件因为脚本出错没录到. 算的、继承的 (`test_computed_value`、`assert_inherited` …) 也录了, 等层叠做好再判.
分母是录到的全部调用, 表里没有的属性单独计数, 不从分母里去掉.
2026-11-19 修了录制的一个漏洞: `src` 写成相对路径 (`../../support/parsing-testcommon.js`) 的页面原来没被替换, 跑的是真的辅助函数, 一次调用也没录到;
现在按解析后的路径认. 重录后 1579 个文件 44457 次调用 (原来 1553 和 43398, 漏的 26 个在 `css-values`), 解析类过 19805 (原来 18917)、计算值类过 14715 (原来 14670),
和基线逐次比没有从过变不过的. 基线和 `results/stage3/` 还是旧录制的, 换新录制要重录后 `gate.sh accept`.

2026-11-18 (`results/stage3/wpt-values.json`, 表里 56 个属性时): 42723 次调用里, 表中属性的解析类 11669 次, 过 3599; 没过的 8070 次全在还没做的功能上: 锚点定位
(`anchor()` 2359、`anchor-size()` 4305; 功能范围里写了不做, 要不要至少能解析待定)、相对颜色 1206、`color-layers()` 153、`sibling-index()` / `sibling-count()` 23、`contrast-color()` 16、
`display: grid-lanes` (试验中) 6、`random-item()` 2.

| `wpt_computed.rs` | 同一份录下来的调用里算计算值的那些 (`test_computed_value`、`fuzzy_test_computed_color`、`assert_inherited` / `assert_not_inherited` …) | 每个测试文件用 html5ever 读成 DOM, 文件里的 `<style>`、`<link rel=stylesheet>` (从 WPT 检出读) 和 `style` 属性喂给 acss, UA 样式表用 blitz 给 stylo 的那份 (`UA_SHEET` 给路径, 只在跑的时候读, 不进仓库); 然后照辅助函数的 JS 做: `CSS.supports` 要真、设内联样式、读计算值、和期望比 (颜色模糊比较)、读回的值再设一遍还得一样; 继承的照 `#container` / `#target` 的那几步 |

跑法: `WPT_VALUES=target/judge/wpt-values.json WPT_DIR=<WPT 检出> UA_SHEET=<blitz 的 packages/blitz-dom/assets/default.css> cargo test --release --test wpt_computed -- --ignored --nocapture`
(加 `WPT_COMPUTED_SUMMARY=results/stage3/wpt-computed.json` 写摘要). 不判、单独计数的: 表里没有的属性; `getComputedStyle` 给的是排版后的值的属性 (属性表里 `resolved = "layout"`,
如 `width`、`margin-*`); 期望值是页面运行时读出来而重放不了的 (能重放的单独计数, 见下面「期望值是测试运行时读出来的」); 自定义比较函数; 伪元素. 录调用的脚本同时按顺序记下测试之外对 DOM 的写 (设 style、`setAttribute`…):
按 id 找到元素再改样式的那些照样重放, 重放不了的 (比如 `createElement`) 之后的调用归入「脚本改了 DOM」, 不判. 2026-11-18 有 27 个文件在调用之前这样改过 DOM.

**查差异的工具** `tests/page_dump.rs` (不是裁判): 用同一套读页面的办法 (`tests/common/html.rs` 的 `load_wpt_page`) 读几个 WPT 文件, 打出每个元素几个属性的计算值,
用来在开发机上复现影子模式报的差异: `WPT_DIR=… UA_SHEET=… PAGES="css/a.html css/b.html" PROPS=color,background-color cargo test --test page_dump -- --ignored --nocapture`.
不跑脚本, 所以靠脚本改 DOM 的测试复现不了.

2026-11-18 (`results/stage3/wpt-computed.json`): 16165 次里表中属性的 8769 次判了, 过 6954. 没过的 1815 次: 相对颜色 1697、`color-mix()` 的边角 (近灰色的色相算不算「无力」、
hsl/hwb 缺失分量怎么传) 约 70、`contrast-color()` 16、容器单位 (还没有 `@container`, `cq*` 现在退回视口) 11、`random-item()` 14、`grid-lanes` 6、颜色分量是无穷的 2.

文件名带 `.sub.` 的测试, wptserve 发出去之前会把 `{{host}}`、`{{hosts[][]}}`、`{{ports[http][0]}}` 这类模板换成它的默认值 (`web-platform.test`、8000);
录制照样替换 (`wpt-values.ts` 的 `SUBSTITUTIONS`), 计算值裁判给每页的基地址也是 wptserve 发它的网址 (`http://web-platform.test:8000/<路径>`).
没替换之前期望值里留着字面的 `{{host}}`, 而 acss 不解析网址时原样输出, 两边碰巧相等; 替换后比的才是真的网址.

**期望值是测试运行时读出来的** (2026-11-18 起照测试的做法重放, 之前是录制造成的假失败): 有的测试用 `getComputedStyle` 拿浏览器自己的结果拼期望值, 比如
`gradient-interpolation-method-computed.html` 把色标先设到 `#computedStyleTarget` 上再读回它的 `color`, `border-width-computed.html` 读一个参照元素的
`thin` / `medium` / `thick`. 录制用的桩对象以前读出空串, 期望值成了 `linear-gradient(30deg, , )`, 那 932 次怎么都过不了.

- 录制: `getComputedStyle(元素)` 的每次读属性 (下标或 `getPropertyValue`) 给脚本一段占位文字 (U+E000、读的编号、U+E001), 字符串拼接、`join`、模板字符串都带得走;
  同时记下这次读 (`reads`: 哪个元素、哪个属性、伪元素参数、发生在第几次调用之前、之前已有几次对 DOM 的写). 只留被某次调用的参数用到的读.
- 裁判: 重放到同一位置 (同样多的写之后、同一次调用之前) 时, 对同一个元素用 acss 读同一个属性, 把值填回占位处, 再照常比. 也就是浏览器里这个测试做的事:
  这一段期望是引擎自己的输出, 其余部分 (渐变的写法、插值方式、关键字) 还是测试写死的.
- 这类调用**单独计数** (报告里「counted apart」一段, 摘要里 `expected_from_engine_reads`, 按文件给过 / 判的数), 不进「判了 / 过了」的总数,
  因为期望里有一段是 acss 自己算的, 那一段的对错由别的测试管 (颜色的计算值等).
- 填不回去的一律不判, 各有各的桶, 不会算过: 元素重放找不到 (不是按 id 找的, 比如 `getElementsByTagName(...)[0]`、`createElement`)、属性不在表里、
  要排版后的值 (`width`)、伪元素、之前有重放不了的写、占位文字被脚本拆开过 (`split`、`slice` 之后对不上).
- 2026-11-18 的数 (`results/stage3/wpt-computed.json`): 带占位的调用 1282 次, 在 14 个文件里. 单独计数的判了 964 项 (含继承类调用附带的初始值检查), 过 963:
  渐变那个文件 932 / 932; 没过的 1 项是 `system-color-consistency.html` 深色下 `LinkText` 算出 `rgb(158, 158, 255)`, 而 `<a>` 元素自己的颜色读出来是
  `rgb(0, 0, 238)` (UA 样式表里链接的颜色没跟着 `color-scheme` 变), 是真的不一致, 待查. 其余还在不判里: `font-computed.html` 309 次 (参照元素是
  `createElement` 出来的, 归「脚本改了 DOM」)、属性不在表里的 14 次、要排版值的 1 次、元素找不到的 2 次.
- 改动前后逐次对过 (`WPT_COMPUTED_CALLS=<文件>` 让裁判写出每次调用的结果): 状态变了的 958 次全是带占位的调用; 普通调用一次没变,
  解析类裁判 (`wpt_values.rs`) 的输出也没变. 原来的不判桶「期望值是页面运行时读出来的」17 次里 15 次现在判了、2 次进了「元素找不到」, 不判的总数从 5099 降到 5084.
  普通调用的数从 8314 / 11174 变成 8306 / 10233: 少的 941 次判的是挪到单独计数里的 (932 次原来算失败的渐变, 1 次 `border-width`, 8 次原来就过的继承类).

**阶段 5 的裁判** `tests/wpt_interpolation.rs` (2026-11-19): `css/` 下所有调 `interpolation-testcommon.js` 的 `test_interpolation`、`test_no_interpolation`、
`test_not_animatable`、`test_composition` 的文件. 录调用用同一个脚本加 `interpolation` 参数: `bun scripts/judge/wpt-values.ts <WPT 检出> target/judge/wpt-interpolation.json interpolation`
(录的环境里 `innerWidth` / `innerHeight` 是 800 × 600, 和裁判用的 `Device::default()` 一样, 也是 wptrunner 的视口; 2026-11-19 之前没有,
`width-interpolation.html` 由 `innerWidth` 算的 6 个期望录成了 `NaNpx`, 重录后是 `0.00px`、`16.00px`、`35.20px`、`54.40px`、`80.00px`、`112.00px`,
别的期望和 `wpt-values.json` 一个字节都没变; `neutralKeyframe` 录成 `{"neutral": true}`; 被替换的 `*-testcommon.js` 按解析后的路径认, 写成相对路径 `../../../support/…` 的也算). 再
`WPT_INTERPOLATION=target/judge/wpt-interpolation.json WPT_DIR=<WPT 检出> UA_SHEET=<同上> cargo test --release --test wpt_interpolation -- --ignored --nocapture`
(`WPT_INTERPOLATION_SUMMARY=<文件>` 写摘要, `WPT_INTERPOLATION_CALLS=<文件>` 一行一条子测试, 子测试名照 WPT 的写法).

- 计数的单位是子测试, 和浏览器里一样: 一次调用 × 每种做法 × 每个期望点 × 期望里的每个属性. 做法照 `interpolation-testcommon.js` 展开: `test_interpolation` 四种 (过渡、
  `transition: all` 的过渡、CSS 动画、Web Animations), 另两个不插值的再加两种 `allow-discrete` 的过渡共六种, `test_composition` 两种 (CSS 动画、Web Animations);
  `method`、`target_names` 只留点名的, `transition: all` 的两种跳过自定义属性, Web Animations 跳过空串的起止值, `options[做法名]` 换掉显式的期望, 期望里 `option` 优先于 `expect`.
  不插值的期望照 `expectFlip`: 动画、Web Animations 和 `allow-discrete` 的过渡在 0.5 翻, 普通过渡一直是终值; 不能动画的: 动画保持 `underlying`, 过渡一直是终值.
- 一个文件一份 DOM: 照 `createTargetContainer` 在 `body` 下建 `div > div > div`, 里面一个空 `div` 和两个 `.container` (有 `#target-template` 就把模板内容克隆进去,
  `.target` 加上 `actual` / `expected`, 它的父元素加 `.parent`), 每条子测试之后把两个目标的内联样式还原. 期望值是 acss 自己算的: 在 `expected` 目标上设
  `属性: 期望`, 读计算值 (中性关键帧不设), 和浏览器里一样. 比较前两边都过一遍 `normalizeValue` 的移植 (数保留两位、照 `toFixed` 四舍五入、`-0` 写成 `0`, 记号之间加空格,
  网址只留最后一段), 单元测试 `normalize_matches_wpt` 里数和记号的期望是拿原版 JS (bun) 跑出来的, 网址那一条是照 `sanitizeUrls` 手推的 (它要浏览器的 `<a>` 解析网址).
- 判: `CSS.supports` 对起止值和 `underlying` 都要真 (假的算失败, 不算不判), 然后问 acss 的 `Engine::sample_animation` (下面) 要实际值; 它给不出 (2026-11-19 自定义属性接上之后没有了)
  算失败 (原因「acss gave no value」). 2026-11-19 起这个裁判也在 `scripts/judge/gate.sh` 里, 逐条子测试和基线比 (`target/judge/interpolation-calls.base`), 摘要在 `results/stage5/`.
- 不判、单独计数 (以子测试计): 表里没有的属性、矩阵要看盒子大小的 `transform` (见下一条)、自定义比较函数、期望里有运行时从页面读出的值、
  调用之前脚本改过页面 (这里不重放). 有脚本错误的文件另报个数.
- 属性表里 `resolved = "layout"` 的属性 (2026-11-19 起判, 之前整个不判): 浏览器里两边都是同一个结构里的目标上 `getComputedStyle` 读出的解析值,
  解析值由计算值和盒子决定, 两个目标的盒子一样, 所以**计算值一样, 浏览器里解析值也一样**, 判过是可靠的. 计算值不一样时分三种 (`resolved()`):
  `min-*` / `max-*` (8 个) 在 CSSOM「Resolved Values」里不是特例, 浏览器读出的就是计算值, 照常判; `transform` 的解析值是排进盒子后的矩阵 (2026-11-19 起按矩阵判, 之前整个不判):
  两边的计算值 (`ComputedTransform`, 实际值从 `Engine::sample_animation_style` 拿, 不经过字符串: 矩阵插值的中间值写成字符串时百分比按 0×0 的盒子算了)
  一样就算过; 否则两边各用 `to_matrix(宽, 高)` 化成矩阵, 换三个盒子大小 (0×0、100×0、0×100) 矩阵都不变的才和盒子无关 (没有百分比),
  照浏览器 `getComputedStyle` 的写法写成 `matrix(…)` (二维的) 或 `matrix3d(…)`、`none`, 两边过 `normalizeValue` 比字符串, 和 WPT 默认的比较
  (`assert_equals(normalizeValue(actual), normalizeValue(expected))`, 数保留两位) 是同一个; 有一边和盒子有关时, 两边都没有矩阵插值的中间值、
  写出来的字符串归一后一样的算过, 否则不判、单独计数 (「transforms differ and their matrices depend on the box size」);
  其余的 (`width` / `height` 和逻辑尺寸、`margin-*`、`padding-*`、`top` 这些、`transform-origin`、`perspective-origin`、`grid-template-*`) 解析值是用的值:
  两边都只是 px 数 (`layout_free`) 时计算值不一样就是用的值不一样, 算失败; 尺寸属性上的 `calc-size()` 也算「只是 px」, 如果它的用的值和基准、百分比基准都无关
  (`used_text`: 计算式和基准里有数学函数 (`round()`、`mod()` 这些) 的一律要排版; 没有数学函数时计算式对基准尺寸 s 和百分比基准 b 是仿射的 c₀ + c₁·s + c₂·b, 用 `CalcSize::resolve` 在三点上求出系数, 第四点验证仿射;
  c₁、c₂ 都是 0 时用的值是 max(0, c₀), 三个都不大于 0 时恒为 0 (尺寸夹到不小于 0), 别的要排版); 有一边带百分比、关键字 (`auto`、`max-content`)、`fr`、`calc-size()`、`repeat()` 时,
  WPT 的期望常写成排好后的 px (`width: 10px → 100%` 在 0.3 处期望 `37px`, 父元素宽 100px), 不排版定不了, 这一条不判、单独计数
  (「computed values differ where only the laid-out used values could be compared」). 过不过也就不影响「判过的不会变成不判」: 判过的那些两边计算值一样, 留着就还是判过.
- 过渡的终值是中性关键帧时 (2026-11-19 改): `interpolation-testcommon.js` 先把起值设成内联、读一次 (变化前的样式), 再 `setProperty(属性, '')`
  把内联清掉, 变化后的样式是没有内联值的样式. 裁判原来照样把起值设成内联的基础样式, acss 的中性关键帧取基础样式, 终值就成了起值 (浏览器里不会).
  现在这种过渡不设内联, 起值作为关键帧给 acss: 关键帧的值在动画层 (作者普通声明之上、`!important` 之下), 在层叠里赢的地方和内联的起值一样,
  所以起值是浏览器里的变化前样式, 中性的终值是浏览器里的变化后样式. 不是放松: 两头都还是照 WPT 的步骤算, 期望不变. 修好 144 条
  (`min-*` / `max-*` 从关键字到中性 136、`corner-top-left-shape` 从 `round` 到中性 8).
- 自检 `WPT_INTERPOLATION_SELF_CHECK=1`: 只对 `test_interpolation` 的进度 0 和 1, 把起值 / 终值直接设成内联样式读回来, 和期望比; 只打一行数和不一样的例子,
  不进判的总数 (`WPT_INTERPOLATION_SELF_CHECK_SHOW=<条数>` 打出更多的例子). 用来证明期望那一侧和比较是通的 (桩全失败时看不出裁判坏没坏). 采样在自检之前做,
  自检不影响判的结果. 2026-11-19: 6268 / 7199 一样; 不一样的 931 条按属性分组, 每组抽看了例子, 都是插值的结果本来就和起止值的写法不同:
  `offset-path` 120 (插值后 `path()` 写成绝对命令)、初始值插值时变成函数形式 (`filter: none` → `hue-rotate(0deg)`、`box-shadow`、`translate: none` → `0px`)、
  长度和百分比混着插值写成 `calc(0% + …)` (`clip-path`、`background-position`、`text-underline-offset`、`border-image-width`、`shape-outside`)、`rotate` 的轴归一、
  颜色在 `oklab` 里插值、列表补齐到同样长 (`background-size`、`repeat()` 展开)、`display` 的过渡在 0 处已是终值. 只有一组像是 acss 自己的: 自定义属性
  `--number: random(300, 100)` 读回 `0`. 查过 (2026-11-19): acss 的数学函数里没有 css-values-5 的 `random()`, 这个值配不上注册的 `<number>`,
  在计算值时无效, 注册成继承的就取父元素的值, 也就是初始值 `0`. 照规范 `random(300, 100)` 的上限比下限小, 结果就是下限 `300`, 和随机无关.
  所以是 acss 缺 `random()`, 不是裁判的问题; `random-in-animations.tentative.html` 里 `--number` 的这组 (0 处以外的 12 条) 等 `random()` 做了再过.
  2026-11-19 做了 `random()` ([data-model.md](data-model.md)「`random()`」), 注册的 `--number` 算出 `300`.

**CSS 动画走真的路** (2026-11-19 晚): 「CSS Animations」这种做法照 `interpolation-testcommon.js` 在浏览器里的做法: 加一张只有 `@keyframes animationN { from {…} to {…} }` 的表
(合成的调用每个关键帧带 `animation-composition`), 在目标上设内联 `animation-name`、`animation-duration: 100s`、`animation-delay: -50s` 和同样算出来的缓动
(`createEasing`: 0 → `steps(1, end)`, 1 → `steps(1, start)`, 0.5 → `linear`, 其余 `cubic-bezier(0, b, 1, b)`), 读计算值, 再删表. 走的是引擎的时钟、`@keyframes`、
时间模型和缓动, 不是 `sample_animation`. 自定义属性的 CSS 动画还走 `sample_animation` (动画值进层叠还不管自定义属性).
「CSS Transitions」的四种做法同样照浏览器里的做法: 内联设起值、读一次计算值 (相当于 `getComputedStyle` 冲一次样式)、内联设 `transition-duration: 100s`、
`transition-delay: -50s`、缓动、`transition-property` (属性或 `all`)、需要时 `transition-behavior: allow-discrete`, 再设终值 (中性的就清掉), 读计算值. 走的是引擎的过渡
(改前改后的样式、开始、`display` 的特别规矩), 结果和原来的采样一样 (52066 条一条没变); 自定义属性还走 `sample_animation`. 换过来时 4 条外推的整数 / 宽度先变成了不过:
`cubic-bezier()` 的参数原来按 `f32` 解析, 让缓动在 0.5 处给不出正好的 −0.5; 改成照原文按 `f64` 读之后全过.

**采样的入口** (2026-11-19 做了, 做法见 [incremental.md](incremental.md)「动画和过渡」的「现在做到的」). 裁判的 `sample` 把自己的类型换成 acss 的再调, 形状是:

```
Engine::sample_animation(&mut self, host: &impl Host, node: NodeId, sample: &Sample, read: &str) -> Option<String>
Engine::sample_animation_style(&mut self, host: &impl Host, node: NodeId, sample: &Sample) -> Option<Arc<ComputedStyle>>   (同一次采样的整个样式)
Sample { property, from: Keyframe, from_composite: Composite, to: Keyframe, to_composite: Composite, driver: Driver, progress: f64 }
Keyframe = Neutral | Value(字符串)        Composite = Replace | Add | Accumulate
Driver = CssAnimation | WebAnimation | CssTransition { all: bool, allow_discrete: bool }
```

在 `node` 现在的基础样式上 (裁判已照 WPT 设好: 过渡设起值 (终值是中性关键帧时不设, 见下), 不能动画和合成的设 `underlying`) 采样这一个效果在 `progress` 处的值, 返回 `read` (长写或简写) 的计算值,
不留状态. 做法的规矩 (0.5 处翻、过渡对不能插值的不开始、动画不碰不能动画的属性、`add` / `accumulate`) 都归 acss 管, 裁判不替它把「离散」翻成起值或终值,
否则判的是裁判自己. 起止值用字符串, 因为关键帧要对着基础样式算 (`em`、`var()`、`inherit`), 属性常是简写, 期望还可能是别的属性. 真正的动画 (时钟、`@keyframes`、
过渡的开始和取消、事件, 见 [incremental.md](incremental.md)「动画和过渡」) 由同一套插值做, 另由 `css/css-animations`、`css/css-transitions` 的整轮 WPT 判.

2026-11-19 的基线 (WPT `a17acfbc8a`, `results/stage5/wpt-interpolation.json`): 336 个文件 2432 次调用 (`test_interpolation` 1355、`test_no_interpolation` 503、
`test_composition` 568、`test_not_animatable` 6), 展开成 57646 条子测试. 判了 41154 条, 过 0 (桩 41038、`CSS.supports` 假 116); 不判 16492: 排版后的值 13938、
属性不在表里 932、运行时读值 588、脚本先改了页面 570、自定义比较 464. 有脚本错误的 3 个文件引用了不存在的 `../interpolation/resources/interpolation-test.js`.
调用最多的目录: `css-transforms` 285、`css-backgrounds` 219、`css-masking` 215、`motion` 182、`css-values` 163、`css-fonts` 141、`css-sizing` 138、`css-grid` 136.
接上 `sample_animation`、还没有任何插值 (所有类型都还是 `discrete_for_now!`) 时 (2026-11-19): 过 22627 / 41154. 按做法: `test_no_interpolation` 14770 / 14784、
`test_not_animatable` 214 / 217 (证明离散翻转、过渡不开始、不能动画这些规矩和整条路是通的)、`test_interpolation` 6521 / 21971 (只有起止点和离散的过)、`test_composition` 1122 / 4182.
从这一版起进 `gate.sh`. 第一批插值 (数、长度百分比、颜色和 36 种用它们的类型) 之后: 28507 / 41154, 没有回退. 加上 `visibility` / `display` 的特别规矩、列表和位置组、阴影和滤镜组、`mask-position` / `mask-size` 改回列表之后: 33072 / 41154; 字体和其他组、形状组之后: 39075 / 41154; 网格轨道 (这个裁判不判 `grid-template-*`, 数不变) 和自定义属性之后: 39114 / 41154. 变换组合进、裁判改成按计算值判排版后的值 (见上) 之后: 判 52216 条, 过 49438. 过渡到中性关键帧照 WPT 重放、`transform` 按矩阵比、录制补上视口之后: 判 54716 条, 过 52066 (95.2%). CSS 动画和过渡改走引擎真的路之后不变; 变换组修了 10 条之后过 52076.
`calc-size()` 和 `interpolate-size: allow-keywords` 之后: 判 53566 条, 过 53118 (99.2%); 解析类 19805 → 19843. 判的条数少了 1150: `calc-size-{width,height}-interpolation.html`
里原来因为 `CSS.supports` 假而算失败的子测试, 现在解析得了, 但期望是排版后的像素, 归进「要排版才知道」的不判里. 「不判」的总数因此涨了,
用户 2026-11-19 同意 (「acss 只管样式, 不管排版, 那就不打分」).
`progress()`、`random()` 之后: 插值过 53222 / 53566 (99.4%), 解析类 19843 → 19914 (`random-serialize`).
排版后的值改成上面那样判之后 (同一个提交上): 判 41154 → 52216 条, 过 39114 → 47854, 没有回退; 新判的 11062 条过 8740. 还不判的: `transform` 2424、
要排版才能比的 452 (`transform-origin` / `perspective-origin` 的百分比对 px 172、`interpolate-size` 的 182、`width` / `height` 的百分比和关键字 98).
新判失败的 2322 条全在尺寸属性上: `calc-size()` 不认 (`CSS.supports` 假) 1500、`interpolate-size: allow-keywords` 和 `calc-size()` 的插值没做 710 (acss 缺的功能);
裁判的问题两组: 过渡的终值是中性关键帧时, 裁判把起值设成内联的基础样式, 中性关键帧就成了起值 (浏览器里是去掉内联后的样式) 88 (`min-*` / `max-*` 从关键字到中性);
`width` 从 `1em` 到 `10vw` 的 24 条录下来的期望是 `NaNpx` (期望由 `window.innerWidth` 算, 录的时候没有).
接着 (2026-11-19, 同一批三个提交): 过渡到中性关键帧照 WPT 重放、`transform` 按矩阵判、录调用的环境给了视口 (见上): 判 52216 → 54716 条,
过 49438 → 52066, 没有回退. 过渡那一条修好 144 条 (失败变过); `transform` 新判 2420 条, 过 2410, 和盒子有关不判的 4 条
(`transform-interpolation-003.html`); `1em` → `10vw` 的 24 条重录后都过. 新判失败的 40 条: `transform` 10 条三家浏览器都过, 是 acss 的毛病
(`rotateX(360deg)` → `rotateZ(90deg)` 在 0.5 处轴算成 `(-1.7e-16, 0, 1)`, 矩阵就成了三维的 `matrix3d`; `skewX(0deg) rotate(0deg)` → `skewY(0deg) rotate(360deg)`
把 `skewX` / `skewY` 当成同一种逐个插值, 浏览器是整个化成矩阵插值得到单位矩阵; `skewX(45deg)` 上 `accumulate` 的 `skewY(45deg)` 同样该按矩阵累加);
尺寸属性 30 条是 `interpolate-size` 没做 (从 `max-content` / `fit-content` 底下合成、到中性的过渡不开始), 之前因为一边是关键字不判, 现在两边都是 px 就判了.
`calc-size()` 和 `interpolate-size` 做了之后 (2026-11-19): 判 54716 → 53566 条, 过 52066 → 53108, 失败 2650 → 458, 没有回退. 尺寸属性 (`width`、`height`、
`min-*`、`max-*` 和逻辑的那些) 的失败全清了 (之前 2174 条); 少判的 1150 条是原来「`CSS.supports` 假」算失败的 `calc-size-*-interpolation.html`, 现在认了,
期望是排好后的 px (`calc-size(auto, size * 2)` 期望 `400px`), 和 `calc-size(auto, …)` 比要排版, 进「要排版才能比」(这一类 372 → 1522 条). `wpt_values` 19805 → 19843
(`calc-size-parsing.html` 94 条全过).

**阶段 5 验收要过的线** (2026-11-19 从阶段 1 的 stylo 整轮 `stylo-css` 里数的, `.234` 上 `~/acde-test/acss-base/wpt-state/results/stylo-css/results.jsonl`):
`css/css-animations` stylo 过 580 / 1422 条子测试 (testharness 117 个文件 OK, 参考测试 16 过 12 不过), `css/css-transitions` 过 1882 / 3439 (testharness 119 个 OK).
过得最多的是 `properties-value-001.html`、`properties-value-inherit-001/002.html` (各 288 条, 设值、等、读 `getComputedStyle`), 其次是事件接口、
`transition-properties-not-animatable.html`、解析类. 这些要在真的运行时里跑、由 acss 答 `getComputedStyle` 和动画事件 (影子模式加一个开关, 排版和绘制仍用 stylo),
要 acss 0.0.6 和 blitz 跟着升. 插值裁判 (上面) 只是其中按插值判的那部分.

**阶段 5 在运行时里的结果** (`.110` `~/acde-test/acss-lib2`: libacde `962fe46` 加 `d8daafd`、blitz `b8e140056` 加 `e132c06df`、acdev `8861115b`, 同一份源码编两份,
`plain` 是 stylo 答, `answer` 是 `ACSS_ANSWER=1` 由 acss 答 `getComputedStyle` 和动画事件; acss 换成仓库源码 (`vendor/acss`) 后要删掉它在 `target-acss` 里的
`build/acss-*`、`.fingerprint/acss-*`、`deps/libacss-*` 再编: 注册源来的包 cargo 不按文件变化重编, 不删就还是旧的 (`rebuild-acss.sh` 现在会删);
结果在 `~/acde-test/acss-lib2-wpt/results/`):

| 2026-11-20 | `css-animations` | `css-transitions` |
| --- | --- | --- |
| stylo (`plain-task`) | 580 | 1908 |
| acss `ebc469f` (`answer-attr`) | 602 | 1910 |

WPT 这半条过了 (每帧样式时间那半条见 [incremental.md](incremental.md)「数字」). 一路上的数:

- `plain-anim` / `answer-anim` (没有 `d8daafd`): 580 / 1889 和 602 / 1841. acss 少的 53 条 `vertical-align` 和 5 条 `text-shadow` 都是读到 `19.01px` 这种,
  原因不在 acss: libacde 每次 `getComputedStyle` 冲刷都拿墙上时间重算, 同一个任务里先起的动画到读的时候已经多走了几十毫秒, acss 答的时候冲刷更慢, 多走得更多.
  `d8daafd` 让一个任务里动画时钟不走 (HTML 的文档时间线只在「更新渲染」时前进), 两边都涨了.
- `answer-task` 的 1927 里有 31 条是碰巧: `properties-value-inherit-003.html` 等 `transitionend` 的那些, 两个引擎各重跑 3 遍都只过 31 条, 这一轮过了 62.
  `properties-value-inherit-001.html` 同样: acss 答时原来 302, 之后稳定 287 (stylo 288), 少的 15 条 stylo 本来就不过. 推测原因: 测试靠 `document.getAnimations()`
  把 CSS 过渡拨到结尾, libacde 的 `getAnimations()` 只有脚本建的动画, 不含 CSS 动画和过渡, 所以事件到没到全看墙上时间; 没逐条核对. 正经修法是 libacde 的
  `getAnimations()` 带上 CSS 动画和过渡 (阶段 6 之后由 acss 给).
- 去掉碰巧的, acss `e1b056e` 是 602 / 1900 (`answer-perf2`). 差的 8 条是 `z-index` 和 `text-shadow` 在 1.5 处 (`z-index` 得 8 不是 9、颜色 247 不是 248):
  测试的缓动 `cubic-bezier(0, 1.8333333333333333, 1, …)` 只剩 6 位有效数字, 1.5 算成 1.4999975. 丢在两处: acss 的 `animation` / `transition` 简写把每一列写回文字再按长写解析
  (`ebc469f` 改成直接用解析出来的值), 影子模式把行内样式按 stylo 的序列化交给 acss (blitz `e132c06df` 改成交 `style` 属性的原文, 只有经 `set_style_property` 改过的才用序列化).

acss 还比 stylo 少的 30 条 (`answer-attr` 对 `plain-task`): `text-decoration-inset-auto.html` 21 条 (测试的 `@keyframes` 在 `<style>` 里, 影子模式交给 acss 的样式表仍是 stylo 序列化的,
stylo 不认这个属性就整条丢了; 推测, 没逐条核对; 阶段 6 acss 直接读原文就没了)、`events-006.html` 伪元素上的过渡事件 2 条 (伪元素的动画在做)、
`display-none-dont-cancel`、`revert-rule-keyframes`、`keyframes-unrelated-custom-property`、`animation-iteration-event-001` 和 `properties-value-*` 里的
`text-decoration-inset` 各 1 条. 多过的 54 条: `display-interpolation.html` 34、`display-none-dont-cancel` 4、`cancel-events-on-remove` 3、`column-width-001` 3 等.

**acss 0.0.8 复测** (2026-11-20 晚, `.110` 同一个 `acss-lib2`, 换成 libacde `005eb99c` (blitz `8a116ce18`, 依赖 acss 0.0.8, 转发伪元素事件) 和 acdev `a7b6f212`
(选了同一天的 acdev `main`, 因为 libacde 改了协议、SDK 名字和 wgpu-hal; 原来的 acdev `8861115b` 没试); acss 0.0.8 的包和 `7d35abd` 的 `src/`、`build.rs`、属性表逐字一样, `vendor/acss` 放的是 `7d35abd` 的源码,
编之前删了 `target-acss` 里的 acss 产物, 日志里有 `Compiling acss v0.0.8`; 旧版的源码挪到 `acss-lib2/old-962fe46/`). 两份各跑 3 遍、交替 (`plain-j5-1..3`、`answer-j5-1..3`,
8 个 worker, 每遍 357 个文件都有结果, 卡住的文件数各遍一样 (stylo 29 个、acss 21 个), 跑完显卡还在); 怀疑不稳的 11 个文件再各跑 3 遍 (`flaky-j5-*`, 3 个 worker, `flaky-j5.sh`). 计数的脚本先在旧结果上数出了 580 / 1908 和 602 / 1910.

| 2026-11-20 晚 | `css-animations` | `css-transitions` | 参考测试 (animations / transitions) |
| --- | --- | --- | --- |
| stylo (`plain-j5-*`) | 580, 580, 580 | 1908, 1908, 1908 | 62 / 14–15 |
| acss 0.0.8 (`answer-j5-*`) | 604, 604, 604 | 1944, 1944, 1913 | 63 / 15 |

- 宿主换版本对 stylo 没有影响: `plain-j5-*` 和 `plain-task` 逐条一样 (只有下面两个两边都不稳的文件不同).
- 1944 里的 31 条还是 `properties-value-inherit-003.html` 的碰巧 (acss 6 遍过 2 遍, stylo 0 遍), 去掉是 **604 / 1913 对 580 / 1908**, 两个目录都不低于 stylo, 这半条仍然过.
- 和 `answer-attr` 比, acss 多过 5 条, 没有少的, 都是伪元素的动画和过渡: `events-006.html` 的 `::before` / `::after` 两条 (原来卡住, 现在两边都过, 不再是少过的)、
  `animationevent-pseudoelement.html`、`event-order.tentative.html` 的「Same events on pseudo-elements follow the prescribed order」、`non-rendered-element-002.html`.
- 按子测试比 (每边 3 遍都过 / 都不过才算): acss 多过 57 条加 1 个崩溃测试 (`crashtests/zoomed-length`, 算在参考测试那一列)、少过 28 条, 和上表的差 (24 + 5 = 29) 对得上.
  两边都不稳的是 2 个参考测试 (整个文件, 不是子测试): `render-blocking/no-transition-from-ua-to-blocking-stylesheet.html` stylo 6 遍过 3、acss 过 5; `transition-test.html` 4 和 3.
  少过的 28 条 (原因是推测, 没逐条核对):
  - `animation-iteration-event-001.html` 1 条: stylo 6 遍都过; acss 8 个 worker 的 3 遍都不过, 3 个 worker 的重跑 3 遍都过, 和时间有关 (事件到没到看墙上时间), 但在验收那种跑法下是少过.
  - `text-decoration-inset` 24 条 (`text-decoration-inset-auto.html` 21、`properties-value-001` / `-inherit-001` / `-inherit-002` 各 1): 影子模式交给 acss 的是 stylo 序列化的样式表, stylo 不认这个属性, 声明整条丢了; 阶段 6 读原文就没了.
  - 自定义属性的动画值没进层叠 (incremental.md「还没做」) 3 条: `display-none-dont-cancel.tentative.html`「Animating a variable of "none"…」(`display: var(--x)` 跟着动画的 `--x`)、
    `keyframes-unrelated-custom-property.html` (得 `rgb(255, 0, 0)` 不是绿色)、`revert-rule-keyframes.html` 的 `--x` 那条 (得 `100px` 不是 `150px`).
  多过的 57 条: `display` 的动画和过渡 (`display-interpolation.html` 34、`display-none-dont-cancel` 4、`display-contents-animates`、`transition-behavior-events`)、
  取消事件 (`cancel-events-on-remove` 3、`disconnected-element-001` 2、`transitioncancel-003`)、关键帧里跟着字号走的值 (`responsive/column-width-001` 3、`responsive/line-height`)、
  `all-interpolates-same-as-explicit-property` 2、`animation-iteration-event-002`、`event-dispatch.tentative`, 加上面伪元素的 3 个文件; 崩溃测试 `crashtests/zoomed-length` stylo 不过、acss 过.
- 结果在 `~/acde-test/acss-lib2-wpt/results/` (`plain-j5-*`、`answer-j5-*`、`flaky-j5-*`), 整套命令是 `acss-lib2/go-j5.sh` (删 acss 产物 → `build.sh` → `run.sh`) 和 `flaky-j5.sh`.

**0.0.9 候选在运行时里** (2026-11-21, `.234` / `.110` 的 `~/acde-test/rc1121`: acss `10665b8`、blitz `47b27571f`、libacde `1cb32a64` 加 XML 那处改动、acdev `a7b6f212`;
旧的参照是 libacde `005eb99c` + blitz `8a116ce18` + acss 0.0.8; 跑法 `rc1121/run-rc.sh`, 结果在 `~/acde-test/rc1121-wpt/results/`, 比较工具 `rc1121/tools/cmp.py`):

| 跑法 | 线 | 候选 |
| --- | --- | --- |
| `css-animations` / `css-transitions`, `ACSS_ANSWER=1`, 3 遍 (stylo 580 / 1908) | 609 / 1936 (阶段 6 的树) | 613 / 1936, 对阶段 6 的树 +4 −0 |
| 容器查询: 不带 acss / `ACSS_LAYOUT=1` / 再加 `ACSS_ANSWER=1`, 5 遍 | 250 / 266 / 427 | 250 / 266 / 429, 参照测试 12 / 14–16 |
| 整个 `css/` 影子模式, 说不清的值 | ≤ 2231 (172 个文件) | 2728 (169 个文件), 见下 |
| 默认构建 (不带 acss) 旧对新, `css/` 整轮各 2 遍 (`.110`) | 不变 | 子测试 +3 −0; `css-grid` 在 `.234` 各 3 遍 +0 −0 |

- 影子模式多出来的 595 个值都在 `css-transitions/properties-value-inherit-001.html` (重跑 3 遍 196 / 126 / 14, 不稳): `rgba(79, 79, 79, 0.74409)` 对 stylo 的 `0.744`.
  两边都和 Chrome 不一样 (Chrome 158 写 `0.745`), 所以改的是 acss 的透明度 (`6bbe126`, 规矩在 [data-model.md](data-model.md)「颜色」) 加 blitz 的原因 `stylo-alpha-precision`.
  XML / XHTML 那三个文件 (`css3-modsel-181.xml` 44、`xhtml-mixed-case-attribute-ancestor.xhtml` 24、`case-sensitive-007.xht` 8) 都降到 0.
- `.110` 上参照测试很不稳 (每边 1300 多个两遍不一样); `css-variables` 有 12 个参照测试两遍新版都不过、两遍旧版都过, 在 `.234` 上 4 个 worker 各跑 3 遍是旧 11 / 11 / 11、
  新 12 / 11 / 10 (12 个里), 是负载, 不是退步.
- 动画: 和 stylo 比 +86 −25, 少的 24 条是 `text-decoration-inset` 的 `auto` 插值 (`9fc31f7` 修了, 见 [incremental.md](incremental.md)), 修后 3 遍 635 / 1939, 对候选 +25 −0;
  和 stylo 比还少的只有 `animation-iteration-event-001` 1 条 (`text-decoration-inset-auto.html` 的子测试名里带 `auto` 读出来的长度, stylo 1.28px、acss 和 Chrome 1px, 名字变了, 换名之后都过).
- 0.0.9 用户同意后发了 (acss `844599d`), blitz `dd309044e`、libacde `59687715` / `d1db84e3` 推了.

**WPT 和浏览器对不上时** 先查三家浏览器在钉住的那个 WPT 提交上这条子测试的结果: `https://wpt.fyi/api/runs?sha=a17acfbc8a&products=chrome,firefox,safari` 给每家的 `results_url`,
把结尾的 `-summary_v2.json.gz` 换成 `/<测试路径>` 就是那个测试逐条子测试的 JSON (状态和失败信息). 三家都不过的期望是测试自己的问题: 我们照浏览器做, 这几条在裁判里留作失败,
在 [data-model.md](data-model.md) 对应那一批里写明 (现在有: `transform-valid.html` 的 10 条小写函数名).

**每一批的关** (`scripts/judge/gate.sh check`, 加属性、改解析或层叠的每个提交之前跑): `cargo fmt --all --check`、`cargo clippy --all-targets`、`cargo test`, 再把三个 WPT 裁判
逐个调用的结果 (`WPT_VALUES_CALLS`、`WPT_COMPUTED_CALLS`、`WPT_INTERPOLATION_CALLS` 写出来的文件, 一行一个调用或子测试) 和上次认可的基线 (`target/judge/*-calls.base`) 比: 有调用从过变成不过、
或者原来过的调用不见了, 就退出 1 并列出来. 总数涨了但有回退的也不放行. 提交之后 `gate.sh accept` 把这次的结果记成基线. 基线在 `target/` 里, 不进 git;
换机器或删了 `target/` 就在上一个提交上先跑一遍 `check` 再 `accept`.

**和 Chrome 比** 的规则:

- 页面是一个目录 (冻结出来的, 或者手写的 `index.html`). 同一份文件由同一个静态服务器 (`serve.ts`) 发给两边: Chrome 直接连, acdert 里是一个应用的后端
  (和 WPT 的跑法一样). 冻结的页面没有脚本, 两边拿到的 DOM 和 CSS 相同, 差异只来自引擎.
- Chrome 钉在 Chrome for Testing `157.0.8103.78`, 和 acdert 在同一台机器上跑 (字体一样), 用原始的 CDP 驱动 (`chrome.ts`), 视口和设备像素比两边相同.
  启动参数里的 `--password-store=basic` 不能去掉: Linux 上 Chrome 读 cookie 之前要问系统密钥环, 在没有桌面会话的机器上一直等不到回答, 每个请求都卡住
  (`Page.navigate` 不返回). CDP 的每次调用都有时限, 卡住会报是哪一个调用.
- 属性表从 Chrome 来 (`chrome-properties.json`, 它的 `getComputedStyle` 枚举出的 480 个, 不含自定义属性), 两边都用 `getPropertyValue(名字)` 读: 不枚举
  acdert 的对象, 它上面没有属性名. `::before` / `::after` 以 Chrome 说有内容的为准.
- 字符串原样比, 不做归一化. 不一样的再分两种: acdert 读不出值 (`null` 或空串, 多半是它根本没有这个属性) 和两边都有值但不一样. 只按属性名分三类分开报: 样式 (headline)、受排版影响的 (`width`、`margin-*`、`top`、`transform` 这些读出来是排版后的实际值,
  差异多半来自 taffy 和字体, 名单在 `chrome-diff.ts` 的 `LAYOUT`)、带厂商前缀的.
- 元素按文档顺序配对. 两边的元素个数或者某个位置的标签、id、class 不一样, 这一页记「结构不一样」, 不比属性.
- 每次先跑探针页 (`probe/`, 答案已知的 16 项): Chrome 不全过说明工具坏了, 直接停; acdert 的通过数写进结果, 用来证明读回来的是真值.
- 截图用 driver 的 `Png.diff` 比, 输出「Chrome、acdert、差异」三联图.
- `compare` 写两份: `summary.json` (总数、每页的数、每个属性的次数; 进 `results/<阶段>/chrome-diff.json`) 和 `pages.json` (每页每个属性的例子, 留在跑的那台机器上).

冻结丢掉的东西 (`freeze.json` 里记着每页的情况): 脚本插进去的规则 (`insertRule`、`adoptedStyleSheets`, CSS-in-JS 的生产模式), `<canvas>` 和 `<iframe>` 的内容,
别的源上的资源, hover / focus 这类状态.

**性能** 的规则: 要用带 `phase-times` 特性的运行时 (acdev 里 `cargo build --release -p acdev --features libacde/phase-times`; 钉住的旧版本里是 `acdert/phase-times`), 它每次重算往 stdout 打一行
`Resolve(文档): … (style: …, …)`. `perf.ts` 在一次操作前后各记一下日志的位置, 把中间那些行的 `style` 加起来除以操作数; 同样的样本另记一列「整次 resolve」(每行开头的总时间: 样式、损伤、构建、排版、绘制树…, 2026-11-24 起): acss 版在 style 阶段里就把计算值转成排版要的结构 (`acss_take_damage`), stylo 版是排版时现读, 所以只比 style 一列对 acss 不利, 两列都报. 这个计时器 10 以上只打两位有效数字, 所以单个数
最多有 5% 的取整误差. 进程内存在 Linux 上读 `/proc/<pid>/status` 的 `VmRSS` 和 `RssAnon` (私有的那部分), 在 macOS 上 (2026-11-23 起) 是 `ps` 的 RSS 和 `vmmap --summary` 的 `Physical footprint` (私有的脏页加压缩的, 和 `RssAnon` 对应的那个); 两种系统的数不能互相比, 只和同一台机器上的另一个引擎比. 合成页 (5000 个元素 1500 条规则、300 个动画元素) 由脚本用固定的种子生成, 每次一样. 汇报写中位数、最小和最大, 加机器和当时的负载. 中途失败时脚本报是哪次启动的哪一项, 带运行时日志的最后 40 行.

### 测试机上分片跑 WPT (`rigwpt.ts`)

宿主里整轮跑 `css/` 一台机器 8 个 worker 要 38 到 42 分钟 (.234, 2026-11-21 的影子模式版, 35222 个文件); 其中 583 个超时的文件 (1.7%) 占了 39% 的时间,
每个白等约 10 秒, 而且基本每轮都超时. 以前一次判断要跑候选和参照两轮, 再加不稳的重跑, 一个问题一两个小时. `scripts/judge/rigwpt.ts` (用法在脚本开头):

- **基线代替参照**: 主线那一版整轮跑三遍 (`--full`), `rigwpt.ts baseline L1 L2 L3` 合成期望文件 (libacde 的 `expectations.ts`, 三遍不一样的标不稳),
  放 `results/wpt/linux/`, 进 git. 之后每次只跑候选那一版, 和期望文件比, 不再跑参照.
- **分片**: 一台机器编译 (`build`: acdev + libacde + 给定的 acss 提交或工作区, `--config patch.ac.acss.path`; `--acss none` 用 libacde 自己写的版本,
  `--tree` 放别的 libacde 版本), 可执行文件拷到其他机器并核对 sha256; 每台跑一片, 结果收回 Mac 合成一轮. 一个测试在哪一片只看它所在的目录
  (libacde `run.ts`), 片和机器按 `--hosts` 的顺序钉住, 所以不管怎么挑测试, 同一个测试总在同一台机器上跑; 基线用哪个机器列表跑的, 比的时候就用同一个.
- **机器自己排队**: 每台机器上我们的运行和编译拿同一把锁 (`~/acde-test/wptq/run.flock`), 机器上已经有别的 `LOCK-*` (性能测量、别的测试台) 时等着.
  所以任务可以一起交, 哪台空了哪台先跑, 不用在 Mac 上排成一串等最慢的那台.
- **日常跳过已知超时**: 不加 `--full` 时, 基线里记成 TIMEOUT / NOLOAD / HANG 的文件不跑. 验收和写基线都用 `--full`.
- **退步再跑两遍**: 退步的测试在跑它的那台机器上再跑 (`--retries`, 默认 2), 每遍都退步的才算退步, 有一遍好了的列成不稳 (`retry.md`); 判的标准不变,
  每遍都和同一份期望文件比, 没跑出结果的仍算退步. 只差 1–2 个像素、差 1 的单列一节 (原因见下), 仍算退步.
- **少跑就是失败**: `run.ts` 每轮写 `selected.json` (该有结果的测试), 少了的、整片没跑起来的都让这一轮失败; 原来不过的测试变成 CRASH / HANG 也算退步
  (libacde `scripts/wpt` 的改动).

`--quick` 是改完之后的快查: 基线写出时一并生成 `results/wpt/linux-quick.json`, 从每个目录挑三遍都过、每遍都在 2 秒内的测试, 约 4000 个, 每个目录至少 5 个.
它只能发现「原来过的不过了」, 覆盖不全, 不能当验收. 按改动的文件挑目录试算过: 最近 150 个提交里改了引擎的 121 个, 97 个动了 `engine`、`cascade`、
`stylist`、`values`、`selectors` 这些公用的模块, 按路径挑等于全跑, 所以没做.

机器 (2026-11-23): .234 (编译也在这台)、.243、.110 (`dopame@192.168.10.110`, Dopame 系统, 没有 git / cargo, rsync 和 bun 放在用户目录, 见脚本开头).
现在的基线 (2026-11-24) 是 acss `b1f7aca`、libacde `ea88deb9`、blitz `353ab7f9`、acdev `c3f0c2a`, vello 打测试机补丁 (定点步长 1/2^20), 三台各一片、
各 8 个 worker: `css/` 加 `html/rendering` 35732 个文件, 每遍每台 13 到 17 分钟 (.243 13, .234 16, 上面在跑模糊测试; .110 16);
三遍整个文件不一样的 107 个, 只有部分子测试不一样的 70 个 (上一份 3affe24 的基线是 2187 和 89). 快查样本 4051 个.
和上一份基线比, 每处期望变化按原因 (vello 修复 / 补丁副作用 / 代码 / 时序) 列在 `results/wpt/linux-changes.md`, 原因靠同一份代码、原版 vello
编的对照跑一遍 (b1124s-1) 来分.

**reftest 的 1 像素噪声**: 同一个可执行文件、同一台机器, 约 2000 个 reftest 在过和不过之间跳, 差别几乎都是「1 到 2 个像素差 1」, 在第一行文字的一个
抗锯齿像素上, 测试页和参照页谁是 127 谁是 128 每次不一样. 原因在 vello: `path_count.wgsl` 用 `atomicAdd` 把线段排进 16×16 的块, 块里线段的顺序跟着
GPU 的调度变, `fine.wgsl` 的 `fill_path` 按这个顺序用 f32 累加覆盖率, 浮点加法不满足结合律, 末位跟着变, 正好落在取整边界上的像素就差 1. Mac (Metal)
上 100 次渲染逐字节一样, Intel Xe (Mesa) 上会变. 改成定点整数累加之后, 跳过的那 2082 个 reftest 各跑三遍:
不改 1310 个三遍不一样、每遍约 900 个不过, 改了 66 个、每遍约 70 个不过. 定点的步长有副作用: 每段先取整再相加, 同一个形状在测试页和参照页里
切成不同的段时, 可能落到取整边界的两边. 步长 1/65536 时整套里有 33 个测试原版每次过、打补丁每次差 1 个像素; 1/2^20 时 18 个, 其中 7 个是
「必须不一样」的测试, 引擎本来就没画出它们要的差别, 原版是靠噪声过的; 1/2^22、1/2^24 不比 2^20 好. 所以用 2^20 (每个像素最后的绕数
绝对值要小于 2048; i32 加法回绕, 中间和溢出不要紧).

这个改动**只用在测试机上**: libacde、acdev 不 vendor vello, 用户拿到的构建一直是 crates.io 上原样的 vello_shaders. `rigwpt.ts build` 默认把
`scripts/judge/vello/vello_shaders-<版本>-*.patch` 打到发布的 crate 上 (先按 acdev `Cargo.lock` 的 checksum 校验), 用 cargo 的命令行
`--config patch.crates-io.vello_shaders.path=…` 编进测试用的二进制, 编完查 `Cargo.lock` 确认用的是打过补丁的那份, `SOURCES` 里记一行
`vello_shaders … + rig patch …`. `--vello stock` 编原样的 vello, 用来对照发布版. 基线在 `results/wpt/linux-vello.txt` 记下它用的是哪种,
`check` 拒绝拿另一种 vello 编的结果去比. acdev 锁的 vello_shaders 升了版本而这里没有对应的补丁时, 构建直接停下: 先看上游修没修,
再把补丁移到新版本或删掉. 上游修好、版本升上去以后删掉这个目录和 `--vello`.

验证 (2026-11-23, 上面那份基线, 去掉 acss `61af497` 即 `@font-feature-values` 的校验当作故意的退步):

| 跑的 | 每台用时 (秒) | 退步的文件 | 重跑两遍后每遍都退步 | 其中差 1–2 个像素、差 1 | 其余 |
| --- | --- | --- | --- | --- | --- |
| 主线, 跳过超时 | 746 / 579 / 1091 | 268 | 26 | 24 | 2 (`white-space-intrinsic-size-005`、`containing-block-022` 差 3 个像素) |
| 去掉 `61af497`, 跳过超时 | 618 / 657 / 753 | 278 | 37 | 35 | 2, 一个是 `test_font_feature_values_parsing.html` 的 43 个子测试 |
| 主线, 快查 | 81 / 68 / 95 | 56 | 9 | 8 | 1 (`word-spacing-003`, 别的几轮也这样跳) |
| 去掉 `61af497`, 快查 | 71 / 59 / 252 | 52 | 6 | 4 | 2, 都是文字, 样本里没有那个文件, 抓不到 |

本地合成的结果在 `~/Code/dopame/_local/wptq-state/results/<标签>/` (`check.md` 是逐条的退步、少跑和进步, `retry.md` 是重跑之后的结论).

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
