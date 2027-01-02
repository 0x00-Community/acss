# 数据模型

东西怎么存: 编号和表、原子、属性表、值类型、声明块、计算值、自定义属性. 为什么用编号和槽位而不用指针见 [architecture.md](architecture.md)「从硬规矩推出来的做法」.

## 编号和表

没有一个通用的「带类型编号的表」, 每种东西按谁拿着它来存:

- **元素** 用宿主给的 `NodeId` (`u64`, 低 32 位是槽位下标、高 32 位是代数, 见 [host-interface.md](host-interface.md)「元素表」). 元素表 (`tree::Tree`)
  和命中列表的旁表 (`tree::MatchTable`) 都按槽位下标存, 取的时候比整个 `NodeId`: 槽位复用后, 拿着旧编号的取不到东西 (对外的调用得到
  `Error::UnknownNode`), 不会读到别的元素.
- **样式表** 是 `SheetId` (`u64`), 引擎从 1 起按顺序发, 不复用.
- **规则** 在规则索引里是 `u32` 下标 (先是 UA 的共享规则, 文档自己的接在后面), 只在索引的同一代 (`Stylist::generation`) 里有效: 索引整个重建时
  代数加一, 拿着旧下标的 (命中列表的旁表) 先比代数. 见 [cascade.md](cascade.md)「命中列表」.
- **声明块、计算值、解析好的样式表** 是 `Arc` 共享的不可变值, 最后一个拿着它的放手时释放. 内容变了就换一个新的 `Arc` (CSSOM 改规则的声明、
  `set_inline_style`、`set_inline_property` 都新建), 不原地改, 所以拿着旧 `Arc` 的缓存看不到改了一半的东西. 层叠结果缓存的键里有父样式的地址,
  缓存项同时拿着那个 `Arc`, 地址不会被别的样式占用 ([cascade.md](cascade.md)「缓存」).
- **原子** (下一节) 是唯一靠清扫回收的: 元素表、选择器、依赖表到处拿着它的 `u32` 代号, 没有一个主人.

## 原子

原子 (`atom::Atom`) 是标签名、id、class、属性名的 `u32` 代号, 相等就是整数相等. 祖先 bloom filter 和分桶用的哈希由代号乘常数混出来
(`stylist::AncestorFilter`), 不回去读字符串.

两层, 代号的区间不重叠:

| 层 | 有什么 | 什么时候建 | 回收 |
| --- | --- | --- | --- |
| 进程共享 (`AtomBase`) | UA 样式表里出现的字符串 (规范里的标签名、属性名只要 UA 表里出现就在这层) | 建 `Shared` 时, 之后只读 | 不回收 |
| 文档 | 页面带来的 class、id、`data-*` 这类名字 | 运行中, 每个文档一张表 | 清扫 |

- 建 `Shared` 时用一张普通的表解析全部 UA 样式表, 再冻住 (`Atoms::freeze` → `Arc<AtomBase>`). 用 `Engine::with_shared` 建的引擎的表
  (`Atoms::with_base`) 先查共享层, 查不到再查自己的, 自己的代号从共享层的大小往后排. 用 `Engine::new()` 建的引擎没有共享层.
- 清扫、空位复用、`DOCUMENT_ATOMS` 上限、`Atoms::len` / `Engine::atom_count` 都只算文档层; 共享层的原子从不回收.
  超过 `DOCUMENT_ATOMS` 的新字符串得到 `Atom::OVERFLOW` (记一次警告), 见 [stability.md](stability.md)「上限」.
- 构建时生成的第三层 (把规范里的标签名、属性名、伪类名做成常量) 没做.

规矩:

- **文档层要回收**: React 的 `useId`、CSS-in-JS 的类名会一直产生新字符串, 桌面连着跑几周. 表涨到上次清扫后的两倍 (至少 `ATOM_SWEEP_FLOOR`) 时,
  下一次 `maintain` (每次 `restyle` 开头都调) 从根标一遍, 没标到的删 (`Engine::sweep_atoms`). 根是元素表 (标签名、命名空间、id、class、属性的命名空间和名字)、
  选择器 API 的解析缓存、各张样式表里规则的选择器 (含 `@scope` 的边界, `Stylist::atoms`), 和引擎建好时就 intern 的三个祖先属性名 `lang`、`headingoffset`、`headingreset`:
  每次 class / id / 属性 / 状态变了, 失效都要拿改了的名字和它们比 (`:lang()`、`:heading()` 读祖先的这几个属性), 所以存在引擎里而不是每次按文字查表.
- **原子不出 acss.** 宿主给的是文字 (`set_classes(node, "a b")`), 拿到的计算值里没有原子. 所以清扫不用问宿主「你还拿着哪些」.
- 两个文档的文档层代号互不相干, 不能拿去比.
- **大小写.** HTML 文档里 HTML 元素的标签名和属性名不分大小写, XML 文档 (XHTML、`DOMParser` 出来的 XML) 里区分 (HTML「Case-sensitivity of
  selectors」): 元素表照宿主给的原样存 (DOM 在 HTML 文档里已经把 HTML 元素的名字变成小写), 选择器里存原样和小写两个. 元素是「HTML 文档里的
  HTML 元素」时 (`Element::folds_case`) 拿小写的比、属性值按 HTML 那张表不分大小写, 否则拿原样的比 (WPT `xhtml-mixed-case-attribute-ancestor.xhtml`、
  `css3-modsel-181.xml`、`case-sensitive-007.xht`). 「是不是 XML 文档」是每个元素的 (宿主一棵树里可以有几个文档, 节点会被收养), 见
  [host-interface.md](host-interface.md)「元素表」的 `set_xml_document`. `:heading` 这类只看「是不是 HTML 命名空间」的不受影响.
- 不用 stylo 的 `string_cache`, 因为它是进程级的: 4096 个带锁的桶, 长于 7 字节的字符串建、最后一次丢都要拿桶锁, 克隆是原子量加一,
  几十个文档用同一批类名时在抢同一把锁.

**名字** 是另一种东西: 会进计算值、被宿主长期拿着的字符串 (动画名、网格线名、计数器名、字体族、容器名…) 在值类型里就是自己的字符串
(`String` / `Box<str>` / `Arc<str>`), 不进原子表, 也没有去重表. 自定义属性的名字是 `properties::custom::Name` (`Arc<str>` 的包装, 克隆不复制).

## 属性表

一张表是属性的唯一来源, 在仓库里 (`properties/longhands.toml`、`properties/shorthands.toml`), build.rs 读它生成代码 (不用 Python).
现在有 475 个长写、154 个简写、115 个别名. 每个长写一条 (`[[longhand]]`):

| 字段 (`longhands.toml` 里的键) | 说明 |
| --- | --- |
| 名字、别名 (`name`、`aliases`) | 别名含 `-webkit-` 前缀的那些 (见下「旧名」) |
| 值的类型 (`value` 或 `keywords`) | `values` 里的一个类型 (它的 `ToComputed::Computed` 是计算值的类型), 或者一串关键字 (生成枚举, 指定值和计算值同一个类型). 两个字段给且只给一个 (build.rs 查) |
| 共用的关键字类型 (`keyword_type`) | 几个属性共用一组关键字时写同一个名字, 生成一个共用的枚举; 同名而关键字不同 build.rs 报错. 逻辑组里的属性值类型必须一样, 所以逻辑组靠它 |
| 关键字的旧写法 (`keyword_aliases`) | 关键字属性才有. 哪里都认的别名, 解析时就换成 `keywords` 里的一个, 指定值和计算值都写新的 (照 Firefox; Chrome 指定值留原样, WPT 不查). 现在有 `writing-mode` 的 SVG 1.1 写法 (`lr`、`lr-tb`、`rl`、`rl-tb` → `horizontal-tb`, `tb`、`tb-rl` → `vertical-rl`, 见 css-writing-modes-3「SVG1.1 writing-mode values」), 以及 `dominant-baseline` 和 `alignment-baseline` 的 SVG 1.1 写法 (`text-before-edge`、`before-edge` → `text-top`, `text-after-edge`、`after-edge` → `text-bottom`, 见 SVG 2 §11.10.2), 还有老网页的 WebKit 写法 (`overflow: overlay` → `auto`, `unicode-bidi: -webkit-isolate` 一类, `image-rendering: -webkit-optimize-contrast` → `crisp-edges`, `text-align: -webkit-auto` / `-webkit-match-parent`) |
| 只在 UA 样式表里认的关键字 (`ua_keywords`、`ua_aliases`) | 关键字属性才有. `ua_keywords` 是多出来的枚举值, `ua_aliases` 把别的写法映射到 `keywords` 里的一个. 只在 UA 来源的样式表 (含里面的 `@supports` 和 `var()` 替换后的再解析) 里解析得了; 作者样式表、内联样式、`CSS.supports` 都不认, 和 Chrome 的 `-internal-*` 值一样 (WPT 查作者不能用). 现在只有 `text-align`: blitz 的 UA 表用 Gecko 的写法, `-moz-center` / `-moz-left` / `-moz-right` 当 `-webkit-*` (作者也能用, 计算值照 Chrome 写 `-webkit-center`), `-moz-center-or-inherit` 是 HTML 对 `th` 的要求「父的 `text-align` 是初始值时居中」, 修正时变成 `center` 或父的值 |
| 初始值 (`initial`) | CSS 文字, 进程里解析一次 (`style::initial_declarations`, 有测试保证每个都解析得了、和现解析的算出来一样); 算好的初始样式按 `Device` 和标准字体族在进程里缓存 (`limits::INITIAL_STYLES` 个), 文档之间共用一个 `Arc`. 不这样的话每个文档第一次重算都要各解析、各算一遍, 小页面第一次样式的一半时间花在这 |
| 是否继承 (`inherited`) | |
| 组 (`group`) | 计算值放在哪个组 (见下「计算值」). 逻辑属性不存, 没有组; 别的属性都有 (build.rs 查). 一个组里继承的和不继承的不能混 (build.rs 查) |
| 动画类型 (`animation`) | `none` 不可动画 / `discrete` 离散 / `interpolate` 按计算值插值 / `special` 特殊 (生成的 `Animation::Special`; 现在没有属性用, 也没有代码按它分路) |
| 影响什么 (`affects`) | `rebuild` 重建盒 / `layout` 排版 / `overflow` 溢出 / `stacking` 层叠上下文 / `repaint` 重画 / `none` 无 ([incremental.md](incremental.md)「影响范围」) |
| 逻辑属性 (`logical`、`physical`) | 逻辑的那个写 `logical = { group, side }`, 同组的物理属性写 `physical = { group, side }`. 三种组: 按边 (逻辑 `block-start` / `block-end` / `inline-start` / `inline-end`, 物理 `top` / `right` / `bottom` / `left`, 四个)、按轴 (逻辑尺寸: `inline` / `block`, 物理 `horizontal` / `vertical`, 两个)、按角 (逻辑圆角和角的形状: `start-start` / `start-end` / `end-start` / `end-end`, 物理 `top-left` …, 四个; 块方向的边和行内方向的边各映射一次, 合成一个角). 物理属性的个数不对、同组的值类型不一样 build.rs 都报错. 层叠时按书写模式换过去 |
| 锚点函数 (`anchor_functions`) | 这个属性的值里哪里能写 `<length-percentage>`, 哪里就还能写哪些锚点函数: `anchor` (`anchor()`, css-anchor-position-1 只给 inset 属性) 和 `anchor-size` (`anchor-size()`, 尺寸、inset、外边距属性). 生成的解析对它们调 `ParseAnchored::parse_anchored`, 把允许的函数一路传到 `calc()` 的解析 (`calc::Anchors`), 别的属性 (包括同样用 `Margin` 类型的 `text-underline-offset`、`padding-*`) 不认. 只能给 `value` 类型的属性 (build.rs 查). 怎么算见 [cascade.md](cascade.md)「锚点函数」 |
| 解析值 (`resolved`) | `layout`: `getComputedStyle` 给的是排版后的实际值 (CSSOM 的「resolved value」), 不用宿主就判不了. 现在 41 个: 尺寸、外边距、内边距、inset、`transform`、`transform-origin`、`perspective-origin`、`grid-template-columns` / `-rows` |
| 标记 (`early`、`direct`) | `early`: 先算的 (别的属性的计算依赖它; 见下「先算的属性和字体」). `direct`: 动画值能直接盖在基础样式上, 不用重新层叠 ([incremental.md](incremental.md)「动画和过渡」); 只能是物理的、按计算值插值、不先算的属性 (build.rs 查). 没做: 「哪些伪元素上有效」 |
| 规范链接 (`spec`) | |

简写另一张表 (`[[shorthand]]`):

- `name`、`aliases`、`longhands` (展开成哪些长写)、`spec`.
- `form`: 解析和序列化用哪种写法, build.rs 生成 `Form` 枚举, 每种写法的代码手写在 `src/properties/shorthand.rs` (和 `properties/` 下按类分的
  `grid.rs`、`gaps.rs`、`decoration.rs`、`background.rs`、`mask.rs`、`animation.rs`、`list.rs`). 几种通用的:
  - `four-sides`: `margin` 那种 1 到 4 个值; `pair`: `margin-block` 那种 1 到 2 个值; `same`: 一个值给每个长写, 读回来要每个都相同.
  - `line`: 宽度、样式、颜色任意顺序 (`border-top` 这类和 `outline`; 三个都是初始值时写 `medium`, WPT `outline-valid.html` 写 `medium` 和 `none`
    都收); `line-repeat`: 一组 `line` 的值给每条边 (`border`、`border-block` / `-inline`).
  - `any-order`: 几个长写任意顺序各至多一次, 没写的取初始值; 序列化第一个长写总写, 别的不是初始值才写. `any-order-short`: 同样解析,
    序列化省掉初始值, 全是初始值写第一个长写的初始值.
  - `grid-lines`: 用 `/` 分开; 省掉的那条线在前一条是单个名字时取同名, 不然 `auto`.
  - 别的 (`font`、`background`、`mask`、`animation`、`columns`、`gap-rule`、`inset`、`side-radius`、`corner`…) 一个或几个简写专用, 写在下面对应的类里.
- 同一个简写的长写值类型一样时, 展开用生成的 `Declaration::retarget` 换变体.
- `resets`: 简写设不了、只会重置成初始值的长写 (`font` 的 `font-variant-*` 那些、`border` 的 `border-image-*`、`mask` 的 `mask-border-*`、
  `animation` 的 `animation-range-*`). 生成的 `longhands()` 是两张表接起来 (CSSOM 删简写、算哪些长写属于它都按全表), `sets()` / `resets()`
  分开取. 展开时写法只管 `sets()`, 后面统一补初始值; 序列化时 `resets()` 里有一个不是初始值简写就读不出 (空串), 写法也只看 `sets()` 的值.
