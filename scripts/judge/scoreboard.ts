import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { parseArgs } from 'node:util'

type Stat = { median: number; min: number; max: number; samples: number[] }
type Note = { stage: string; build: string; machine: string; names: Record<string, string>; pending: string[] }
type Style = { date: string; files: number; union: number; runs: { label: string; files: number; filesNotOk: number; passing: number }[] }
type Kind = { files: number; statuses: Record<string, number>; subtests: number; subtestsPassing: number }
type Css = {
  date: string
  runs: { label: string; files: number; kinds: Record<string, Kind> }[]
  stability: { runs: string[]; unstableFiles: number; kinds: Record<string, { files: number; filesSame: number; filesGoodInAll: number; subtests: number; subtestsSame: number; subtestsPassingInAll: number }> } | null
}
type Bucket = 'style' | 'layout' | 'vendor'
type Diff = {
  label: string
  engine: string
  chrome: string
  date: string
  probe: { passed: number; of: number }
  totals: Record<Bucket, { compared: number; differing: number; missing: number }>
  structural: { page: string; structure: string }[]
  missing: string[]
  errors: Record<string, string>
  properties: { property: string; bucket: Bucket; differing: number; missing: number }[]
  pages: {
    page: string
    elements: number
    targets: number
    structure: string
    compared: Record<Bucket, number>
    differing: Record<Bucket, number>
    missing: Record<Bucket, number>
    pixels: { width: number; height: number; differing: number; ratio: number } | { error: string }
  }[]
}
type Perf = {
  label: string
  date: string
  machine: { host: string; cpu: string; cores: number; loadBefore: number[] }
  launches: number
  rounds: number
  firstStyle: ({ page: string } & Stat)[]
  operations: ({ name: string; what: string; ops: number } & Stat)[]
  memory: { page: string; rssKb: Stat; overBlankKb: Stat }[]
}

const { values } = parseArgs({ options: { results: { type: 'string' }, images: { type: 'string' }, out: { type: 'string' } } })
if (!values.results || !values.out) {
  console.error('usage: bun scripts/judge/scoreboard.ts --results DIR --out FILE.html [--images CHROME_DIFF_LABEL_DIR]')
  process.exit(2)
}
const results = resolve(values.results)
const read = <T>(name: string): T | null => (existsSync(join(results, name)) ? (JSON.parse(readFileSync(join(results, name), 'utf8')) as T) : null)
const note = read<Note>('scoreboard.json') ?? { stage: '', build: '', machine: '', names: {}, pending: [] }
const style = read<Style>('wpt-style.json')
const css = read<Css>('wpt-css.json')
const diff = read<Diff>('chrome-diff.json')
const perf = read<Perf>('perf.json')

const esc = (text: unknown) => String(text).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]!)
const int = (n: number) => n.toLocaleString('en-US')
const pct = (n: number, of: number, digits = 1) => (of ? ((100 * n) / of).toFixed(digits) + '%' : '—')
const day = (iso: string) => iso.slice(0, 10)
const ms = (n: number) => (Number.isFinite(n) ? (n >= 100 ? n.toFixed(0) : n >= 10 ? n.toFixed(1) : n >= 1 ? n.toFixed(2) : n.toFixed(3)) : '—')
const name = (label: string) => note.names[label] ?? label
const KINDS: Readonly<Record<string, string>> = { testharness: '脚本测试 (testharness)', reftest: '截图对比测试 (reftest)', crashtest: '崩溃测试 (crashtest)' }
const PAGES: Readonly<Record<string, string>> = { tree: '合成页: 5000 个元素, 1500 条规则', animated: '合成页: 300 个带 CSS 动画的元素' }

function chip(state: 'done' | 'todo', text: string) {
  return `<span class="chip ${state}">${state === 'done' ? '有基线' : '未做'}</span><span class="chip-text">${esc(text)}</span>`
}

function styleSection(): string {
  if (!style) return `<p class="empty">未跑.</p>`
  const rows = [...style.runs]
    .sort((a, b) => b.passing - a.passing)
    .map((run) => {
      const ours = !run.label.startsWith('fyi-')
      return `<div class="bar-row${ours ? ' ours' : ''}" title="${esc(name(run.label))}: ${int(run.passing)} / ${int(style.union)}">
        <div class="bar-name">${esc(name(run.label))}</div>
        <div class="bar-track"><div class="bar" style="width:${((100 * run.passing) / style.union).toFixed(2)}%"></div></div>
        <div class="bar-value">${pct(run.passing, style.union)}<small>${int(run.passing)}</small></div>
      </div>`
    })
    .join('\n')
  return `<div class="bars" role="img" aria-label="各家通过的子测试占并集的比例">${rows}</div>
  <p class="foot">${int(style.files)} 个测试文件, 分母是五家出现过的子测试的并集 ${int(style.union)} 个; 条的满格是并集的 100%. 浏览器的结果来自 wpt.fyi 上同一个 WPT 提交. ${day(style.date)} 汇总.</p>`
}

