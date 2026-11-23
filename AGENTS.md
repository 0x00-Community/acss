# acss

acss 是 acde (Dopame 的桌面基座) 自己的 CSS 样式引擎: 解析样式表、匹配选择器、层叠 (cascade)、算出每个元素的计算值、DOM 变了只重算该重算的
(失效)、CSS 动画和过渡的值. 不管 DOM 的存储、排版和绘制. 用它的是 Blitz fork (libacde 的 `vendor/blitz` 子模块, Gitea `AC/blitz`) 里的
blitz-dom, 换掉现在的 stylo 0.22 (crates.io 原版, servo 模式). 运行时库原来叫 acdert, 2026-11-18 起是独立仓库 Gitea `AC/libacde`
(中间在 `AC/acdev` 的 `acdert/` 目录里待过一天), 和 acdev (宿主窗口、命令行) 并排检出. 文档里写「acdert 的某路径」的, 现在是 libacde 仓库根下的同一路径;
历史记录里的 acdert 提交号不改.

```
页面 JS (V8) → libacde src/render → blitz-dom (DOM 树) ⇄ acss (样式) → taffy (排版) → blitz-paint (绘制)
```

没有 README, 子目录不放 AGENTS.md. `CLAUDE.md` 是指向本文件的软链.

用户定 (2026-11-17):

- 名字 acss, 独立仓库 Gitea `AC/acss`, 发到内网 cargo 源 ac. blitz-dom 用 crate 依赖它, 别的仓库里不放它的拷贝.
- **架构参考 stylo, 按我们的场景设计, 实现全部自己写.**
- **目标两个: 高性能、高稳定性.**
- 用户不读代码, 靠结果验收: 裁判是我们改不了的东西 (WPT、Chrome、用户挑的页面), 见 [docs/verification.md](docs/verification.md).

用户 2026-11-17 听完架构的讲解后说「那我们开始做呗, 既然架构没问题的话」. 我们的理解 (用户没有逐条说): 下面这些照设计做.

- 和 stylo 不一样的几处设计: acss 自己存元素表、命中列表代替规则树、规则单条插删加倒排表、动画值直接盖、每个文档自己的原子表
  (每条的理由和拿什么证明见 [docs/architecture.md](docs/architecture.md)「和 stylo 的对应」).
- 选择器的解析和匹配也自己写, 不用 Servo 的 selectors crate (理由见 [docs/architecture.md](docs/architecture.md)「依赖」).
- 功能范围: 不做 Shadow DOM、怪异模式、`:visited` (宿主现在也没有), 见 [docs/architecture.md](docs/architecture.md)「功能范围」.
- 阶段 2 是「接入加影子模式」, 见 [docs/roadmap.md](docs/roadmap.md).

我们的提议, 没问过用户 (确认了就挪到上面):

