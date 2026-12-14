# 验证

用户不读代码. 对不对由我们改不了的裁判说了算, 汇报的是裁判给的数字和截图, 不是对代码的描述.

## 裁判

| 裁判 | 测什么 | 给用户看的 |
| --- | --- | --- |
| **WPT** 的 `css/` (浏览器厂商写的几千个测试, 钉住提交) | 规范行为 | 通过数, 和 stylo 版运行时、Chrome 并排 |
| **Chrome** | 真实页面看起来对不对 | 同一页面左右两张截图和差异图; 每个元素逐属性比 `getComputedStyle` 的差异数 |
| **性能** | 快不快 | 样式计算的毫秒数 (blitz-dom `log-phase-times` 里 `style` 那一段; libacde 的 `perf::frame` 日志 `resolve=` 是样式、建盒、排版的总和, 不用它)、内存, 和 stylo 版运行时在同一批页面、同一台机器上比 |
| **增量 = 整页重算** | 改动之后只重算一部分, 结果对不对 | 模糊测试: 随机的改动序列, 每步比增量的结果和从头算的结果, 跑了多久、差异几次 ([stability.md](stability.md)「模糊测试」) |
| **对账** | acss 的元素表和 blitz-dom 的 DOM 是不是一致 | 宿主开 `ACSS_AUDIT` 跑 WPT 整轮的差异数 ([host-interface.md](host-interface.md)「对账和重建」) |
| **webref** (W3C 的规范数据) | 属性表对不对、全不全 | 和它不一致的条数; 它的 758 个属性 (不算 64 个旧别名) 里我们做了多少 ([data-model.md](data-model.md)「属性表」) |
| **稳定性** | 会不会崩、卡、内存涨 | 模糊测试跑了多久、崩了几次 (目标见 [stability.md](stability.md)); 同一组操作重复几万轮后的内存; 真实桌面连续跑几天的崩溃数 |

- WPT 用 libacde 的设施 (`scripts/wpt/`, 说明在 libacde `docs/dev/testing.md`): `wpt.sh run --runtime <acdev> --dirs css`. 运行时的样式只由 acss 算;
  acdev 默认编进 blitz 钉住的那个 acss 提交 (git 依赖). 测 acss 的某个提交或工作区, 编 acdev 时加
  `--config 'patch."ssh://git@github.com/Akira-TL/acss.git".acss.path="<acss 检出>"'`, 编完查 `Cargo.lock` 里 `acss` 那一条没有 `source` 行 (不是 git 来的). 测试机上 `rigwpt.ts build` 就这样编,
  见「测试机上分片跑 WPT」.
- 参照不用自己跑: WPT 钉在 wpt.fyi 四家都有结果的 `a17acfbc8a` (libacde `scripts/wpt/revision`), `wpt.sh fyi` 导入 Chrome、Firefox、Safari、Servo 的结果.
  Servo (stylo servo 模式) 是只测样式的那些测试的 stylo 基线, Firefox (stylo gecko 模式) 是 stylo 功能全开的水平. reftest 主要看排版,
  stylo 的基线用 stylo 时代 libacde CI 的 `baseline` (stylo 0.22 跑的全量, 生成期望文件时本来就跑).
- **只测样式的那批** (`scripts/judge/wpt-style.ts` 定的, 能重跑): `css/` 里路径带 parsing / inheritance / computed / cascade / selectors / variables 的
  testharness, 2340 个文件. 分母是五家出现过的子测试的并集 (53009 个), 所以各家的百分比能直接比 (`results/stage1/wpt-style.json`):

  | 谁 | 过的子测试 | 占并集 |
  | --- | --- | --- |
  | Chrome | 48468 | 91.4% |
  | Safari | 46833 | 88.3% |
  | Firefox (stylo gecko 模式) | 46422 | 87.6% |
  | Servo (stylo servo 模式) | 38886 | 73.4% |
  | **stylo 版运行时** | 15506 | **29.3%** |

  stylo 版运行时这一轮: 2338 个文件跑了 155 秒, 231 个文件没跑完 (ERROR 198、TIMEOUT 21、HANG 12).
- **同一个引擎 (stylo, servo 模式; 两边的版本没有逐一核对), 在 Servo 里 73.4%, 在 stylo 版运行时里 29.3% (只跑了一遍). 差的 44 个百分点不在样式引擎,
  在 JS 和样式引擎之间的那层** (那时的 CSSOM 是 JS 写的). Servo 过、stylo 版运行时不过的 27340 个子测试里: 11803 个是 `getComputedStyle()` 返回的对象上
  没有属性名 (`'color' in style` 是假); 6914 个是 `el.style.x = 非法值` 也收下; 3767 个是 `el.style.x` 读回来不是规范化的写法; 2014 个是整个文件出错或超时;
  1081 个是选择器和 `insertRule` 的校验; 只有 176 个是计算值本身不对; 其余 1585 个没归类. 所以这个裁判量的是「acss 加上接它的那层」:
  `el.style`、`getComputedStyle`、CSSOM 的读写都直接落到 acss 上 ([host-interface.md](host-interface.md)「样式表和 CSSOM」), 不在 JS 里再实现一遍.
- 页面集分两份: 固定的一份 (dopame 桌面和上面的应用, acdemo 的应用), 和用户挑的一份 (B 组): 写引擎时没针对它调过, 用来看没见过的页面.
  B 组怎么挑交给了我们, 现在是我们挑的 12 个公开网站 (`scripts/judge/pages-b.tsv`: 维基百科、MDN、GitHub、Hacker News、Bootstrap 示例、Tailwind、Rust、React、BBC、Vue、web.dev、Stripe),
  各种写法都有 (老式样式表、CSS-in-JS 插进去的规则、Tailwind 的工具类、设计系统的自定义属性). 用户可以换掉或加页面.
  B 组用 `freeze-web.ts` 冻结: 钉住的 Chrome 打开网址, 等一会儿, 去掉脚本, 每张样式表的原文 (CDP 的 `Page.getResourceContent`, 跨域的也拿得到,
  不在缓存里的再 `fetch`) 换成 `<style>` 放回原位, `@import` 展开, 样式表里的 `url()` 改成绝对地址, 脚本插进去的规则从 CSSOM 序列化出来;
  输出和 `freeze.ts` 一样 (`index.html`、`_types.json`、`freeze.json`), 页面集的工具直接能跑. 图片这些不存 (地址改成绝对的), 比样式用不着.
  冻结时间记在 `freeze.json`, 网站以后变了就是另一份页面, 要重冻时整组一起.

