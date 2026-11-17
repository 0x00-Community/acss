import { mkdirSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { parseArgs } from 'node:util'
import { Acde } from 'acdev/driver'
import { hostEnv, poll } from './acdert.ts'
import { SETTLE_START, SETTLED } from './page.ts'
import { TYPES_FILE } from './serve.ts'

type Listing = {
  url: string
  origin: string
  html: string
  resources: string[]
  foreign: string[]
  notes: { styleRulesNotInText: number; canvases: number; frames: number; elements: number }
}
type Fetched = { ok: boolean; status: number; type: string; base64: string; refs: string[]; error?: string }

const LIST = `(() => {
  const here = location.href
  const own = []
  const foreign = []
  const add = (raw, base) => {
    if (!raw || raw.startsWith('data:') || raw.startsWith('blob:') || raw.startsWith('#') || raw.startsWith('about:')) return
    let url
    try { url = new URL(raw, base) } catch { return }
    url.hash = ''
    const list = url.origin === location.origin ? own : foreign
    if (!list.includes(url.href)) list.push(url.href)
  }
  const css = (text, base) => {
    for (const m of text.matchAll(/url\\(\\s*(?:"([^"]*)"|'([^']*)'|([^)\\s]*))\\s*\\)/g)) add(m[1] ?? m[2] ?? m[3], base)
    for (const m of text.matchAll(/@import\\s+(?:"([^"]*)"|'([^']*)')/g)) add(m[1] ?? m[2], base)
  }
  for (const el of document.querySelectorAll('link[rel~="stylesheet"][href], link[rel~="icon"][href]')) add(el.getAttribute('href'), document.baseURI)
  for (const el of document.querySelectorAll('img[src], source[src], input[type="image"][src], video[poster]')) add(el.getAttribute('src') ?? el.getAttribute('poster'), document.baseURI)
  for (const el of document.querySelectorAll('img[srcset], source[srcset]')) for (const part of el.getAttribute('srcset').split(',')) add(part.trim().split(/\\s+/)[0], document.baseURI)
  for (const el of document.querySelectorAll('image, use')) add(el.getAttribute('href') ?? el.getAttribute('xlink:href'), document.baseURI)
  for (const el of document.querySelectorAll('style')) css(el.textContent ?? '', document.baseURI)
  for (const el of document.querySelectorAll('[style]')) css(el.getAttribute('style') ?? '', document.baseURI)
  let styleRulesNotInText = 0
  for (const el of document.querySelectorAll('style')) {
    let rules = 0
    try { rules = el.sheet ? el.sheet.cssRules.length : 0 } catch {}
    if (rules > 0 && !(el.textContent ?? '').trim()) styleRulesNotInText += rules
  }
  try { styleRulesNotInText += (document.adoptedStyleSheets ?? []).reduce((n, s) => n + s.cssRules.length, 0) } catch {}
  const live = document.querySelectorAll('input, textarea, select, option')
  const clone = document.documentElement.cloneNode(true)
  const copies = clone.querySelectorAll('input, textarea, select, option')
  live.forEach((el, i) => {
    const copy = copies[i]
    if (!copy) return
    if (el.localName === 'input') {
      if (el.type === 'checkbox' || el.type === 'radio') el.checked ? copy.setAttribute('checked', '') : copy.removeAttribute('checked')
      else if (el.type !== 'file' && el.type !== 'password') copy.setAttribute('value', el.value)
    } else if (el.localName === 'textarea') copy.textContent = el.value
    else if (el.localName === 'option') el.selected ? copy.setAttribute('selected', '') : copy.removeAttribute('selected')
  })
  for (const el of clone.querySelectorAll('script, noscript, link[rel~="modulepreload"], link[rel~="preload"], link[rel~="prefetch"], base')) el.remove()
  return {
    url: here,
    origin: location.origin,
    html: '<!doctype html>\\n' + clone.outerHTML,
    resources: own,
    foreign,
    notes: { styleRulesNotInText, canvases: document.querySelectorAll('canvas').length, frames: document.querySelectorAll('iframe, frame').length, elements: document.querySelectorAll('*').length },
  }
})()`

function fetchCode(url: string, slot: string): string {
  return `window[${JSON.stringify(slot)}] = null; (async () => {
  const out = { ok: false, status: 0, type: '', base64: '', refs: [] }
  try {
    const response = await fetch(${JSON.stringify(url)})
    out.ok = response.ok
    out.status = response.status
    out.type = response.headers.get('content-type') ?? ''
    const bytes = new Uint8Array(await response.arrayBuffer())
    let binary = ''
    for (let i = 0; i < bytes.length; i += 0x8000) binary += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000))
    out.base64 = btoa(binary)
    if (/css/.test(out.type) || /\\.css($|\\?)/.test(${JSON.stringify(url)})) {
      const text = new TextDecoder().decode(bytes)
      const add = (raw) => {
        if (!raw || raw.startsWith('data:') || raw.startsWith('#')) return
        try { const u = new URL(raw, ${JSON.stringify(url)}); u.hash = ''; if (u.origin === location.origin && !out.refs.includes(u.href)) out.refs.push(u.href) } catch {}
      }
      for (const m of text.matchAll(/url\\(\\s*(?:"([^"]*)"|'([^']*)'|([^)\\s]*))\\s*\\)/g)) add(m[1] ?? m[2] ?? m[3])
      for (const m of text.matchAll(/@import\\s+(?:"([^"]*)"|'([^']*)')/g)) add(m[1] ?? m[2])
    }
  } catch (e) {
    out.error = String(e)
  }
  window[${JSON.stringify(slot)}] = out
})(); 1`
}

const { values } = parseArgs({
  options: {
    acdert: { type: 'string' },
    app: { type: 'string' },
    dir: { type: 'string' },
    id: { type: 'string' },
    out: { type: 'string' },
    size: { type: 'string', default: '1280x800' },
    wait: { type: 'string', default: '1500' },
    do: { type: 'string' },
  },
})
if (!values.acdert || !values.app || !values.dir || !values.out) {
  console.error('usage: bun scripts/judge/freeze.ts --acdert BIN --app DIST --dir ACDE_APP_DIR --out PAGES/NAME [--id APP_ID] [--size WxH] [--wait MS] [--do JS]')
  process.exit(2)
}
const out = resolve(values.out)
const [width, height] = values.size.split('x').map(Number) as [number, number]
const work = join(dirname(out), '_work', 'freeze')
const acde = await Acde.launch({ dirs: [resolve(values.dir)], headless: true, force: true, timeout: 20000, env: hostEnv({ acdert: resolve(values.acdert), app: resolve(values.app), work }, 'freeze') })
try {
  const webs = await acde.webs()
  const web = webs.find((w) => (values.id ? w.app === values.id : w.app !== null && w.kind !== 'desktop')) ?? webs.find((w) => w.app !== null)
  if (!web) throw new Error(`freeze: no page for ${values.dir}; pages: ${JSON.stringify(webs)}`)
  const evaluate = <T>(code: string) => acde.evaluate<T>(web.name, code)
  await acde.resize(web.name, width, height)
  await poll(() => evaluate<[number, number]>('[innerWidth, innerHeight]'), ([w, h]) => w === width && h === height, 10_000, `freeze: viewport ${width}x${height}`)
  await poll(() => evaluate<string>('document.readyState'), (state) => state === 'complete', 30_000, 'freeze: load')
  if (values.do) await evaluate(`${values.do}; 1`)
  await new Promise((r) => setTimeout(r, Number(values.wait)))
  await evaluate(SETTLE_START)
  await poll(() => evaluate<number>(SETTLED), (v) => v === 1, 30_000, 'freeze: settle')
  const listing = await evaluate<Listing>(LIST)
  rmSync(out, { recursive: true, force: true })
  mkdirSync(out, { recursive: true })
  const types: Record<string, string> = {}
  const failed: { url: string; why: string }[] = []
  const queue = [...listing.resources]
  const seen = new Set(queue)
  let saved = 0
  for (let n = 0; queue.length; n++) {
    const url = queue.shift()!
    const slot = `__judgeFetch${n}`
    await evaluate(fetchCode(url, slot))
    const got = await poll(() => evaluate<Fetched | null>(`window[${JSON.stringify(slot)}]`), (v) => v !== null, 30_000, `freeze: fetch ${url}`).catch((e) => ({ ok: false, status: 0, type: '', base64: '', refs: [], error: String(e) }) as Fetched)
    await evaluate(`delete window[${JSON.stringify(slot)}]; 1`).catch(() => null)
    if (!got || !got.ok) {
      failed.push({ url, why: got?.error ?? `status ${got?.status}` })
      continue
    }
    let path = decodeURIComponent(new URL(url).pathname)
    if (path.endsWith('/')) path += 'index.html'
    const file = join(out, path)
    mkdirSync(dirname(file), { recursive: true })
    writeFileSync(file, Buffer.from(got.base64, 'base64'))
    if (got.type) types[path] = got.type
    saved++
    for (const ref of got.refs) {
      if (seen.has(ref)) continue
      seen.add(ref)
      queue.push(ref)
    }
  }
  let path = decodeURIComponent(new URL(listing.url).pathname)
  if (path.endsWith('/')) path += 'index.html'
  if (!/\.html?$/.test(path)) path += '/index.html'
  const file = join(out, path)
  mkdirSync(dirname(file), { recursive: true })
  writeFileSync(file, listing.html)
  types[path] = 'text/html; charset=utf-8'
  writeFileSync(join(out, TYPES_FILE), JSON.stringify(types, null, 2) + '\n')
  const meta = { source: resolve(values.dir), app: web.app, url: listing.url, path, width, height, date: new Date().toISOString(), acdert: resolve(values.acdert), did: values.do ?? null, saved, failed, foreign: listing.foreign, notes: listing.notes }
  writeFileSync(join(out, 'freeze.json'), JSON.stringify(meta, null, 2) + '\n')
  console.log(`froze ${web.app} (${listing.url}) into ${out}: ${listing.notes.elements} elements, ${saved} resources, ${failed.length} failed, ${listing.foreign.length} from other origins not saved`)
  if (listing.notes.styleRulesNotInText) console.log(`  ${listing.notes.styleRulesNotInText} rules were inserted by script and are not in the frozen page`)
  if (listing.notes.canvases || listing.notes.frames) console.log(`  ${listing.notes.canvases} canvas, ${listing.notes.frames} frame elements keep no content`)
  for (const f of failed) console.log(`  failed: ${f.url}: ${f.why}`)
} finally {
  await Promise.race([acde.close().catch(() => null), new Promise((r) => setTimeout(r, 15_000))])
}
