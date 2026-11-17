import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

type Sub = { name: string; status: number; message?: string | null }
type Result = { url: string; kind: string; status: string; message?: string | null; tests?: Sub[] }

const STYLE = /parsing|inheritance|computed|cascade|selectors|variables/
const args = process.argv.slice(2)
const flag = (name: string) => {
  const i = args.indexOf(name)
  return i < 0 ? null : (args.splice(i, 2)[1] ?? null)
}
const list = flag('--write-list')
const json = flag('--json')
const [root, reference, ...labels] = args
if (!root || !reference || labels.length === 0) {
  console.error('usage: bun scripts/judge/wpt-style.ts <results dir> <reference label> <label>... [--write-list FILE] [--json FILE]')
  process.exit(2)
}

function load(root: string, label: string): Map<string, Result> {
  const map = new Map<string, Result>()
  for (const line of readFileSync(join(root, label, 'results.jsonl'), 'utf8').split('\n')) {
    if (!line) continue
    const result = JSON.parse(line) as Result
    map.set(result.url, result)
  }
  return map
}

const all = [reference, ...labels.filter((l) => l !== reference)]
const runs = new Map(all.map((label) => [label, load(root, label)]))
const urls = [...(runs.get(reference) ?? new Map<string, Result>()).values()]
  .filter((r) => r.kind === 'testharness' && r.url.startsWith('/css/') && STYLE.test(r.url))
  .map((r) => r.url)
  .sort()
if (list) writeFileSync(list, JSON.stringify(urls) + '\n')

const union = new Set<string>()
for (const run of runs.values()) for (const url of urls) for (const sub of run.get(url)?.tests ?? []) union.add(url + '\n' + sub.name)

console.log(`${urls.length} files, ${union.size} subtests (the union over ${all.join(', ')})`)
console.log('')
console.log('| run | files run | files not OK | subtests passing | of the union |')
console.log('| --- | --- | --- | --- | --- |')
const rows: { label: string; files: number; filesNotOk: number; passing: number }[] = []
for (const [label, run] of runs) {
  let files = 0
  let broken = 0
  let passing = 0
  for (const url of urls) {
    const result = run.get(url)
    if (!result) continue
    files++
    if (result.status !== 'OK') broken++
    for (const sub of result.tests ?? []) if (sub.status === 0) passing++
  }
  rows.push({ label, files, filesNotOk: broken, passing })
  console.log(`| ${label} | ${files} | ${broken} | ${passing} | ${((100 * passing) / Math.max(union.size, 1)).toFixed(1)}% |`)
}
if (json) writeFileSync(json, JSON.stringify({ date: new Date().toISOString(), files: urls.length, union: union.size, runs: rows }, null, 2) + '\n')