## 工具

都在 `scripts/judge/` (bun; `bun install` 一次, `acdev` 用 `bun link` 出来的那份, 即 acdev 检出的 `npm/`). 被测的运行时用 `--acdert` 给 (acdev 的可执行文件,
`target/release/acdev`), 不写死宿主的目录; `--app` 只有更老的运行时要 (含 `broker.js` 的目录, 现在的运行时自带页面文件). 结果的摘要 (JSON) 放 `results/<阶段>/`, 进 git;
截图和逐元素的原始数据留在跑的那台机器上.

| 脚本 | 做什么 |
| --- | --- |
| `wpt-style.ts` | 只测样式的那批: 从几份 WPT 结果里挑出那 2340 个文件, 按并集算各家的通过数 |
| `wpt-css.ts` | `css/` 全量: 每种测试的文件数、各状态的个数、通过的子测试; 给两个以上的标签时算哪些测试几轮结果不一样 |
| `wpt-values.ts` | 录下 WPT 测试文件对辅助函数的调用, 给下面不用宿主的裁判 |
| `freeze.ts` | 把在运行时里跑起来的 acde 应用「冻结」成静态页: 序列化 DOM (去掉脚本, 表单的值写回属性), 在页面里把样式表、图片、字体取下来按原路径存盘 |
| `freeze-web.ts` | 把公开网站冻结成同样的静态页 (B 组, 见上) |
| `chrome-diff.ts` | 和 Chrome 比. `chrome`: 用钉住的 Chrome 读每个元素的计算值、截图; `acdert`: 对同一批元素在运行时里读、截图; `compare`: 逐元素逐属性比, 出差异图 |
| `perf.ts` | 性能: 第一次加载的样式时间、改动之后的样式时间、动画页每帧的样式时间、进程内存 |
| `scoreboard.ts` | 从 `results/<阶段>/` 生成记分板页面 |
| `gate.sh` | 每一批提交前的关 (见下「每一批的关」) |
| `rigwpt.ts` | 在测试机上分片跑 WPT, 和提交进仓库的基线比 (见下) |

### 不用宿主就能跑的 WPT 裁判

`tests/` 里忽略的测试, 在开发机上几秒跑完, 不等测试机. 它们是 WPT 那些测试的移植, 不是它们本身: 期望值原样从 WPT 读, 最终的判决仍然是真的 WPT
在宿主上的结果. WPT 的 HTML 用 html5ever (只在测试里依赖, libacde 用的也是它) 读成测试用的 DOM (`tests/common/html.rs`). `WPT_DIR` 是钉住的 WPT 检出
(和 libacde 钉的是同一个提交 `a17acfbc8a`); `UA_SHEET` 是 blitz 的 UA 样式表 `packages/blitz-dom/assets/default.css` (只在跑的时候读, 不进仓库).

#### 选择器: `wpt_selectors.rs`、`wpt_selector_parsing.rs`

| 测试 | 读 WPT 的什么 | 怎么判 |
| --- | --- | --- |
| `wpt_selectors.rs` | `dom/nodes/ParentNode-querySelector-All-content.html` 和 `selectors.js` 的 `invalidSelectors`、`validSelectors` | 照 `ParentNode-querySelector-All.html` 的 JS 原样搭四种上下文 (文档、文档里的元素、游离的元素、片段; 特殊元素、克隆、`data-clone`、`#target`), 每条无效的选择器要被拒, 每条有效的在每种上下文里结果要和 `expect` 的 id 一样、顺序一样, 且不含克隆 |
| `wpt_selector_parsing.rs` | `css/` 下所有调 `test_valid_selector` / `test_valid_forgiving_selector` / `test_invalid_selector` 的文件 (76 个) | 参数是字面量的那些 (618 处; 76 处是变量或拼出来的, 跳过并报数): 无效的要被拒; 有效的要能解析、`selectorText` 等于期望 (或在期望的几个里)、再解析一遍不变. 这个辅助函数还查 `CSS.supports(selector(…))`, 这一项不判 |

跑法: `WPT_DIR=<WPT 检出> cargo test --test wpt_selectors -- --ignored --nocapture` (另一个换成 `--test wpt_selector_parsing`).
宿主要给的状态位 (`:link` 只给有 `href` 的 `a` / `area`, `:checked`、`:disabled` / `:enabled` 照 HTML 的规则) 由测试里的宿主算, 这一层是我们写的, 出错时先查它.

2026-11-18 的数: `wpt_selectors` 34 条无效的全拒, 793 个有效用例全对 (同一个文件在 stylo 版运行时的 WPT 里整体超时). `wpt_selector_parsing` 546 / 618;
剩下的 72 处: 试验中的 (`*.tentative.html`: `:has-slotted` 19、`.foo-*` 23) 42 处; 滚动按钮、分栏、`::checkmark` 这几个新伪元素后面能跟什么 22 处;
`::part()` 后的媒体 / WebVTT / XR 状态类 8 处.

#### 解析: `wpt_values.rs`

读的是 `css/`、`svg/` 和 `scroll-animations/` 下所有调 `test_valid_value` / `test_invalid_value` / `test_shorthand_value` / `fuzzy_test_valid_color` 这些辅助函数的文件. 照辅助函数的 JS 原样做:
在一个声明块上 `set_property` 再读回来, 有效的要等于期望 (颜色的模糊比较照 `color-testcommon.js`: 数字差在 epsilon 内、去掉数字后的文字相同) 并且读回的再写一遍不变;
无效的读回要是空串; 简写要把每个长写设成期望的值、且不碰别的长写.

跑法: 先录调用 `bun scripts/judge/wpt-values.ts <WPT 检出> target/judge/wpt-values.json`, 再
`WPT_VALUES=target/judge/wpt-values.json cargo test --test wpt_values -- --ignored --nocapture` (加 `WPT_VALUES_SUMMARY=<文件>` 写摘要, `WPT_VALUES_CALLS=<文件>` 一行一个调用).

