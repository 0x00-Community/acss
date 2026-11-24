import { spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs'
import { cpus, hostname, loadavg, totalmem } from 'node:os'
import { join, resolve } from 'node:path'
import { parseArgs } from 'node:util'
import { Acdert, poll, type Host } from './acdert.ts'
import { SETTLE_START, SETTLED } from './page.ts'

type Page = { name: string; root: string; path: string; width: number; height: number }
type Workload = { name: string; page: string; what: string; ops: number; setup: string; op: string }
type Stat = { median: number; min: number; max: number; samples: number[] }

const TREE_ELEMENTS = 5000
const TREE_RULES = 1500
const ANIMATED = 300

function random(seed: number): () => number {
  let state = seed >>> 0
  return () => {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0
    return state / 0x100000000
  }
}

function treePage(): string {
  const next = random(7)
  const pick = (n: number) => Math.floor(next() * n)
  const colour = () => `rgb(${pick(256)}, ${pick(256)}, ${pick(256)})`
  const declarations = [
    () => `color: ${colour()}`,
    () => `background-color: ${colour()}`,
    () => `padding: ${pick(8)}px ${pick(8)}px`,
    () => `margin-top: ${pick(6)}px`,
    () => `border: ${1 + pick(3)}px solid ${colour()}`,
    () => `font-size: ${11 + pick(8)}px`,
    () => `font-weight: ${[400, 500, 600, 700][pick(4)]}`,
    () => `opacity: ${(0.5 + next() / 2).toFixed(2)}`,
    () => `border-radius: ${pick(10)}px`,
    () => `line-height: ${(1.1 + next()).toFixed(2)}`,
    () => `letter-spacing: ${(next() / 2).toFixed(2)}px`,
    () => `text-decoration: ${['none', 'underline'][pick(2)]}`,
  ]
  const cls = () => `c${pick(40)}`
  const selectors = [
    () => `.${cls()}`,
    () => `.${cls()}.${cls()}`,
    () => `.${cls()} .${cls()}`,
    () => `.${cls()} > .${cls()}`,
    () => `div.${cls()} span`,
    () => `.${cls()}:nth-child(${1 + pick(5)}n)`,
    () => `.${cls()}[data-k="${pick(10)}"]`,
    () => `.${cls()}:hover`,
    () => `section .${cls()} + .${cls()}`,
    () => `.${cls()}:not(.${cls()})`,
    () => `#n${pick(TREE_ELEMENTS)}`,
  ]
  const rules: string[] = ['body { margin: 0; font: 13px/1.4 sans-serif; --gap: 4px }', '.alt .n { color: rgb(20, 40, 60); border-color: rgb(1, 2, 3) }', '.n.on { background-color: rgb(250, 240, 10) }', '.n { margin-left: var(--gap) }']
  while (rules.length < TREE_RULES) {
    const body = Array.from({ length: 1 + pick(4) }, () => declarations[pick(declarations.length)]!()).join('; ')
    rules.push(`${selectors[pick(selectors.length)]!()} { ${body} }`)
  }
  let made = 0
  const build = (depth: number): string => {
    if (made >= TREE_ELEMENTS) return ''
    const id = made++
    const tag = depth === 1 ? 'section' : depth > 5 ? 'span' : 'div'
    let inner = ''
    if (depth < 7) for (let k = 0, kids = 2 + pick(5); k < kids && made < TREE_ELEMENTS; k++) inner += build(depth + 1)
    return `<${tag} id="n${id}" class="n ${cls()} ${cls()}" data-k="${pick(10)}">${inner || 'item ' + id}</${tag}>`
  }
  let body = ''
  while (made < TREE_ELEMENTS) body += build(1)
  return `<!doctype html><html><head><meta charset="utf-8"><title>tree</title><style id="sheet">\n${rules.join('\n')}\n</style></head><body><main id="host">${body}</main></body></html>`
}

function animatedPage(): string {
  const next = random(11)
  const pick = (n: number) => Math.floor(next() * n)
  let css = 'body { margin: 0 } .a { width: 24px; height: 24px; display: inline-block; animation-iteration-count: infinite; animation-direction: alternate; animation-timing-function: ease-in-out }\n'
  for (let k = 0; k < 10; k++) {
    css += `@keyframes k${k} { from { opacity: ${(0.2 + next() / 2).toFixed(2)}; transform: translate(${pick(20)}px, ${pick(20)}px) rotate(${pick(90)}deg); background-color: rgb(${pick(256)}, ${pick(256)}, ${pick(256)}) } to { opacity: 1; transform: translate(${pick(40)}px, ${pick(40)}px) rotate(${pick(360)}deg); background-color: rgb(${pick(256)}, ${pick(256)}, ${pick(256)}) } }\n`
    css += `.k${k} { animation-name: k${k}; animation-duration: ${600 + pick(1500)}ms }\n`
  }
  const body = Array.from({ length: ANIMATED }, (_, i) => `<i class="a k${i % 10}"></i>`).join('')
  return `<!doctype html><html><head><meta charset="utf-8"><title>animated</title><style>\n${css}</style></head><body>${body}</body></html>`
}

const WORKLOADS: Workload[] = [
  { name: 'restyle-all', page: 'tree', what: `toggle a class on body that a descendant rule uses (${TREE_ELEMENTS} elements restyled)`, ops: 30, setup: '', op: `document.body.classList.toggle('alt')` },
  { name: 'restyle-one', page: 'tree', what: 'toggle a class on one element', ops: 200, setup: `window.__els = document.querySelectorAll('.n')`, op: `window.__els[(i * 37) % window.__els.length].classList.toggle('on')` },
  { name: 'inline-style', page: 'tree', what: 'set style.color on one element', ops: 200, setup: `window.__els = document.querySelectorAll('.n')`, op: `window.__els[(i * 53) % window.__els.length].style.color = i % 2 ? 'red' : 'blue'` },
  { name: 'insert-rule', page: 'tree', what: `insertRule of one rule into a sheet of ${TREE_RULES}`, ops: 30, setup: `window.__sheet = document.getElementById('sheet').sheet`, op: `window.__sheet.insertRule('.c' + (i % 40) + '.z' + i + ' { color: red }', window.__sheet.cssRules.length)` },
  { name: 'insert-nodes', page: 'tree', what: 'append 50 elements', ops: 50, setup: `window.__host = document.getElementById('host')`, op: `for (let k = 0; k < 50; k++) { const d = document.createElement('div'); d.className = 'n c' + (k % 40); d.textContent = 'x'; window.__host.appendChild(d) }` },
  { name: 'animation-frame', page: 'animated', what: `one frame of ${ANIMATED} elements under CSS animations`, ops: 120, setup: '', op: '' },
]

const UNITS: Readonly<Record<string, number>> = { ns: 1e-6, us: 1e-3, ms: 1, s: 1000 }

type Phases = { style: number; resolve: number }

function phaseMs(lines: readonly { text: string }[]): Phases {
  const perDocument = new Map<string, Phases>()
  for (const { text } of lines) {
    const head = /^Resolve\((\d+)\): ([\d.]+)(ns|us|ms|s) \(/.exec(text)
    if (!head) continue
    const style = /\bstyle: ([\d.]+)(ns|us|ms|s)\b/.exec(text)
    const sum = perDocument.get(head[1]!) ?? { style: 0, resolve: 0 }
    sum.resolve += Number(head[2]) * UNITS[head[3]!]!
    if (style) sum.style += Number(style[1]) * UNITS[style[2]!]!
    perDocument.set(head[1]!, sum)
  }
  const sums = [...perDocument.values()]
  return { style: Math.max(0, ...sums.map((s) => s.style)), resolve: Math.max(0, ...sums.map((s) => s.resolve)) }
}

function stat(samples: number[]): Stat {
  const sorted = [...samples].sort((a, b) => a - b)
  const median = sorted.length ? ((sorted[(sorted.length - 1) >> 1] ?? 0) + (sorted[sorted.length >> 1] ?? 0)) / 2 : NaN
  return { median, min: sorted[0] ?? NaN, max: sorted[sorted.length - 1] ?? NaN, samples }
}

function runtimeRss(host: Host): { rss: number; anon: number } | null {
  const marker = join(host.work, 'data', 'judge')
  if (process.platform === 'darwin') return darwinRss(host, marker)
  for (const pid of readdirSync('/proc')) {
    if (!/^\d+$/.test(pid)) continue
    try {
      const argv = readFileSync(`/proc/${pid}/cmdline`, 'utf8').split('\0')
      if (argv[0] !== host.acdert || argv[1] !== 'app') continue
      if (!readFileSync(`/proc/${pid}/environ`, 'utf8').includes(marker)) continue
      const status = readFileSync(`/proc/${pid}/status`, 'utf8')
      const kb = (field: string) => Number(new RegExp(`^${field}:\\s+(\\d+) kB`, 'm').exec(status)?.[1] ?? NaN)
      return { rss: kb('VmRSS'), anon: kb('RssAnon') }
    } catch {}
  }
  return null
}

function darwinRss(host: Host, marker: string): { rss: number; anon: number } | null {
  const listing = spawnSync('ps', ['-axwwE', '-o', 'pid=,rss=,command='], { encoding: 'utf8' }).stdout ?? ''
  for (const line of listing.split('\n')) {
    const found = /^\s*(\d+)\s+(\d+)\s+(.*)$/.exec(line)
    if (!found || !found[3]!.startsWith(`${host.acdert} app `) || !found[3]!.includes(marker)) continue
    const summary = spawnSync('vmmap', ['--summary', found[1]!], { encoding: 'utf8' }).stdout ?? ''
    const footprint = /^Physical footprint:\s+([\d.]+)([KMG])/m.exec(summary)
    const scale = { K: 1, M: 1024, G: 1024 * 1024 }[footprint?.[2] as 'K' | 'M' | 'G'] ?? NaN
    return { rss: Number(found[2]), anon: footprint ? Number(footprint[1]) * scale : NaN }
  }
  return null
}

const { values } = parseArgs({
  options: {
    acdert: { type: 'string' },
    app: { type: 'string' },
    pages: { type: 'string' },
    out: { type: 'string' },
    label: { type: 'string', default: 'stylo' },
    engine: { type: 'string' },
    launches: { type: 'string', default: '3' },
    rounds: { type: 'string', default: '5' },
  },
})
if (!values.acdert || !values.out) {
  console.error('usage: bun scripts/judge/perf.ts --acdert BIN_WITH_PHASE_TIMES --out DIR [--app DIST (a runtime older than 11-18 only)] [--pages DIR] [--label L] [--engine TEXT] [--launches N] [--rounds N]')
  process.exit(2)
}
const out = resolve(values.out)
const host: Host = { acdert: resolve(values.acdert), app: values.app ? resolve(values.app) : '', work: join(out, '_work', `${values.label}-perf`) }
const launches = Number(values.launches)
const rounds = Number(values.rounds)

const generated = join(out, '_perf-pages')
for (const [name, html] of [['tree', treePage()], ['animated', animatedPage()], ['blank', '<!doctype html><meta charset="utf-8"><title>blank</title>']] as const) {
  mkdirSync(join(generated, name), { recursive: true })
  writeFileSync(join(generated, name, 'index.html'), html)
}
const own = (name: string): Page => ({ name, root: join(generated, name), path: '/index.html', width: 1280, height: 800 })
const pages: Page[] = [own('tree'), own('animated')]
if (values.pages) {
  const dir = resolve(values.pages)
  for (const name of readdirSync(dir).sort()) {
    const root = join(dir, name)
    if (name.startsWith('.') || name.startsWith('_') || !statSync(root).isDirectory() || !existsSync(join(root, 'freeze.json'))) continue
    const frozen = JSON.parse(readFileSync(join(root, 'freeze.json'), 'utf8')) as { path: string; width: number; height: number }
    pages.push({ name, root, path: frozen.path, width: frozen.width, height: frozen.height })
  }
}

const before = loadavg()
const ops = new Map<string, number[]>()
const first = new Map<string, number[]>()
const opsResolve = new Map<string, number[]>()
const firstResolve = new Map<string, number[]>()
const memory = new Map<string, { rss: number[]; anon: number[]; overBlank: number[] }>()
const push = (map: Map<string, number[]>, key: string, value: number) => map.set(key, [...(map.get(key) ?? []), value])

async function settle(acdert: Acdert, what: string) {
  await acdert.evaluate(SETTLE_START)
  await poll(() => acdert.evaluate<number>(SETTLED), (v) => v === 1, 30_000, `settle ${what}`)
}

async function load(acdert: Acdert, page: Page): Promise<Phases> {
  const logs = acdert.acde.logs
  if (!logs) throw new Error('perf: the driver keeps no logs of this session')
  await acdert.size(page.width, page.height)
  const from = logs.next
  await acdert.navigate(page.root, page.path)
  await settle(acdert, page.name)
  await new Promise((r) => setTimeout(r, 200))
  const slice = logs.since(from, { grep: /^Resolve\(/ })
  if (slice.dropped) throw new Error(`perf: ${slice.dropped} log lines were dropped while loading ${page.name}`)
  return phaseMs(slice.lines)
}

function fail(acdert: Acdert, at: string, error: unknown): never {
  const tail = (acdert.acde.logs?.tail(5000).lines ?? []).filter((line) => !/^Resolve\(/.test(line.text)).slice(-40).map((line) => line.text).join('\n')
  throw new Error(`perf: failed at ${at}: ${String((error as Error)?.message ?? error)}\nlast lines of the runtime log:\n${tail}`)
}

for (let launch = 0; launch < launches; launch++) {
  const acdert = await Acdert.launch(host)
  let at = `launch ${launch + 1}`
  try {
    const logs = acdert.acde.logs!
    for (const page of pages) {
      at = `launch ${launch + 1}, first load of ${page.name}`
      for (let round = 0; round < rounds; round++) {
        const phases = await load(acdert, page)
        push(first, page.name, phases.style)
        push(firstResolve, page.name, phases.resolve)
      }
      if (launch === 0 && logs.tail(5000, { grep: /^Resolve\(/ }).lines.length === 0) throw new Error(`perf: ${host.acdert} prints no Resolve(...) lines; build it with the phase-times feature of acdert`)
      for (const workload of WORKLOADS.filter((w) => w.page === page.name)) {
        at = `launch ${launch + 1}, ${workload.name}`
        await load(acdert, page)
        await acdert.evaluate(`${workload.setup || '0'}; 1`)
        for (let round = 0; round < rounds; round++) {
          await settle(acdert, workload.name)
          const from = logs.next
          await acdert.evaluate(`window.__perfDone = 0; (async () => {
            const frame = () => new Promise((r) => requestAnimationFrame(() => r()))
            for (let i = ${round * workload.ops}; i < ${(round + 1) * workload.ops}; i++) { ${workload.op}; void document.documentElement.offsetHeight; await frame() }
            await frame()
            window.__perfDone = 1
          })(); 1`)
          await poll(() => acdert.evaluate<number>('window.__perfDone'), (v) => v === 1, 120_000, workload.name)
          await new Promise((r) => setTimeout(r, 100))
          const slice = logs.since(from, { grep: /^Resolve\(/ })
          if (slice.dropped) throw new Error(`perf: ${slice.dropped} log lines were dropped in ${workload.name}`)
          const phases = phaseMs(slice.lines)
          push(ops, workload.name, phases.style / workload.ops)
          push(opsResolve, workload.name, phases.resolve / workload.ops)
        }
      }
    }
  } catch (error) {
    fail(acdert, at, error)
  } finally {
    await acdert.close()
  }
  for (const page of pages) {
    const fresh = await Acdert.launch(host)
    try {
      await load(fresh, own('blank'))
      const blank = runtimeRss(host)
      await load(fresh, page)
      await new Promise((r) => setTimeout(r, 500))
      const loaded = runtimeRss(host)
      if (blank && loaded) {
        const entry = memory.get(page.name) ?? { rss: [], anon: [], overBlank: [] }
        entry.rss.push(loaded.rss)
        entry.anon.push(loaded.anon)
        entry.overBlank.push(loaded.rss - blank.rss)
        memory.set(page.name, entry)
      }
    } catch (error) {
      fail(fresh, `launch ${launch + 1}, memory of ${page.name}`, error)
    } finally {
      await fresh.close()
    }
  }
  console.error(`launch ${launch + 1} of ${launches} done`)
}

const report = {
  label: values.label,
  engine: values.engine ?? values.label,
  acdert: host.acdert,
  date: new Date().toISOString(),
  machine: { host: hostname(), cpu: cpus()[0]?.model ?? '', cores: cpus().length, memoryGb: Math.round(totalmem() / 2 ** 30), loadBefore: before, loadAfter: loadavg() },
  launches,
  rounds,
  unit: 'ms of the style phase (blitz-dom log-phase-times; the timer prints 2 significant digits above 10 of a unit)',
  firstStyle: pages.map((page) => ({ page: page.name, ...stat(first.get(page.name) ?? []) })),
  operations: WORKLOADS.map((w) => ({ name: w.name, page: w.page, what: w.what, ops: w.ops, ...stat(ops.get(w.name) ?? []) })),
  resolveUnit: 'ms of the whole resolve (the timer\'s total: style, damage, construct, layout, paint tree...), same samples',
  firstResolve: pages.map((page) => ({ page: page.name, ...stat(firstResolve.get(page.name) ?? []) })),
  operationsResolve: WORKLOADS.map((w) => ({ name: w.name, page: w.page, ops: w.ops, ...stat(opsResolve.get(w.name) ?? []) })),
  memory: pages.map((page) => {
    const entry = memory.get(page.name) ?? { rss: [], anon: [], overBlank: [] }
    return { page: page.name, rssKb: stat(entry.rss), rssAnonKb: stat(entry.anon), overBlankKb: stat(entry.overBlank) }
  }),
}
mkdirSync(join(out, values.label), { recursive: true })
writeFileSync(join(out, values.label, 'perf.json'), JSON.stringify(report, null, 2) + '\n')

const f = (n: number) => (Number.isNaN(n) ? 'n/a' : n >= 100 ? n.toFixed(0) : n >= 10 ? n.toFixed(1) : n >= 1 ? n.toFixed(2) : n.toFixed(3))
console.log(`${report.label} (${report.engine}) on ${report.machine.host}: ${report.machine.cpu}, ${report.machine.cores} cores, load ${before.map((n) => n.toFixed(1)).join(' ')} before; ${launches} launches x ${rounds} rounds`)
console.log('')
console.log('| style time of the first load (ms, all resolves until settled) | median | min | max |')
console.log('| --- | --- | --- | --- |')
for (const row of report.firstStyle) console.log(`| ${row.page} | ${f(row.median)} | ${f(row.min)} | ${f(row.max)} |`)
console.log('')
console.log('| operation | style ms per operation: median | min | max |')
console.log('| --- | --- | --- | --- |')
for (const row of report.operations) console.log(`| ${row.name}: ${row.what} | ${f(row.median)} | ${f(row.min)} | ${f(row.max)} |`)
console.log('')
console.log('| whole resolve (ms): first load / per operation | median | min | max |')
console.log('| --- | --- | --- | --- |')
for (const row of report.firstResolve) console.log(`| first load of ${row.page} | ${f(row.median)} | ${f(row.min)} | ${f(row.max)} |`)
for (const row of report.operationsResolve) console.log(`| ${row.name} | ${f(row.median)} | ${f(row.min)} | ${f(row.max)} |`)
console.log('')
console.log('| process memory with the page loaded (MiB) | RSS median | RSS over a blank page |')
console.log('| --- | --- | --- |')
for (const row of report.memory) console.log(`| ${row.page} | ${f(row.rssKb.median / 1024)} | ${f(row.overBlankKb.median / 1024)} |`)
