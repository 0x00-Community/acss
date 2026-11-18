import { mkdirSync, rmSync, writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { parseArgs } from 'node:util'
import { Chrome } from './chrome.ts'
import { TYPES_FILE } from './serve.ts'

type Sheet = {
  kind: 'link' | 'style' | 'adopted'
  index: number
  href: string | null
  media: string
  text: string | null
  imports: { href: string; media: string }[]
}
type Listing = { url: string; html: string; sheets: Sheet[]; notes: { elements: number; canvases: number; frames: number; scriptRules: number } }

const LIST = `(() => {
  const serialize = (sheet) => { try { return Array.from(sheet.cssRules, (r) => r.cssText).join('\\n') } catch { return null } }
  const imports = (sheet) => {
    try { return Array.from(sheet.cssRules).filter((r) => r instanceof CSSImportRule && r.href).map((r) => ({ href: new URL(r.href, sheet.href ?? document.baseURI).href, media: r.media.mediaText })) } catch { return [] }
  }
  const sheets = []
  let scriptRules = 0
  const owners = Array.from(document.querySelectorAll('link[rel~="stylesheet"], style'))
  owners.forEach((el, index) => {
    const sheet = el.sheet
    if (!sheet || sheet.disabled) return
    if (el.localName === 'link') {
      sheets.push({ kind: 'link', index, href: new URL(el.getAttribute('href'), document.baseURI).href, media: el.media, text: null, imports: imports(sheet) })
      return
    }
    const own = el.textContent ?? ''
    let rules = 0
    try { rules = sheet.cssRules.length } catch {}
    const fromScript = rules > 0 && !own.trim()
    if (fromScript) scriptRules += rules
    sheets.push({ kind: 'style', index, href: null, media: el.media, text: fromScript ? serialize(sheet) : own, imports: imports(sheet) })
  })
  for (const sheet of document.adoptedStyleSheets ?? []) {
    scriptRules += sheet.cssRules.length
    sheets.push({ kind: 'adopted', index: -1, href: null, media: sheet.media.mediaText, text: serialize(sheet), imports: [] })
  }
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
  clone.querySelectorAll('link[rel~="stylesheet"], style').forEach((el, index) => el.setAttribute('data-freeze-sheet', String(index)))
  for (const el of clone.querySelectorAll('script, noscript, link[rel~="modulepreload"], link[rel~="preload"], link[rel~="prefetch"], link[rel~="dns-prefetch"], link[rel~="preconnect"], base, iframe')) el.remove()
  for (const el of clone.querySelectorAll('[src], [srcset], [href]')) {
    for (const name of ['src', 'href']) {
      const raw = el.getAttribute(name)
      if (raw && !raw.startsWith('data:') && !raw.startsWith('#') && !raw.startsWith('javascript:')) try { el.setAttribute(name, new URL(raw, document.baseURI).href) } catch {}
    }
    el.removeAttribute('srcset')
  }
  return {
    url: location.href,
    html: '<!doctype html>\\n' + clone.outerHTML,
    sheets,
    notes: { elements: document.querySelectorAll('*').length, canvases: document.querySelectorAll('canvas').length, frames: document.querySelectorAll('iframe, frame').length, scriptRules },
  }
})()`

const absoluteUrls = (css: string, base: string): string =>
  css.replace(/url\(\s*(?:"([^"]*)"|'([^']*)'|([^)\s]*))\s*\)/g, (whole, a?: string, b?: string, c?: string) => {
    const raw = a ?? b ?? c ?? ''
    if (!raw || raw.startsWith('data:') || raw.startsWith('#')) return whole
    try {
      return `url(${JSON.stringify(new URL(raw, base).href)})`
    } catch {
      return whole
    }
  })

const withoutImports = (css: string): string => css.replace(/@import\s+(?:url\([^)]*\)|"[^"]*"|'[^']*')[^;]*;/g, '')