function cssSection(): string {
  if (!css) return `<p class="empty">未跑.</p>`
  const parts: string[] = []
  for (const run of css.runs) {
    const rows = Object.entries(run.kinds)
      .map(([kind, k]) => {
        const good = (k.statuses['PASS'] ?? 0) + (k.statuses['OK'] ?? 0)
        const other = Object.entries(k.statuses)
          .filter(([s]) => s !== 'PASS' && s !== 'OK')
          .sort((a, b) => b[1] - a[1])
          .map(([s, n]) => `${s} ${int(n)}`)
          .join(', ')
        return `<tr><th scope="row">${esc(KINDS[kind] ?? kind)}</th><td>${int(k.files)}</td><td>${int(good)} <small>${pct(good, k.files)}</small></td><td class="wrap">${esc(other)}</td><td>${k.subtests ? `${int(k.subtestsPassing)} / ${int(k.subtests)} <small>${pct(k.subtestsPassing, k.subtests)}</small>` : '—'}</td></tr>`
      })
      .join('\n')
    parts.push(`<h3>${esc(name(run.label))}: ${int(run.files)} 个测试文件</h3>
    <div class="scroll"><table><thead><tr><th>种类</th><th>文件</th><th>通过 (PASS / OK)</th><th>没通过的</th><th>通过的子测试</th></tr></thead><tbody>${rows}</tbody></table></div>`)
  }
  if (css.stability) {
    const rows = Object.entries(css.stability.kinds)
      .map(([kind, k]) => `<tr><th scope="row">${esc(KINDS[kind] ?? kind)}</th><td>${int(k.files)}</td><td>${int(k.filesSame)} <small>${pct(k.filesSame, k.files)}</small></td><td>${int(k.filesGoodInAll)}</td><td>${k.subtests ? `${int(k.subtestsSame)} / ${int(k.subtests)}` : '—'}</td><td>${k.subtests ? int(k.subtestsPassingInAll) : '—'}</td></tr>`)
      .join('\n')
    parts.push(`<h3>两轮之间稳不稳</h3>
    <p>同一个版本跑了两轮 (${css.stability.runs.map((r) => esc(name(r))).join('、')}). ${int(css.stability.unstableFiles)} 个文件两轮结果不一样. 以后拿来比的基线是「两轮都过」的那些.</p>
    <div class="scroll"><table><thead><tr><th>种类</th><th>两轮都跑了的文件</th><th>结果一样</th><th>两轮都过</th><th>子测试结果一样</th><th>两轮都过的子测试</th></tr></thead><tbody>${rows}</tbody></table></div>`)
  } else parts.push(`<p class="foot">只跑了一轮, 还不知道哪些测试不稳.</p>`)
  parts.push(`<p class="foot">${day(css.date)} 汇总.</p>`)
  return parts.join('\n')
}

function image(page: string): string {
  if (!values.images) return ''
  const file = join(resolve(values.images), page, 'compare.png')
  if (!existsSync(file)) return ''
  return `<img class="shot" alt="${esc(page)}: Chrome、acdert、差异" src="data:image/png;base64,${readFileSync(file).toString('base64')}">`
}

