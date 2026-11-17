import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

type Sub = { name: string; status: number }
type Result = { url: string; kind: string; status: string; tests?: Sub[] }
type Kind = { files: number; statuses: Record<string, number>; subtests: number; subtestsPassing: number }

const args = process.argv.slice(2)
const flag = (name: string) => {
  const i = args.indexOf(name)
  return i < 0 ? null : (args.splice(i, 2)[1] ?? null)
}
const json = flag('--json')
const [root, ...labels] = args
if (!root || labels.length === 0) {
  console.error('usage: bun scripts/judge/wpt-css.ts <results dir> <label>... [--json FILE]')
  process.exit(2)
}

function load(dir: string, label: string): Map<string, Result> {
  const map = new Map<string, Result>()
  for (const line of readFileSync(join(dir, label, 'results.jsonl'), 'utf8').split('\n')) {
    if (!line) continue
    const result = JSON.parse(line) as Result
    map.set(result.url, result)
  }
  return map
}

const good = (r: Result) => r.status === 'PASS' || r.status === 'OK'
const runs = labels.map((label) => ({ label, results: load(root, label) }))
const summary = runs.map(({ label, results }) => {
  const kinds: Record<string, Kind> = {}
  for (const r of results.values()) {
    const kind = (kinds[r.kind] ??= { files: 0, statuses: {}, subtests: 0, subtestsPassing: 0 })
    kind.files++
    kind.statuses[r.status] = (kind.statuses[r.status] ?? 0) + 1
    for (const sub of r.tests ?? []) {
      kind.subtests++
      if (sub.status === 0) kind.subtestsPassing++
    }
  }
  return { label, files: results.size, kinds }
})

let stability = null
if (runs.length > 1) {
  const [first, ...others] = runs
  const kinds: Record<string, { files: number; filesSame: number; filesGoodInAll: number; subtests: number; subtestsSame: number; subtestsPassingInAll: number }> = {}
  const unstable: string[] = []
  for (const [url, a] of first!.results) {
    const rest = others.map((run) => run.results.get(url))
    if (rest.some((r) => !r)) continue
    const kind = (kinds[a.kind] ??= { files: 0, filesSame: 0, filesGoodInAll: 0, subtests: 0, subtestsSame: 0, subtestsPassingInAll: 0 })
    kind.files++
    const same = rest.every((r) => r!.status === a.status)
    if (same) kind.filesSame++
    else unstable.push(`${url}: ${[a, ...rest].map((r) => r!.status).join(' / ')}`)
    if (good(a) && rest.every((r) => good(r!))) kind.filesGoodInAll++
    const maps = rest.map((r) => new Map((r!.tests ?? []).map((t) => [t.name, t.status])))
    for (const sub of a.tests ?? []) {
      kind.subtests++
      const statuses = maps.map((m) => m.get(sub.name))
      if (statuses.every((s) => s === sub.status)) kind.subtestsSame++
      if (sub.status === 0 && statuses.every((s) => s === 0)) kind.subtestsPassingInAll++
    }
  }
  stability = { runs: labels, kinds, unstableFiles: unstable.length, unstable: unstable.sort() }
}

for (const run of summary) {
  console.log(`${run.label}: ${run.files} files`)
  console.log('')
  console.log('| kind | files | by status | subtests passing |')
  console.log('| --- | --- | --- | --- |')
  for (const [kind, k] of Object.entries(run.kinds)) {
    const statuses = Object.entries(k.statuses).sort((a, b) => b[1] - a[1]).map(([s, n]) => `${s} ${n}`).join(', ')
    console.log(`| ${kind} | ${k.files} | ${statuses} | ${k.subtests ? `${k.subtestsPassing} of ${k.subtests} (${((100 * k.subtestsPassing) / k.subtests).toFixed(1)}%)` : ''} |`)
  }
  console.log('')
}
if (stability) {
  console.log(`same in ${labels.join(' and ')}:`)
  console.log('')
  console.log('| kind | files in all runs | same status | PASS or OK in all | subtests | same status | passing in all |')
  console.log('| --- | --- | --- | --- | --- | --- | --- |')
  for (const [kind, k] of Object.entries(stability.kinds)) console.log(`| ${kind} | ${k.files} | ${k.filesSame} | ${k.filesGoodInAll} | ${k.subtests} | ${k.subtestsSame} | ${k.subtestsPassingInAll} |`)
  console.log('')
  console.log(`${stability.unstableFiles} files changed status between runs`)
}
if (json) writeFileSync(json, JSON.stringify({ date: new Date().toISOString(), runs: summary, stability }, null, 2) + '\n')