const { values } = parseArgs({
  options: {
    chrome: { type: 'string' },
    url: { type: 'string' },
    out: { type: 'string' },
    size: { type: 'string', default: '1280x800' },
    wait: { type: 'string', default: '3000' },
  },
})
if (!values.chrome || !values.url || !values.out) {
  console.error('usage: bun scripts/judge/freeze-web.ts --chrome BIN --url URL --out PAGES/NAME [--size WxH] [--wait MS]')
  process.exit(2)
}
const out = resolve(values.out)
const [width, height] = values.size.split('x').map(Number) as [number, number]
const chrome = await Chrome.launch(values.chrome)
try {
  await chrome.size(width, height)
  await chrome.navigate(values.url, 60_000)
  await Bun.sleep(Number(values.wait))
  const listing = await chrome.evaluate<Listing>(LIST)
  const tree = (await chrome.call('Page.getResourceTree')) as { frameTree: { frame: { id: string } } }
  const frameId = tree.frameTree.frame.id
  const failed: { url: string; why: string }[] = []
  const fetched = new Map<string, string>()
  const content = async (url: string): Promise<string> => {
    if (fetched.has(url)) return fetched.get(url)!
    let text = ''
    try {
      const got = (await chrome.call('Page.getResourceContent', { frameId, url })) as { content: string; base64Encoded: boolean }
      text = got.base64Encoded ? Buffer.from(got.content, 'base64').toString('utf8') : got.content
    } catch (cached) {
      try {
        text = await chrome.evaluate<string>(`fetch(${JSON.stringify(url)}).then((r) => (r.ok ? r.text() : Promise.reject(new Error('status ' + r.status))))`)
      } catch (e) {
        failed.push({ url, why: `${cached}; then ${e}` })
      }
    }
    fetched.set(url, text)
    return text
  }
  const inline = async (text: string, base: string, imports: { href: string; media: string }[], depth: number): Promise<string> => {
    let head = ''
    if (depth < 8) {
      for (const imp of imports) {
        const inner = await content(imp.href)
        const nested = [...inner.matchAll(/@import\s+(?:url\(\s*["']?([^"')\s]+)["']?\s*\)|["']([^"']+)["'])\s*([^;]*);/g)].map((m) => ({ href: new URL(m[1] ?? m[2] ?? '', imp.href).href, media: (m[3] ?? '').trim() }))
        const body = await inline(inner, imp.href, nested, depth + 1)
        head += imp.media ? `@media ${imp.media} {\n${body}\n}\n` : `${body}\n`
      }
    }
    return head + absoluteUrls(withoutImports(text), base)
  }
  const blocks = new Map<number, string>()
  const adopted: string[] = []
  for (const sheet of listing.sheets) {
    const base = sheet.href ?? listing.url
    const raw = sheet.kind === 'link' ? await content(sheet.href!) : (sheet.text ?? '')
    const css = await inline(raw, base, sheet.imports, 0)
    const style = `<style${sheet.media ? ` media="${sheet.media.replace(/"/g, '&quot;')}"` : ''}>\n${css.replace(/<\/style/gi, '<\\/style')}\n</style>`
    if (sheet.kind === 'adopted') adopted.push(style)
    else blocks.set(sheet.index, style)
  }
  let html = listing.html
  html = html.replace(/<link\b[^>]*\bdata-freeze-sheet="(\d+)"[^>]*>|<style\b[^>]*\bdata-freeze-sheet="(\d+)"[^>]*>[\s\S]*?<\/style>/gi, (_, a?: string, b?: string) => blocks.get(Number(a ?? b)) ?? '')
  html = html.replace(/<\/head>/i, `${adopted.join('\n')}</head>`)
  rmSync(out, { recursive: true, force: true })
  mkdirSync(out, { recursive: true })
  writeFileSync(join(out, 'index.html'), html)
  writeFileSync(join(out, TYPES_FILE), JSON.stringify({ '/index.html': 'text/html; charset=utf-8' }, null, 2) + '\n')
  const meta = { source: values.url, url: listing.url, path: '/index.html', width, height, date: new Date().toISOString(), chrome: chrome.version, sheets: listing.sheets.length, failed, notes: listing.notes }
  writeFileSync(join(out, 'freeze.json'), JSON.stringify(meta, null, 2) + '\n')
  console.log(`froze ${listing.url} into ${out}: ${listing.notes.elements} elements, ${listing.sheets.length} sheets (${listing.notes.scriptRules} script-inserted rules kept), ${failed.length} failed`)
  for (const f of failed) console.log(`  failed: ${f.url}: ${f.why}`)
} finally {
  await chrome.close()
}