- 计算样式里的简写 (`shorthand::join_computed`) 照 Chrome 写全, 不省等于初始值的部分: 边框和轮廓 (`0px none rgb(0, 0, 0)`)、`flex-flow` (`row nowrap`)、
  `background` (`rgba(0, 0, 0, 0) none repeat scroll 0% 0% / auto padding-box border-box`). 指定值照旧写最短的. `list-style` 照 WPT 也写最短的.
- `legacy = true`: 旧简写 (css-cascade-4 的 legacy shorthand: `page-break-*`、`-webkit-border-image`、`-webkit-column-break-*`、`-webkit-text-combine`、`-webkit-ruby-position`), 能设能读, 但 `cssText` 永远不用它们 (写成新长写).
- `folds = false` (默认 `true`): `cssText` 不把长写并成这个简写, 现在是 css-sizing-4 的 `size`、`min-size`、`max-size`: 没有浏览器发布它们,
  WPT `css-nesting/nested-declarations-cssom.html` 要 `width: 100px; height: 200px;`, blitz 的 `el.style.cssText` 也要这样. 它们照样能解析,
  `getPropertyValue("size")` 照样回答.

**生成什么.** build.rs 写两个文件 (`OUT_DIR` 下的 `properties.rs`、`keywords.rs`), `src/properties/mod.rs` 用 `include!` 接进来:

- `LonghandId` (`COUNT`、`ALL`、按名字查 `from_name` (含别名)、元数据 `name` / `inherited` / `early` / `initial_css` / `affects` / `layout_resolved` …
  都是一个 `match` 的函数、`by_logical`), `LogicalGroup`, `ShorthandId` 和它的元数据 (`form`、`legacy`、`folds` …).
- `Declaration`: 每个长写一个变体, 加 `Wide` (CSS 全局关键字)、`Unparsed` (带 `var()` 的未解析值)、`Custom` (自定义属性); `retarget`、`value_css`;
  按属性解析的 `parse_longhand_value` 和 UA 来源的 `parse_ua_longhand_value`.
- `LonghandSet` 的几个固定集合: `EARLY`、`DIRECT`、`INHERITED`、`LOGICAL`、`ALL`.
- 计算值各组的结构体和 `Groups` (`inherit_from`、`same_inherited`、`max_affects`、`changed_groups`、每个属性一个读的方法), `build_initial`;
  层叠时「把这条声明算出计算值写进去」的 `apply` (一个 `match`)、`copy`、按属性插值的 `animate`、`same`、`getComputedStyle` 用的 `write_computed`.
- 每组关键字一个枚举和它的 `Parse` / `ToCss` / `ToComputed` / `ToResolved` (`emit_keywords`).

都是普通的安全代码, 没有 stylo 生成代码里那种按标签直接读内存的写法, 代价是编译慢些.

**数据从哪来.** 名字、是否继承、初始值、动画类型、简写展开成哪些、逻辑属性组从 W3C 的 webref (`@webref/css`) 取, 对的是 8.7.9 版
(`tests/data/webref/VERSION`): 822 个属性, 其中 64 个是旧名 (`legacyAliasOf`), 170 个有长写列表. 仓库 (w3c/webref) 的许可证是 MIT,
版权 2020 W3C, 文本在 `tests/data/webref/LICENSE`. 值的类型、组、影响什么、标记是我们的设计, 手写. 不看 stylo 的属性表 (AGENTS.md 硬规矩).

**和 webref 对.** webref 的 `css.json` 在测试数据里 (`tests/data/webref/`), `tests/webref.rs` 拿我们的表和它比: 我们的每个长写, 是否继承、
逻辑属性组要一致, webref 没有的长写算一处不一致; 每个简写展开成哪些要一致 (webref 有时列的是子简写, 如 `border` 列 `border-width` …,
先展开成长写再按集合比). 不一致的逐条列在 `properties/webref-exceptions.toml`, 每条写原因; 例外里列了、其实已经一致的, 测试也报错,
免得例外只增不减. webref 是我们改不了的, 所以它是属性表的裁判. 测试打印「webref 有多少 (不算旧名)、表里有多少、缺多少」和例外条数, 这个数上记分板,
以测试的输出为准. 照测试的算法数现在的表: 758 个里有 612 个、缺 146 个; 例外 20 条 (14 条简写展开成哪些、4 条 webref 没有的属性、
2 条逻辑组).

### 各属性的取值

下面按类写取值、计算值、序列化里不显然的规矩, 和照谁 (规范、WPT、Chrome、webref) 定的. 每类有哪些属性以 `properties/*.toml` 为准, 只有关键字、
关键字照 webref 文法的属性 (`visibility`、`box-sizing`、`overflow-*`、`break-*`、`hyphens`、`mix-blend-mode`、`overscroll-behavior-*` …) 不逐个列.
和 WPT 冲突时照谁、剩哪几条不过写在对应的类里 ([verification.md](verification.md) 指到这里).

#### 先算的属性和字体

先算的 (`early`) 有 `writing-mode`、`direction`、`font-family`、`font-style`、`font-weight`、`font-width`、`math-style`、`math-depth`、`font-size`、
`font-variation-settings`、`font-size-adjust`、`line-height`、`color-scheme`、`color`.

- **`font-family`** 不带引号的族名: CSS 全局关键字和 `default` 只在单独成名时无效, 多个标识符里出现可以 (`foo initial`、`default bar`),
  通用族名不能打头 (`serif bongo` 无效); 照 Chrome 158 和 WPT `test_font_family_parsing`.
- **关键字字号的基准取决于字体族**, 所以 `font-family` 排在 `font-size` 前面: 只有一个 `monospace` 时 `medium` 是 13px, 不然 16px.
  `font-size` 的计算值除了像素还记着两样: 是不是关键字本身 (`keyword`), 是不是「相对」的 (`relative`: 关键字、或从相对的父字号乘出来的
  `em` / `%` / `larger` / `smaller` / `math`; `px`、`rem`、`calc()` 这些是绝对的). 孩子的通用族在等宽和非等宽之间换了、字号又是相对的时候重算:
  是关键字就按新的那一行查表, 不然乘 13/16 (换成等宽) 或 16/13 (换出等宽). 写了 `em` / `%` 的孩子先按父的像素乘, 再做这一步;
  继承来的字号直接做这一步. 显式写 `font-size: inherit` 时不重算, Chrome 怎么做没测.
- **关键字表**照浏览器的整数表, 不用 css-fonts-4 建议的比例 (`small` 8/9 是 14.22px、`large` 6/5 是 19.2px; 页面集 B 的 Wikipedia 用
  `font-size: small`, Chrome 是 13px): WPT `css-fonts/font-size-computed-keyword.html` 钉住 medium 16px 那一行 `xx-small` 到 `xxx-large`
  依次 9、10、13、16、18、24、32、48px; 等宽 (medium 13px) 那一行 WPT 没有, 用 Chrome 157 `--dump-dom` 实测是 9、10、12、13、16、20、26、39px.
- 上面的规则照 测试机 A 上钉住的 Chrome 157 实测 (`--dump-dom`) 定, 单元测试 `generic_family_changes_rescale_relative_sizes` (16 组): 等宽 `1.5em`
  19.5px、等宽 `100%` 13px、等宽 `1.5em` 里再写衬线 `2em` 48px、等宽 `larger` 15.6px、`font: 2em monospace` 26px、等宽 `1rem` 16px、`xxx-large` 48px;
  `large` 里的等宽孩子 16px (查表)、`large` 里写等宽 `1.5em` 21.9375px (18 × 13/16 × 1.5)、等宽 `large` 里写衬线 `1em` 19.6923px (16 × 16/13)、
  `large` 里 `1.5em` 再里面的等宽孩子 21.9375px (27 × 13/16)、`20px` 里的等宽 `1.5em` 30px (绝对的不换算)、`small` 里的等宽 `calc(1em + 1px)` 14px、
  等宽 `small` 里的 `2em` 24px (族没换).
- **用户的字号设置** (`Device::fonts`, 默认 16 / 13 / 0): `medium` 和 `monospace_medium` 是 `medium` 在两种字体族下的像素, 也是初始字号, 没有父元素时的父字号和媒体查询里的
  `em`. 别的关键字从它推: 整数 9 到 16 查表 (`AbsoluteSize::STANDARD`, 每行一个 `medium`), 别的乘固定的比例 (`FACTORS`), 不小于 1px 和 `minimum_logical`. 等宽换算的比例是
  `monospace_medium / medium`, 有一个是 0 时不换算. `minimum_logical` 是「相对」字号的下限 (不是 0 的才夹, 页面写死的 px、`rem`、`calc()` 不夹), 夹的是字号本身
  (`px`: 读出的值、`line-height` 的倍数和百分比、`lh`、字体度量); `em`、`rem` 和孩子的百分比照夹之前的 `specified` 算, 所以 `50%` 里的 `200%` 回到原来的字号.
  怪异模式的文档在 9 到 16 之间用另一张表 (`AbsoluteSize::QUIRKS`; medium 是 16 时两张表一样, 等宽的 13 是 9、9、10、13、16、20、26、40px).
  表、比例和下限都是 Chrome 159 改 `webkit.webprefs` 实测的 (测试 `src/tests/document_settings.rs`).
- **标准字体族**: `font-family` 的初始值是用户设置里的标准字体, 和 `serif` 是两回事. 默认算成 `serif`; 宿主用 `Engine::set_standard_family` 给了名字时初始值就是它
  (Chrome 159 读出 `Times` 这样的名字), 给空串时是空的列表 (`FontFamily` 里一个也没有, 序列化成空串, `font` 也是空串). 它在初始样式里, 所以 `initial`、没有声明的根、继承它的后代都是它.
- **MathML** 的 `math-style`、`math-depth` 排在 `font-size` 前: `math-depth` 的 `auto-add` 在继承来的 `math-style` 是 `compact` 时加 1, `add(n)` 加 n,
  整数直接用; `font-size: math` 按 MathML Core §2.1 从父字号缩放: 从 0 级到 1 级、2 级是父的字体说的两个比例 (`FontMetrics::script_scales`, 就是 MATH 表的
  `scriptPercentScaleDown` 和 `scriptScriptPercentScaleDown`), 再往下每级 × 0.71, 往回走是倒数; 宿主没给时每级都 × 0.71.
- **简写 `font`** 含系统字体 (`caption` …), 系统字体展开成 13.3333px 的 `system-ui` (照 Chrome). 它也重置设不了的长写 (`font-variant-*`、
  `font-size-adjust`、`font-kerning`、`font-optical-sizing`、`font-feature-settings`、`font-variation-settings`、`font-language-override`, 表的 `resets`),
  哪个不是初始值 `font` 就读不出. `font-width` 的别名是 `font-stretch`.
- **`font-feature-settings`、`font-variation-settings`** (`values/font_features.rs`): 计算值按标签排序, 同一个标签留最后一个. 别的: `font-variant-ligatures`、
  `font-variant-east-asian`、`font-variant-alternates`、`font-palette` (含 `palette-mix()`, 和 `color-mix()` 共用 `Mix` 的解析和序列化, 项是调色板)、
  `font-language-override`; 简写 `font-variant` (七个长写各至多一组值, 任意顺序; `normal` / `none` 只能单独写). `font-variant-numeric` 遇到不认识的
  关键字停下而不报错 (简写里后面还要接别的长写的值).
- **`font-size-adjust` 的 `from-font`** 在计算值里换成元素自己的字体的比值 (度量 / 字号, 度量向宿主要: `x_height`、`cap_height`、`zero_advance`、
  `ic_width`、`ic_height`; 宿主没给时用 0.5 / 0.7 / 0.5 / 1 / 1, 前四个和 `ex` / `cap` / `ch` / `ic` 单位的后备一样), 孩子继承这个数. 这时问的是没有调过的字号
  (`MetricsOf::OwnUnadjusted`); 别的长度里的 `ex`、`ch` 这些按调过的字号算 (`FontFace::size_adjust` 告诉宿主).
  WPT `font-size-adjust-computed.html` 期望 `from-font` 读出 `0.5`, 钉住的 Chrome 157 读出 `0.458984` (`cap-height from-font` 是 `cap-height 0.654785`).
- **简写 `font-synthesis`**: 四个长写含 `font-synthesis-position` (webref 的 `font-synthesis` 长写表里没有它, 文法和 WPT 有; 例外文件记了一条),
  `none` 或 `weight || [style | oblique-only] || small-caps || position`, 写了的是 `auto` (`oblique-only` 给 `font-synthesis-style`), 没写的是 `none`;
  序列化按这个顺序.

#### 盒模型、尺寸、弹性和对齐

- `margin-*`、`padding-*`、`top` / `right` / `bottom` / `left`、`width` / `height` / `min-*` / `max-*` 和它们的逻辑写法 (按边或按轴, 见上表「逻辑属性」);
  简写 `margin`、`padding`、`inset` 和它们的 `-block` / `-inline`.
- 尺寸简写 `size`、`min-size`、`max-size` (css-sizing-4, 写法 `pair`, `folds = false`, 见上).
- `-webkit-fill-available` 在 `width` / `height` / `min-*` / `max-*` 和逻辑尺寸里是 `stretch` 的旧名, 读出来是 `stretch`; `flex-basis` 和 `calc-size()`
  的基准里不收 (钉住的 Chrome 157 在测试机 A 上实测: `min-width` 读出 `stretch`, `flex-basis: -webkit-fill-available` 无效).
- 弹性: `flex-grow` / `-shrink` / `-basis` (简写 `flex`, 序列化总是三个值)、`flex-flow`、`order`、`row-gap` / `column-gap` (简写 `gap`, 别名 `grid-*-gap`)、
  `aspect-ratio`.
- 对齐 (`align-content` / `justify-content` / `align-items` / `align-self` / `justify-items` / `justify-self`, 简写 `place-*`) 照 WPT 的期望:
  `safe` / `unsafe` 能放在 `normal` 前, `flex-start` / `flex-end` 算成 `flow-start` / `flow-end`; `justify-items: legacy` 的计算值看父元素
  (父元素是 `legacy 某方向` 就用它, 不然是 `normal`). `anchor-center` 只给 `align-self` / `justify-self`, 前面可以有 `safe` / `unsafe` (webref 和 WPT `*-items-invalid.html` 都这样).
- `opacity` 钳到 0 到 1; `z-index` 是整数或 `auto`.
- `overflow-x` / `-y` 和逻辑的 `overflow-inline` / `-block` (简写 `overflow`)、`overscroll-behavior-x` / `-y` 和逻辑的 `-inline` / `-block`
  (简写 `overscroll-behavior`) 只有关键字, 逻辑的按轴换.

#### 边框、圆角和角

- `border-{top,right,bottom,left}-{width,style,color}` 和逻辑的 `border-{block,inline}-{start,end}-*`; 简写 `border-width` / `-style` / `-color`、
  `border-top`、`border-block-start` 这类 (`line`)、`border`、`border-block` / `-inline` (`line-repeat`). 宽度的计算值在层叠的最后 (`fixup_line_widths`) 取整: 乘上元素的有效 `zoom` 以后是整数个设备像素 (不到 1 个的算 1 个), 再除回来, 所以 `zoom: .8` 里的 `2px` 算成 `1.25px`, 与 Chrome 相同. 继承来的值、初始值和动画混合出来的值同样处理, 关键帧里的不取整.
  样式是 `none` / `hidden` 时宽度算成 0 (在层叠的修正里). `outline-width` 不这样: css-ui-4 的计算值在 `outline-style: none` 时留着写的宽度, Chrome 也是. 线宽的 `hairline` (css-borders-4) 是一个设备像素.