- 高性能和高稳定性冲突时先保稳定.
- [毕业标准](docs/verification.md#毕业标准) 的草案.

背景: servo 模式的 stylo 没有 `@container`、`accent-color`、`field-sizing`、`prefers-reduced-motion`、SVG 的 `pointer-events` 取值,
`:has()` 默认关着; 补的那些在 acdert `02c1bfa` 里去掉了 (见 acdert `docs/graphics/vendor.md`).

## 硬规矩

- ⛔ **不拷 stylo 的代码和数据.** stylo 是 MPL-2.0, 拷进来的文件必须保持 MPL. 只读它学设计 (源码在
  `~/.cargo/registry/src/index.crates.io-*/stylo-0.22.0/`), `properties/longhands.toml` 这类属性表也不拷: 属性数据从规范来
  (见 [docs/data-model.md](docs/data-model.md)「属性表」).
- ⛔ **非测试代码不写 `unsafe`, 不 panic.** `Cargo.toml` 的 `[lints]` 拦 `unsafe`、`unwrap`、`expect`、`panic!`、`todo!`、`unimplemented!`、
  `unreachable!` 和下标访问, 不许用 `#[allow]` 绕开. lints 拦不住的要自己防: 整数除零和溢出、`RefCell` 重复借用、栈溢出 (栈溢出是 abort,
  带掉整个运行时). 出错是返回值; 坏的 CSS 照规范丢掉那一条声明或规则, 不影响其余的.
- ⛔ **会放大的输入都有上限**: `var()` 的循环和展开长度、`calc()` 嵌套、选择器嵌套、`@import` 深度、解析和遍历的递归深度 (规则嵌套、DOM 深度)、
  每个文档的规则数和样式内存. 上限的值写在
  [docs/stability.md](docs/stability.md)「上限」, 超了按规范当无效值处理, 不崩、不卡.
- ⛔ **不为过测试改裁判.** WPT 钉住的提交、Chrome 的结果、期望文件都是裁判. 期望文件的每处改动在提交正文和汇报里逐条列出;
  「跳过 / 预期失败」的总数只降不升, 要升先问用户.
- ⛔ **没跑过的不说做完.** 汇报里写清已验证 (带命令和输出、截图) 还是未验证. 性能的说法带数字: 负载、机器、改前改后.

## 协作规则

- 闭源: 自己的代码是专有的 (根目录 `LICENSE`), Cargo.toml 不写 `license`, 只发到 cargo 源 ac (`publish = ["ac"]`, 源的配置在 `.cargo/config.toml`, 发法照 libacde
  `docs/dev/release.md`「cargo 源 ac」: 从已推送的提交导出干净副本再 `cargo publish --registry ac`, 令牌要有写包权限). 仓库不公开.
  包里只有库编译要的文件 (`Cargo.toml` 的 `include`). blitz 写的是 `acss = "0.0.16"`: 改了 blitz 要用的接口就升版本号、发布, 再改 blitz 的版本号和锁文件
  (0.0.1 发于 2026-11-18, 提交 `3481b6c`; 0.0.2 到 0.0.5 都发于 2026-11-19, 用户同意; 0.0.3 加了 `value_source`, 0.0.4 的 `FontMetrics` 多了 `line_spacing`, 0.0.5 是增量重算 (阶段 4 前四片) 和性能; 0.0.6 发于 2026-11-19 晚, 用户同意: 动画和过渡 (插值、`@keyframes`、时钟、事件)、`calc-size()`, 改了 blitz 要接的类型 (`ValueSource::Animation`、`SizeOf::CalcSize`); 0.0.7 发于 2026-11-20, 用户同意: 阶段 4 提速 (相似元素共用命中列表等)、每帧动画快路、动画和过渡的修正、`progress()` / `random()`, 对外类型没变; 0.0.8 发于 2026-11-20, 用户同意: `::before` / `::after` 的动画和过渡 (`AnimationEvent::pseudo`, blitz 要接)、自定义属性分层和 `var()` 替换缓存、选择器匹配提速、不渲染的元素取消动画; 0.0.9 发于 2026-11-21, 用户同意: `@container` 全程 (宿主给容器尺寸、`containers_changed`)、`cq*` 单位、改动清单 (`StyleChange` / `take_changes`)、`original_display`、`calc()` 的范围夹在 `ComputedLp` 里、`effective_zoom()`、`-webkit-box` (`Inside::WebkitBox`)、XML 文档里的元素、阶段 4 提速、`text-decoration-inset: auto` 插值, 改了 blitz 要接的类型; 0.0.10 发于 2026-11-21 晚, 用户同意: `rgb()` / `rgba()` 透明度照 Chrome (逗号写法存 n/255、写最短小数)、`CalcSize::size_free()` (blitz 要用)、`vi` / `vb` 跟书写方向、书写方向和父盒子不同的 `inline` 变 `inline-block` (`ParentBox`); 0.0.11 发于 2026-11-22, 用户同意: getComputedStyle 换成 acss 答要用的 `ComputedTransform::used_css` (blitz 要接)、`ComputedAngle::Deg` 改成 `f64` (对外类型变了)、`:heading()` 的 `headingoffset` / `headingreset`、`var()` 环照 css-values-5、`attr()` 污点照每次替换、`display` 和书写模式的兼容值、容器查询里的 `sibling-index()` 等 20 多处修正; 0.0.12 发于 2026-11-23, 用户同意: blitz 去掉 stylo 要用的接口 (CSSOM 走规则路径、`@import` 由宿主取 (`pending_imports` / `set_import_sheet`, 带 origin-clean)、`font_faces`、`style_attr_*` 和 `parse_color` 自由函数、`anonymous_style`、`sheet_disabled`、`SheetStats::declarations`、`rule_path_readable`), 补给 getComputedStyle 的六个属性 (`position-area`、`position-try-*`、`-webkit-mask-position-x` / `-y`、`-webkit-text-security`、`-webkit-border-image`; webref 例外多 5 条, 用户同意), 对外类型变了 (`set_import_sheet` 多一个参数, `mask_position` 没了); 0.0.13 发于 2026-11-23, 用户同意: `prefers-reduced-transparency` 跟 `Device.reduced_transparency` (`Device` 多一个字段, blitz 要接); 0.0.14 发于 2026-11-23 晚 (用户 11-22 同意阶段 6 随时发): `@counter-style` 描述符查值、`:has()` 候选往锚走的步记进 `:has()` 的预算、媒体类型转义写回、字符串里转义碰到结尾丢掉、没有元素的地方不收 `sibling-index()`、`:lang()` 和默认命名空间的序列化, 对外类型没变; 0.0.15 发于 2026-11-23 晚, 用户同意 (“acss 那边, 我们直接改, 直接 push”): `Device.accent` (系统强调色, `AccentColor` 跟随它, `AccentColorText` 按对比度取黑或白; `Device` 多一个字段, blitz 要接); 0.0.16 发于 2026-11-24 (用户 11-22 同意阶段 6 随时发): UA 样式表进程里只解析、索引一次, 各文档共用 (`Shared::new` 改收多张表的文字, `Engine::shared_sheets()`; blitz 要接); 提交见 `git log -- Cargo.toml`).
- Rust 代码不写注释, 要说明的写进 `docs/` 里对应的文件. derive 要读的文字写成属性.
- 提交在 `main` 上, 一个提交一件事. 提交信息英文, Conventional Commits, 每行不超过 72 字符, 正文写原因和验证情况, 不加 Co-Authored-By.
  几个会话共用工作区: 提交一律 `git commit -- <自己的路径>`. 不 force push, 不 amend / rebase 已推送的提交.
- 只推 `origin` (`ssh://git@gitea.dopamine:2333/AC/acss.git`, 网页 `http://gitea.dopamine/AC/acss`), 推之前用户同意.
- 提交前 `cargo fmt --all` (`rustfmt.toml`: 宽 160, `use_small_heuristics = "Max"`) 和 `cargo clippy --all-targets`, 都要干净.
- 依赖照 acdert 的写法: 1.0 及以上只写主版本号, 0.x 写到次版本, 用最新的. `Cargo.lock` 不进 git. 除 crates.io 外构建不从外网取东西 (照 acdert
  `docs/dev/build-run.md`「构建不从外网取东西」). 加依赖要说理由, 能自己写好的不加.
- 诊断用 `log` 的宏, 不用 `eprintln!` (测试除外).

## 文件路由

| 什么时候读 | 文件 |
| --- | --- |
| 第一次接手, 要弄清场景、一次重算怎么走、模块划分、线程、依赖、和 stylo 的对应、功能范围 | [docs/architecture.md](docs/architecture.md) |
| 改 acss 对外的调用, 在 blitz-dom 里接 acss, 做对账或影子模式, 动计算值的类型 | [docs/host-interface.md](docs/host-interface.md) |
| 写表、原子、属性表和它生成的代码、值类型、声明块、计算值的存放、自定义属性 | [docs/data-model.md](docs/data-model.md) |
| 写解析、样式表的增删改、规则索引、选择器、命中列表、层叠、缓存 | [docs/cascade.md](docs/cascade.md) |
| 写失效、遍历、`@container`、动画和过渡、影响范围 | [docs/incremental.md](docs/incremental.md) |
| 加或改上限, 处理出错的路径, 写模糊测试, 写可能递归或可能涨内存的代码 | [docs/stability.md](docs/stability.md) |
| 写测试、跑 WPT 或和 Chrome / stylo 对比、汇报结果、更新记分板 | [docs/verification.md](docs/verification.md) |
| 决定下一步做什么、某个阶段算不算完 | [docs/roadmap.md](docs/roadmap.md) |