录调用的脚本在 node 的 `vm` 里跑每个测试文件的脚本 (内联的和 `src` 引的, 除了 testharness 和被替换的几个 `*-testcommon.js`; 被替换的按解析后的路径认,
`src` 写成相对路径 `../../support/…` 的也算), DOM、`CSS`、`getComputedStyle` 是什么都答应的空壳, 辅助函数换成只记参数的版本.
所以循环、模板字符串、数组表驱动的调用都录得到 (字面量提取只能拿到约三分之一). 算的、继承的 (`test_computed_value`、`assert_inherited` …) 也录了, 由下面的计算值裁判判.
「判了」只算表里有的属性的解析类调用; 计算值类、表里没有的属性、自定义比较、值不是字符串的各进「不判」的一个桶, 单独计数.

现在的数 (`results/stage3/wpt-values.json`, `gate.sh accept` 时更新): 录到 45596 次调用, 判了 29418, 过 29165. 没过的按功能: `color-layers()` 153、相对颜色 17、
`display: grid-lanes` (试验中) 9、其余 74 (其中 25 个是 `view-timeline` 简写带 inset, 见 [data-model.md](data-model.md)). 不判: 计算值类的调用 16874 (归下一个裁判)、表里没有的属性 752 (多半是试验中的 `animation-trigger`、`timeline-trigger-*`)、脚本出错的文件 1 个.

#### 计算值: `wpt_computed.rs`

用同一份录下来的调用里算计算值的那些 (`test_computed_value`、`fuzzy_test_computed_color`、`assert_inherited` / `assert_not_inherited` …). 每个测试文件用 html5ever 读成 DOM,
文件里的 `<style>`、`<link rel=stylesheet>` (从 WPT 检出读) 和 `style` 属性喂给 acss, UA 样式表用 `UA_SHEET`; 然后照辅助函数的 JS 做: `CSS.supports` 要真、设内联样式、
读计算值、和期望比 (颜色模糊比较)、读回的值再设一遍还得一样; 继承的照 `#container` / `#target` 的那几步.

跑法:

```
WPT_VALUES=target/judge/wpt-values.json WPT_DIR=<WPT 检出> UA_SHEET=<blitz 的 packages/blitz-dom/assets/default.css> \
  cargo test --release --test wpt_computed -- --ignored --nocapture
```

(加 `WPT_COMPUTED_SUMMARY=<文件>` 写摘要, `WPT_COMPUTED_CALLS=<文件>` 让裁判写出每次调用的结果.)

不判、单独计数的: 表里没有的属性; `getComputedStyle` 给的是排版后的值的属性 (属性表里 `resolved = "layout"`, 如 `width`、`margin-*`); 期望值是页面运行时读出来而重放不了的
(能重放的单独计数, 见下「期望值是测试运行时读出来的」); 自定义比较函数; 伪元素. 录调用的脚本同时按顺序记下测试之外对 DOM 的写 (设 style、`setAttribute`…):
按 id 找到元素再改样式的那些照样重放, 重放不了的 (比如 `createElement`) 之后的调用归入「脚本改了 DOM」, 不判.

现在的数 (`results/stage3/wpt-computed.json`): 录到 16874 次, 判了 14749, 过 14599. 不判: 要排版的解析值 775、脚本改了 DOM 317、表里没有的属性 337、别的辅助函数 24、
期望里运行时读的值要排版 7、重放找不到元素 2.

文件名带 `.sub.` 的测试, wptserve 发出去之前会把 `{{host}}`、`{{hosts[][]}}`、`{{ports[http][0]}}` 这类模板换成它的默认值 (`web-platform.test`、8000);
录制照样替换 (`wpt-values.ts` 的 `SUBSTITUTIONS`), 计算值裁判给每页的基地址也是 wptserve 发它的网址 (`http://web-platform.test:8000/<路径>`).
不替换的话期望值里留着字面的 `{{host}}`, 而 acss 不解析网址时原样输出, 两边碰巧相等, 比的就不是真的网址.

**期望值是测试运行时读出来的**: 有的测试用 `getComputedStyle` 拿浏览器自己的结果拼期望值, 比如 `gradient-interpolation-method-computed.html` 把色标先设到
`#computedStyleTarget` 上再读回它的 `color`, `border-width-computed.html` 读一个参照元素的 `thin` / `medium` / `thick`. 裁判照测试的做法重放:

- 录制: `getComputedStyle(元素)` 的每次读属性 (下标或 `getPropertyValue`) 给脚本一段占位文字 (U+E000、读的编号、U+E001), 字符串拼接、`join`、模板字符串都带得走;
  同时记下这次读 (`reads`: 哪个元素、哪个属性、伪元素参数、发生在第几次调用之前、之前已有几次对 DOM 的写). 只留被某次调用的参数用到的读.
- 裁判: 重放到同一位置 (同样多的写之后、同一次调用之前) 时, 对同一个元素用 acss 读同一个属性, 把值填回占位处, 再照常比. 也就是浏览器里这个测试做的事:
  这一段期望是引擎自己的输出, 其余部分 (渐变的写法、插值方式、关键字) 还是测试写死的.
- 这类调用**单独计数** (报告里「counted apart」一段, 摘要里 `expected_from_engine_reads`, 按文件给过 / 判的数), 不进「判了 / 过了」的总数,
  因为期望里有一段是 acss 自己算的, 那一段的对错由别的测试管 (颜色的计算值等).
- 填不回去的一律不判, 各有各的桶, 不会算过: 元素重放找不到 (不是按 id 找的, 比如 `getElementsByTagName(...)[0]`、`createElement`)、属性不在表里、
  要排版后的值 (`width`)、伪元素、之前有重放不了的写、占位文字被脚本拆开过 (`split`、`slice` 之后对不上).
- 现在单独计数的判了 996 项, 过 995 (渐变那个文件 932 / 932). 没过的 1 项是 `system-color-consistency.html` 深色下 `LinkText` 算出 `rgb(158, 158, 255)`,
  而 `<a>` 元素自己的颜色读出来是 `rgb(0, 0, 238)` (UA 样式表里链接的颜色没跟着 `color-scheme` 变), 是真的不一致, 待查.
  `font-computed.html` 的参照元素是 `createElement` 出来的, 归「脚本改了 DOM」, 不判.

#### 插值: `wpt_interpolation.rs`