- `outline-color` 也认 `-webkit-focus-ring-color` (老样式表里的 `outline: 5px auto -webkit-focus-ring-color`), 指定值留原样, 计算值是 `rgb(0, 95, 204)`, 深色方案下是 `rgb(153, 200, 255)`, 与 Chrome 相同; 别的颜色属性不认它, Chrome 也是
  `border` 也重置 `border-image-*` (`resets`; css-backgrounds 要求, WPT `border-shorthand.html` 查; webref 没列, 例外文件记了一条).
- **边框图** (`values/border_image.rs`): `border-image-source`、`-slice`、`-width`、`-outset`、`-repeat` 和简写 `border-image` (序列化省掉初始值,
  全是初始值写 `none`; 宽是初始值而外扩不是时写 `切片 / / 外扩`).
- **`-webkit-border-image`**: Chrome 里它是单独一个长写, 和 `border-image-*` 存在同一处 (两者谁后写谁赢, 本机 Chrome 158 实测
  `-webkit-border-image: … 10; border-image-slice: 5` 算出切片 `5`, 反过来写算出 `10 fill`), 写法同 `border-image`, 但写了切片就总带 `fill`.
  acss 用旧简写 (`legacy = true`, 写法 `webkit-border-image`) 得到同样的层叠: 展开成五个 `border-image-*` 长写, 写了切片时给切片加上 `fill`
  (没写切片时切片是初始值 `100%`, 不加). 读回: 指定值照 `border-image` 的写法从长写拼 (`url("a.png") 10 fill`); 计算值照 Chrome 总写全
  `图 切片 / 宽 / 外扩 平铺` (`url("a.png") 10 fill / 1 / 0 stretch`), 图是 `none` 时只写 `none`. Chrome 158 不再照 WebKit 的老规矩拿它的宽度去设
  边框宽度 (`border: 1px solid; -webkit-border-image: … / 5px` 的 `border-top-width` 还是 `1px`), acss 也不设; `border` 简写重置 `border-image-*`,
  所以也盖掉它. webref 没有它, 例外文件记了一条.
  和 Chrome 不一样的 (都只在 CSSOM 的指定值上):
  - `el.style` 列的是五个 `border-image-*` 长写, `cssText` 写 `border-image: …` (Chrome 列 `-webkit-border-image` 一个、写原名).
  - 指定值省掉初始值的部分 (`none 10 / 1 / 0 stretch` 读回 `10 fill`, `stretch` 读回 `none`; Chrome 照写); `url(a.png) 10 / / 2px` 读回
    `… 10 fill / / 2px` (Chrome 158 读回 `… 10 fill / 2px`, 重新解析会变成宽度, 是 Chrome 的错).
  - 两个名字在指定值上互相读得出 (`border-image: url(a.png) 10` 的块读 `-webkit-border-image` 得 `url("a.png") 10`, Chrome 是空串, 因为在它那里是两个属性);
    计算值 `-webkit-border-image` 写全, `border-image` 简写省掉初始值 (Chrome 两个都写全).
- **圆角**: 四个物理的、四个逻辑的 (`border-start-start-radius` …, 按角的逻辑组). 边的简写 `border-{top,…,inline-end}-radius` (写法 `side-radius`:
  一到两个值, 可带 `/`, 序列化时每个方向相同的两个值写一个, 两个方向一样时不写 `/`).
- **角的形状** (css-borders-4, `values/decoration.rs` 的 `CornerShape`): 八个长写 `corner-{top-left,…}-shape` 和逻辑的 `corner-{start-start,…}-shape`
  (逻辑组 `corner-shape`), 简写 `corner-shape` (1 到 4 个值) 和每边的 `corner-top-shape` / `corner-block-start-shape` 这类 (1 到 2 个值). 值是 `round` /
  `scoop` / `bevel` / `notch` / `square` / `squircle` 或 `superellipse(<数> | infinity | -infinity)`, 声明里保留关键字, 计算值都写成 `superellipse(n)`
  (round 1、scoop -1、bevel 0、notch -infinity、square infinity、squircle 2). 角的简写 `corner`、`corner-<角>` (八个)、`corner-<边>` (八个) (写法 `corner`:
  形状部分 `||` 半径部分, 各自交给对应的 `corner-*-shape` 和 `border-*-radius` 解析; 序列化时形状是 `round` 不写、半径是 0 不写, 两个都是初始值写半径 `0px`).
- `border-*-clip` 四个 (逻辑组 `border-clip`, 长度和 `fr` 的列表, 上限 `BORDER_CLIP_VALUES`) 和简写 `border-clip`; `border-shape` (一个形状时隐含的框是
  `half-border-box`, 两个时是 `border-box`、`padding-box`; 计算值合并两个相同的, 序列化省掉隐含的框).
- WPT 和 webref 不一致、照 webref 的: `border-clip` 的 `normal` (webref 是 `none`)、单个角的简写里带 `/` 的半径.

#### 背景、遮罩和图

- **`<image>`** (凡是收图的地方: `background-image`、`mask-image`、`list-style-image`、`border-image-source`、`shape-outside`、`content`、`cursor` …):
  - `none`、`url()`、渐变: `linear-` / `radial-` / `conic-gradient` 及 `repeating-` 版, 含 `in <颜色空间> [<色相方法> hue]`; 序列化时省掉默认的部分:
    `to bottom`、`farthest-corner`、`ellipse`、计算值里的 `at 50% 50%`、`from 0deg` 和线性渐变正好朝下的角度 (`180deg`、`0.5turn`; 照 Chrome 和 Firefox, 没有 WPT 测), 插值方法等于这组色标的默认值 (全是旧式写法的颜色时是 `srgb`,
    不然是 `oklab`) 时也省掉. 渐变的计算值把有两个位置的色标拆成两个色标 (WPT `list-style-image-computed.sub.html`).
  - 旧式渐变 (`src/values/gradient/legacy.rs`): `-webkit-linear-gradient()` (`Kind::WebkitLinear`, 写的是起点的边或从三点钟方向逆时针数的角度)、
    `-webkit-radial-gradient()` (`Kind::WebkitRadial`, 位置写在最前、不带 `at`, 默认 `cover`; `contain` 就是 `closest-side`)、各自的 `-webkit-repeating-` 版, 和 2008 年的
    `-webkit-gradient(linear | radial, 点[, 半径], 点[, 半径], from() / to() / color-stop() …)` (`Kind::Webkit`). 它们的几何和新写法不一样, 所以各有各的种类, 不换算成新写法;
    序列化写原名. 前两种不收色标之间的插值提示, `-webkit-gradient()` 的色标不收 `currentcolor`. 都照本机 Chrome 159.
  - `image-set()` (`-webkit-image-set()` 是同一个): 每项是「图或字符串, 分辨率和 `type()` 任意顺序」; 指定值里没写分辨率的写 `1x`, 字符串写成 `url()`;
    计算值的分辨率换成 `dppx` (负的 `calc()` 夹到 0). 项数上限用背景层数那个 (`BACKGROUND_LAYERS`).
    `ComputedImage::used(dppx, 能不能显示某种 type)` 选出要画的那一项和它的密度: 不低于屏幕密度的里面最小的, 没有就取最大的, 一样时取前面的; 选中的密度是 0 或者一项都不能用时是 `none`. 图的自然尺寸由宿主除以这个密度.
  - `light-dark(图, 图)`: 按 `color-scheme` 选, 选中的是 `none` 时算成 `image(rgba(0, 0, 0, 0))`; `cursor` 里只收两边都是网址或 `image-set()` 的.
  - `image()` 只有单色 `image(<颜色>)` 和 `image(<网址>)` 两种写法 (颜色的计算值照颜色算). 方向标记 `ltr` / `rtl`、网址加后备颜色没做: WPT 不测, 浏览器也都没做.
  - `cross-fade()` (css-images-4): 逗号分隔的若干项, 每项是图或颜色, 前后可带一个 0% 到 100% 的百分比 (写成「图 百分比」); 没写的百分比不补
    (WPT `cross-fade-computed-value.html` 的约定), `calc()` 的百分比在计算值里钳到 0% 到 100%; 可以嵌套. 老写法 `-webkit-cross-fade(图, 图, 数或百分比)` 当成写了两个
    百分比的 `cross-fade()`, 序列化也写成它 (Chrome 留原名). 宿主画的时候从 `CrossFadeItem::percent()` 读百分比.
  - `image-set()` 的一项可以是 `none` 和 `image-set()` 以外的任何图 (同 Chrome 159: `image-set(image(red) 1x)`).
  - 图里的 `currentcolor` (渐变的色标、`image()`、`cross-fade()` 的颜色) 在读解析值时换成元素的颜色 (WPT `border-image-source-computed.sub.html`),
    计算值里仍是 `currentcolor`.
- **`url()`**: 计算值按声明所在样式表 (或文档) 的地址变成绝对地址 (`image::resolve_url`, 用 `url` crate, 和宿主一样按 WHATWG 的规则). 带引号的写法能跟
  请求修饰 (css-values-5): `url("…" cross-origin(anonymous | use-credentials) integrity("…") referrer-policy(…))`, 每种至多一个, 序列化按这个顺序;
  地址和修饰一起存在 `image::Url` 里, 所有收网址的属性 (图、`clip-path`、`filter`、SVG 的填充和标记、注册属性的 `<url>`) 都一样. 不带引号的 `url(…)`
  不能带修饰.
- **背景**: `background-image`、`background-position-x` / `-y` (关键字算成百分比, `right 10px` 算成 `calc(100% - 10px)`, `x-start` 这类逻辑关键字原样留着)、
  `background-size`、`background-repeat`、`background-attachment`、`background-origin`、`background-clip` (含 `border-area`、`text`)、`background-blend-mode`,
  简写 `background-position` 和 `background`. 这些是按层的列表, 计算值保持写的个数 (WPT 的期望), 层数上限见 [stability.md](stability.md)「上限」.
  简写 `background` 序列化时每层只写不是初始值的部分 (顺序: 图、位置 / 尺寸、平铺、附着、origin、clip, 最后一层再加颜色), 全是初始值的层写 `none`;
  一个轴写成「关键字 + 偏移」时另一个轴也写成关键字形式 (`right 10px top 0%`), 照 WPT `background-shorthand-serialization.html`.
  WPT 自己有一处矛盾: `background-position-x: x-start` 期望算成 `x-start`, 同一个文件里列表 `0.5em, x-start, x-end` 又期望 `20px, 0%, 100%`,
  两个不能都对, 过的是前者.
- **遮罩**: `mask-image`、`mask-mode`、`mask-repeat`、`mask-clip`、`mask-origin`、`mask-size`、`mask-composite` 和简写 `mask`, 都是按层的列表,
  图、平铺、尺寸用背景的类型. 简写每层的顺序是「图 位置 / 尺寸 平铺 origin clip 合成 模式」, 省掉初始值, 全是初始值写 `none`; origin 和 clip 相同时
  只写一个, origin 是 `border-box` 而 clip 是 `no-clip` 时只写 `no-clip`.
- **遮罩的位置照 Chrome**: 长写是 `-webkit-mask-position-x` / `-y` (按层的列表, 每项是 `left` / `center` / `right` (竖的是 `top` / `center` / `bottom`)、
  「边 + 偏移」(`right 10px`) 或长度百分比; 不收 `x-start` 这类逻辑关键字, 也不收不带单位的数), `mask-position` (别名 `-webkit-mask-position`)
  是它们的简写 (写法 `mask-position`: 逗号分隔的 `<position>`, 不收三个值的写法和逻辑关键字; 序列化和 `background-position` 一样把每层的 x、y 拼起来,
  一个轴写成「边 + 偏移」时另一个轴也写成关键字形式), `mask` 简写设这两个长写.
  - 为什么不照规范: css-masking-1 和 webref 里 `mask-position` 是一个长写 (一串 `<position>`), 但 `-webkit-mask-position-x` 这两个名字要能单独设、
    单独层叠、读回来和 Chrome 一样: 本机 Chrome 158 实测 `el.style` 设了 `mask-position` 列出的是这两个长写, `#t { mask-position: 10px 20px }
    #t.b { -webkit-mask-position-x: 30px }` 算出 `30px 20px`, 只设 x 时 `mask-position` 读出空串、`cssText` 写 `-webkit-mask-position-x: 10px;`.
    只有把它们当长写才层叠得对 (简写只能在解析时展开, 不能读别的规则里的另一半). 例外文件因此有三条 (`mask-position` 的长写、两个 `-webkit-` 名字不在 webref).
  - 逻辑关键字照 Chrome 158 不收 (Chrome 两处都当无效, 没有 WPT 调用查遮罩的逻辑关键字). WPT 的 `mask-position-valid.html` / `-invalid.html`、
    `mask-valid.sub.html` 里查 `mask-position` 的调用、`mask-position-interpolation.html` 都过 (简写按长写读出来).
  - 计算值: 每项算成长度百分比 (`right 10px` 是 `calc(100% - 10px)`, 和 Chrome 一样), `mask-position` 的计算值是两个长写拼起来. 和 Chrome 不一样的:
    计算值的项数是写的项数, Chrome 是 `mask-image` 的层数 (WPT 的其他按层属性也按写的项数期望, 和 `background-position-x` 一样); x、y 项数不同时
    `mask-position` 读出空串, Chrome 照各自的写法拼 (`10px top, 20px`).
- **遮罩边框** (css-masking-1): `mask-border-source` / `-slice` (初始 `0`) / `-width` (初始 `auto`) / `-outset` / `-repeat` 用 `border-image-*` 的值类型,
  加 `mask-border-mode` (`luminance` / `alpha`); 简写 `mask-border` 和 `border-image` 同一个写法, 多一个任意位置的 mode. `mask` 简写也重置五个
  `mask-border-*` (不含 mode; 规范和 WPT `mask-shorthand-subproperties-reset.html`、`mask-valid.sub.html` 要, webref 的 `mask` 长写表里没有, 例外文件记了),
  它们不是初始值时读不出 `mask`. `mask-border-mode` 不重置: `mask-valid.sub.html` 的「不设无关长写」检查要它不变; `mask-shorthand-subproperties-reset.html`
  要重置它, 两个 WPT 测试冲突, 照前一个 (后一个因此有 1 条不过).

#### 文字和行内排版

- `text-align`: `match-parent` 照父元素的 `text-align` 和方向算成 `left` / `right`; 当长写, 和 Chrome 一样, 没拆成 `text-align-all` (UA 专用的关键字见上表).
  `text-align-last`、`text-indent` (含 `hanging`、`each-line`)、`text-transform`、`letter-spacing` (0 算成 `normal`)、`word-spacing` (`normal` 算成 `0px`)、
  `text-overflow`.
