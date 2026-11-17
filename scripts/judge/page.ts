export type Outline = [tag: string, id: string, cls: string, before: number, after: number][]
export type Target = [element: number, pseudo: string | null]
export type Dump = { table: (string | null)[]; rows: number[][] }

export const PROPERTIES = `Array.from(getComputedStyle(document.documentElement)).filter((p) => !p.startsWith('--'))`

export const OUTLINE = `(() => {
  const out = []
  for (const el of document.querySelectorAll('*')) {
    const has = (pseudo) => {
      try {
        const content = getComputedStyle(el, pseudo).getPropertyValue('content')
        return content && content !== 'none' && content !== 'normal' ? 1 : 0
      } catch {
        return 0
      }
    }
    out.push([el.localName, el.id, el.getAttribute('class') ?? '', has('::before'), has('::after')])
  }
  return out
})()`

export function dump(properties: readonly string[], targets: readonly Target[]): string {
  return `((props, targets) => {
  const els = document.querySelectorAll('*')
  const table = []
  const index = new Map()
  const rows = []
  for (const [i, pseudo] of targets) {
    const el = els[i]
    let style = null
    try {
      style = el ? (pseudo ? getComputedStyle(el, pseudo) : getComputedStyle(el)) : null
    } catch {}
    const row = []
    for (const p of props) {
      let v = null
      try {
        v = style ? style.getPropertyValue(p) : null
      } catch {}
      if (typeof v !== 'string') v = null
      const key = v === null ? '\\u0000' : v
      let n = index.get(key)
      if (n === undefined) {
        n = table.length
        table.push(v)
        index.set(key, n)
      }
      row.push(n)
    }
    rows.push(row)
  }
  return { table, rows }
})(${JSON.stringify(properties)}, ${JSON.stringify(targets)})`
}

export const SETTLE_START = `window.__judgeSettled = 0; (async () => {
  try { await document.fonts?.ready } catch {}
  await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))
  window.__judgeSettled = 1
})(); 1`

export const SETTLED = `window.__judgeSettled === 1 ? 1 : 0`

export function probe(expect: Readonly<Record<string, Readonly<Record<string, string>>>>): string {
  return `((expect) => {
  const out = []
  for (const [selector, props] of Object.entries(expect)) {
    const el = document.querySelector(selector)
    for (const [name, want] of Object.entries(props)) {
      let got = null
      try {
        got = el ? getComputedStyle(el).getPropertyValue(name) : null
      } catch (e) {
        got = 'threw ' + e
      }
      out.push({ selector, name, want, got, ok: got === want })
    }
  }
  return out
})(${JSON.stringify(expect)})`
}