读的是 `css/` 下所有调 `interpolation-testcommon.js` 的 `test_interpolation`、`test_no_interpolation`、`test_not_animatable`、`test_composition` 的文件.
录调用用同一个脚本加 `interpolation` 参数. 录的环境里 `innerWidth` / `innerHeight` 是 800 × 600, 和裁判用的 `Device::default()` 一样, 也是 wptrunner 的视口
(`width-interpolation.html` 的期望由 `innerWidth` 算); `neutralKeyframe` 录成 `{"neutral": true}`. 跑法:

```
bun scripts/judge/wpt-values.ts <WPT 检出> target/judge/wpt-interpolation.json interpolation
WPT_INTERPOLATION=target/judge/wpt-interpolation.json WPT_DIR=<WPT 检出> UA_SHEET=<同上> \
  cargo test --release --test wpt_interpolation -- --ignored --nocapture
```

(`WPT_INTERPOLATION_SUMMARY=<文件>` 写摘要, `WPT_INTERPOLATION_CALLS=<文件>` 一行一条子测试, 子测试名照 WPT 的写法.)

- 计数的单位是子测试, 和浏览器里一样: 一次调用 × 每种做法 × 每个期望点 × 期望里的每个属性. 做法照 `interpolation-testcommon.js` 展开: `test_interpolation` 四种
  (过渡、`transition: all` 的过渡、CSS 动画、Web Animations), 另两个不插值的再加两种 `allow-discrete` 的过渡共六种, `test_composition` 两种 (CSS 动画、Web Animations);
  `method`、`target_names` 只留点名的, `transition: all` 的两种跳过自定义属性, Web Animations 跳过空串的起止值, `options[做法名]` 换掉显式的期望, 期望里 `option` 优先于 `expect`.
  不插值的期望照 `expectFlip`: 动画、Web Animations 和 `allow-discrete` 的过渡在 0.5 翻, 普通过渡一直是终值; 不能动画的: 动画保持 `underlying`, 过渡一直是终值.
- 一个文件一份 DOM: 照 `createTargetContainer` 在 `body` 下建 `div > div > div`, 里面一个空 `div` 和两个 `.container` (有 `#target-template` 就把模板内容克隆进去,
  `.target` 加上 `actual` / `expected`, 它的父元素加 `.parent`), 每条子测试之后把两个目标的内联样式还原. 期望值是 acss 自己算的: 在 `expected` 目标上设
  `属性: 期望`, 读计算值 (中性关键帧不设), 和浏览器里一样. 比较前两边都过一遍 `normalizeValue` 的移植 (数保留两位、照 `toFixed` 四舍五入、`-0` 写成 `0`,
  记号之间加空格, 网址只留最后一段), 单元测试 `normalize_matches_wpt` 里数和记号的期望是拿原版 JS (bun) 跑出来的, 网址那一条是照 `sanitizeUrls` 手推的
  (它要浏览器的 `<a>` 解析网址).
- 判: `CSS.supports` 对起止值和 `underlying` 都要真 (假的算失败, 不算不判), 然后取实际值 (下面「三种做法怎么取值」); 取不到算失败 (原因「acss gave no value」).
  这个裁判也在 `gate.sh` 里, 逐条子测试和基线比 (`target/judge/interpolation-calls.base`), 摘要在 `results/stage5/`.
- 不判、单独计数 (以子测试计): 表里没有的属性、矩阵要看盒子大小的 `transform` (见下一条)、自定义比较函数、期望里有运行时从页面读出的值、
  调用之前脚本改过页面 (这里不重放). 有脚本错误的文件另报个数.
- 属性表里 `resolved = "layout"` 的属性: 浏览器里两边都是同一个结构里的目标上 `getComputedStyle` 读出的解析值, 解析值由计算值和盒子决定, 两个目标的盒子一样,
  所以**计算值一样, 浏览器里解析值也一样**, 判过是可靠的. 计算值不一样时分三种 (`resolved()`):
  - `min-*` / `max-*` (8 个) 在 CSSOM「Resolved Values」里不是特例, 浏览器读出的就是计算值, 照常判.
  - `transform` 的解析值是排进盒子后的矩阵: 两边的计算值 (`ComputedTransform`, 实际值从 `Engine::sample_animation_style` 拿, 不经过字符串:
    矩阵插值的中间值写成字符串时百分比按 0×0 的盒子算) 一样就算过; 否则两边各用 `to_matrix(宽, 高)` 化成矩阵, 换三个盒子大小 (0×0、100×0、0×100)
    矩阵都不变的才和盒子无关 (没有百分比), 照浏览器 `getComputedStyle` 的写法写成 `matrix(…)` (二维的) 或 `matrix3d(…)`、`none`, 两边过 `normalizeValue` 比字符串,
    和 WPT 默认的比较 (`assert_equals(normalizeValue(actual), normalizeValue(expected))`, 数保留两位) 是同一个; 有一边和盒子有关时, 两边都没有矩阵插值的中间值、
    写出来的字符串归一后一样的算过, 否则不判、单独计数 (「transforms differ and their matrices depend on the box size」).
  - 其余的 (`width` / `height` 和逻辑尺寸、`margin-*`、`padding-*`、`top` 这些、`transform-origin`、`perspective-origin`、`grid-template-*`) 解析值是用的值:
    两边都只是 px 数 (`layout_free`) 时计算值不一样就是用的值不一样, 算失败. 尺寸属性上的 `calc-size()` 也算「只是 px」, 如果它的用的值和基准、百分比基准都无关
    (`used_text`: 计算式和基准里有数学函数 (`round()`、`mod()` 这些) 的一律要排版; 没有数学函数时计算式对基准尺寸 s 和百分比基准 b 是仿射的 c₀ + c₁·s + c₂·b,
    用 `CalcSize::resolve` 在三点上求出系数, 第四点验证仿射; c₁、c₂ 都是 0 时用的值是 max(0, c₀), 三个都不大于 0 时恒为 0 (尺寸夹到不小于 0), 别的要排版).
    有一边带百分比、关键字 (`auto`、`max-content`)、`fr`、`calc-size()`、`repeat()` 时, WPT 的期望常写成排好后的 px (`width: 10px → 100%` 在 0.3 处期望 `37px`,
    父元素宽 100px; `calc-size(auto, size * 2)` 期望 `400px`), 不排版定不了, 不判、单独计数 (「computed values differ where only the laid-out used values could be compared」):
    acss 只管样式, 不管排版, 这些不打分. 判过的那些两边计算值一样, 所以这一条不会让判过的变成不判.
