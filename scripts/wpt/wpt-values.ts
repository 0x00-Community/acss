import { readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs'
import { join, relative } from 'node:path'
import vm from 'node:vm'

const [wpt, out, mode] = process.argv.slice(2)
if (!wpt || !out || (mode !== undefined && mode !== 'interpolation')) {
  console.error('usage: bun scripts/wpt/wpt-values.ts <wpt checkout> <out.json> [interpolation]')
  process.exit(2)
}
const root: string = wpt
// `interpolation` records the calls of css/support/interpolation-testcommon.js instead (stage 5's judge, tests/wpt_interpolation.rs)
const INTERPOLATION = mode === 'interpolation'

const VALUE_HELPERS = [
  'test_valid_value',
  'test_invalid_value',
  'test_computed_value',
  'assert_inherited',
  'assert_not_inherited',
  'test_shorthand_value',
  'fuzzy_test_valid_color',
  'fuzzy_test_valid_color_property',
  'fuzzy_test_computed_color',
  'fuzzy_test_computed_color_property',
  'test_pseudo_computed_value',
  'testComputedValueGreaterOrLowerThan',
  'testTransformValuesCloseTo',
]
const INTERPOLATION_HELPERS = ['test_interpolation', 'test_no_interpolation', 'test_not_animatable', 'test_composition']
const HELPERS = INTERPOLATION ? INTERPOLATION_HELPERS : VALUE_HELPERS
const REPLACED = INTERPOLATION
  ? /\/css\/support\/(parsing|computed|inheritance|shorthand|color|interpolation)-testcommon\.js$/
  : /\/css\/support\/(parsing|computed|inheritance|shorthand|color)-testcommon\.js$/
// interpolation-testcommon.js's neutralKeyframe: a keyframe without a value, recorded as { neutral: true }
const NEUTRAL = Object.freeze({})
const HARNESS = /\/resources\/(testharness|testharnessreport|testdriver|testdriver-vendor|testdriver-actions)\.js$/

type Call = { helper: string; args: unknown[]; custom?: boolean; epsilon?: number }
type FileResult = { file: string; calls: Call[]; errors: string[]; writes: Write[]; reads: Read[] }

function walk(dir: string, found: string[]) {
  for (const name of readdirSync(dir).sort()) {
    const path = join(dir, name)
    const st = statSync(path)
    if (st.isDirectory()) walk(path, found)
    else if (/\.(html?|xht|xhtml|svg)$/.test(name)) found.push(path)
  }
}

type Write = { path: string[]; key: string; value: unknown; at: number }

// a read of getComputedStyle(element)[property] made while the script runs: the script gets the text READ_OPEN + id + READ_CLOSE, which
// survives concatenation, join and template literals; the judge makes the same read at the same point of the replay (after `writes` writes,
// before call `at`) and puts the engine's value in its place
type Read = { id: number; path: string[] | null; pseudo: string | null; property: string; at: number; writes: number }

const READ_OPEN = '\uE000'
const READ_CLOSE = '\uE001'
// members of CSSStyleDeclaration and of every object that are not property names: these stay the generic stub
const NOT_PROPERTIES = new Set([
  'length',
  'then',
  'item',
  'cssText',
  'parentRule',
  'getPropertyPriority',
  'getPropertyCSSValue',
  'setProperty',
  'removeProperty',
  'constructor',
  'toString',
  'toLocaleString',
  'valueOf',
  'toJSON',
  'hasOwnProperty',
  'isPrototypeOf',
  'propertyIsEnumerable',
  '__proto__',
])

let writes: Write[] = []
let reads: Read[] = []
let callCount = 0
const paths = new WeakMap<object, string[]>()

function computedStyle(path: string[], element: unknown, pseudo: unknown): any {
  const generic = stub(path)
  const of = typeof element === 'function' || (typeof element === 'object' && element !== null) ? (paths.get(element as object) ?? null) : null
  const read = (property: string) => {
    const id = reads.length
    reads.push({ id, path: of, pseudo: pseudo === undefined || pseudo === null ? null : typeof pseudo === 'string' ? pseudo : '?', property, at: callCount, writes: writes.length })
    return `${READ_OPEN}${id}${READ_CLOSE}`
  }
  return new Proxy(function () {}, {
    get(_t, key) {
      if (typeof key !== 'string' || NOT_PROPERTIES.has(key) || /^\d+$/.test(key)) return generic[key]
      if (key === 'getPropertyValue') return (name: unknown) => read(String(name))
      return read(key)
    },
    apply: (_t, self, args) => Reflect.apply(generic, self, args),
    construct: (_t, args) => Reflect.construct(generic, args),
    set: (_t, key, value) => Reflect.set(generic, key, value),
    has: () => true,
  })
}

function stub(path: string[] = []): any {
  const target = function () {}
  const handler: ProxyHandler<any> = {
    get(_t, key) {
      if (key === Symbol.toPrimitive) return () => ''
      if (key === Symbol.iterator) return function* () {}
      if (key === 'length') return 0
      if (key === 'then')
        return (resolve?: (v?: unknown) => unknown) => {
          try {
            resolve?.()
          } catch {}
          return proxy
        }
      return stub([...path, String(key)])
    },
    apply: (_t, _this, args) => {
      const last = path[path.length - 1]
      if (last === 'setAttribute' || last === 'removeAttribute' || last === 'setProperty' || last === 'removeProperty' || last === 'add' || last === 'remove' || last === 'appendChild' || last === 'append' || last === 'insertBefore' || last === 'insertRule' || last === 'replaceSync') {
        writes.push({ path: path.slice(0, -1), key: `${last}()`, value: plain(args), at: callCount })
      }
      if (last === 'getElementById' || last === 'querySelector') return stub([...path.slice(0, -1), `${last}(${String(args[0])})`])
      if (last === 'getComputedStyle') return computedStyle([...path, '()'], args[0], args[1])
      return stub([...path, '()'])
    },
    construct: () => stub([...path, 'new']),
    set: (_t, key, value) => {
      writes.push({ path, key: String(key), value: plain(value), at: callCount })
      return true
    },
    has: () => true,
  }
  const proxy: any = new Proxy(target, handler)
  paths.set(proxy, path)
  return proxy
}

function plain(value: unknown, depth = 0): unknown {
  if (depth > 8) return null
  if (value === NEUTRAL) return { neutral: true }
  if (value === null || value === undefined) return value ?? null
  if (typeof value === 'string' || typeof value === 'number' || typeof value === 'boolean') return value
  if (Array.isArray(value)) return value.map((v) => plain(v, depth + 1))
  if (typeof value === 'function') return { __function: true }
  if (typeof value === 'object') {
    const o: Record<string, unknown> = {}
    for (const [k, v] of Object.entries(value as object)) o[k] = plain(v, depth + 1)
    return o
  }
  return String(value)
}

function scripts(html: string): { src?: string; text?: string }[] {
  const found: { src?: string; text?: string }[] = []
  // SVG test files are XML: scripts are <script> (src is href or xlink:href, text in CDATA) or XHTML <h:script src/> , maybe self-closed
  const re = /<((?:[a-z]+:)?script)\b([^>]*?)(?:\/>|>([\s\S]*?)<\/\1\s*>)/gi
  for (const m of html.matchAll(re)) {
    const attrs = m[2] ?? ''
    const src = /(?:^|\s)(?:src|href|xlink:href)\s*=\s*["']?([^"'\s>]+)/i.exec(attrs)?.[1]
    const type = /\btype\s*=\s*["']?([^"'\s>]+)/i.exec(attrs)?.[1]
    if (type && !/javascript|module/i.test(type)) continue
    found.push(src ? { src } : { text: (m[3] ?? '').replace(/<!\[CDATA\[/g, '').replace(/\]\]>/g, '') })
  }
  return found
}

function resolveSrc(file: string, src: string): string | null {
  if (/^https?:/.test(src)) return null
  if (src.startsWith('/')) return join(root, src.split('?')[0]!)
  return join(file, '..', src.split('?')[0]!)
}

// wptserve fills these templates in `.sub.` files before serving them; the values are its defaults (web-platform.test, port 8000)
const SUBSTITUTIONS: [RegExp, string][] = [
  [/\{\{host\}\}/g, 'web-platform.test'],
  [/\{\{hosts\[\]\[\]\}\}/g, 'web-platform.test'],
  [/\{\{ports\[http\]\[0\]\}\}/g, '8000'],
  [/\{\{ports\[https\]\[0\]\}\}/g, '8443'],
]

function served(file: string, text: string): string {
  if (!/\.sub\./.test(file)) return text
  return SUBSTITUTIONS.reduce((t, [re, value]) => t.replace(re, value), text)
}

function run(file: string): FileResult {
  writes = []
  reads = []
  callCount = 0
  const result: FileResult = { file: relative(root, file), calls: [], errors: [], writes: [], reads: [] }
  const html = served(file, readFileSync(file, 'utf8'))
  const record = (helper: string) =>
    (...args: unknown[]) => {
      const options = args.find((a) => a && typeof a === 'object' && !Array.isArray(a) && 'comparisonFunction' in (a as object))
      result.calls.push({ helper, args: plain(args) as unknown[], custom: options ? true : undefined })
      callCount = result.calls.length
    }
  const recordFuzzy = (helper: string, withProperty: boolean) =>
    (...args: unknown[]) => {
      const epsilon = args[withProperty ? 3 : 2]
      result.calls.push({ helper, args: plain(args) as unknown[], epsilon: typeof epsilon === 'number' ? epsilon : 0.01 })
      callCount = result.calls.length
    }
  const sandbox: Record<string, unknown> = {
    document: stub(['document']),
    CSS: stub(['CSS']),
    getComputedStyle: stub(['getComputedStyle']),
    navigator: stub(['navigator']),
    location: stub(['location']),
    performance: stub(['performance']),
    // the judges' viewport: acss's Device::default() (800 x 600, as in wptrunner); width-interpolation.html computes 10vw from it
    innerWidth: 800,
    innerHeight: 600,
    requestAnimationFrame: () => 0,
    setTimeout: () => 0,
    clearTimeout: () => {},
    console: { log() {}, warn() {}, error() {} },
    test: () => {},
    promise_test: () => {},
    async_test: () => stub(),
    setup: () => {},
    done: () => {},
    promise_setup: () => {},
    add_completion_callback: () => {},
    step_timeout: () => 0,
    format_value: (v: unknown) => String(v),
    HTMLElement: stub(),
    Element: stub(),
    Node: stub(),
    DOMException: stub(),
    neutralKeyframe: NEUTRAL,
    roundNumbers: (v: unknown) => String(v),
    normalizeValue: (v: unknown) => String(v),
  }
  for (const m of html.matchAll(/\bid\s*=\s*["']?([A-Za-z_$][\w$]*)/g)) {
    const id = m[1]!
    if (!(id in sandbox)) sandbox[id] = stub([`#${id}`])
  }
  sandbox.window = sandbox
  sandbox.self = sandbox
  sandbox.globalThis = sandbox
  const context = vm.createContext(sandbox)
  vm.runInContext('for (const n of ["assert_equals","assert_true","assert_false","assert_in_array","assert_not_equals","assert_throws_dom","assert_throws_js","assert_approx_equals","assert_array_equals","assert_array_approx_equals","assert_less_than","assert_greater_than","assert_less_than_equal","assert_greater_than_equal","assert_unreached","assert_implements","assert_implements_optional","assert_class_string","assert_regexp_match"]) globalThis[n] = () => {};', context)
  const define = () => {
    for (const h of HELPERS) {
      if (h.startsWith('fuzzy_')) sandbox[h] = recordFuzzy(h, h.endsWith('_property'))
      else sandbox[h] = record(h)
    }
  }
  define()
  for (const s of scripts(html)) {
    let code: string
    let label: string
    if (s.src) {
      if (HARNESS.test(s.src) || REPLACED.test(s.src)) continue
      const path = resolveSrc(file, s.src)
      if (!path) continue
      // relative srcs (../../support/parsing-testcommon.js) are matched after resolving them
      if (REPLACED.test(path)) continue
      try {
        code = readFileSync(path, 'utf8')
      } catch {
        result.errors.push(`missing ${s.src}`)
        continue
      }
      label = s.src
    } else {
      code = s.text ?? ''
      label = 'inline'
    }
    try {
      vm.runInContext(code, context, { timeout: 2000, filename: label })
    } catch (e) {
      result.errors.push(`${label}: ${String(e).slice(0, 200)}`)
    }
    define()
  }
  result.writes = writes
  const used = new Set<number>()
  for (const m of JSON.stringify(result.calls).matchAll(new RegExp(`${READ_OPEN}(\\d+)${READ_CLOSE}`, 'g'))) used.add(Number(m[1]))
  result.reads = reads.filter((r) => used.has(r.id))
  return result
}

const files: string[] = []
walk(join(wpt, 'css'), files)
walk(join(wpt, 'svg'), files)
walk(join(wpt, 'scroll-animations'), files)
const results: FileResult[] = []
const needle = new RegExp(HELPERS.join('|'))
for (const file of files) {
  const text = readFileSync(file, 'utf8')
  if (!needle.test(text)) continue
  const r = run(file)
  if (r.calls.length || r.errors.length) results.push(r)
}
writeFileSync(out, JSON.stringify(results))
const calls = results.reduce((n, r) => n + r.calls.length, 0)
const errored = results.filter((r) => r.errors.length).length
const empty = results.filter((r) => !r.calls.length).length
const writing = results.filter((r) => r.writes.some((w) => w.at < r.calls.length)).length
const reading = results.reduce((n, r) => n + r.calls.filter((c) => JSON.stringify(c.args).includes(READ_OPEN)).length, 0)
console.log(
  `${results.length} files, ${calls} calls; ${errored} files had script errors, ${empty} of them recorded no call; ${writing} files change the DOM outside a test before a recorded call; ${reading} calls carry a value the script read from getComputedStyle`,
)