- **`white-space`** 照 css-text-4 是 `white-space-collapse`、`text-wrap-mode`、`white-space-trim` 的简写 (webref 的长写表里没有 `white-space-trim`,
  例外文件记了一条). `white-space-trim` 是 `none` 或 `discard-before || discard-after || discard-inner`. 单个的 `normal` / `pre` / `pre-wrap` /
  `pre-line` / `nowrap` / `break-spaces` 照 css-text-4 的映射, `white-space-trim` 回到 `none`; 多值写法里三部分任意顺序, `discard-*` 一个个读 (不能重复,
  `none` 只能单独出现), 没写的部分回初始值; 预定义的单个关键字不能和 `discard-*` 合用. 序列化: `white-space-trim` 是 `none` 时能用单个关键字就用,
  否则写不是初始值的 collapse、wrap 再写 trim (`preserve nowrap discard-inner`、`discard-before`).
- 简写 `text-wrap`: `text-wrap-mode || text-wrap-style`, 写法 `any-order-short`.
- `text-emphasis-style` / `-color` / `-position` (简写 `text-emphasis`; 只写 `filled` / `open` 时形状看元素的书写模式: 横排 `circle`, 竖排 `sesame`).
  `text-emphasis-position` 的初始值是 `auto` (css-text-decor-4, WPT `css-text-decor/inheritance.html`): 位置看元素声明的语言, 中文在下, 别的在上.
- `text-size-adjust` (别名 `-webkit-text-size-adjust`)、`-webkit-text-fill-color`、`-webkit-text-stroke-width` / `-color` (简写 `-webkit-text-stroke`)、
  `text-underline-offset`、`text-underline-position`、`hyphenate-character`、`text-justify` (`distribute` 算成 `inter-character`)、`text-decoration-inset`.
- **`-webkit-text-security`** (`none` / `circle` / `disc` / `square`, 继承, 离散, 影响排版): 没有规范, Chrome 和 Safari 都有, 照本机 Chrome 158 实测
  (解析不分大小写、写成小写, `auto` 无效, 孩子继承). webref 没有它, 例外文件记了一条 (`exists`). Chrome 的 UA 样式表给 `input[type=password]`
  写了 `disc !important`, blitz 的 UA 样式表里没有, 要的话在 blitz 那边加.
- **行内排版、间距和节奏** (`values/inline.rs`, 文法照 webref, 规整的写法照 WPT 的解析测试):
  - `text-box-edge` (`auto` 或「上沿 下沿」, 只写一个时能两边都用的就两边都用, 否则缺的那边是 `text`; 序列化取最短: 两边相同写一个, `cap` / `ex` 配
    `text` 写上沿, `text alphabetic` 写 `alphabetic`). 简写 `text-box` (webref 8.7.9 没列它的长写, 例外文件记了一条): `normal` 或
    `<'text-box-trim'> || <'text-box-edge'>`, 没写 trim 时是 `trim-both`、没写 edge 时是 `auto`; 序列化: `none auto` 写 `normal`, edge 是 `auto` 时只写 trim,
    trim 是 `trim-both` 时只写 edge, 别的两个都写.
  - `text-autospace` (`normal` / `auto` / `no-autospace` / 三个开关加 `insert` 或 `replace`, 序列化按 `ideograph-alpha ideograph-numeric punctuation insert`
    的顺序)、`text-spacing-trim` 和简写 `text-spacing` (`none` = `space-all no-autospace`, `auto` = 两个都 `auto`; 两部分任意顺序, `normal` 两边都收,
    序列化略去 `normal`, 只有一边是 `auto` 时写不出).
  - `block-step-size` (`none` 或非负长度, 和 `perspective` 同一个值类型)、`block-step-insert` / `-align` / `-round` 和简写 `block-step` (任意顺序,
    序列化略去初始值, 全是初始值写 `none`).
  - `initial-letter` (`normal` 或「大小 [行数 | drop | raise]」, `drop` / `raise` 可以写在前, 大小至少 1、行数是至少 1 的整数, 计算值里 `calc()` 的行数取整)、
    `initial-letter-align`、`initial-letter-wrap`.
  - `hanging-punctuation` (按写的顺序保留, WPT 的解析测试要的就是原样)、`hyphenate-limit-chars` (一到三个 `auto` 或非负整数; 缺第二个是 `auto`、
    缺第三个同第二个, 序列化取最短)、`text-decoration-skip-spaces` (`start end` 的顺序固定)、`reading-order` (整数)、`margin-trim` (`block-start block-end`
    写成 `block`)、`scroll-marker-group` (位置在前、种类可省, 同 Chrome 159 和 tentative 测试, webref 的文法是 `||`; 计算值里有位置没种类时补 `links`)、`page` (`auto` 或自定的名字, 不收 `default` 和全局关键字).
  - 和 WPT 冲突照 webref 的: `reading-flow` 的 `grid-lanes-*` 三个值 (tentative 测试, webref 没有).
- **关键字和小值**: `ruby-position` (`alternate` 单独写等于 `alternate over`, 序列化成 `alternate`)、`ruby-merge`、`ruby-overhang`、`caret-animation`、
  `caret-shape` 和简写 `caret` (`any-order-short`)、`text-align-all` (含字符串)、`hyphenate-limit-lines`、`word-space-transform` (按文法顺序写
  `space auto-phrase`)、`text-combine-upright` (计算值里 `digits` 补上默认的 2). `continue` 是 Rust 关键字, build.rs 给字段和读值的方法加 `r#`.
  `ruby-overhang: none` 是 `spaces` 的旧写法 (和 WPT、Chrome 一致).
- **行数截断**: 长写 `max-lines` (`<integer> || auto`, 序列化整数在前)、`block-ellipsis`、`continue`, 简写 `line-clamp` 和 `-webkit-line-clamp`
  (写法 `line-clamp` / `webkit-line-clamp`): `none` 是 `auto` / `no-ellipsis` / `normal`; 别的值里没写整数也没写 `auto` 时补 `auto`, 没写省略号补
  `ellipsis`, `continue` 是 `collapse`, 结尾有 `-webkit-legacy` 时是它. 序列化按文法顺序, 省略号是 `ellipsis` 时不写; 长写的组合简写表达不了时是空串.
- `<position>` 里的 `x-start` / `x-end` / `y-start` / `y-end` (webref 的 `<position-one>`): 各种写法都收; 成对的位置 (`object-position`、`perspective-origin`、
  `offset-position`、`offset-anchor`) 算计算值时按元素的书写模式和方向换成物理的一边 (x 轴的 start 是行内方向或块方向落在 x 轴上的那一头, y 轴同理;
  WPT `css-values/position/position-computed.tentative.html` 这样期望, Safari 也这样), 为此算的上下文里有书写模式 (`Context::axes`).
  `background-position-x` / `-y` 留关键字 (见上「背景」), 遮罩不收 (见上). 不收 `<position-one>` 里的 `block-start` / `inline-start` 这些 (WPT 不测).

#### 列表和生成内容

- `list-style-type` (预定义的计数器样式名不分大小写、算成小写, 别的名字照原样; 字符串; `symbols()` 只收字符串, 和 Chrome 一样不收图)、
  `list-style-image`, 简写 `list-style` (`none` 设给没另外写的那一个或两个; 序列化按位置、图、类型只写不是初始值的, 全是初始值写 `outside`,
  类型名正好是 `inside` / `outside` 时位置也写上).
- `content`: `normal`、`none`, 或一串项: 字符串、图、`counter()`、`counters()`、四个引号关键字; `/` 后面是替代文字, 只能是字符串和计数器;
  `counter()` 的样式是 `decimal` 时不写; `attr()` 走 `var()` 那套替换, 成字符串.
- `quotes` (`auto`、`none`、`match-parent` 或成对的字符串)、`counter-reset` (可带 `reversed(名字)`)、`counter-increment`、`counter-set`
  (没写数的补上缺省值: 递增是 1, 其余是 0; `reversed()` 没写数的不补).

#### SVG

- 填充和描边 `fill` / `stroke`: `none`、`context-fill` / `context-stroke`、颜色、`url()` 后面可跟 `none` 或颜色作后备; 计算值里颜色算好、网址变绝对.
- `fill-rule`、`fill-opacity`、`stroke-width` (长度、百分比或不带单位的数, 计算值是 px)、`stroke-linecap`、`stroke-linejoin` (照 WPT 收 `miter-clip`、`arcs`)、
  `stroke-miterlimit`、`stroke-dasharray` (逗号或空格分隔, 序列化用逗号)、`stroke-dashoffset`、`stroke-opacity`、`paint-order` (序列化写最短的:
  后两个是缺省顺序时只写第一个)、`marker-start` / `-mid` / `-end` 和简写 `marker` (写法 `same`).
- `color-interpolation`、`color-interpolation-filters`、`shape-rendering`、`text-rendering`、`image-rendering` (含 SVG 的旧写法 `optimizespeed` /
  `optimizequality`)、`text-anchor`、`dominant-baseline`、`clip-rule`; 不继承的 `alignment-baseline`、`baseline-shift`、`vector-effect`、`mask-type`、
  `stop-color`、`stop-opacity`、`flood-color`、`flood-opacity`、`lighting-color`; 几何属性 `cx`、`cy`、`r`、`rx`、`ry`、`x`、`y`、`path-length`.
- 路径 `d` (`path("…")`): 指定值把数字和空白规整、保留相对命令, 计算值全换成绝对命令; 路径数据不合语法时整条声明无效.
- `vertical-align` 照 css-inline-3 是简写 (`baseline-source`、`alignment-baseline`、`baseline-shift`, 任意顺序各一次; 序列化省掉初始值,
  全是初始值写 `baseline`). `-webkit-baseline-middle` (盒子的中线在父盒子的基线上, `<img align=middle>` 是它, 照 Chrome) 归 `alignment-baseline`.
- `pointer-events` 含 SVG 的取值 (序列化成小写). 关键字里带大写的 (`optimizeSpeed`) 表里写小写, 解析不分大小写.

#### 变换和运动路径

- `transform`: 全部 2D / 3D 函数; `none` 是空列表; 函数名照浏览器写成 `scaleX`、`skewX` 这种驼峰. WPT `transform-valid.html` 有 10 条期望函数名是小写的
  `scalex` / `skewx`, Chrome、Firefox、Safari 都不这样 (wpt.fyi 上三家这 10 条都是 FAIL), 我们照浏览器, 这 10 条算失败.
- `transform-origin` (一到两个关键字或长度, 可再跟一个 z 的长度; 序列化成「水平 垂直」, z 是 0 时不写; 计算值里关键字变百分比)、`transform-box`、
  `transform-style`、`backface-visibility`、`perspective`、`perspective-origin` (一个 `<position>`).
- 单独的 `translate` (y 是 0 且没有 z 时只写 x, z 是 0 时不写)、`rotate` (`x` / `y` / `z` 或三个数加角度; 只沿一个轴的向量规整成轴名, 分量为负时
  角度取反; 绕 z 轴时只写角度)、`scale` (百分比算成数; 能省的分量省掉).
- `transform`、`transform-origin`、`perspective-origin` 的解析值要排版 (`resolved = "layout"`): `getComputedStyle` 给的是矩阵和 px.
- 运动路径: `offset-path` (`none`、`url()`、`ray()`、基本形状, 可带参考框; 形状用 `clip-path` 的那套, `path()` 不许写填充规则)、`offset-distance`、
  `offset-rotate` (计算值把 `reverse` 并进角度: `auto 180deg`)、`offset-anchor`、`offset-position` 和简写 `offset`.

#### 过渡和动画的值

这里只讲值 (解析、计算、序列化); 动画和过渡怎么跑见 [incremental.md](incremental.md)「动画和过渡」.

- `transition-property` (`none` 或一串 `all` / 标识符, 标识符原样留着)、`transition-duration`、`transition-timing-function`、`transition-delay`、
  `transition-behavior` 和简写 `transition`.
- `animation-name` (标识符或字符串; 字符串能写成标识符的写成标识符, 和关键字撞名的 (`"none"`、`"initial"` …) 留成字符串)、`animation-duration`
  (`auto` 或时间; 计算值留着 `auto`, 读出来时只有 `animation-timeline` 正好是一个 `auto` 才给成 `0s`, 照 css-animations-2 的向后兼容和 WPT `animation-duration-computed.html`)、`animation-timing-function`、`animation-delay`、`animation-iteration-count`、
  `animation-direction`、`animation-fill-mode`、`animation-play-state`、`animation-composition`、`animation-timeline` (`auto`、`none`、带 `--` 的名字、
  `scroll()` / `view()`)、`animation-range-start` / `-end` 和简写 `animation`、`animation-range`.
- 都是逗号分隔的列表 (项数上限同背景的层数). 时间的计算值是秒.
- 缓动函数: 关键字、`cubic-bezier()` (x 要在 0 到 1)、`steps()` (`step-start` 写成 `steps(1, start)`, `end` / `jump-end` 省掉; 计算值把个数钳到至少 1,
  `jump-none` 至少 2)、`linear()` (计算值把每个点的位置补全: 头是 0%、尾是 100%、中间没写的按前后均分、不许往回走; 位置用双精度算、最多 6 位小数,
  百分比直接读原文的数字, 不然 `33.333333%` 过一遍单精度就变了).
- 两个简写每项里各部分任意顺序, 序列化省掉初始值: `transition` 是「属性 时长 缓动 延迟 行为」, `animation` 是「时长 缓动 延迟 次数 方向 填充 状态 名字」.
  `animation` 还把 `animation-timeline` 重置成 `auto`, 时间线不是 `auto` 时读不出简写; 也把两个 `animation-range-*` 重置成 `normal` (只重置不设置,
  WPT 的简写测试查这两个; webref 不列, 例外文件记了), 它们不是 `normal` 时同样读不出 `animation`.
- `scroll([<scroller>] || [<axis>])`: 序列化省掉默认的 `nearest` 和 `block`, 两项都写时先写滚动容器. `view([<axis>] || [<inset>{1,2}])`: inset 每项是
  `auto` 或长度百分比, 两项相同时只写一项, 都是 `auto` 时不写.
- `animation-range-start` / `-end`: `normal`、长度百分比, 或范围名 (`cover`、`contain`、`entry`、`exit`、`entry-crossing`、`exit-crossing`、`scroll`) 跟一个可省的偏移;
  偏移等于默认值时省掉 (start 是 0%, end 是 100%, 计算值算完再比一次, 所以 `calc(50% + 50%)` 的计算值也省掉). 简写 `animation-range` 每项是
  「start [end]」, 省掉 end 时: start 带范围名就是同名范围的 100%, 不然是 `normal`; 序列化时 end 正好等于这个隐含值 (或 start 没有范围名时 end 是 `100%`)
  就不写. 两个长写项数不同时读不出简写.