- 过渡的终值是中性关键帧时: `interpolation-testcommon.js` 先把起值设成内联、读一次 (变化前的样式), 再 `setProperty(属性, '')` 把内联清掉,
  变化后的样式是没有内联值的样式. 所以这种过渡裁判不设内联, 起值作为关键帧给 acss: 关键帧的值在动画层 (作者普通声明之上、`!important` 之下),
  在层叠里赢的地方和内联的起值一样, 起值就是浏览器里的变化前样式, 中性的终值是浏览器里的变化后样式. 两头都照 WPT 的步骤算, 期望不变.
- 自检 `WPT_INTERPOLATION_SELF_CHECK=1`: 只对 `test_interpolation` 的进度 0 和 1, 把起值 / 终值直接设成内联样式读回来, 和期望比; 只打一行数和不一样的例子,
  不进判的总数 (`WPT_INTERPOLATION_SELF_CHECK_SHOW=<条数>` 打出更多的例子). 用来证明期望那一侧和比较是通的 (实际值全失败时看不出裁判坏没坏). 采样在自检之前做,
  自检不影响判的结果. 不一样的是插值的结果本来就和起止值的写法不同, 不是错 (2026-11-19 是 6268 / 7199 一样, 不一样的 931 条按属性分组抽看过):
  `offset-path` (插值后 `path()` 写成绝对命令)、初始值插值时变成函数形式 (`filter: none` → `hue-rotate(0deg)`、`box-shadow`、`translate: none` → `0px`)、
  长度和百分比混着插值写成 `calc(0% + …)` (`clip-path`、`background-position`、`text-underline-offset`、`border-image-width`、`shape-outside`)、`rotate` 的轴归一、
  颜色在 `oklab` 里插值、列表补齐到同样长 (`background-size`、`repeat()` 展开)、`display` 的过渡在 0 处已是终值.

**三种做法怎么取值**:

- 「CSS Animations」照 `interpolation-testcommon.js` 在浏览器里的做法: 加一张只有 `@keyframes animationN { from {…} to {…} }` 的表
  (合成的调用每个关键帧带 `animation-composition`), 在目标上设内联 `animation-name`、`animation-duration: 100s`、`animation-delay: -50s` 和同样算出来的缓动
  (`createEasing`: 0 → `steps(1, end)`, 1 → `steps(1, start)`, 0.5 → `linear`, 其余 `cubic-bezier(0, b, 1, b)`), 读计算值, 再删表.
  走的是引擎的时钟、`@keyframes`、时间模型和缓动. 外推的整数 / 宽度要在 0.5 处给出正好的 −0.5, 所以 `cubic-bezier()` 的参数照原文按 `f64` 读.
- 「CSS Transitions」的四种同样照浏览器里的做法: 内联设起值、读一次计算值 (相当于 `getComputedStyle` 冲一次样式)、内联设 `transition-duration: 100s`、
  `transition-delay: -50s`、缓动、`transition-property` (属性或 `all`)、需要时 `transition-behavior: allow-discrete`, 再设终值 (中性的就清掉), 读计算值.
  走的是引擎的过渡 (改前改后的样式、开始、`display` 的特别规矩).
- Web Animations 和自定义属性的 CSS 动画、过渡走采样的入口:

```
Engine::sample_animation(&mut self, host: &impl Host, node: NodeId, sample: &Sample, read: &str) -> Option<String>
Engine::sample_animation_style(&mut self, host: &impl Host, node: NodeId, sample: &Sample) -> Option<Arc<ComputedStyle>>   (同一次采样的整个样式)
Sample { property, from: Keyframe, from_composite: Composite, to: Keyframe, to_composite: Composite, driver: Driver, progress: f64 }
Keyframe = Neutral | Value(字符串)        Composite = Replace | Add | Accumulate
Driver = CssAnimation | WebAnimation | CssTransition { all: bool, allow_discrete: bool }
```

在 `node` 现在的基础样式上 (裁判已照 WPT 设好: 过渡设起值 (终值是中性关键帧时不设, 见上), 不能动画和合成的设 `underlying`) 采样这一个效果在 `progress` 处的值,
返回 `read` (长写或简写) 的计算值, 不留状态. 做法的规矩 (0.5 处翻、过渡对不能插值的不开始、动画不碰不能动画的属性、`add` / `accumulate`) 都归 acss 管,
裁判不替它把「离散」翻成起值或终值, 否则判的是裁判自己. 起止值用字符串, 因为关键帧要对着基础样式算 (`em`、`var()`、`inherit`), 属性常是简写, 期望还可能是别的属性.
真正的动画 (时钟、`@keyframes`、过渡的开始和取消、事件, 见 [incremental.md](incremental.md)「动画和过渡」) 由同一套插值做, 另由 `css/css-animations`、
`css/css-transitions` 的整轮 WPT 判 (下面「动画和过渡在运行时里」).

现在的数 (`results/stage5/wpt-interpolation.json`, WPT `a17acfbc8a`): 336 个文件 2432 次调用, 展开成 57646 条子测试. 判了 53986 条, 过 53662;
没过的: 采样的值和期望不一样 300、`CSS.supports` 对起止值或 `underlying` 是假 24. 不判: 要排版才能比 1522、运行时读值 588、脚本先改了页面 570、属性不在表里 512、
自定义比较 464、和盒子有关的 `transform` 4. 有脚本错误的 3 个文件引用了不存在的 `../interpolation/resources/interpolation-test.js`.

#### `@property` 的语法: `wpt_registered.rs`

读 `css/css-properties-values-api/register-property-syntax-parsing.html` 和 `register-property-sign-mixed-lengths.html` 里参数是字面量的
`assert_valid(语法, 初始值)` / `assert_invalid(…)`, 用 acss 的 `Registration::new` 注册, 能不能注册要和期望一样. 跑法 `WPT_DIR=<WPT 检出> cargo test --test wpt_registered -- --ignored --nocapture`.

#### 查差异的工具: `page_dump.rs`