function diffSection(): string {
  if (!diff) return `<p class="empty">未跑.</p>`
  const real = diff.pages.filter((p) => p.page !== '_probe')
  const rows = real
    .map((p) => {
      const same = p.structure === 'same'
      const cell = (b: Bucket) => (same ? `${int(p.differing[b])} <small>${pct(p.differing[b], p.compared[b], 2)}</small>` : '—')
      const px = 'error' in p.pixels ? esc(p.pixels.error) : `${pct(p.pixels.differing, p.pixels.width * p.pixels.height, 2)}`
      return `<tr><th scope="row">${esc(p.page)}</th><td>${int(p.elements)}</td><td>${same ? '一样' : '<span class="bad">不一样</span>'}</td><td>${cell('style')}</td><td>${same ? int(p.differing.style - p.missing.style) : '—'}</td><td>${cell('layout')}</td><td>${px}</td></tr>`
    })
    .join('\n')
  const missing = diff.missing.filter((m) => m !== '_probe').map((m) => `<li>${esc(m)}: 没跑出来. ${esc((diff.errors[m] ?? '').slice(0, 200))}</li>`).join('')
  const structural = diff.structural.map((s) => `<li>${esc(s.page)}: ${esc(s.structure)}</li>`).join('')
  const valued = diff.properties.filter((p) => p.bucket === 'style' && p.differing > p.missing).sort((a, b) => b.differing - b.missing - (a.differing - a.missing))
  const top = valued.slice(0, 16).map((p) => `<li><code>${esc(p.property)}</code> <span>${int(p.differing - p.missing)}</span></li>`).join('')
  const absent = diff.properties.filter((p) => p.bucket === 'style' && p.missing > 0).length
  const shots = real.map((p) => {
    const img = image(p.page)
    return img ? `<figure><figcaption>${esc(p.page)}: 左 Chrome, 中 acdert, 右 差异 (红色是不一样的像素)</figcaption>${img}</figure>` : ''
  }).join('\n')
  const t = diff.totals
  const same = real.filter((p) => p.structure === 'same')
  const perTarget = Math.round(same.reduce((n, p) => n + p.compared.style + p.compared.layout + p.compared.vendor, 0) / Math.max(same.reduce((n, p) => n + p.targets, 0), 1))
  return `<p>同一份静态页面分别给 ${esc(diff.chrome)} 和 acdert (${esc(diff.engine)}), 对每个元素读 Chrome 的 ${int(perTarget)} 个计算属性, 原样比字符串.</p>
  <div class="tiles">
    <div class="tile"><b>${pct(t.style.differing, t.style.compared, 2)}</b><span>样式属性不一样 (${int(t.style.differing)} / ${int(t.style.compared)})</span></div>
    <div class="tile"><b>${int(t.style.missing)}</b><span>其中 acdert 读不出值 (${int(absent)} 个属性它没有)</span></div>
    <div class="tile"><b>${int(t.style.differing - t.style.missing)}</b><span>其中两边都有值但不一样</span></div>
    <div class="tile"><b>${pct(t.layout.differing, t.layout.compared, 2)}</b><span>受排版影响的属性不一样 (宽高、边距等的实际值)</span></div>
    <div class="tile"><b>${diff.probe.passed} / ${diff.probe.of}</b><span>探针页: 已知答案的检查, 证明读到的是真值</span></div>
  </div>
  <div class="scroll"><table><thead><tr><th>页面</th><th>元素</th><th>DOM 结构</th><th>样式属性不一样</th><th>其中值不一样</th><th>受排版影响的不一样</th><th>像素不一样</th></tr></thead><tbody>${rows}</tbody></table></div>
  ${missing || structural ? `<ul class="issues">${missing}${structural}</ul>` : ''}
  <h3>两边都有值但不一样的样式属性 (所有页面合计, 次数)</h3>
  <ul class="props">${top}</ul>
  ${shots}
  <p class="foot">页面是把在 acdert 里跑起来的真实应用「冻结」成不带脚本的静态页. 带厂商前缀的属性另算 (${int(t.vendor.differing)} / ${int(t.vendor.compared)} 不一样), 不计入上面. ${day(diff.date)} 跑的.</p>`
}

function perfSection(): string {
  if (!perf) return `<p class="empty">未跑.</p>`
  const page = (p: string) => PAGES[p] ?? p
  const first = perf.firstStyle.map((r) => `<tr><th scope="row">${esc(page(r.page))}</th><td>${ms(r.median)}</td><td>${ms(r.min)} – ${ms(r.max)}</td></tr>`).join('\n')
  const ops = perf.operations.map((r) => `<tr><th scope="row">${esc(r.name)}<small class="what">${esc(r.what)}</small></th><td>${ms(r.median)}</td><td>${ms(r.min)} – ${ms(r.max)}</td></tr>`).join('\n')
  const mem = perf.memory.map((r) => `<tr><th scope="row">${esc(page(r.page))}</th><td>${ms(r.rssKb.median / 1024)}</td><td>${ms(r.overBlankKb.median / 1024)}</td></tr>`).join('\n')
  return `<p>量的是 blitz-dom 每次重算里「样式」那一段的毫秒数. 机器 ${esc(perf.machine.host)} (${esc(perf.machine.cpu)}, ${perf.machine.cores} 核), 开跑前负载 ${perf.machine.loadBefore.map((n) => n.toFixed(1)).join(' / ')}; ${perf.launches} 次启动, 每次 ${perf.rounds} 轮, 取中位数.</p>
  <h3>第一次加载的样式时间 (毫秒)</h3>
  <div class="scroll"><table><thead><tr><th>页面</th><th>中位数</th><th>最小 – 最大</th></tr></thead><tbody>${first}</tbody></table></div>
  <h3>改动之后的样式时间 (每次操作, 毫秒)</h3>
  <div class="scroll"><table><thead><tr><th>操作</th><th>中位数</th><th>最小 – 最大</th></tr></thead><tbody>${ops}</tbody></table></div>
  <h3>内存 (整个进程, MiB)</h3>
  <div class="scroll"><table><thead><tr><th>页面</th><th>加载后占用</th><th>比空白页多</th></tr></thead><tbody>${mem}</tbody></table></div>
  <p class="foot">内存是整个运行时进程的, 分不出样式引擎单独占多少. ${day(perf.date)} 跑的.</p>`
}