- 时间线的声明: `scroll-timeline-name` / `view-timeline-name` (`none` 或带 `--` 的名字)、`-axis` (`block`、`inline`、`x`、`y`)、`view-timeline-inset`
  (每项一到两个 `auto` 或长度百分比, 两个相同时只写一个)、`timeline-scope`; 简写 `scroll-timeline` 每项「名字 [轴]」, `view-timeline` 每项「名字 [轴 || inset]」,
  轴是 `block`、inset 是 `auto` 时不写, 长写项数不同时读不出简写. webref 的 `view-timeline` 长写表只列名字和轴 (它的语法里有 inset, 两处自相矛盾),
  我们照语法和规范, 例外文件记了一条.
- 没做: 解析时就能算出常数的 `calc()` 的范围检查 (2 条).

#### 阴影、滤镜和别的效果

- `box-shadow`、`text-shadow`: 颜色、两到四个长度、`inset` 任意顺序, 长度要连着; 序列化是「颜色 x y 模糊 扩展 inset」, 指定值只写给了的;
  计算值没写颜色的是 `currentcolor`, `box-shadow` 总是四个长度、`text-shadow` 三个.
- `filter`、`backdrop-filter`: `none` 或一串函数 (`blur`、`brightness`、`contrast`、`grayscale`、`invert`、`opacity`、`saturate`、`sepia`、`hue-rotate`、
  `drop-shadow`、`url()`). 参数可以省 (指定值照写 `blur()`); 计算值补上默认值, 百分比换成数, `grayscale`、`invert`、`opacity`、`sepia` 夹到 1 以内
  (指定值里 `300%` 写成 `100%`), `drop-shadow` 是「颜色 x y 模糊」三个长度, 没写颜色的是 `currentcolor`. 负的量、带扩展或 `inset` 的 `drop-shadow`
  是无效值.
- `contain` (按 `size`、`layout`、`style`、`paint` 的顺序写; 计算值里 `layout style paint` 并成 `content`, 再加 `size` 并成 `strict`)、`clip`
  (`rect()` 四条边用逗号或全用空格)、`scrollbar-width`、`scrollbar-gutter`、`scrollbar-color`.
- `content-visibility` 变了要重建盒子: 跳过的内容没有盒子.
- `cursor` 的热点收任何数学函数, 计算值时求值 (`calc(7 * sign(1em - 18px))`、`calc(4 * sibling-index())`), WPT `css-ui/cursor-calc-hotspot.html`,
  Firefox 和 Safari 都过.
- **`app-region`** (别名 `-webkit-app-region`; `none` / `drag` / `no-drag`, 不继承, 不可动画, 影响重画): 没有规范, Chrome 和 Electron 用它在窗口控件浮层下
  标出拖动窗口的区域. acss 只给计算值, 拖动区 (`drag` 的盒减去 `no-drag` 的盒) 由宿主按排版算. webref 没有它, 例外文件记了一条 (`exists`).
- `object-fit` 含 `[contain | cover] || scale-down` (`contain scale-down` 写成 `scale-down`)、`object-position` (`<position>`)、`object-view-box`
  (`inset()` / `rect()` / `xywh()`)、`image-orientation`、`image-resolution` (`snap` 只能在头或尾).
- `dynamic-range-limit` (计算值把嵌套的 `dynamic-range-limit-mix()` 展平成 `standard` / `constrained` / `no-limit` 三个归一化的权重, 只剩一个时写关键字)、
  `text-fit` (百分比不设上限, 计算值省掉默认的 `consistent`)、`fit-tolerance`.
- `accent-color` (`auto | <color>`, 继承): `currentcolor` 的计算值就是 `currentcolor`, 继承它的后代照自己的 `color` 解 (Chrome 159 实测). 画控件的宿主读
  `ComputedStyle::accent_color()`: 解好的颜色, `auto` 是 `None` (用宿主默认的强调色). 控件上的勾用白还是黑由宿主按对比度定.
- `zoom`、`orphans`、`widows`、`will-change`、`overflow-clip-margin`、`view-transition-name`、`view-transition-class`、
  `view-transition-group`、`scroll-initial-target`、`scroll-target-group`、`frame-sizing`. `zoom` 不乘进别的长度的计算值, 见
  [host-interface.md](host-interface.md)「计算值的类型归谁」.
- 没做:
  - `box-shadow` 拆成五个长写: webref 有, 但 WPT 的简写测试要分清「没写模糊」和「写了 0」, 拆开后长写存的是 0, 现在过的这些会不过.
  - `link-parameters` (值里的 `var()` 要在计算值时替换)、`shape-inside` (WPT 的写法和 webref 的文法对不上).

#### 网格

- `grid-template-columns` / `-rows`: `none`、轨道列表、`subgrid` 加线名列表. 轨道尺寸是长度 / 百分比、`fr`、`min-content`、`max-content`、`auto`、
  `minmax()` (最小值不能是 `fr`)、`fit-content()`; `repeat()` 的次数是正整数或 `calc()` (超过 `GRID_REPEAT` 钳到它)、`auto-fill` 或 `auto-fit`, 不能嵌套;
  自动重复最多一个, 有它时它外面的轨道都得是固定尺寸, 它里面的照 WPT 的期望可以是任意轨道尺寸; 两组线名不能挨着, 空的 `[]` 丢掉; 线名不能是
  `auto` / `span`. 解析值要排版 (给出每条轨道的实际宽度).
- `grid-template-areas`: 每行一个字符串, 规整成单个空格分隔、一串点写成一个 `.`; 各行列数相同, 同名的格子要拼成矩形.
- `display: grid-lanes` / `inline-grid-lanes` (css-grid-3, 瀑布流) 的项和网格项一样块化. `grid-lanes-direction` 是 `normal` 或 `row` / `column` 加
  `fill-reverse`、`track-reverse` (任意次序; 指定值照写的次序, 计算值 `fill-reverse` 在前), `grid-lanes-pack` 是 `normal` / `dense`. 简写 `grid-lanes` (`parse_grid_lanes`):
  一个区域字符串、一组轨道、一个方向, 任意次序, 至少一样; 方向省了是 `column`. 方向是 `row` 时轨道归 `grid-template-rows`、区域一格一行, 不然归
  `grid-template-columns`; 序列化总写方向, 区域不止一条轨道宽的写不出来.
- `grid-auto-columns` / `-rows`、`grid-auto-flow` (`row dense` 写成 `dense`)、`grid-row-start` / `-end`、`grid-column-start` / `-end` (`span`、整数、名字
  任意顺序, 序列化成「span 数 名字」; 带名字的 `span 1` 省掉 1), 简写 `grid-row`、`grid-column`、`grid-area` (`grid-lines`).
- 简写 `grid-template` (`src/properties/grid.rs`): `none`、`行 / 列`、带区域字符串的写法: 每行「线名? 字符串 行高? 线名?」, 相邻两组线名并成一组,
  没写行高是 `auto`, 后面可跟 `/ 列` (不能有 `repeat()`). 简写 `grid`: `grid-template` 的全部写法, 加 `行 / auto-flow dense? 列宽?` 和
  `auto-flow dense? 行高? / 列`. 序列化: 区域是 `none` 时写 `行 / 列` (都是 `none` 写 `none`); 有区域时把行模板拆回每行, 行高是 `auto` 的不写,
  行模板里有 `repeat()`、轨道数和字符串数对不上的读不出 (空串). WPT 两个简写的解析测试全过 (146 和 136 条).

#### 多栏、滚动和间隔装饰

- 多栏: `column-count`、`column-width`、`column-height`、`column-fill`、`column-span`, 简写 `columns` (写法 `columns`: 宽和栏数任意顺序, `auto`
  归没写的那个, 后面可以跟 `/ 高`).
- 滚动: `scroll-margin-*` 和 `scroll-padding-*` 的物理、逻辑长写和简写, `scroll-snap-type`、`scroll-snap-align`、`scroll-snap-stop` (WPT 的
  `scroll-snap-stop: before` 不收, webref 没有这个值, 1 条不过). `contain-intrinsic-width` / `-height` (逻辑的 `-inline-size` / `-block-size`,
  简写 `contain-intrinsic-size`).
- **间隔装饰** (css-gaps-1, `values/gaps.rs` 和 `src/properties/gaps.rs`): `column-rule-width` / `-style` / `-color` 和 `row-rule-*` 是列表. 列表是逗号分隔的项,
  一项是一个值或 `repeat(<次数> | auto, <值>#)`; `repeat()` 不展开, 次数可以是 `calc()` (计算值取整、至少 1), 整个列表至多一个 `repeat(auto, …)`,
  值的个数 (含 `repeat()` 里的) 上限 1024 ([stability.md](stability.md)「上限」). 只有一个值时写法就是单个值.
  - 宽度的计算值照 css-gaps 是「绝对长度的列表, 按边框宽度取整」, 样式是 `none` / `hidden` 时也不变 0 (和 `border-*-width` 不一样;
    WPT `column-rule-width-computed.html` 也这么要).
  - 简写 `column-rule` / `row-rule` (写法 `gap-rule`): `<gap-rule>` 是宽度、样式、颜色任意顺序至少一个, 整个值是它的列表 (同样可以 `repeat()`),
    拆成三个结构相同的长写列表, 没写的部分取初始值. 序列化反过来: 三个长写的结构 (项数、每项是不是 `repeat()`、次数、`repeat()` 里的个数) 对得上
    才写得出, 每条规则省掉等于初始值的部分 (都省掉时写 `medium`, WPT `column-rule-valid.html` 只收它), 对不上是空串 (WPT `gap-decorations-rule-shorthand-from-longhands.tentative.html`).
    计算值同样处理, 宽度和颜色已是计算值、不等于初始值的写法, 所以只省 `none` 的样式. `rule` 设列和行两组, 两组一样才写得出;
    `rule-width` / `-style` / `-color` / `-break` / `-visibility-items` 是 `same`.
  - `column-rule-break` / `row-rule-break` (`none` / `normal` / `intersection`)、`*-rule-visibility-items` (`all` / `around` / `between` / `normal`)、
    `rule-overlap` (`row-over-column` / `column-over-row`) 是关键字.
  - 端头和交汇处的内缩: 八个长写 `{column,row}-rule-inset-{cap,junction}-{start,end}`, 值是 `<length-percentage>` (可以是负的) 或 `overlap-join`,
    计算值保留百分比. 简写 `*-rule-inset` (写法 `inset`): `端头 [/ 交汇]?`, 两组各 1 到 2 个值, 没写交汇时和端头一样; 四个都一样时写一个值,
    不然总是写全 `a b / c d`; `*-rule-inset-cap` / `-junction` 是 `pair`, `*-rule-inset-start` / `-end` 是 `same`; `rule-inset` 和
    `rule-inset-cap` / `-junction` (写法 `pair-repeat`, 列和行用同一对) 设两组.
  - WPT `css/css-gaps/parsing/` 全过; 这些属性 webref 都有, 没有例外. 只有值, 宿主不画间隔装饰.

#### 形状

`values/shape.rs`: `clip-path` (`none`、`url()`、基本形状和参考框任意顺序各至多一个)、`shape-outside` (`none`、图、基本形状和框)、`shape-margin`、
`shape-image-threshold`.

- 基本形状是 `inset()`、`xywh()`、`rect()`、`circle()`、`ellipse()`、`polygon()`、`path()`、`shape()`. 序列化写最短的: 四条边和圆角照 `margin` /
  `border-radius` 的规矩并, 圆角全 0 不写 `round`, `closest-side` 的半径、`nonzero`、`round 0px`、`ccw`、`small`、`rotate 0deg`、和形状连着写的默认框
  (`clip-path` 是 `border-box`, `shape-outside` 是 `margin-box`) 都省掉; `shape()` 的控制点 `from` 后面是默认锚点的省掉 (`to` 命令默认 `origin`,
  `by` 命令默认 `start`). 位置用 `<position>` 的写法 (三个值的不收).
- 计算值: `xywh()` 和 `rect()` 换成 `inset()` (`rect()` 的 `auto` 是 0%), 关键字位置换成百分比, `hline to left` 这类换成 `0%` / `50%` / `100%`.
  `path()` 的路径计算值都照原样留相对命令 (插值时 `path()` 对 `shape()` 要分 `by` / `to`); `shape-outside` 序列化计算值时换成绝对命令:
  两边的 WPT 期望不一样 (`clip-path-computed.html` 和 `shape-outside-computed.html`), 各照各的.
- `ellipse()` 收一个半径 (`ellipse(3%)`、`ellipse(closest-side)`): WPT 的 `clip-path-valid.html` 要求收, `css-shapes/shape-functions/ellipse-function-invalid.html`
  要求不收, 两个文件冲突, 照前者和规范现在的文法 (后者 4 条不过).

#### 锚点定位和容器

- **`position-area`** (css-anchor-position-1, 不继承, 离散, 影响排版; `values/anchor.rs`): `none` 或一两个关键字. 关键字分九类: 横轴 (`left`、
  `span-x-start`、`self-x-end` …)、竖轴、`block-*`、`inline-*`、`self-block-*`、`self-inline-*`、不定轴的 `start` / `end` 那组、不定轴的
  `self-start` / `self-end` 那组、两轴都行的 `center` / `span-all`.
  - 存成规整后的一对 (第一项横轴或块方向, 第二项竖轴或行内方向): 只写一个时, 定了轴的那个另一半是 `span-all`, 不定轴的两半相同; 两个定了轴的必须是
    一横一竖 (或块和行内、self 的块和行内), 和 `center` / `span-all` 配时按轴放; 两个都不定轴的照写的顺序 (`start` 那组和 `self-start` 那组不能混).
  - 序列化: 两半相同写一个, 定了轴的配 `span-all` 只写定了轴的那个, 别的写两个 (`center span-all`、`start span-all` 写两个).
  - 计算值照规范「Computed Value and Serialization of <position-area>」和 WPT `position-area-computed.html`: 块和行内两个都写了时换成不定轴的短写法
    (`block-start inline-end` → `start end`, 两半相同写一个), 块方向的配 `center` 也换短写法 (`block-start center` → `start center`, `center inline-end`
    → `center end`), 不定轴的配 `span-all` 按位置换成定了轴的 (`start span-all` → `block-start`, `span-all start` → `inline-start`). 本机 Chrome 158 这几种也一样.
- **`position-try-order`** (`normal` 或 `most-width` / `most-height` / `most-block-size` / `most-inline-size`)、`position-try-fallbacks` 和简写
  `position-try` (写法 `position-try`: `<'position-try-order'>? <'position-try-fallbacks'>`, 序列化时 `normal` 不写; 两个长写都不继承、离散、影响排版).
  `position-try-fallbacks` 是 `none` 或逗号分隔的项, 每项是 `<dashed-ident> || <try-tactic>` 或一个 `position-area` 的值. `<try-tactic>` 是 `flip-block`、
  `flip-inline`、`flip-start`、`flip-x`、`flip-y` 里不重复的几个, 照写的顺序留着 (WPT 这样期望); 名字和它们一起写时名字写在前面 (`flip-y --foo` →
  `--foo flip-y`), 名字只能在这一串的头或尾, 不能夹在中间. 项里的 `position-area` 指定值和计算值都照上面的规矩 (本机 Chrome 158: `block-start inline-end`
  的计算值是 `start end`). 项数上限 `POSITION_TRY_FALLBACKS` ([stability.md](stability.md)「上限」). 名字可以用 `ident()` 拼 (WPT
  `position-try-ident-function.html`), 走的是 `ident()` 在计算值时的通用替换.