不是裁判: 用同一套读页面的办法 (`tests/common/html.rs` 的 `load_wpt_page`) 读几个 WPT 文件, 打出每个元素几个属性的计算值, 用来在开发机上复现运行时里
(WPT、和 Chrome 比) 看到的差异: `WPT_DIR=… UA_SHEET=… PAGES="css/a.html css/b.html" PROPS=color,background-color cargo test --test page_dump -- --ignored --nocapture`.
不跑脚本, 所以靠脚本改 DOM 的测试复现不了.

### 每一批的关

`scripts/judge/gate.sh check`, 加属性、改解析或层叠的每个提交之前跑: `cargo fmt --all --check`、`cargo clippy --all-targets`、`cargo test`, 再把三个 WPT 裁判
逐个调用的结果 (`WPT_VALUES_CALLS`、`WPT_COMPUTED_CALLS`、`WPT_INTERPOLATION_CALLS` 写出来的文件, 一行一个调用或子测试) 和上次认可的基线 (`target/judge/*-calls.base`) 比:
有调用从过变成不过、或者原来过的调用不见了, 就退出 1 并列出来. 总数涨了但有回退的也不放行.

`check` 过了以后 `gate.sh accept` 把这次的结果记成基线, 并把三份摘要拷进 `results/stage3/wpt-values.json`、`wpt-computed.json` 和 `results/stage5/wpt-interpolation.json`,
摘要和这一批一起提交. 基线在 `target/` 里, 不进 git; 换机器或删了 `target/` 就在上一个提交上先跑一遍 `check` 再 `accept`.
它要 `WPT_DIR` (默认见脚本开头)、`UA_SHEET` (默认 `target/judge/default.css`, 先把 blitz 的 `default.css` 拷过去) 和两份录下来的调用
(`target/judge/wpt-values.json`、`target/judge/wpt-interpolation.json`, 录法见上).

### 动画和过渡在运行时里

阶段 5 的线: 宿主里整轮跑 `css/css-animations`、`css/css-transitions`, 过的子测试不低于 stylo 版运行时. stylo 版是 580 / 1908 (3 遍一样).
acss 最近一次在运行时里量的 (2026-11-21, acss 0.0.9 候选加 `text-decoration-inset: auto` 插值的修正, 测试机 A / 测试机 C, 3 遍) 是 635 / 1939; 比 stylo 版还少过的只有
`animation-iteration-event-001.html` 1 条 (事件到没到看墙上时间: 8 个 worker 时不过, 3 个 worker 时过). 读这两个目录的数要知道:

- `css-transitions/properties-value-inherit-003.html` 等 `transitionend` 的 31 条是碰巧过的 (两个引擎各重跑几遍都只偶尔过), 比较时去掉.
  推测原因: 测试靠 `document.getAnimations()` 把 CSS 过渡拨到结尾, libacde 的 `getAnimations()` 不含 CSS 动画和过渡, 事件到没到全看墙上时间; 没逐条核对.
- libacde 在一个任务里不让动画时钟走 (HTML 的文档时间线只在「更新渲染」时前进). 否则 `getComputedStyle` 每次冲刷拿墙上时间重算,
  同一个任务里先起的动画读的时候多走了几十毫秒 (读到 `19.01px` 这种).
- 缓动只剩 6 位有效数字的测试 (`cubic-bezier(0, 1.8333333333333333, 1, …)`) 在 1.5 处要正好: `animation` / `transition` 简写直接用解析出来的值, 不写回文字再按长写解析.

### WPT 和浏览器对不上时

先查三家浏览器在钉住的那个 WPT 提交上这条子测试的结果: `https://wpt.fyi/api/runs?sha=a17acfbc8a&products=chrome,firefox,safari` 给每家的 `results_url`,
把结尾的 `-summary_v2.json.gz` 换成 `/<测试路径>` 就是那个测试逐条子测试的 JSON (状态和失败信息). 三家都不过的期望是测试自己的问题: 我们照浏览器做,
这几条在裁判里留作失败, 在 [data-model.md](data-model.md) 对应那一批里写明 (现在有: `transform-valid.html` 的 10 条小写函数名).

### 和 Chrome 比

- 页面是一个目录 (冻结出来的, 或者手写的 `index.html`). 同一份文件由同一个静态服务器 (`serve.ts`) 发给两边: Chrome 直接连, 运行时里是一个应用的后端
  (和 WPT 的跑法一样). 冻结的页面没有脚本, 两边拿到的 DOM 和 CSS 相同, 差异只来自引擎.
- Chrome 钉在 Chrome for Testing `157.0.8103.78` (`--chrome` 给可执行文件, 结果里记着版本), 和运行时在同一台机器上跑 (字体一样), 用原始的 CDP 驱动 (`chrome.ts`),
  视口和设备像素比两边相同. 启动参数里的 `--password-store=basic` 不能去掉: Linux 上 Chrome 读 cookie 之前要问系统密钥环, 在没有桌面会话的机器上一直等不到回答,
  每个请求都卡住 (`Page.navigate` 不返回). CDP 的每次调用都有时限, 卡住会报是哪一个调用.
- 属性表从 Chrome 来 (`chrome-properties.json`, 它的 `getComputedStyle` 枚举出的 480 个, 不含自定义属性), 两边都用 `getPropertyValue(名字)` 读, 不枚举运行时的对象.
  `::before` / `::after` 以 Chrome 说有内容的为准.
- 字符串原样比, 不做归一化. 不一样的再分两种: 运行时读不出值 (`null` 或空串, 多半是它根本没有这个属性) 和两边都有值但不一样.
  按属性名分三类分开报: 样式 (headline)、受排版影响的 (`width`、`margin-*`、`top`、`transform` 这些读出来是排版后的实际值, 差异多半来自 taffy 和字体,
  名单在 `chrome-diff.ts` 的 `LAYOUT`)、带厂商前缀的.
- 元素按文档顺序配对. 两边的元素个数或者某个位置的标签、id、class 不一样, 这一页记「结构不一样」, 不比属性.
- 每次先跑探针页 (`probe/`, 答案已知的 16 项): Chrome 不全过说明工具坏了, 直接停; 运行时的通过数写进结果, 用来证明读回来的是真值.
- 截图用 driver 的 `Png.diff` 比, 输出「Chrome、运行时、差异」三联图.
- `compare` 写两份: `summary.json` (总数、每页的数、每个属性的次数; 进 `results/<阶段>/chrome-diff.json`) 和 `pages.json` (每页每个属性的例子, 留在跑的那台机器上).

