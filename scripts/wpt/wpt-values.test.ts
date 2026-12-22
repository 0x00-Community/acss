import { afterAll, expect, test } from 'bun:test'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'

const root = mkdtempSync(join(tmpdir(), 'acss-wpt-'))
afterAll(() => rmSync(root, { recursive: true, force: true }))

const pages: Record<string, string> = {
  'svg/empty.html': '<p>no helper</p>',
  'scroll-animations/empty.html': '<p>no helper</p>',
  'css/a/loop.html': `<script src="/resources/testharness.js"></script>
    <script src="../support/list.js"></script>
    <script>
      for (const value of list) test_valid_value('color', value)
      test_invalid_value("color", \`\${list.length} reds\`)
      fuzzy_test_valid_color('lab(1 2 3)', undefined, 0.5)
    </script>`,
  'css/support/list.js': `const list = ['red', 'blue']; globalThis.list = list`,
  'css/a/reads.html': `<div id="t"></div><script>
      const t = document.getElementById('t')
      t.style.color = 'red'
      test_computed_value('background-color', 'currentcolor', 'a ' + getComputedStyle(t).color)
    </script>`,
  'css/a/host.sub.html': `<script>test_computed_value('content', 'url(a)', 'http://{{host}}:{{ports[http][0]}}/a')</script>`,
  'css/a/broken.html': `<script>test_valid_value('width', '1px'); missing()</script><script src="/css/none.js"></script>`,
  'css/a/interpolate.html': `<script>test_interpolation({ property: 'width', from: neutralKeyframe, to: '10px' }, [{ at: 0.5, expect: '5px' }])</script>`,
}
for (const [path, text] of Object.entries(pages)) {
  mkdirSync(join(root, dirname(path)), { recursive: true })
  writeFileSync(join(root, path), text)
}

function record(...mode: string[]) {
  const out = join(root, 'out.json')
  const run = Bun.spawnSync([process.execPath, join(import.meta.dir, 'wpt-values.ts'), root, out, ...mode])
  expect(run.stderr.toString()).toBe('')
  expect(run.exitCode).toBe(0)
  const files = JSON.parse(readFileSync(out, 'utf8')) as { file: string; calls: unknown[]; errors: string[]; writes: unknown[]; reads: unknown[] }[]
  return new Map(files.map((f) => [f.file, f]))
}

const values = record()

test('only files that call a helper are recorded', () => {
  expect([...values.keys()]).toEqual(['css/a/broken.html', 'css/a/host.sub.html', 'css/a/loop.html', 'css/a/reads.html'])
})

test('calls driven by loops, templates and included scripts are recorded', () => {
  expect(values.get('css/a/loop.html')).toEqual({
    file: 'css/a/loop.html',
    calls: [
      { helper: 'test_valid_value', args: ['color', 'red'] },
      { helper: 'test_valid_value', args: ['color', 'blue'] },
      { helper: 'test_invalid_value', args: ['color', '2 reds'] },
      { helper: 'fuzzy_test_valid_color', args: ['lab(1 2 3)', null, 0.5], epsilon: 0.5 },
    ],
    errors: [],
    writes: [],
    reads: [],
  })
})

test('a value read from getComputedStyle is recorded with the write before it', () => {
  const page = values.get('css/a/reads.html')
  expect(page?.calls).toEqual([{ helper: 'test_computed_value', args: ['background-color', 'currentcolor', 'a \uE0000\uE001'] }])
  expect(page?.reads).toEqual([{ id: 0, path: ['document', 'getElementById(t)'], pseudo: null, property: 'color', at: 0, writes: 1 }])
  expect(page?.writes).toEqual([{ path: ['document', 'getElementById(t)', 'style'], key: 'color', value: 'red', at: 0 }])
})

test('wptserve templates of .sub. files are filled', () => {
  expect(values.get('css/a/host.sub.html')?.calls).toEqual([
    { helper: 'test_computed_value', args: ['content', 'url(a)', 'http://web-platform.test:8000/a'] },
  ])
})

test('script errors and missing scripts keep the calls before them', () => {
  const page = values.get('css/a/broken.html')
  expect(page?.calls).toEqual([{ helper: 'test_valid_value', args: ['width', '1px'] }])
  expect(page?.errors).toEqual(['inline: ReferenceError: missing is not defined', 'missing /css/none.js'])
})

test('interpolation mode records only the interpolation helpers', () => {
  const pages = record('interpolation')
  expect([...pages.keys()]).toEqual(['css/a/interpolate.html'])
  expect(pages.get('css/a/interpolate.html')?.calls).toEqual([
    { helper: 'test_interpolation', args: [{ property: 'width', from: { neutral: true }, to: '10px' }, [{ at: 0.5, expect: '5px' }]] },
  ])
})