- `position-area` 占的那块由 `Area::region(包含块的轴, 盒子的轴)` 换成横竖两个方向各从第几条线到第几条线 (`Tracks`, 0 到 3: 包含块的边、锚点的两条边、包含块的边).
  锚点函数见上表「锚点函数」, 按锚点算的样式见 [cascade.md](cascade.md)「锚点函数」.
- **容器**: `container-type`、`container-name` 和简写 `container` (`名字 / 类型`). `@container` 和容器单位怎么求值见
  [host-interface.md](host-interface.md)「`@container`」和 [incremental.md](incremental.md).

#### 旧名

- webref 标了 `legacyAliasOf` 的 64 个名字 (`-webkit-transform`、`-webkit-box-shadow`、`-webkit-transition`、`-webkit-flex`、`grid-gap`、`font-stretch` …),
  除了 6 个 `-webkit-mask-box-image*` (目标 `mask-border*` 在表里, 别名还没加), 都是表里的别名 (长写和简写都有). 另有 `-webkit-user-select`
  (webref 里是单独的属性) 当 `user-select` 的别名.
- 别名一般和目标属性一样解析. 例外 (`ParseMode::WebkitLegacy`, 名字在 `WEBKIT_LEGACY`): 用 `-webkit-perspective` 和 `-webkit-transform` 这两个名字写时, 透视的长度可以不带单位,
  当成 px (`-webkit-perspective: 1000` 是 `1000px`, `perspective(25)` 是 `perspective(25px)`; WPT `webkit-perspective-valid.tentative.html` /
  `webkit-transform-valid.tentative.html`, Chrome 和 Firefox 都这样). 样式表、CSSOM 的 `setProperty` 和 `CSS.supports` 三处都按名字选这个模式.
  同一个模式还管: `-webkit-border-radius: 10px 20px` (没有斜杠的两个值是横、竖两个半径, 不是对角)、`-webkit-mask-clip` / `-origin` 的 `border` / `padding` / `content`、
  `-webkit-mask-composite` 的 `source-over` / `source-in` / `source-out` / `xor`、`-webkit-line-break: after-white-space`.
- webref 没有而 Chrome 159 认的 `-webkit-` 名字也是别名: 逻辑方向的旧名 (`-webkit-margin-before`、`-webkit-padding-start`、`-webkit-border-end-color`、`-webkit-logical-width` …)、
  `-webkit-column-*`、`-webkit-text-emphasis*`、`-webkit-shape-*`、`-webkit-box-decoration-break`、`-webkit-opacity`、`-webkit-writing-mode`、`-webkit-font-feature-settings` 等.
  块里存的和写出来的是新名字 (Chrome 对其中一部分留原名).
- 2009 年的弹性盒 (`display: -webkit-box`) 有自己的长写 `-webkit-box-align` / `-pack` / `-direction` / `-flex` / `-ordinal-group` (`-webkit-box-orient` 本来就有), 不是新属性的别名:
  Chrome 里两套互不影响, 新属性在旧盒子里不起作用. `-webkit-font-smoothing`、`-webkit-tap-highlight-color`、`-webkit-user-drag` 也是单独的长写.
- 没做的: `-webkit-box-reflect`、`-webkit-user-modify`、`-webkit-mask-box-image*`、`-webkit-perspective-origin-x` / `-y`、`-webkit-transform-origin-x` / `-y` / `-z`、`-webkit-locale`、
  `-webkit-rtl-ordering`.
- `-webkit-column-break-*` (`always` ↔ `column`)、`-webkit-text-combine` (`horizontal` ↔ `all`)、`-webkit-ruby-position` (`before` ↔ `over`, `after` ↔ `under`) 和下面的 `page-break-*` 一样是旧简写.
- 旧简写 `page-break-before` / `-after` (`always` ↔ `page`, `auto` / `left` / `right` / `avoid` 原样) 和 `page-break-inside` (`auto` / `avoid`), 写法
  `legacy-break`; 新长写的别的值 (`column`、`avoid-page` …) 让旧简写读出空串. 例外文件记了三条.

#### SVG 呈现属性

`DeclarationBlock::presentation_attributes` 把宿主交的 (属性名, 原文) 一条条变成声明 (`ParseMode::SvgAttribute`), 照 SVG 2 types.html「Attribute syntax」:

- 原文当这个属性的值解析 (不是声明: 带 `!important` 的不合法; CSS 通用关键字和 `var()` 照常认, `var()` 层叠时替换完也按这个模式再解析).
  文法里的 `<length>` / `<length-percentage>` 也收 `<number>` (当 px), `<angle>` 也收 `<number>` (当 deg): `x="10"`、`stroke-width="2"`、
  `transform-origin="1 1"`、`font-style="oblique 10"`. 写在样式表和 `style` 里不带单位照样不合法. 这个模式靠一个线程局部的开关
  (`values::Leniency::SvgNumbers`, 解析这条值的时候开, 出来就关) 让长度和角度的解析认数, 不用给每个属性的解析函数加参数.
  `calc()` 里的类型不跟着放宽 (`x="calc(10)"` 不合法), `filter` 的 `blur()` 和 `hue-rotate()` 里也不 (`blur(3)` 不合法, `drop-shadow(1 2 0 red)` 合法, 同 Chrome 159).
- 不合法的丢掉 (这个属性当没写, 照 Chrome 和 Firefox; 规范说当写了初始值, 没有 WPT 测).
- `d`: 原文是路径数据 (不是 `path("…")`). 出错时照 SVG 2 paths.html「Error handling in path data」留出错那条命令之前的部分
  (`M 0 0 L 10 10 20` 是 `path("M 0 0 L 10 10")`), 一条都没留下 (空、开头不是 `M`) 是 `none`.
- `transform` (宿主也把 `gradientTransform`、`patternTransform` 交成这个名字): 照 css-transforms-1 §6.2 的 SVG 写法, 不是 CSS 的:
  `matrix` / `translate` / `scale` / `rotate` / `skewX` / `skewY` 区分大小写, 参数只能是数 (逗号可省, `translate(10-5)` 是两个数), 函数之间逗号可省.
  `translate` 的数当 px, `rotate` / `skew*` 的当 deg, `rotate(a cx cy)` 存成 `translate(cx, cy) rotate(a) translate(-cx, -cy)` (§6.3).
  空串是 `none`; 写错一处整条丢掉. 函数个数的上限和 CSS 的一样 (`TRANSFORM_FUNCTIONS`).

#### 怪异模式的值