const html = `<title>acss 记分板</title>
<meta name="claude:viewport-fit-sides" content="cover">
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=IBM+Plex+Mono:wght@400;500&family=IBM+Plex+Sans:wght@400;500;600&display=swap">
<style>
/* layout: one column of judge sections under a status strip; numbers in mono, tables scroll inside themselves */
:root {
  --bg: #f6f7f9; --panel: #ffffff; --ink: #14181f; --ink-2: #4a5361; --ink-3: #6f7886; --line: #dde1e7;
  --series: #2a78d6; --track: #e8ebf0; --good: #0c7a43; --good-bg: #dff3e7; --todo: #8a5a00; --todo-bg: #fbecc8; --bad: #b3261e;
  --sans: "IBM Plex Sans", "PingFang SC", "Noto Sans SC", "Microsoft YaHei", system-ui, sans-serif;
  --mono: "IBM Plex Mono", ui-monospace, "SF Mono", Menlo, monospace;
}
@media (prefers-color-scheme: dark) { :root:not([data-theme="light"]) { --bg: #101318; --panel: #181c23; --ink: #eceef2; --ink-2: #b6bdc8; --ink-3: #8b94a1; --line: #2b313b; --series: #3987e5; --track: #252b34; --good: #5fd39a; --good-bg: #123524; --todo: #f0c36a; --todo-bg: #3a2c0c; --bad: #ff8a80; color-scheme: dark } }
:root[data-theme="dark"] { --bg: #101318; --panel: #181c23; --ink: #eceef2; --ink-2: #b6bdc8; --ink-3: #8b94a1; --line: #2b313b; --series: #3987e5; --track: #252b34; --good: #5fd39a; --good-bg: #123524; --todo: #f0c36a; --todo-bg: #3a2c0c; --bad: #ff8a80; color-scheme: dark }
body { background: var(--bg); color: var(--ink); font: 15px/1.6 var(--sans); padding-block: 28px 48px; padding-left: max(16px, env(safe-area-inset-left, 0px)); padding-right: max(16px, env(safe-area-inset-right, 0px)) }
main { max-width: 980px; margin: 0 auto; display: flex; flex-direction: column; gap: 20px }
header h1 { font-size: 26px; font-weight: 600; margin: 0; letter-spacing: -0.01em }
header p { margin: 4px 0 0; color: var(--ink-2) }
.status { display: grid; grid-template-columns: repeat(auto-fit, minmax(200px, 1fr)); gap: 8px 16px; padding: 14px 16px; background: var(--panel); border: 1px solid var(--line); border-radius: 6px }
.status div { display: flex; gap: 8px; align-items: baseline; min-width: 0 }
.chip { font: 500 12px/1 var(--sans); padding: 4px 6px; border-radius: 3px; white-space: nowrap }
.chip.done { background: var(--good-bg); color: var(--good) }
.chip.todo { background: var(--todo-bg); color: var(--todo) }
.chip-text { color: var(--ink-2); min-width: 0 }
section { background: var(--panel); border: 1px solid var(--line); border-radius: 6px; padding: 18px 20px 16px; min-width: 0 }
section h2 { font-size: 18px; font-weight: 600; margin: 0 0 2px; text-wrap: balance }
section .lede { color: var(--ink-2); margin: 0 0 14px; max-width: 65ch }
h3 { font-size: 14px; font-weight: 600; margin: 18px 0 6px }
p { margin: 8px 0; max-width: 72ch }
small { color: var(--ink-3); font-size: 12px; margin-left: 4px }
small.what { display: block; margin: 0; font-weight: 400 }
.foot, .empty { color: var(--ink-3); font-size: 13px }
.bad { color: var(--bad); font-weight: 600 }
.bars { display: flex; flex-direction: column; gap: 6px; margin: 6px 0 10px }
.bar-row { display: grid; grid-template-columns: minmax(96px, 190px) 1fr minmax(92px, auto); gap: 12px; align-items: center }
.bar-name { color: var(--ink-2); min-width: 0 }
.bar-row.ours .bar-name { color: var(--ink); font-weight: 600 }
.bar-track { background: var(--track); height: 14px; border-radius: 0 4px 4px 0 }
.bar { background: var(--series); height: 100%; border-radius: 0 4px 4px 0 }
.bar-row:hover .bar-track { outline: 1px solid var(--ink-3) }
.bar-value { font: 500 14px var(--mono); font-variant-numeric: tabular-nums; text-align: right }
.bar-value small { display: block; font-weight: 400 }
.scroll { overflow-x: auto }
table { border-collapse: collapse; width: 100%; font-variant-numeric: tabular-nums }
th, td { text-align: right; padding: 7px 10px; border-bottom: 1px solid var(--line); white-space: nowrap; font-weight: 400 }
td { font-family: var(--mono); font-size: 13px }
td.wrap { white-space: normal; min-width: 180px; font-family: var(--sans) }
thead th { color: var(--ink-3); font-size: 12px; font-weight: 500 }
th:first-child { text-align: left; white-space: normal }
tbody th { font-weight: 500 }
.tiles { display: grid; grid-template-columns: repeat(auto-fit, minmax(210px, 1fr)); gap: 12px; margin: 12px 0 }
.tile { border-left: 3px solid var(--series); padding: 2px 0 2px 12px; min-width: 0 }
.tile b { display: block; font: 500 24px/1.2 var(--mono) }
.tile span { color: var(--ink-2); font-size: 13px }
.props { list-style: none; padding: 0; margin: 6px 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(210px, 1fr)); gap: 4px 20px }
.props li { display: flex; justify-content: space-between; gap: 8px; border-bottom: 1px dotted var(--line); min-width: 0 }
.props code { font: 13px var(--mono); overflow-wrap: anywhere }
.props span { font: 13px var(--mono); color: var(--ink-2) }
.issues { color: var(--ink-2); font-size: 13px; padding-left: 18px; overflow-wrap: anywhere }
figure { margin: 16px 0 0 }
figcaption { color: var(--ink-3); font-size: 13px; margin-bottom: 4px }
.shot { display: block; max-width: 100%; height: auto; border: 1px solid var(--line) }
.pending { margin: 0; padding-left: 18px; color: var(--ink-2) }
</style>
<main>
<header>
  <h1>acss 记分板</h1>
  <p>${esc(note.stage)}</p>
  <p>被测的版本: ${esc(note.build)}. ${esc(note.machine)}</p>
</header>
<div class="status">
  <div>${chip(style ? 'done' : 'todo', 'WPT 只测样式的那批')}</div>
  <div>${chip(css ? 'done' : 'todo', 'WPT css/ 全量')}</div>
  <div>${chip(diff ? 'done' : 'todo', '和 Chrome 比')}</div>
  <div>${chip(perf ? 'done' : 'todo', '性能')}</div>
</div>
<section><h2>规范测试: 只测样式的那批</h2><p class="lede">WPT 里路径带 parsing / inheritance / computed / cascade / selectors / variables 的脚本测试. 这一批直接量样式引擎加上接它的那层.</p>${styleSection()}</section>
<section><h2>规范测试: css/ 全量</h2><p class="lede">WPT 的整个 css/ 目录, 包括看排版和绘制的截图对比测试. 换引擎之后这些数字不能变差.</p>${cssSection()}</section>
<section><h2>和 Chrome 比</h2><p class="lede">真实页面在两边算出来的样式一不一样, 画出来像不像.</p>${diffSection()}</section>
<section><h2>性能</h2><p class="lede">现在的 stylo 版有多快. acss 要在同一台机器、同一批页面上不比它差.</p>${perfSection()}</section>
<section><h2>还没做的</h2><ul class="pending">${note.pending.map((p) => `<li>${esc(p)}</li>`).join('')}</ul></section>
</main>
`
writeFileSync(resolve(values.out), html)
console.log(`wrote ${resolve(values.out)} (${(html.length / 1024).toFixed(0)} KiB)`)