冻结丢掉的东西 (`freeze.json` 里记着每页的情况): 脚本插进去的规则 (`insertRule`、`adoptedStyleSheets`, CSS-in-JS 的生产模式), `<canvas>` 和 `<iframe>` 的内容,
别的源上的资源, hover / focus 这类状态.

### 性能

- 要用带 `phase-times` 特性的运行时 (acdev 里 `cargo build --release -p acdev --features libacde/phase-times`; stylo 版运行时的源码里是 `acdert/phase-times`),
  它每次重算往 stdout 打一行 `Resolve(文档): … (style: …, …)`.
- `perf.ts` 在一次操作前后各记一下日志的位置, 把中间那些行的 `style` 加起来除以操作数. 同样的样本另记一列「整次 resolve」(每行开头的总时间: 样式、损伤、构建、排版、绘制树…):
  acss 在 style 阶段里就把计算值转成排版要的结构 (blitz 的 `acss_take_damage`), stylo 是排版时现读, 所以只比 style 一列对 acss 不利, 两列都报.
- 这个计时器 10 以上只打两位有效数字, 所以单个数最多有 5% 的取整误差.
- 进程内存在 Linux 上读 `/proc/<pid>/status` 的 `VmRSS` 和 `RssAnon` (私有的那部分), 在 macOS 上是 `ps` 的 RSS 和 `vmmap --summary` 的 `Physical footprint`
  (私有的脏页加压缩的, 和 `RssAnon` 对应的那个); 两种系统的数不能互相比, 只和同一台机器上的另一个引擎比.
- 合成页 (5000 个元素 1500 条规则、300 个动画元素) 由脚本用固定的种子生成, 每次一样.
- 汇报写中位数、最小和最大, 加机器和当时的负载. 中途失败时脚本报是哪次启动的哪一项, 带运行时日志的最后 40 行.

### stylo 版运行时

stylo 对照用的是 stylo 时代的运行时. 阶段 1 的基线是 libacde `352c012` (blitz `96e852f`、acdebin-dbg `0a0ac4c6`, stylo 0.22 servo 模式, release),
删 `web/` 之前最后一个能编的版本; 它的 WPT、Chrome、性能的摘要在 `results/stage1/`.

现在 blitz 里没有 stylo, 要重新量 stylo 就编 stylo 时代的源码: `rigwpt.ts build --libacde <stylo 时代的 libacde 检出> --acss none --tree <名> --acdev <同期的提交>`
(`--acss none` 不打 acss 的路径补丁, `--tree` 让它有自己的源码和 cargo 目录). 老的 acdev 锁的 vello_shaders 版本可能没有测试机补丁, 那就加 `--vello stock`,
并用同样是原版 vello 的基线 (`--baseline`) 比. 量性能时同样要带 `phase-times` 特性.

### 测试机上分片跑 WPT (`rigwpt.ts`)

宿主里整轮跑 `css/` 一台机器 8 个 worker 约 40 分钟 (35222 个文件); 其中约 600 个每轮都超时的文件 (1.7%) 占了 39% 的时间, 每个白等约 10 秒.
一次判断要是跑候选和参照两轮, 再加不稳的重跑, 一个问题要一两个小时. `scripts/judge/rigwpt.ts` (用法在脚本开头) 这样省:

- **基线代替参照**: 主线那一版整轮跑三遍 (`--full`), `rigwpt.ts baseline L1 L2 L3` 合成期望文件 (libacde 的 `expectations.ts`, 三遍不一样的标不稳),
  放 `results/wpt/linux/`, 进 git. 之后每次只跑候选那一版, 和期望文件比, 不再跑参照.
- **分片**: 一台机器编译 (`build`: acdev + libacde + 给定的 acss 提交 (`--acss`) 或工作区 (`--acss-dir`), 用 `--config patch.ac.acss.path` 编进去, 编完查 `Cargo.lock`;
  `--acss none` 用 libacde 的 blitz 写的那个 acss 版本; `--tree` 放别的 libacde 版本), 可执行文件拷到其他机器并核对 sha256; 每台跑一片, 结果收回 Mac 合成一轮.
  一个测试在哪一片只看它所在的目录 (libacde `run.ts`), 片和机器按 `--hosts` 的顺序钉住, 所以不管怎么挑测试, 同一个测试总在同一台机器上跑;
  基线用哪个机器列表跑的, 比的时候就用同一个.
- **机器自己排队**: 每台机器上我们的运行和编译拿同一把锁 (`~/acde-test/wptq/run.flock`); 机器上已经有别的 `LOCK-*` (性能测量、别的测试台) 或显卡不在时等着,
  等满 `--wait-locks` (默认 120 分钟) 就放弃. 所以任务可以一起交, 哪台空了哪台先跑, 不用在 Mac 上排成一串等最慢的那台.
- **日常跳过已知超时**: 不加 `--full` 时, 基线里记成 TIMEOUT / NOLOAD / HANG 的文件不跑. 验收和写基线都用 `--full`.
- **退步再跑两遍**: 退步的测试在跑它的那台机器上再跑 (`--retries`, 默认 2), 每遍都退步的才算退步, 有一遍好了的列成不稳 (`retry.md`); 判的标准不变,
  每遍都和同一份期望文件比, 没跑出结果的仍算退步. 只差 1–2 个像素、差 1 的单列一节 (原因见下「reftest 的 1 像素噪声」), 仍算退步.
- **少跑就是失败**: `run.ts` 每轮写 `selected.json` (该有结果的测试), 少了的、整片没跑起来的都让这一轮失败; 原来不过的测试变成 CRASH / HANG 也算退步.
- 每轮的标签 (`--label`) 必须是新的; 合成的结果在 `--state` 目录 (默认见脚本) 的 `results/<标签>/` 下 (`check.md` 是逐条的退步、少跑和进步, `retry.md` 是重跑之后的结论).