照 [Quirks Mode](https://quirks.spec.whatwg.org/) 的两条, 在怪异模式的文档 (`ParseMode::Quirks`, 见 [host-interface.md](host-interface.md)「怪异模式」) 里, 只给
`src/properties/quirks.rs` 里列的属性. 和 SVG 呈现属性用同一个线程局部的开关 (`values::Leniency`), `calc()` 和别的函数里都不放宽 (`clip` 的 `rect()` 除外).

- **不带单位的长度** (`QuirkyLengths`): 数当 px. `width: 20`、`margin: auto 20`、`text-indent: 20 hanging`. 给物理方向的尺寸、外边距、内边距、inset、边框宽度
  (和 `margin`、`padding`、`border-width`), `font-size`、`letter-spacing`、`word-spacing`、`text-indent`、`vertical-align`、`border-spacing`、`clip`、`background-position`,
  另有规范没列而 Chrome 认的 `mask-position`. 别的简写 (`border`、`font`、`background`、`inset` …) 和逻辑属性不认.
- **不带 `#` 的颜色** (`QuirkyColors`): `color`、`background-color`、四条边的颜色和 `border-color`. 标识符照原样, 非负整数和「非负整数 + 单位」前面补 0 到 6 位, 得到的不是 3 或 6 个
  十六进制数字就不是. 所以 `abc` 是 `#abc`, `123` 是 `#000123`, `1e3a` (指数) 不合法.

样式表 (含 `@supports`、`@import` 的 `supports()`、`@keyframes`)、`style` 属性和 CSSOM 里改它们都认; `var()` 替换后的再解析跟着所在的声明. `CSS.supports` (`Engine::supports`、
`supports_declaration`)、脚本动画的关键帧、媒体和容器查询、注册属性的值和 `attr()` 的类型不认. 这些都是 Chrome 159 实测的, 有两处没有照它: Chrome 的 `style.color = "123"`
走快路给 `#112233` (和它自己的样式表不一样), 网格轨道的 `fit-content(20)` 它也认 (规范没有).

#### 替换函数: 自定义属性名、`var()`、`attr()`、`ident()`、`if()`

层叠时怎么替换、环怎么判见 [cascade.md](cascade.md)「层叠」; 这里是值的规矩.

- 自定义属性不在表里, 按名字的 `--` 认; 只有 `--` 两个字符的不是名字 (声明丢掉, `@property --` 无效, `var(--, 后备)` 用后备, WPT `variable-declaration-29.html`).
  `var()` / `inherit()` 的名字按记号解析 (转义要解开: `var(--\30)` 就是 `--0`), 后备值和自定义属性的值一样不许在自己这一层出现 `!` 和 `;`
  (`var(--a, !important)` 整条无效).
- **`ident()`** (css-values-5): 和 `var()` 一样是「任意替换函数」, 解析时只看形状 (不能空、顶层不能有逗号、`{}`、`!`、`;`), 计算值时把参数里的字符串、
  标识符、非负整数 (含能直接算出整数的 `calc()`) 接成一个标识符, 别的就在计算值时无效. 要元素上下文才算得出的 `calc()` (`sign(1em - 1px)`):
  长写属性替换时按这个属性算值的上下文算 (字体属性的 `em` 是父元素的字号), 自定义属性的值里替换时没有元素上下文, 仍算无效.
- **`if()`** (css-values-5, `substitute::conditional`): `if(条件: 值; …; else: 值)`, 取第一个成立的分支的值, 别的分支不读; 一个都不成立就在计算值时无效.
  解析时只看形状 (每个分支有非空的条件和冒号, 自己这层没有 `!`), 不合的整条声明丢掉.
  - 条件先替换再读: `style()` 外面的替换函数先换掉 (`if(var(--else): …)` 换出 `else` 就是 `else`, 换不出来当不成立), `style()` 里面的留到比较时才换,
    所以 `style(not (--x: var(--无效)))` 成立. 条件是 `style()`、`media()`、`supports()` 用 `not` / `and` / `or` 和括号连起来的, 三值逻辑,
    不认得的是「不知道」, 读不懂的整个不成立.
  - `style()` 问的是元素自己的自定义属性, 比较和 `@container style()` 是同一份 (`style_question::Element`), 一处不同: 要比的值替换后无效时,
    `@container` 里等于初始值, 这里不等于任何值. 有类型的注册属性两边都按元素的上下文算成计算值再比.
    `media()` 收一个媒体特性、条件或带类型的查询 (不收逗号列表); `supports()` 和 `@import` 的 `supports()` 一样, 声明按文档的模式 (怪异模式) 解析.
  - 读过的条件带污染 (`attr()`), 取到的值就带污染, 不管那个条件成不成立.
- **自定义函数** (css-mixins, `@function --f(--x <类型>: 默认值) returns <类型> { … }`, 调用写 `--f(…)`; `substitute::functions`). 名字分大小写.
  - 规则在 `stylesheets::function` 里解析: 参数和返回值的类型是一个语法分量或 `type(<语法>)`; 有类型的参数, 默认值要合语法、不能是全局关键字.
    规则体里只认 `result` 描述符、自定义属性 (局部变量) 和 `@media` / `@supports` / `@container`; `!important` 的声明丢掉, 同名的后面的赢.
  - 层叠时按「树、名字」查函数表 (`functions::Functions`, `Stylist` 建表时按层的先后放): 从写调用的那条声明所在的树找起, 往外到文档;
    函数体里的调用从函数定义所在的树找起. `@media` 和 `@supports` 建表时就定下来, `@container` 每次调用按元素求值, 问过的容器和别的规则一样记账.
  - 每次调用是两层帧 (参数一层, 局部变量一层). `var()` 从最里层的帧往外找, 经过调用者的帧, 最后是元素的自定义属性. 实参在调用者的帧里求值.
    实参不合类型用默认值, 没有默认值是无效 (仍然挡住外面的同名变量); 没写的实参又没有默认值, 整个调用无效. 实参里的全局关键字是普通文字 (Chrome 159 这样). 局部变量写 `initial` 是参数的值, `inherit` 和 `inherit()` 是调用者看到的值,
    别的全局关键字是无效. 实参多了、没有 `result`、结果不合返回类型, 整个调用在计算值时无效.
  - 有类型的值按元素算成计算值 (`em` 按写调用的那个属性的规矩, 所以 `font-size` 里按父元素), 颜色里的 `currentcolor` 留着.
  - 局部变量和默认值都要先求 (没用到的也求), 所以藏在里面的环也算数. 环从哪层开始, 那层往里全部无效, 后备也不用.
  - 污染 (`attr()`) 跟着实参、局部变量和结果走. 有调用的值不进替换缓存.
- **`attr()`** (css-values-5): `attr(名字 类型?, 后备?)`. 元素是 HTML 文档里的 HTML 元素时名字按小写查 (`attr(data-Name)` 读 `data-name`).
  - 不写类型或 `raw-string` 给属性值的字符串; 属性不存在又没后备时, 不写类型的是空串 (`content: attr(x)` 这种), 明写 `raw-string` 的在计算值时无效
    (WPT `attr-all-types.html`, Chrome、Firefox 都这样).
  - 名字可以带命名空间前缀 (`attr(color|myAttr)`): 前缀按声明所在样式表的 `@namespace` 查 (解析样式表时, 值里有 `attr(` 的声明带上这张表:
    `Unparsed::namespaces` / `CustomValue::namespaces`), 查不到的前缀当属性不存在 (用后备, WPT `attr-namespace-non-existing.html`), `|名字` 是不带
    命名空间, `*|` 不合法; 内联样式没有前缀表.
  - `number` 和单位 (`px`、`%` …) 把属性值当数字再接上单位. `type(<语法>)`: 属性值先当 `<declaration-value>` 解析 (有坏记号或多出的右括号就算不合法,
    用后备), 里面的 `var()` / `attr()` / `env()` / `ident()` 照样替换, 再用 `@property` 的语法检查, 合语法的按指定值重新写一遍 (`3EM` 写成 `3em`,
    `Syntax::specified`), `type(*)` 原样; 不合法、不合语法都用后备, 没后备就在计算值时无效; `type()` 的语法里有 `<url>` 的算不合法 (css-values-5:
    `attr()` 的值不许当 URL 用, WPT `attr-parse-url.html`).
  - 属性值里又引用了正在替换的属性 (`data-a` 里写 `attr(data-a type(*))`, 或绕几层回来) 是属性环: 错一路传回闭环的那个 `attr()`, 用它的后备
    (中间几层的后备不用); 经 `var()` 绕回正在求的自定义属性的是普通的 `var()` 环, 在计算值时无效. 不写类型的 `attr()` 不替换属性值里的东西,
    但引用正在替换的属性也算环 (WPT `attr-cycle.html`).
- **来自属性的值不能变成地址** (css-values-5 的 attr 污染): 不这样的话页面能用 `image-set(attr(...))` 把元素属性里的数据拼进请求地址发出去.
  - 每一次替换 (`var()`、`attr()`、`inherit()`、`env()`、`ident()`) 的结果整个算一段, 只要它用到了带污染的值 (`attr()` 本身; 名单里的自定义属性;
    名字参数 `var(attr(...))` 是带污染算出来的; 用上的后备里有带污染的) 这一段就带污染.
  - 普通属性替换完以后看输出: 带污染的段落在 `url()`、`src()`、`image-set()`、`image()`、`cross-fade()` 里面 (含没加引号的 `url(...)` 记号) 时整条声明
    在计算值时无效 (`substitute::taints_a_url`), 别处的不管 (`background-image: var(--带污染的none), url(干净的)` 照常).
  - 自定义属性不是地址的位置, 带污染的值照样存下 (`--x: image-set(attr(data-u))` 读出来是 `image-set("...")`), 只把名字记进元素的污染名单
    (`ComputedStyle::custom_taint`, 随继承走, 重新声明成普通值就摘掉; `inherit`、`unset` 和计算值时无效而退回继承值的, 标记跟着父元素的值; 注册的长度算出来以后重读的那一遍也重算标记), 之后被引用时这一段带污染; 注册成非 `*` 语法的自定义属性, 带污染的值里有上面那些
    函数时在计算值时无效 (取初始值).
  - 动画给自定义属性的值也带污染: 插值和相加的结果只要有一头带就带, 翻过去的值照那一头 (`running.rs` 的 `MovingCustom`), 做成声明块时记在
    `CustomValue::tainted`, 层叠取到这条声明就把名字记进名单.
  - 自定义属性的动画和过渡把两头的污染带到中间的值上 (`MovingCustom::joined`).

## 值类型

每个值两层类型, 和 stylo 一样:

- **指定值**: 解析出来的样子, 还带着相对的东西 (`em`、`%`、`currentColor`、`calc()`).
- **计算值**: 相对于这个元素算完的样子. 长度是 `f32` 的 CSS 像素; 百分比留着 (要排版才知道基准). 角度 (`ComputedAngle::Deg`) 是 `f64` 的度:
  `rad` / `grad` / `turn` 换成度在 `f64` 里算, 插值结果也不回落到 `f32`, 因为 `skewX()` 的 `tan` 在渐近线附近会把 `f32` 的末位误差放大到可见
  (`transform-interpolation-001.html` / `-004.html` 的 `skewX(10rad)` → `skewX(20rad)` 外推到 2 时差 9e-5, Chrome 用 `double`).

每个值类型实现 `values` 里的几个 trait:

| trait | 做什么 |
| --- | --- |
| `Parse` | 从 cssparser 的记号解析出指定值 |
| `ParseAnchored` | 收锚点函数的类型 (长度百分比那几种) 另外实现, 带上允许的函数 (见上表「锚点函数」) |
| `ToComputed` | 指定值 + 上下文 (`Context`) → 计算值; 关联类型 `Computed` 就是计算值的类型 |
| `ToCss` | 序列化, 指定值和计算值的类型各自实现 (`cssText`、`getComputedStyle` 用) |
| `ToResolved` | `getComputedStyle` 的解析值; 和计算值写法一样的用 `resolved_as_computed!` 宏接到 `ToCss` |
| `animate::Animated` | 计算值之间的插值、相加、累加 (动画用), 实现在指定值的类型上; 计算值的类型实现 `animate::Lerp` |

都是手写的 impl, 没有派生宏 (只有一个 crate, 不依赖 syn / quote). 省重复的办法:

- 只有关键字的属性, build.rs 从表的 `keywords` 生成枚举和它的四个 trait (见上「生成什么」).
- 一族形状相同的值类型用所在模块的 `macro_rules!` 定义: `length.rs` 的 `size_type!`、`align.rs` 的 `align_type!`、`text.rs` 的 `spacing_type!`、
  `background.rs` 的 `keyword_item!`; 插值那边 `animate/mod.rs` 的 `animated!` (把 `Animated` 接到计算值的 `Lerp` 上, 带取值的范围 `Bound`:
  `All` / `NonNegative` / `AtLeastOne` / `Unit`)、`same_or_lerp!`、`discrete_for_now!`.
- 长度百分比有一头是 `min()`、`max()` 这种要等基准的, 插值写成 `calc((0.75 * 头) + (0.25 * 尾))`; 套得超过 `CALC_NODES` / `CALC_SIZE_DEPTH` 就不能插值.
- 按属性的分发 (按 `LonghandId` 解析、算、序列化、插值) 都是生成的 `match`.

算的时候:

- **算的上下文** (`values::Context`): 父的计算值里要用的 (字号、行高、颜色)、已经算好的先算属性 (字号、行高、书写模式、配色方案…)、设备、根元素的字号
  和行高、宿主的字体度量 (`metrics`)、容器的尺寸 (`container`)、兄弟序号 (`siblings`)、`random()` 的基值 (`random`); 后几样是用到才调的回调.
  用到了哪些相对的东西记在结果的标记上 (`Uses`: 字体相对单位、根字号单位、视口单位、容器单位、行高、配色方案、兄弟序号、显式继承了不继承的属性、
  `attr()`), 失效和缓存按这些标记判断.
- **数值都是有限的**: NaN 算作 0, 无穷钳到最大的有限值 (css-values-4 的规定), 在算出计算值的地方统一做. 整数饱和, 不回绕. 颜色 (`lab()` 这类和
  `color()`) 的分量钳到最大有限值的, 写出来时写成 `calc(infinity)` / `calc(-infinity)` (WPT `color-computed-lab.html`: `lch(50 calc(infinity) 0)`
  的计算值照原样).

### `calc()`

- 解析成一棵树, 节点数 (`CALC_NODES`) 和嵌套深度 (`PARSE_NESTING`) 有上限, 超了这条声明无效; 按量纲合并时求量纲的递归 (`dimensions`) 深度也拿
  `CALC_NODES` 截 ([stability.md](stability.md)「上限」).
- 算的时候尽量化简: 只剩加减乘除的, 化成「像素 + 百分比」两个数; 化不掉的留树. 乘积里夹着化不掉的项时, 两边的数和带单位的叶子照样合并
  (`sibling-index() * 2rad * pi` → `360deg * sibling-index()`). 只有一个参数的 `min()` / `max()` 化简成那个参数 (css-values-4「simplify a calculation
  tree」; `min(1px + 1%)` 写成 `calc(1% + 1px)`, WPT `minmax-length-percent-serialize.html`).
- 一头是 `none` 的 `clamp()` 解析时就写成 `min()` / `max()`; 化不掉的三角、反三角、`pow()`、`sqrt()`、`log()`、`exp()` 在最外层时外面留着 `calc()` (都同 Chrome 159).
- `min()` / `max()` / `clamp()` 这类比较 (还有 `round()`、`mod()`、`hypot()` 这些) 里的百分比不化简, 指定值和计算值都留着 (百分比的基准可能是负的,
  比如 `background-position` 的「容器减图片」, 那时 20% 小于 10%; WPT `minmax-percentage-serialize.html`), 只有一个参数的 `min(1%)` 写成 `calc(1%)`.
  例外是百分比本身就是值、没有长度基准的地方 (`<percentage>`, 如 `linear()` 的停靠点, 和 `opacity` 这类「数或百分比」), 照常比较化简
  (`Accept::percent_comparable`).
- `mod()` 结果是 0 时带第二个参数的符号, `rem()` 结果是 0 时带第一个参数的符号 (css-values-4「IEEE-754 语义」, WPT `signed-zero.html` 的
  `mod(-1, -1)`、`rem(-1, 1)` 这类是 `-0`).
- 中间带平方单位的乘积 (`calc((1px * 1px - 2px * 3px) / 1px)`): 规范的化简只合并「乘出来是合法类型」的乘积, `px²` 不合法, 所以指定值留树 (钉住的
  Chrome 157 在测试机 A 上的指定值也是 `calc(((1px * 1px) - (2px * 3px)) / 1px)`). 计算值和使用值再按量纲算一遍 (`calc::simplify_computed`):
  加减乘除和倒数里只有叶子的子树, 按单位的幂次相乘、同幂次的相加, 最后是数或某个单位的一次方就换成那个叶子, 再照常化简 (Chrome 的计算值是 `-5px`;
  WPT `typed-arithmetic-negated-product.html` 比的是使用值).
- 乘积写出来照「sort a calculation's children」: 数、百分比、带单位的叶子在前, 其余 (和、倒数) 照原来的顺序.
- **树计数函数** (css-values-5): `sibling-index()`、`sibling-count()` 是没有参数的数学函数 (calc 的 `Func`, 类型是整数), 单独写和在 `calc()` 里都行
  (`calc(sibling-index())` 写回成 `sibling-index()`). 解析时留着, 计算值时按元素在兄弟里的位置换成数: `Context::siblings` 是个用到才算的回调,
  走选择器那份 nth 缓存 (一个父元素的兄弟一次走完, 两个方向的序号都记下), 所以没用到的元素不花钱. 用到的样式记 `Uses::SIBLINGS`, 兄弟增删时
  这些元素重算 ([incremental.md](incremental.md)). 没有元素的地方不收它们 (WPT `tree-counting/sibling-function-descriptors` / `-media-query`):
  `@page`、`@font-face`、`@counter-style` 的值里有就丢掉那一条 (`text::contains_function` 扫记号), 媒体查询里的特性值有就当不认识
  (`Condition::Unknown`, 求值是未知); 容器查询照收 (按容器元素算), 问过序号的容器记在 `Asked::counted`, 它的兄弟增删时它下面重算.
- **`progress()`** (css-values-5): `progress(no-clamp? 值, 起点, 终点)` 是 calc 的 `Func::Progress { clamp }`, 三个参数的类型要一致, 而且是数、单个维度
  (长度、角度…) 或百分比 (`10px * 10px` 这种平方不行), 结果是数. 三个参数化简成同一个单位的叶子时算掉: (值 − 起点) / (终点 − 起点), 默认夹到 0 到 1;
  起点等于终点时默认是 0, `no-clamp` 时按值等于 / 小于 / 大于起点给 0 / −∞ / +∞. 单位不同 (`em` 对 `px`) 时留着 (`progress(10em, 0px, 10em)` 照写),
  到计算值时 `em` 变成 `px` 再算. 三个都是百分比时在长度百分比里也直接算: 比值和百分比的基准无关 (基准是 0 时浏览器也给比值, WPT
  `progress-serialize.html` 的 `calc(1px * progress(abs(10%), (10% - 10%), 100% / 10))` 要 `1px`). 规范说结果「和参数的一致类型保持一致」(带百分比提示),
  这里和 `sign()` 一样直接给数, 现有的用法看不出差别. 单元测试的例子取自 `progress-serialize.html` 和 `progress-invalid.html`.

### `random()`

css-values-5「Generating Random Values」, `values/random.rs` 和 calc 的 `Node::Random`. 照钉住的 WPT 和规范现在的写法 (`<random-key>` = `auto` |
`fixed <数>` | `<dashed-ident> || element-scoped || [property-scoped | property-index-scoped | ua-…]`; 旧写法 `per-element` / `element-shared` 在 WPT 里
是无效的). 做之前查过 wpt.fyi (钉住的提交): Chrome 157 稳定版过 `random-serialize` 68/71、`random-computed` 167/173; Safari 27.2 稳定版 22/71、131/173
(多半还是旧写法); Firefox 160 稳定版 0/71 (161 beta 全过). WPT 文件都还是 `.tentative`.

- **键在解析时化简**: 规范要求解析时把省掉的键 / `auto` 换成 `element-scoped ua-属性-序号`, `property-scoped` 换成 `ua-属性`, `property-index-scoped`
  换成 `ua-属性-序号`; 属性是声明写的那个 (简写就是简写的名字, 别名是它指向的属性), 序号是这条声明里所有 `random()` 按源文字顺序数的第几个.
  这要声明一级的信息, 值的解析器拿不到, 所以在声明一级做: `parse_property_value` (所有声明都走这里: 样式表、行内、`CSS.supports`、`var()` 替换后的
  再解析) 扫值时看到 `random(` 就先把值的文字里的键改写好 (`random::simplify_keys`, 只改写合法的键; 不合法的原样留下, calc 再拒), 再解析改写后的文字.
  注册的自定义属性在算计算值和验语法时 (`cascade::custom::compute_typed`、`substitute::Scope::accepts`) 用自定义属性的名字做同样的改写; 没注册的自定义属性
  不求值, 原样留着.
- `if()` 的条件替换完以后按写 `if()` 的那条声明的名字化简 (`Substitution::with_random_keys`; `style()` 里的 `var()` 换进来的文字同样), 序号从
  `RANDOM_FUNCTIONS` + 1 接着数, 所以条件和选中的值里的 `random()` 各是各的. `@container style()` 没有声明, 里面的 `random()` 一律不收.
- calc 只认化简后的键 (`fixed`、名字、`element-scoped`、`ua-…`), 所以不在声明里的地方 (媒体查询、容器查询、关键帧选择器) 写省掉键的 `random()` 自然无效;
  写了显式键的, 媒体查询和关键帧选择器看 `Calc::random` (解析时碰到过 `random()`, 化掉了也记着) 拒掉. 一条声明里最多 `RANDOM_FUNCTIONS` (1024) 个
  `random()`, 改写后的文字不超过 `VAR_VALUE`, 超了这条声明无效 ([stability.md](stability.md)「上限」).
- **取值**: `fixed R` 直接用 R (夹到 [0, 1)); 其余的键在算计算值时由 `Context::random` 回调给出随机基值: 文档一个随机种子 (`Engine` 建的时候从标准库的
  `RandomState` 取, 宿主可以用 `set_random_seed` 换), 基值是 (种子, 名字, `ua-` 名, `element-scoped` 时再加元素和伪元素) 的哈希映到 [0, 1).
  同一个缓存名同一个值, 不用存表, 也就不用上限. 用到 `element-scoped` 的样式不进层叠结果缓存 (和读了属性、兄弟序号一样, 记 `element_read`).
- 基值代进去后, 最小、最大 (和步长) 化简成同一个单位的叶子就算掉: 没步长是 min + R × (max − min); 有步长照规范 9.3 (epsilon = step / 1000,
  最后一档离 max 不到 epsilon 时给 max); max < min 当 max = min; min 是无穷时给 min, 差是无穷时给 NaN, 步长是 +∞ 给 min, 不大于 0 或档数是无穷时
  不管步长. 化不掉的 (长度百分比里有百分数) 计算值留成 `random(fixed R, …)`, 孩子继承的是同一个 R. 指定值里 `fixed` 的那种照样在解析时算掉
  (`random(fixed 0.5, 0px, 100px)` → `calc(50px)`; 百分数在长度百分比里不算, 写回成 `random(fixed calc(0.5), 0%, 100%)`).
- 验证: `random-serialize.tentative.html` 的 71 条和 `random-invalid.tentative.html` 的 39 条在单元测试里走声明一级跑一遍 (都对); 计算值的共享规则
  (名字共享、`element-scoped` 每个元素不同、`property-scoped` 跨元素相同、步长、注册的 `<number>`、媒体查询里无效) 有单元测试
  (`src/tests.rs` 的 `random_values_share_by_cache_name`); `random-computed.tentative.html` 在 WPT 基线里跑 (不过的条目见
  `results/wpt/linux/css-css-values.json`).
- 没做: `random-item()`; 自定义函数 (`@function`) 里的 `random()` 用 `ua-函数名-…` 这样的键 (现在按写调用的那个属性的名字); `@property` 的 `initial-value` 里的 `random()`
  (什么键都算) 不算与计算无关, 注册无效 (WPT `random-computed.tentative.html` 要这样).

### 颜色

- **系统色** (`Canvas`、`Mark`、`ButtonBorder`…) 的取值由 UA 定, 表在 `src/values/color/named.rs` (浅色和深色各一个值), 照 macOS 上的 Chrome:
  `Mark` 两个方案都是黄底黑字, `Highlight` `#b5d5ff`, `ButtonBorder` (和 `ActiveBorder`、`ThreeDShadow` 这些当它的旧名字) 与 `ButtonText` 相同. Linux 上的 Chrome 有几个不一样, 所以按平台跑的 WPT 系统色测试会有差.
- `color` 的初始值 (`canvastext`) 按元素自己的 `color-scheme` 取: 写 `color: initial` 的元素, 和没有声明 `color` 的根元素, 深色方案下是白. 共用的初始样式里那份
  只是浅色的, 层叠时另算 (`cascade::Applier::initial_color`). 只改 `color-scheme`、不碰 `color` 的后代照常继承父的颜色.
- 计算值留着颜色空间和 `currentColor` (插值要用); 给使用方的是 `ComputedColor::resolve(当前颜色)` 得到的 `AbsoluteColor`, 要 sRGB 的再 `to_srgb()`.
- **透明度的精度照 Chrome** (Chrome 158 实测): 逗号写法的 `rgb()` / `rgba()` (和十六进制) 的透明度在计算值里就是 n/255
  (`color-mix(in srgb, rgba(0,0,0,0.5), rgba(0,0,0,0.5))` 是 `/ 0.501961`), 空格写法 (`rgb(0 0 0 / 0.5)`)、逗号写法的 `hsl()` / `hwb()` 和别的颜色空间
  留原值; 通道一律留原值 (`rgb(79.4, 0, 0)` 混出来是 `0.311373`). 写成 `rgb()` / `rgba()` 时透明度先取最近的 n/255, 再写能回到同一个 n 的最短小数
  (先 2 位再 3 位): `0.74409` 写 `0.745`, `0.123` 写 `0.12`, `0.002` 写 `0.004` (指定值和计算值都这样; Firefox 不量化). WPT 的插值比较把两边都
  四舍五入到两位小数, 所以起点是逗号写法的颜色时, 存 n/255 才和 Chrome 一样 (`background-color-interpolation.html` 从 `currentcolor` 到
  `rgba(0, 255, 0, 0.75)` 那组).
- **换算**: `rec2020` 的传递函数是 gamma 2.4 (BT.1886, css-color-4 现在的写法); `hwb` 的色相不跟着 `hsl` 的「饱和度为负时转 180°」走; `hsl` 饱和度、
  `hwb` 的 w + b 离边界不到 1/100000 时色相算无力 (`none`).
- **相对颜色** (css-color-5, `values/color/relative.rs`): `rgb()`、`hsl()`、`hwb()`、`lab()`、`lch()`、`oklab()`、`oklch()`、`color()` 都能写 `from <颜色>`.
  分量里能用通道名 (`r g b`、`h s l`、`h w b`、`l a b`、`l c h`、`x y z`, 都有 `alpha`), 在 `calc()` 里也能用 (calc 的节点 `Channel`, 只在颜色分量里认,
  类型是数). 通道的值按函数自己的数的范围: `rgb` 是 0–255, `hsl` 的 s / l 是 0–100. 起点颜色先换到目标空间; 起点缺的分量 (`none`, 或换空间时变成
  无力的色相) 单独写通道名时还是 `none`, 在 `calc()` 里当 0.
  - 指定值保持原样 (不钳、`25deg`、`20%` 照写); 计算值: `rgb` / `hsl` / `hwb` 的结果是 `color(srgb …)` (不钳, 可以出色域), `hsl` / `hwb` 有缺的分量时
    保留 `hsl()` / `hwb()`; 亮度钳到范围、色度不小于 0、色相模 360、alpha 钳到 0–1, 都过 `finite()`.
  - 起点是 `currentcolor` (或含它的 `color-mix()`) 时计算值留着 `ComputedColor::Relative`, 分量里 `em` 这类先按元素自己的上下文折掉, 到用的时候拿
    当前颜色算 (子元素继承的是折好的).
- `contrast-color(<颜色>)` 算成黑或白 (规范没定算法, WPT 两个都收): 用 WCAG 2.1 的相对亮度, 和白的对比度不小于和黑的就取白; 颜色里有
  `currentcolor` 时留到用的时候算.
- `alpha(from <颜色> / <alpha>)` 是只换 alpha 的相对颜色 (`/ alpha` 必须写, 只有 `alpha` 一个通道名), 结果留在起点的空间 (旧式写法的颜色变
  `color(srgb …)`).

## 声明块

一个声明块 (`properties::DeclarationBlock`) = 声明的数组 (每条带是否 `!important`) + 「有哪些长写属性」的位集 (`LonghandSet`) + 有没有 `!important`
的标记 + 自定义属性的条数. 按名字查一条时, 块有 12 条以上就在第一次查的时候建一张名字 → 下标的索引, 之后都查它.

- `setProperty` 在原位换值; 后面有同一逻辑属性组里另一种映射 (物理 / 逻辑) 的声明时, 换成删掉再加到末尾, 不然新值被它盖住 (cssom 的
  [set a CSS declaration](https://drafts.csswg.org/cssom/#set-a-css-declaration)).
- 声明列表 (`style` 属性、`cssText`) 里多余的 `}` 连同它后面到 `;` 为止的一条一起丢, 和别的坏声明一样. cssparser 的 `RuleBodyParser` 只跳过 `}`,
  所以 `parse_body` 在取下一条之前自己处理.
- 解析时去重: 同一个块里同一属性后写的盖先写的, 但先写的是 `!important`、后写的不是时留先写的. 一个块里的自定义属性有上限
  (`BLOCK_CUSTOM_PROPERTIES`, [stability.md](stability.md)「上限」).
- 简写在解析时展开成长写. 值里有 `var()` 的展不开: 每个长写记成「未解析值」(`Declaration::Unparsed`), 共用同一段记号; 层叠时替换完再解析一次.
- 块的内容不原地改: 规则的声明变了、内联样式变了就换一个新的 `Arc<DeclarationBlock>` (见上「编号和表」).
- 元素自己的块有两个: 内联样式的、呈现提示的 (`Element::inline`、`Element::hints`). 它们不进命中列表 ([cascade.md](cascade.md)「命中列表」).
  同样文字的内联样式怎么共用替换和解析的结果见 [cascade.md](cascade.md)「缓存」.

## 计算值

`ComputedStyle` 带:

- `groups` (`Groups`): 24 个组, 每组一个 `Arc`. 组怎么分写在属性表里 (`group`), 调分组不改别的代码 (都是生成的).
- `custom`、`custom_own`、`custom_taint`、`registry`: 自定义属性 (见下).
- `axes` (书写模式定下的轴)、`uses` (上面「算的上下文」说的「用到了哪些相对的东西」的标记)、`parent_zoom` (父的有效缩放, 给 `effective_zoom()`)、
  `original_display` (块化之前的 `display`; 按行截断的 `-webkit-box` 计算成 `flow-root`, 这里仍是 `-webkit-box`).
- 用的配色方案是不是深色 (`uses_dark_scheme()`), 见 [host-interface.md](host-interface.md)「宿主要实现的」的「配色方案」.
- 作者有没有设背景、边框、各边的外边距 (`has_author_background()`、`has_author_border()`、`author_margins()`), 见 [cascade.md](cascade.md)「作者的背景和边框」.

分组的原则:

- 继承的和不继承的分开 (必须, build.rs 查). 继承的组 (`font`、`inherited_text`、`inherited_box`、`inherited_ui`、`inherited_svg`) 孩子没改就和父共用同一个
  `Arc`; 不继承的组没被任何声明碰到就和初始样式共用.
- 常一起变、常被同一个使用方读的放一组 (`flow`、`box`、`size`、`margin`、`padding`、`inset`、`flex`、`grid`、`background`、`border`、`outline`、
  `text_decoration`、`mask`、`svg`、`content`、`timing`、`ui` …).
- 动画里常变的放小组, 每帧复制的东西少: `effects` (`opacity`、`filter`、`box-shadow`、`clip-path` …)、`transform` (变换和运动路径).

层叠时用一个构建器: 每组先是借来的 (父的或初始的), 第一次写才复制 (`Arc::make_mut`), 结束时没写过的组还是原来那个 `Arc`. 比较新旧样式时先比各组
的指针, 指针一样的组不用看.

## 自定义属性

- **值** (`CustomValue`): 原始的记号文字 (`css`), 有没有引用 (`references`), 解析时就记下的 `var()` 引用的名字 (`names`, 层叠时找自定义属性之间的引用
  (找环) 直接用它, 不再每个元素把值重新分词), 替换计划 (`plan`, [cascade.md](cascade.md)「缓存」), 值里有 `attr(` 时声明所在样式表的命名空间表
  (`namespaces`).
- **元素的表** (`style::CustomMap`) 是名字 → 值, 值可以是「明确无效」(规范的 guaranteed-invalid; 只有注册过、又有初始值的名字才需要和「没有」分开).
  - 表分层: 自己这层的条目 (有序映射, 可以是「删掉」的记号, 盖住父层同名的) 加父的表的 `Arc`. 写一个和父层一样的值不记, 删父层没有的名字也不记;
    一个元素层叠完自己这层是空的 (比如 Tailwind 每个元素都写一遍的 `--tw-*` 和父的一样, 或者只写了注册成不继承的), 就直接用父的 `Arc`, 不新建表.
  - 层数超过 `CUSTOM_LAYERS` (8) 时, 下一次写入先把整条链压平成一张没有父的表, 所以查一个名字最多走 9 层. 这样「几千个元素继承两百个设计变量」
    每个元素是 O(1), 不用整张复制父的表.
  - 相等先比「同一个父 `Arc`、自己这层相同」, 不行再展开比内容.
  - 证据: 每个有自定义属性声明的元素都整张复制父的表 (Tailwind 页上四百多项) 改成分层后, Mac 上整页重算 Tailwind 快 6%、Stripe 快 4% (剖析里表的复制和
    释放从约 13% 降到 2% 以下), 剩下的主要是 `var()` 的替换.
- `ComputedStyle` 带两张: 继承的 (`custom`) 和这个元素自己的「不继承」的注册属性 (`custom_own`, 没有就是空), 再带算它时用的注册表 (`registry`, `Arc`).
  查一个名字 (`style::custom_lookup`): 注册成不继承的查自己的那张, 别的查继承的那张, 都没有就用注册的初始值. 所以父的「不继承」的值不会经共享的
  那张表漏给孩子. `custom_taint` 是带污染的名字 (见上「替换函数」).
- 替换 (`var()` → 值) 在层叠里做, 见 [cascade.md](cascade.md)「层叠」; 一个元素待解开的自定义属性不超过 16 个 (`PENDING_SCAN`) 时, 按名字找下标是
  顺序比较, 不建哈希表. 环的检测和长度上限见 [stability.md](stability.md).
- **注册表** (`src/properties/registry.rs`) 每个文档一张, 来自生效的样式表里的 `@property` (跟着 `@media` / `@supports`; 同名的几条照 `@layer` 的次序,
  不在 layer 里的最优先, 同一个 layer 里文档顺序后面的赢, WPT `css-cascade/layer-property-override.html`) 和 `Engine::register_property` (宿主的
  `CSS.registerProperty`, 盖过 `@property`; 同名再注册报错). CSSOM 里是 `CSSPropertyRule`. 注册过的名字值按注册的语法解析、算成计算值,
  按 `inherits` 决定继不继承.
- 注册的语法字符串照 css-properties-values-api 解析 (`*`, 或 `|` 分开的数据类型名 / 自定义标识符, 带 `+` / `#`); 初始值要是合法的声明值、合语法、
  「计算上独立」(不能用字体相对单位、容器单位、`var()` 这类).
- **注册的属性按类型算**: 语法不是 `*` 的, 在声明它的元素上把值换成计算值再存 (`<length>` 成 px、`<length-percentage>` 成计算后的长度百分比、
  `<number>` / `<integer>` 算掉 `calc()`、`<color>` 成解析后的颜色 (`currentcolor` 换成这个元素的 `color`, WPT `registered-property-computation.html`)、
  `<angle>` 成 `deg`、`<time>` 成 `s`、`<resolution>` 成 `dppx`、`<url>` 按声明所在样式表的地址成绝对地址, 带 `+` / `#` 的逐项算; `<image>` (不含 `none`,
  渐变、`image()` 这些都收)、`<transform-function>`、`<transform-list>` 用属性那边的值类型解析和计算), 所以子元素继承到的、`var()` 换进去的、
  `getComputedStyle` 读到的都是计算值 (`--w: 2em` 在 20px 的元素上是 `40px`, 10px 的子元素继承到的还是 `40px`). 时机在字体那几个属性算完之后、
  其余属性之前 (要用到自己的字号); 字体属性自己引用的注册属性看到的还是原文.
- 注册的初始值在注册时就按语法算成计算值 (`1in` 存成 `96px`, `calc(1in + 10% + 4px)` 存成 `calc(10% + 100px)`; 初始值规定和元素无关, 所以用根的上下文算),
  提到 `currentcolor` 的留原文 (要按元素算), `url()` 也还是原文 (注册时不知道样式表或文档的地址). WPT 注册语法的裁判 242 / 242.
- 注册过的属性按类型插值 (`values/animate/custom.rs`).
