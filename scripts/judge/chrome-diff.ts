import { existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { parseArgs } from 'node:util'
import { Png, type Image } from 'acdev/driver'
import { Acdert, poll } from './acdert.ts'
import { Chrome } from './chrome.ts'
import { dump, OUTLINE, probe, PROPERTIES, SETTLE_START, SETTLED, type Dump, type Outline, type Target } from './page.ts'
import { respond } from './serve.ts'

const HERE = import.meta.dir
const PROPERTIES_FILE = join(HERE, 'chrome-properties.json')
const CHUNK = 100
const GAP = 8

const LAYOUT = new Set([
  'width', 'height', 'block-size', 'inline-size',
  'min-width', 'min-height', 'min-block-size', 'min-inline-size',
  'margin-top', 'margin-right', 'margin-bottom', 'margin-left', 'margin-block-start', 'margin-block-end', 'margin-inline-start', 'margin-inline-end',
  'padding-top', 'padding-right', 'padding-bottom', 'padding-left', 'padding-block-start', 'padding-block-end', 'padding-inline-start', 'padding-inline-end',
  'top', 'right', 'bottom', 'left', 'inset-block-start', 'inset-block-end', 'inset-inline-start', 'inset-inline-end',
  'transform', 'transform-origin', 'perspective-origin', 'grid-template-columns', 'grid-template-rows',
])

type Bucket = 'style' | 'layout' | 'vendor'
const BUCKETS: readonly Bucket[] = ['style', 'layout', 'vendor']
const bucketOf = (property: string): Bucket => (property.startsWith('-') ? 'vendor' : LAYOUT.has(property) ? 'layout' : 'style')

type PageDir = { name: string; root: string; path: string; width: number; height: number }
type Check = { selector: string; name: string; want: string; got: string | null; ok: boolean }
type Styles = {
  page: string
  engine: string
  width: number
  height: number
  properties: string[]
  outline: [string, string, string][]
  targets: Target[]
  table: (string | null)[]
  rows: number[][]
}
type Example = { element: string; chrome: string | null; other: string | null }
type PageSummary = {
  page: string
  elements: number
  targets: number
  structure: 'same' | string
  compared: Record<Bucket, number>
  differing: Record<Bucket, number>
  missing: Record<Bucket, number>
  properties: { property: string; bucket: Bucket; differing: number; missing: number; examples: Example[] }[]
  pixels: { width: number; height: number; differing: number; ratio: number } | { error: string }
}

function pages(dir: string): PageDir[] {
  const out: PageDir[] = []
  for (const name of readdirSync(dir).sort()) {
    const root = join(dir, name)
    if (name.startsWith('.') || name.startsWith('_') || !statSync(root).isDirectory()) continue
    const meta = join(root, 'freeze.json')
    if (existsSync(meta)) {
      const frozen = JSON.parse(readFileSync(meta, 'utf8')) as { path: string; width: number; height: number }
      out.push({ name, root, path: frozen.path, width: frozen.width, height: frozen.height })
    } else if (existsSync(join(root, 'index.html'))) {
      out.push({ name, root, path: '/index.html', width: 1280, height: 800 })
    }
  }
  return out
}

const PROBE: PageDir = { name: '_probe', root: join(HERE, 'probe'), path: '/index.html', width: 800, height: 600 }
const EXPECT = JSON.parse(readFileSync(join(HERE, 'probe', 'expect.json'), 'utf8')) as Record<string, Record<string, string>>

function describe(outline: readonly (readonly [string, string, string, ...unknown[]])[], target: Target): string {
  const [tag, id, cls] = outline[target[0]] ?? ['?', '', '']
  return `${tag}${id ? '#' + id : ''}${cls ? '.' + cls.trim().split(/\s+/).join('.') : ''}${target[1] ?? ''} [${target[0]}]`
}

function targetsOf(outline: Outline): Target[] {
  const targets: Target[] = []
  outline.forEach(([, , , before, after], i) => {
    targets.push([i, null])
    if (before) targets.push([i, '::before'])
    if (after) targets.push([i, '::after'])
  })
  return targets
}

async function collect(evaluate: <T>(code: string) => Promise<T>, properties: readonly string[], targets: readonly Target[]): Promise<Dump> {
  const table: (string | null)[] = []
  const index = new Map<string, number>()
  const rows: number[][] = []
  for (let at = 0; at < targets.length; at += CHUNK) {
    const part = await evaluate<Dump>(dump(properties, targets.slice(at, at + CHUNK)))
    const remap = part.table.map((value) => {
      const key = value === null ? '\u0000' : value
      let n = index.get(key)
      if (n === undefined) {
        n = table.length
        table.push(value)
        index.set(key, n)
      }
      return n
    })
    for (const row of part.rows) rows.push(row.map((n) => remap[n] ?? -1))
  }
  return { table, rows }
}

function save(out: string, engine: string, page: PageDir, styles: Styles, shot: Buffer) {
  const dir = join(out, engine, page.name)
  mkdirSync(dir, { recursive: true })
  writeFileSync(join(dir, 'styles.json'), JSON.stringify(styles) + '\n')
  writeFileSync(join(dir, 'shot.png'), shot)
}

async function runChrome(binary: string, set: PageDir[], out: string, writeProperties: boolean) {
  const chrome = await Chrome.launch(binary)
  let root = PROBE.root
  const server = Bun.serve({ port: 0, hostname: '127.0.0.1', fetch: (request) => respond(root, request) })
  try {
    console.log(`chrome: ${chrome.version}`)
    const visit = async (page: PageDir) => {
      root = page.root
      await chrome.size(page.width, page.height)
      await chrome.navigate(`http://127.0.0.1:${server.port}${page.path}`)
      await chrome.evaluate(SETTLE_START)
      await poll(() => chrome.evaluate<number>(SETTLED), (v) => v === 1, 30_000, `chrome: settle ${page.name}`)
    }
    await visit(PROBE)
    const checks = await chrome.evaluate<Check[]>(probe(EXPECT))
    const failed = checks.filter((c) => !c.ok)
    mkdirSync(join(out, 'chrome'), { recursive: true })
    writeFileSync(join(out, 'chrome', 'probe.json'), JSON.stringify({ engine: chrome.version, checks }, null, 2) + '\n')
    if (failed.length) throw new Error(`chrome fails the probe page, the tool is wrong: ${JSON.stringify(failed)}`)
    if (writeProperties || !existsSync(PROPERTIES_FILE)) {
      const properties = await chrome.evaluate<string[]>(PROPERTIES)
      writeFileSync(PROPERTIES_FILE, JSON.stringify({ chrome: chrome.version, properties }, null, 2) + '\n')
      console.log(`chrome: wrote ${properties.length} properties to ${PROPERTIES_FILE}`)
    }
    const { properties } = JSON.parse(readFileSync(PROPERTIES_FILE, 'utf8')) as { properties: string[] }
    for (const page of [PROBE, ...set]) {
      await visit(page)
      const outline = await chrome.evaluate<Outline>(OUTLINE)
      const targets = targetsOf(outline)
      const { table, rows } = await collect((code) => chrome.evaluate(code), properties, targets)
      const styles: Styles = { page: page.name, engine: chrome.version, width: page.width, height: page.height, properties, outline: outline.map(([t, i, c]) => [t, i, c]), targets, table, rows }
      save(out, 'chrome', page, styles, await chrome.screenshot())
      console.log(`chrome: ${page.name}: ${outline.length} elements, ${targets.length} targets`)
    }
    writeFileSync(join(out, 'chrome', 'meta.json'), JSON.stringify({ engine: chrome.version, date: new Date().toISOString(), pages: set.map((p) => p.name) }, null, 2) + '\n')
  } finally {
    server.stop(true)
    await chrome.close()
  }
}

async function runAcdert(host: { acdert: string; app: string; work: string }, label: string, engine: string, set: PageDir[], out: string) {
  const acdert = await Acdert.launch(host)
  try {
    const visit = async (page: PageDir) => {
      await acdert.size(page.width, page.height)
      await acdert.navigate(page.root, page.path)
      await acdert.evaluate(SETTLE_START)
      await poll(() => acdert.evaluate<number>(SETTLED), (v) => v === 1, 30_000, `acdert: settle ${page.name}`)
    }
    await visit(PROBE)
    const checks = await acdert.evaluate<Check[]>(probe(EXPECT))
    mkdirSync(join(out, label), { recursive: true })
    writeFileSync(join(out, label, 'probe.json'), JSON.stringify({ engine, checks }, null, 2) + '\n')
    const failed = checks.filter((c) => !c.ok)
    console.log(`${label}: probe ${checks.length - failed.length}/${checks.length}${failed.length ? ': ' + JSON.stringify(failed) : ''}`)
    const errors: Record<string, string> = {}
    for (const page of [PROBE, ...set]) {
      try {
        const reference = JSON.parse(readFileSync(join(out, 'chrome', page.name, 'styles.json'), 'utf8')) as Styles
        await visit(page)
        const outline = await acdert.evaluate<Outline>(OUTLINE)
        const { table, rows } = await collect((code) => acdert.evaluate(code), reference.properties, reference.targets)
        const styles: Styles = { page: page.name, engine, width: page.width, height: page.height, properties: reference.properties, outline: outline.map(([t, i, c]) => [t, i, c]), targets: reference.targets, table, rows }
        save(out, label, page, styles, await acdert.screenshot())
        console.log(`${label}: ${page.name}: ${outline.length} elements`)
      } catch (e) {
        errors[page.name] = String((e as Error)?.message ?? e).slice(0, 1000)
        console.error(`${label}: ${page.name}: ${errors[page.name]}`)
      }
    }
    writeFileSync(join(out, label, 'meta.json'), JSON.stringify({ engine, acdert: host.acdert, date: new Date().toISOString(), pages: set.map((p) => p.name), errors }, null, 2) + '\n')
  } finally {
    await acdert.close()
  }
}

function blank(width: number, height: number): Image {
  const data = new Uint8Array(width * height * 4)
  data.fill(255)
  return { width, height, data }
}

function paste(onto: Image, image: Image, left: number, top: number) {
  for (let y = 0; y < image.height && y + top < onto.height; y++) {
    const from = y * image.width * 4
    onto.data.set(image.data.subarray(from, from + Math.min(image.width, onto.width - left) * 4), ((y + top) * onto.width + left) * 4)
  }
}

function pixels(dirChrome: string, dirOther: string, dirOut: string): PageSummary['pixels'] {
  const a = join(dirChrome, 'shot.png')
  const b = join(dirOther, 'shot.png')
  if (!existsSync(a) || !existsSync(b)) return { error: 'a screenshot is missing' }
  const chrome = Png.decode(readFileSync(a))
  const other = Png.decode(readFileSync(b))
  const strip = blank(chrome.width + GAP + other.width + (chrome.width === other.width && chrome.height === other.height ? GAP + chrome.width : 0), Math.max(chrome.height, other.height))
  paste(strip, chrome, 0, 0)
  paste(strip, other, chrome.width + GAP, 0)
  if (chrome.width !== other.width || chrome.height !== other.height) {
    writeFileSync(join(dirOut, 'compare.png'), Png.encode(strip))
    return { error: `sizes differ: chrome ${chrome.width}x${chrome.height}, other ${other.width}x${other.height}` }
  }
  const diff = Png.diff(other, chrome)
  paste(strip, diff.image, chrome.width + GAP + other.width + GAP, 0)
  writeFileSync(join(dirOut, 'compare.png'), Png.encode(strip))
  return { width: chrome.width, height: chrome.height, differing: diff.pixels, ratio: diff.pixels / (chrome.width * chrome.height) }
}

function comparePage(out: string, label: string, name: string): PageSummary | null {
  const dirChrome = join(out, 'chrome', name)
  const dirOther = join(out, label, name)
  if (!existsSync(join(dirOther, 'styles.json'))) return null
  const chrome = JSON.parse(readFileSync(join(dirChrome, 'styles.json'), 'utf8')) as Styles
  const other = JSON.parse(readFileSync(join(dirOther, 'styles.json'), 'utf8')) as Styles
  const compared: Record<Bucket, number> = { style: 0, layout: 0, vendor: 0 }
  const differing: Record<Bucket, number> = { style: 0, layout: 0, vendor: 0 }
  const missing: Record<Bucket, number> = { style: 0, layout: 0, vendor: 0 }
  const per = new Map<string, { differing: number; missing: number; examples: Example[] }>()
  let structure = 'same'
  if (chrome.outline.length !== other.outline.length) structure = `element counts differ: chrome ${chrome.outline.length}, ${label} ${other.outline.length}`
  else {
    const at = chrome.outline.findIndex((row, i) => row.join('\n') !== (other.outline[i] ?? []).join('\n'))
    if (at >= 0) structure = `element ${at} differs: chrome ${describe(chrome.outline, [at, null])}, ${label} ${describe(other.outline, [at, null])}`
  }
  if (structure === 'same') {
    chrome.targets.forEach((target, t) => {
      chrome.properties.forEach((property, p) => {
        const want = chrome.table[chrome.rows[t]?.[p] ?? -1] ?? null
        const got = other.table[other.rows[t]?.[p] ?? -1] ?? null
        const bucket = bucketOf(property)
        compared[bucket]++
        if (want === got) return
        differing[bucket]++
        const absent = got === null || got === ''
        if (absent) missing[bucket]++
        const entry = per.get(property) ?? { differing: 0, missing: 0, examples: [] }
        entry.differing++
        if (absent) entry.missing++
        if (entry.examples.length < 5) entry.examples.push({ element: describe(chrome.outline, target), chrome: want, other: got })
        per.set(property, entry)
      })
    })
  }
  return {
    page: name,
    elements: chrome.outline.length,
    targets: chrome.targets.length,
    structure,
    compared,
    differing,
    missing,
    properties: [...per].map(([property, entry]) => ({ property, bucket: bucketOf(property), ...entry })).sort((a, b) => b.differing - a.differing),
    pixels: pixels(dirChrome, dirOther, dirOther),
  }
}

function compare(out: string, label: string) {
  const chromeMeta = JSON.parse(readFileSync(join(out, 'chrome', 'meta.json'), 'utf8')) as { engine: string; pages: string[] }
  const meta = JSON.parse(readFileSync(join(out, label, 'meta.json'), 'utf8')) as { engine: string; date: string; errors: Record<string, string> }
  const probeChecks = (JSON.parse(readFileSync(join(out, label, 'probe.json'), 'utf8')) as { checks: Check[] }).checks
  const results: PageSummary[] = []
  const missing: string[] = []
  for (const name of ['_probe', ...chromeMeta.pages]) {
    const summary = comparePage(out, label, name)
    if (summary) results.push(summary)
    else missing.push(name)
  }
  const real = results.filter((r) => r.page !== '_probe')
  const total = (pick: (r: PageSummary) => number) => real.reduce((n, r) => n + pick(r), 0)
  const totals = Object.fromEntries(BUCKETS.map((b) => [b, { compared: total((r) => r.compared[b]), differing: total((r) => r.differing[b]), missing: total((r) => r.missing[b]) }]))
  const byProperty = new Map<string, { differing: number; missing: number }>()
  for (const r of real) {
    for (const p of r.properties) {
      const entry = byProperty.get(p.property) ?? { differing: 0, missing: 0 }
      entry.differing += p.differing
      entry.missing += p.missing
      byProperty.set(p.property, entry)
    }
  }
  const summary = {
    label,
    engine: meta.engine,
    chrome: chromeMeta.engine,
    date: meta.date,
    probe: { passed: probeChecks.filter((c) => c.ok).length, of: probeChecks.length, failed: probeChecks.filter((c) => !c.ok) },
    totals,
    structural: real.filter((r) => r.structure !== 'same').map((r) => ({ page: r.page, structure: r.structure })),
    missing,
    errors: meta.errors,
    properties: [...byProperty].map(([property, entry]) => ({ property, bucket: bucketOf(property), ...entry })).sort((a, b) => b.differing - a.differing),
    pages: results.map(({ properties: _, ...page }) => page),
  }
  writeFileSync(join(out, label, 'summary.json'), JSON.stringify(summary, null, 2) + '\n')
  writeFileSync(join(out, label, 'pages.json'), JSON.stringify(results) + '\n')
  const pct = (n: number, of: number) => (of ? ((100 * n) / of).toFixed(2) + '%' : 'n/a')
  console.log(`${label} (${meta.engine}) against ${chromeMeta.engine}`)
  console.log(`probe: ${summary.probe.passed}/${summary.probe.of}`)
  console.log('')
  console.log('| page | elements | structure | style props differing | of those, no value | layout-resolved differing | vendor differing | pixels differing |')
  console.log('| --- | --- | --- | --- | --- | --- | --- | --- |')
  for (const r of results) {
    const cell = (b: Bucket) => (r.structure === 'same' ? `${r.differing[b]} of ${r.compared[b]} (${pct(r.differing[b], r.compared[b])})` : 'not compared')
    const px = 'error' in r.pixels ? r.pixels.error : `${r.pixels.differing} (${pct(r.pixels.differing, r.pixels.width * r.pixels.height)})`
    console.log(`| ${r.page} | ${r.elements} | ${r.structure === 'same' ? 'same' : 'DIFFERENT'} | ${cell('style')} | ${r.structure === 'same' ? r.missing.style : ''} | ${cell('layout')} | ${cell('vendor')} | ${px} |`)
  }
  for (const name of missing) console.log(`| ${name} | | NOT RUN: ${(meta.errors[name] ?? 'no result').replace(/\s+/g, ' ').slice(0, 160)} | | | | | |`)
  console.log('')
  for (const b of BUCKETS) console.log(`${b}: ${totals[b]!.differing} of ${totals[b]!.compared} differ (${pct(totals[b]!.differing, totals[b]!.compared)}); ${totals[b]!.missing} of those have no value in ${label}`)
  console.log('')
  console.log('properties with a different value, most first (all pages): ' + summary.properties.filter((p) => p.differing > p.missing).sort((a, b) => b.differing - b.missing - (a.differing - a.missing)).slice(0, 20).map((p) => `${p.property} ${p.differing - p.missing}`).join(', '))
}

const [command, ...rest] = process.argv.slice(2)
const { values } = parseArgs({
  args: rest,
  options: {
    chrome: { type: 'string' },
    acdert: { type: 'string' },
    app: { type: 'string' },
    pages: { type: 'string' },
    out: { type: 'string' },
    label: { type: 'string', default: 'stylo' },
    engine: { type: 'string' },
    'write-properties': { type: 'boolean', default: false },
  },
})
const need = (name: 'chrome' | 'acdert' | 'app' | 'pages' | 'out'): string => {
  const value = values[name]
  if (!value) {
    console.error(`chrome-diff: --${name} is required`)
    process.exit(2)
  }
  return resolve(value)
}

if (command === 'chrome') {
  await runChrome(need('chrome'), pages(need('pages')), need('out'), values['write-properties'])
} else if (command === 'acdert') {
  const out = need('out')
  await runAcdert({ acdert: need('acdert'), app: values.app ?? '', work: join(out, '_work', values.label) }, values.label, values.engine ?? values.label, pages(need('pages')), out)
} else if (command === 'compare') {
  compare(need('out'), values.label)
} else {
  console.error(
    'usage: bun scripts/judge/chrome-diff.ts chrome --chrome BIN --pages DIR --out DIR [--write-properties]\n' +
      '       bun scripts/judge/chrome-diff.ts acdert --acdert BIN [--app DIST] --pages DIR --out DIR [--label L] [--engine TEXT]\n' +
      '       bun scripts/judge/chrome-diff.ts compare --out DIR [--label L]',
  )
  process.exit(2)
}