`--quick` 是改完之后的快查 (和 `--full` 互斥): 基线写出时一并生成 `results/wpt/linux-quick.json`, 从每个目录挑三遍都过、每遍都在 2 秒内的测试,
约 4000 个, 每个目录至少 5 个. 它只能发现「原来过的不过了」, 覆盖不全, 不能当验收. 不按改动的文件挑目录: 改引擎的提交大多 (试算过 121 个里 97 个)
动 `engine`、`cascade`、`stylist`、`values`、`selectors` 这些公用的模块, 按路径挑等于全跑.

机器: 测试机 A (编译也在这台)、B、C (C 是 Dopame 系统, 没有 git / cargo, rsync 和 bun 放在用户目录, 见脚本开头).
现在的基线是 acss `b1f7aca`、libacde `ea88deb9`、blitz `353ab7f9`、acdev `c3f0c2a`, vello 打测试机补丁 (定点步长 1/2^20), 三台各一片、各 8 个 worker:
`css/` 加 `html/rendering` 35732 个文件, 每遍每台 13 到 17 分钟; 三遍整个文件不一样的 107 个, 只有部分子测试不一样的 70 个. 快查样本 4051 个.
和上一份基线比, 每处期望变化按原因 (vello 修复 / 补丁副作用 / 代码 / 时序) 列在 `results/wpt/linux-changes.md`; 原因靠同一份代码、原版 vello 编的对照跑一遍来分.
换基线时同样逐条列出每处期望变化.

这套做法的验证 (2026-11-23, 在上一份基线上: acss `3affe24`、libacde `732f1538`、原版 vello, 所以 1 像素噪声还在;
去掉 acss `61af497` 即 `@font-feature-values` 的校验当作故意的退步):

| 跑的 | 每台用时 (秒) | 退步的文件 | 重跑两遍后每遍都退步 | 其中差 1–2 个像素、差 1 | 其余 |
| --- | --- | --- | --- | --- | --- |
| 主线, 跳过超时 | 746 / 579 / 1091 | 268 | 26 | 24 | 2 (`white-space-intrinsic-size-005`、`containing-block-022` 差 3 个像素) |
| 去掉 `61af497`, 跳过超时 | 618 / 657 / 753 | 278 | 37 | 35 | 2, 一个是 `test_font_feature_values_parsing.html` 的 43 个子测试 |
| 主线, 快查 | 81 / 68 / 95 | 56 | 9 | 8 | 1 (`word-spacing-003`, 别的几轮也这样跳) |
| 去掉 `61af497`, 快查 | 71 / 59 / 252 | 52 | 6 | 4 | 2, 都是文字, 样本里没有那个文件, 抓不到 |

**reftest 的 1 像素噪声**: 同一个可执行文件、同一台机器, 原版 vello 下约 2000 个 reftest 在过和不过之间跳, 差别几乎都是「1 到 2 个像素差 1」,
在第一行文字的一个抗锯齿像素上, 测试页和参照页谁是 127 谁是 128 每次不一样. 原因在 vello: `path_count.wgsl` 用 `atomicAdd` 把线段排进 16×16 的块,
块里线段的顺序跟着 GPU 的调度变, `fine.wgsl` 的 `fill_path` 按这个顺序用 f32 累加覆盖率, 浮点加法不满足结合律, 末位跟着变, 正好落在取整边界上的像素就差 1.
Mac (Metal) 上 100 次渲染逐字节一样, Intel Xe (Mesa) 上会变. 改成定点整数累加之后, 那 2082 个跳的 reftest 各跑三遍: 不改 1310 个三遍不一样、每遍约 900 个不过,
改了 66 个、每遍约 70 个不过. 定点的步长有副作用: 每段先取整再相加, 同一个形状在测试页和参照页里切成不同的段时, 可能落到取整边界的两边.
步长 1/65536 时整套里有 33 个测试原版每次过、打补丁每次差 1 个像素; 1/2^20 时 18 个, 其中 7 个是「必须不一样」的测试, 引擎本来就没画出它们要的差别,
原版是靠噪声过的; 1/2^22、1/2^24 不比 2^20 好. 所以用 2^20 (每个像素最后的绕数绝对值要小于 2048; i32 加法回绕, 中间和溢出不要紧).

这个改动**只用在测试机上**: libacde、acdev 不 vendor vello, 用户拿到的构建一直是 crates.io 上原样的 vello_shaders. `rigwpt.ts build` 默认把
`scripts/judge/vello/vello_shaders-<版本>-*.patch` 打到发布的 crate 上 (先按 acdev `Cargo.lock` 的 checksum 校验), 用 cargo 的命令行
`--config patch.crates-io.vello_shaders.path=…` 编进测试用的二进制, 编完查 `Cargo.lock` 确认用的是打过补丁的那份, `SOURCES` 里记一行
`vello_shaders … + rig patch …`. `--vello stock` 编原样的 vello, 用来对照发布版. 基线在 `results/wpt/linux-vello.txt` 记下它用的是哪种,
`run` 和 `check` 都拒绝拿另一种 vello 编的结果去比. acdev 锁的 vello_shaders 升了版本而这里没有对应的补丁时, 构建直接停下: 先看上游修没修,
再把补丁移到新版本或删掉. 上游修好、版本升上去以后删掉这个目录和 `--vello`.

## 防糊弄

- 期望文件、跳过列表、页面集的每处改动, 在提交正文和汇报里逐条列出. 「跳过 / 预期失败」的总数只降不升, 要升先问用户.
- 汇报里每个「做完了」都附上证据 (命令和输出、截图); 没跑的写「未验证」.
- 定期请独立的审查方 (另一个模型, 或者另一位开发者) 看代码, 只给代码, 不给我们的结论.

## 记分板

一页网页 (claude.ai artifact), 每个阶段更新一次: 上面几个裁判的数字, 加截图对比. 用户只看这一页.

## 毕业标准

全部满足才算替换 stylo 完成:

- WPT `css/` 通过数不低于 stylo 版运行时. 只测样式的那批例外: stylo 版运行时的 29.3% 是被那时用 JS 写的 CSSOM 拖低的 (见「裁判」), 当不了及格线,
  这一批的线是不低于 Servo (38886 个子测试).
- 固定页面集和用户挑的页面, 和 Chrome 的截图看不出差别 (差别逐条列出并说明).
- 同一批页面上, 每帧样式计算的时间和内存都不比 stylo 版运行时差.
- 模糊测试连续跑 24 小时不崩; 用户的真实桌面跑在 acss 上连续一周不崩.
