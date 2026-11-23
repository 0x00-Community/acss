// WPT on the Linux test machines, sharded over several of them, checked against a committed baseline.
//
// One machine builds acdev (acdev + libacde + an acss tree), the binary is copied to the others, each machine runs
// one shard of the selection, the results come back to the Mac, merge into one run and are checked against the
// expectations in results/wpt/linux (libacde's scripts/wpt/expectations.ts with --dir). Tests the baseline records as
// TIMEOUT, NOLOAD or HANG are skipped unless --full. Shards are pinned to the order of --hosts: a baseline taken
// with one order is only comparable with runs in the same order (results differ between machines).
//
//   bun scripts/judge/rigwpt.ts setup    --hosts A,B           WPT checkout + manifest + worker apps on each machine
//   bun scripts/judge/rigwpt.ts build    --hosts A,B --name N [--acss REV | --acss-dir DIR | --acss none] [--acdev REV] [--libacde DIR] [--tree T]
//   bun scripts/judge/rigwpt.ts run      --hosts A,B --name N --label L [--dirs css,html/rendering] [--full | --quick]
//   bun scripts/judge/rigwpt.ts sync     --hosts A,B [source options as build]   sources to the machines, no build (a new machine)
//   bun scripts/judge/rigwpt.ts runner   --hosts A,B           copy the --libacde tree's scripts/wpt to every machine (no build)
//   bun scripts/judge/rigwpt.ts check    L                     check a collected run against the baseline again
//   bun scripts/judge/rigwpt.ts retry    L --hosts A,B --name N  run a collected run's regressions again (as run does)
//   bun scripts/judge/rigwpt.ts baseline L1 L2 …               write the baseline from collected runs (flaky = differs)
//                                                              and the quick sample (results/wpt/linux-quick.json)
//
// --extra='--shots shots --kinds reftest' passes more options to run.ts on every machine (written with '=': the value
// starts with '--').
//
// Regressed tests are run again (--retries, default 2) on the machine that ran them: only those that regress every
// time are reported as regressions, the rest as flaky (retry.md beside check.md).
//
// --quick runs the quick sample instead of whole directories: from every directory, tests that passed in every
// baseline run and took under 2 s, about --size in all (at least a few from each directory). It is the check after
// a change, minutes not the better part of an hour; acceptance is still a run without --quick.
//   bun scripts/judge/rigwpt.ts go       --hosts A,B --name N --label L …   build, then run
//
// --acss none builds with the acss libacde's blitz names (from the registry, or none in a Stylo libacde): no path patch.
// --vello stock builds with vello_shaders as published; the default (patched) applies scripts/judge/vello/<crate>-<version>-*.patch
// to the published crate and builds with it, for the rigs only: libacde and acdev keep the crates.io vello, and so does
// every build users get. The patch makes text antialiasing the same in every render on Intel/Mesa (see
// docs/verification.md); without it ~2000 reftests flip between runs. A new vello_shaders version in acdev's Cargo.lock
// with no patch for it stops the build: check whether upstream fixed it, then rebase the patch or drop it.
// A run is only checked against a baseline taken with the same vello (the baseline records it in <baseline>-vello.txt).
// --tree T keeps the sources in src-T/ and the cargo target in target-T/ (an older libacde rebuilds less, and the runner
// in src/ is not touched while a run uses it); the default tree is src/ + target/.
//
// Remote layout (~/acde-test/wptq): src/{acdev,libacde,acss} sources, target/ the cargo target, bin/<name>/acdev,
// state/ the WPT state (tests.json, worker apps, results), bun-home/ the rig's own BUN_INSTALL, logs/.
// The runner itself (scripts/wpt) comes from the --libacde tree on every machine, so runner fixes need no rebuild.
// Local: ~/Code/dopame/_local/wptq-state is the WPT_STATE the merged runs are checked in.
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { homedir, tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { parseArgs } from 'node:util'

const ACSS = resolve(import.meta.dir, '..', '..')
const CODE = join(homedir(), 'Code', 'dopame')
const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    hosts: { type: 'string', default: process.env.WPTQ_HOSTS ?? '192.168.10.234' },
    name: { type: 'string', default: '' },
    label: { type: 'string', default: '' },
    acss: { type: 'string', default: '' },
    'acss-dir': { type: 'string', default: '' },
    acdev: { type: 'string', default: 'origin/main' },
    libacde: { type: 'string', default: process.env.WPTQ_LIBACDE ?? join(CODE, 'libacde') },
    dirs: { type: 'string', default: 'css,html/rendering' },
    tests: { type: 'string', default: '' },
    workers: { type: 'string', default: '8' },
    full: { type: 'boolean', default: false },
    quick: { type: 'boolean', default: false },
    size: { type: 'string', default: '4000' },
    baseline: { type: 'string', default: join(ACSS, 'results', 'wpt', 'linux') },
    state: { type: 'string', default: join(CODE, '_local', 'wptq-state') },
    'wait-locks': { type: 'string', default: '120' },
    max: { type: 'string', default: '60' },
    tree: { type: 'string', default: '' },
    retries: { type: 'string', default: '2' },
    extra: { type: 'string', default: '' },
    vello: { type: 'string', default: 'patched' },
  },
})
const HOSTS = values.hosts!.split(',').filter(Boolean)
const R = 'acde-test/wptq'
const FIRST = 141
const SERVE_PORT = 19300
const WORKERS = Number(values.workers)
const LOCAL = values.state!
const TREE = values.tree ? `src-${values.tree}` : 'src'
const TARGET = values.tree ? `target-${values.tree}` : 'target'
const PATCHED = values.acss !== 'none'
if (values.vello !== 'patched' && values.vello !== 'stock') throw new Error(`--vello ${values.vello}: patched or stock`)
const VELLO_PATCHED = values.vello === 'patched'
const VELLO_DIR = join(ACSS, 'scripts', 'judge', 'vello')
const VELLO_FILE = (baseline: string) => `${baseline.replace(/\/+$/, '')}-vello.txt`
const QUICK = `${values.baseline!.replace(/\/+$/, '')}-quick.json`
const WPT_CHECKOUT = 'acde-test/acss-base/wpt-state/checkout'
const MANIFEST = 'acde-test/acss-base/wpt-state/MANIFEST.json'

// a machine is HOST (user ahpx) or USER@HOST; a machine without rsync in PATH may keep one in ~/.local/bin
const at = (h: string) => (h.includes('@') ? h : `ahpx@${h}`)
const RSYNC_PATH = '--rsync-path=PATH=$HOME/.local/bin:$PATH rsync'
const RSYNC_REMOTE = `'${RSYNC_PATH}'`
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))
const log = (s: string) => console.log(`[${new Date().toTimeString().slice(0, 8)}] ${s}`)

async function sh(cmd: string[], opts: { input?: string; quiet?: boolean } = {}): Promise<string> {
  const p = Bun.spawn(cmd, { stdin: opts.input !== undefined ? new TextEncoder().encode(opts.input) : 'ignore', stdout: 'pipe', stderr: 'pipe' })
  const [out, err, code] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text(), p.exited])
  if (code !== 0) throw new Error(`${cmd.slice(0, 3).join(' ')} … exited ${code}: ${(err || out).trim().split('\n').slice(-15).join('\n')}`)
  if (!opts.quiet && err.trim()) process.stderr.write(err)
  return out
}

// a bash script on a machine, fed through stdin so nothing in it is quoted twice
const remote = (host: string, script: string) =>
  sh(['ssh', '-o', 'ConnectTimeout=20', '-o', 'ServerAliveInterval=10', '-o', 'ServerAliveCountMax=3', '-o', 'BatchMode=yes', at(host), 'bash -s'], { input: `set -euo pipefail\nR=$HOME/${R}\n${script}` })

const ENV = `export PATH=$HOME/.cargo/bin:$HOME/.bun/bin:$PATH BUN_INSTALL=$R/bun-home WPT_STATE=$R/state WPT_DIR=$HOME/${WPT_CHECKOUT}`

// ---- sources ------------------------------------------------------------------------------------------------

async function exportRev(repo: string, rev: string, into: string) {
  mkdirSync(into, { recursive: true })
  await sh(['sh', '-c', `git -C "$0" archive --format=tar "$1" | tar -x -C "$2"`, repo, rev, into])
}

async function exportTree(dir: string, into: string) {
  mkdirSync(into, { recursive: true })
  await sh(['sh', '-c', `cd "$0" && git ls-files -z -co --exclude-standard | rsync -a --from0 --files-from=- ./ "$1/"`, dir, into])
}

// what goes into a build, written to bin/<name>/SOURCES so a result says what it ran
async function stage(): Promise<{ dir: string; sources: string[] }> {
  const dir = mkdtempSync(join(tmpdir(), 'wptq-'))
  const sources: string[] = []
  const acdevRev = (await sh(['git', '-C', join(CODE, 'acdev'), 'rev-parse', values.acdev!])).trim()
  await exportRev(join(CODE, 'acdev'), acdevRev, join(dir, 'acdev'))
  sources.push(`acdev ${acdevRev}`)
  const lib = values.libacde!
  const libRev = (await sh(['git', '-C', lib, 'rev-parse', 'HEAD'])).trim()
  const libDirty = (await sh(['git', '-C', lib, 'status', '--porcelain', '--untracked-files=no'])).trim()
  await exportTree(lib, join(dir, 'libacde'))
  sources.push(`libacde ${libRev}${libDirty ? ' + working tree' : ''} (${lib})`)
  for (const line of (await sh(['git', '-C', lib, 'submodule', 'status'])).trim().split('\n').filter(Boolean)) {
    const [, sha, path] = line.trim().match(/^[-+ U]?([0-9a-f]{40}) (\S+)/) ?? []
    if (!sha || !path) throw new Error(`libacde submodule line not understood: ${line}`)
    // the recorded commit, from the submodule's repository (shared by every worktree), whatever is checked out
    const common = resolve(lib, (await sh(['git', '-C', lib, 'rev-parse', '--git-common-dir'])).trim())
    await exportRev(join(common, 'modules', path), sha, join(dir, 'libacde', path))
    sources.push(`libacde/${path} ${sha}`)
  }
  sources.push(await stageVello(acdevRev, dir))
  if (values['acss-dir']) {
    const rev = (await sh(['git', '-C', values['acss-dir'], 'rev-parse', 'HEAD'])).trim()
    await exportTree(values['acss-dir'], join(dir, 'acss'))
    sources.push(`acss ${rev} + working tree (${values['acss-dir']})`)
  } else if (!PATCHED) {
    sources.push('acss as libacde names it (no path patch)')
  } else {
    const rev = (await sh(['git', '-C', join(CODE, 'acss'), 'rev-parse', values.acss || 'origin/main'])).trim()
    await exportRev(join(CODE, 'acss'), rev, join(dir, 'acss'))
    sources.push(`acss ${rev}`)
  }
  return { dir, sources }
}

// The vello_shaders acdev locks, as published, plus the rig's patch for that version (unless --vello stock), into
// dir/vello_shaders. Returns the SOURCES line, which says which vello the binary has.
async function stageVello(acdevRev: string, dir: string): Promise<string> {
  const lock = await sh(['git', '-C', join(CODE, 'acdev'), 'show', `${acdevRev}:Cargo.lock`])
  const entry = lock.split('\n\n').find((b) => b.includes('name = "vello_shaders"\n'))
  const version = entry?.match(/^version = "([^"]+)"$/m)?.[1]
  const checksum = entry?.match(/^checksum = "([0-9a-f]{64})"$/m)?.[1]
  if (!version || !checksum || !entry!.includes('source = "registry+https://github.com/rust-lang/crates.io-index"'))
    throw new Error(`acdev ${acdevRev.slice(0, 8)}: vello_shaders is not locked to a crates.io release (${entry?.replace(/\n/g, ' ') ?? 'no entry'})`)
  if (!VELLO_PATCHED) return `vello_shaders ${version} stock`
  const patches = readdirSync(VELLO_DIR).filter((f) => f.startsWith(`vello_shaders-${version}-`) && f.endsWith('.patch')).sort()
  if (!patches.length)
    throw new Error(`acdev locks vello_shaders ${version}, the rig patches are for ${readdirSync(VELLO_DIR).filter((f) => f.endsWith('.patch')).join(', ')}: check whether ${version} fixed the coverage order upstream, then rebase the patch to it or delete it (or build with --vello stock)`)
  // the published crate: the Mac's cargo cache, else crates.io; either way it must be the one the lock names
  const cached = readdirSync(join(homedir(), '.cargo', 'registry', 'cache'), { withFileTypes: true })
    .filter((d) => d.isDirectory())
    .map((d) => join(homedir(), '.cargo', 'registry', 'cache', d.name, `vello_shaders-${version}.crate`))
    .find((f) => existsSync(f))
  const tmp = mkdtempSync(join(tmpdir(), 'wptq-vello-'))
  try {
    const crate = cached ?? join(tmp, 'vello_shaders.crate')
    if (!cached) await sh(['curl', '-fsSL', '-o', crate, `https://static.crates.io/crates/vello_shaders/vello_shaders-${version}.crate`])
    const sum = new Bun.CryptoHasher('sha256').update(readFileSync(crate)).digest('hex')
    if (sum !== checksum) throw new Error(`${crate}: sha256 ${sum}, Cargo.lock says ${checksum}`)
    const into = join(dir, 'vello_shaders')
    mkdirSync(into, { recursive: true })
    await sh(['tar', '-xzf', crate, '-C', into, '--strip-components=1'])
    for (const p of patches) await sh(['patch', '-p1', '--batch', '--forward', '--quiet', '-d', into, '-i', join(VELLO_DIR, p)])
  } finally {
    rmSync(tmp, { recursive: true, force: true })
  }
  const sums = await Promise.all(patches.map(async (p) => `${p} ${new Bun.CryptoHasher('sha256').update(readFileSync(join(VELLO_DIR, p))).digest('hex').slice(0, 12)}`))
  return `vello_shaders ${version} + rig patch ${sums.join(', ')}`
}

// which vello a collected run or a baseline was built with: 'stock' or the patch line. Before the rigs recorded it,
// a build had the published crate unless its libacde vendored a patched copy (the 2026-11-23 A/B, libacde in
// _local/wt/vello-det): those count as 'unknown' and match no baseline.
function velloOf(sources: string[]): string {
  const line = sources.find((l) => l.startsWith('vello_shaders '))
  if (line) return line.endsWith(' stock') ? 'stock' : line.replace(/^vello_shaders \S+ \+ rig patch /, 'patched: ')
  return sources.some((l) => l.includes('vello-det')) ? 'unknown' : 'stock'
}

const baselineVello = () => (existsSync(VELLO_FILE(values.baseline!)) ? readFileSync(VELLO_FILE(values.baseline!), 'utf8').trim() : 'stock')
const velloMismatch = (what: string, run: string, base: string) =>
  `${what} was built with vello ${run}, the baseline ${values.baseline} with ${base}: ~2000 reftests would differ for that alone (take another baseline with --baseline DIR)`

// rsync without times: unchanged files keep the machine's mtime, so cargo rebuilds only what changed
async function push(dir: string, host: string) {
  await remote(host, `mkdir -p $R/${TREE} $R/bin $R/logs $R/state`)
  await sh(['rsync', RSYNC_PATH, '-rlc', '--delete', '--filter=P node_modules/', '--exclude=.git', `${dir}/`, `${at(host)}:${R}/${TREE}/`], { quiet: true })
  // the JS the build bundles; in the default tree also the runner's driver (acdev's npm package beside libacde, linked)
  await remote(host, `${ENV}
mkdir -p $BUN_INSTALL
(cd $R/${TREE}/libacde/js && bun install --frozen-lockfile --silent)
${TREE === 'src' ? `(cd $R/src/acdev/npm && bun install --frozen-lockfile --silent && bun link --silent)
(cd $R/src/libacde/scripts/wpt && bun install --frozen-lockfile --silent)
test -e $R/src/libacde/scripts/wpt/node_modules/acdev/package.json` : ''}`)
}

// the Mac's token for the ac registry (~/.cargo/credentials.toml), passed to the machine's cargo fetch through ssh's stdin
function acToken(): string {
  const file = join(homedir(), '.cargo', 'credentials.toml')
  const text = existsSync(file) ? readFileSync(file, 'utf8') : ''
  const m = text.match(/\[registries\.ac\][^[]*?token\s*=\s*"([^"]+)"/)
  return m?.[1] ?? ''
}

// ---- build --------------------------------------------------------------------------------------------------

async function sync() {
  const { dir, sources } = await stage()
  log(`sources:\n  ${sources.join('\n  ')}`)
  try {
    await Promise.all(HOSTS.map(async (h) => push(dir, h).then(() => log(`${h}: sources synced (${TREE})`))))
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
}

async function build() {
  if (!values.name) throw new Error('--name is required')
  const name = values.name
  const { dir, sources } = await stage()
  log(`sources:\n  ${sources.join('\n  ')}`)
  const [builder, ...others] = HOSTS
  try {
    // only the default tree holds the runner every machine needs; another tree is for the builder alone
    await Promise.all((TREE === 'src' ? HOSTS : [builder!]).map(async (h) => push(dir, h).then(() => log(`${h}: sources synced (${TREE})`))))
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
  log(`${builder}: building ${name}`)
  const t0 = Date.now()
  // the path patch changes Cargo.lock: the machine's copy is not a checkout, nothing is kept from it.
  // The build takes the same lock as our runs: a build beside a run makes its timeouts and flaky reftests.
  await remote(builder!, `${ENV}
mkdir -p $R/logs; exec 9>$R/run.flock; flock 9
# a new tree starts from a copy of the default target (btrfs: reflinks), so the crates it shares are not built again
[ -d $R/${TARGET} ] || cp -a --reflink=auto $R/target $R/${TARGET}
cd $R/${TREE}/acdev
PATCH=()
${PATCHED ? `PATCH+=(--config 'patch.ac.acss.path="'$R'/${TREE}/acss"')` : ''}
${VELLO_PATCHED ? `PATCH+=(--config 'patch.crates-io.vello_shaders.path="'$R'/${TREE}/vello_shaders"')` : ''}
# crates the machine has not seen yet come from crates.io and the ac registry; the build itself is offline.
# The ac registry wants a token to read acss: the Mac's read token, through stdin, only for this fetch (never on disk there)
CARGO_REGISTRIES_AC_TOKEN=${JSON.stringify(acToken())} \
cargo fetch "\${PATCH[@]}" > $R/logs/build-${name}.log 2>&1 || { tail -40 $R/logs/build-${name}.log; exit 1; }
ACDEV_BUN=$(command -v bun) CARGO_TARGET_DIR=$R/${TARGET} nice -n 10 cargo build --release --offline -j 14 -p acdev \\
  "\${PATCH[@]}" >> $R/logs/build-${name}.log 2>&1 || { tail -40 $R/logs/build-${name}.log; exit 1; }
mkdir -p $R/bin/${name}
cp $R/${TARGET}/release/acdev $R/bin/${name}/acdev
cat > $R/bin/${name}/SOURCES <<'EOF'
${sources.join('\n')}
EOF
sha256sum $R/bin/${name}/acdev | cut -d' ' -f1 > $R/bin/${name}/SHA256
${PATCHED ? `# the build must have taken acss from ${TREE}/acss, not from the registry
awk '/^name = "acss"$/{p=1;next} p&&/^source = /{bad=1} /^$/{p=0} END{exit bad}' Cargo.lock || { echo "acss came from a registry, the path patch did not apply"; exit 1; }` : `grep -A1 '^name = "acss"$' Cargo.lock | sed -n 2p >> $R/bin/${name}/SOURCES || true`}
# vello_shaders from ${VELLO_PATCHED ? `${TREE}/vello_shaders (the rig patch)` : 'crates.io'}, as SOURCES says
awk '/^name = "vello_shaders"$/{p=1;next} p&&/^source = /{reg=1} /^$/{p=0} END{exit reg ? ${VELLO_PATCHED ? 1 : 0} : ${VELLO_PATCHED ? 0 : 1}}' Cargo.lock || { echo "vello_shaders is not the ${values.vello} one: the path patch ${VELLO_PATCHED ? 'did not apply' : 'applied'}"; exit 1; }`)
  const sha = (await remote(builder!, `cat $R/bin/${name}/SHA256`)).trim()
  log(`${builder}: built in ${Math.round((Date.now() - t0) / 1000)} s, sha256 ${sha.slice(0, 16)}`)
  for (const h of others) {
    // machine to machine first (the rigs have keys into each other), through the Mac if that is refused
    try {
      await remote(builder!, `ssh -o BatchMode=yes -o ConnectTimeout=10 ${at(h)} mkdir -p ${R}/bin/${name} && scp -q $R/bin/${name}/{acdev,SOURCES,SHA256} ${at(h)}:${R}/bin/${name}/`)
    } catch {
      const tmp = mkdtempSync(join(tmpdir(), 'wptq-bin-'))
      await sh(['scp', '-q', `${at(builder!)}:${R}/bin/${name}/acdev`, `${at(builder!)}:${R}/bin/${name}/SOURCES`, `${at(builder!)}:${R}/bin/${name}/SHA256`, `${tmp}/`])
      await remote(h, `mkdir -p $R/bin/${name}`)
      await sh(['scp', '-q', `${tmp}/acdev`, `${tmp}/SOURCES`, `${tmp}/SHA256`, `${at(h)}:${R}/bin/${name}/`])
      rmSync(tmp, { recursive: true, force: true })
    }
    const got = (await remote(h, `sha256sum $R/bin/${name}/acdev | cut -d' ' -f1`)).trim()
    if (got !== sha) throw new Error(`${h}: copied binary has sha256 ${got}, built ${sha}`)
    log(`${h}: binary copied, sha256 matches`)
  }
}

// the runner alone: scripts/wpt of the --libacde tree into the default tree on every machine (not node_modules: the
// machine's own install links the driver from its acdev tree). A run that is going has
// its modules loaded already; the next one uses the new files.
async function runner() {
  for (const h of HOSTS) {
    await sh(['rsync', RSYNC_PATH, '-rlc', '--delete', '--exclude=node_modules/', `${values.libacde}/scripts/wpt/`, `${at(h)}:${R}/src/libacde/scripts/wpt/`])
    log(`${h}: runner synced from ${values.libacde} (${(await sh(['git', '-C', values.libacde!, 'log', '-1', '--format=%h %s'])).trim()})`)
  }
}

// ---- machines -----------------------------------------------------------------------------------------------

// the pinned WPT checkout (with wptserve's venv) and its manifest; copied from the first machine that has them
async function setup() {
  const has = async (h: string) => (await remote(h, `test -x $HOME/${WPT_CHECKOUT}/_venv3/bin/python && test -f $HOME/${MANIFEST} && echo yes || echo no`)).trim() === 'yes'
  const ready = await Promise.all(HOSTS.map(has))
  const source = HOSTS.find((_, i) => ready[i]) ?? '192.168.10.234'
  for (const [i, h] of HOSTS.entries()) {
    if (ready[i]) continue
    log(`${h}: copying the WPT checkout from ${source}`)
    await remote(h, `mkdir -p $HOME/$(dirname ${WPT_CHECKOUT})`)
    await remote(source, `rsync -a --delete -e 'ssh -o BatchMode=yes' $HOME/${WPT_CHECKOUT}/ ${at(h)}:${WPT_CHECKOUT}/ ${RSYNC_REMOTE} && rsync -a $HOME/${MANIFEST} ${at(h)}:${MANIFEST} ${RSYNC_REMOTE}`)
  }
  await Promise.all(
    HOSTS.map(async (h) => {
      const out = await remote(h, `${ENV}
cd $R/src/libacde/scripts/wpt
bun prepare.ts --manifest $HOME/${MANIFEST} --first ${FIRST} --workers ${WORKERS} --serve-port ${SERVE_PORT} | tail -1
sha256sum $R/state/tests.json | cut -c1-16`)
      log(`${h}: ${out.trim().replace(/\n/g, ' | ')}`)
      return out.trim().split('\n').pop()
    }),
  ).then((shas) => {
    if (new Set(shas).size > 1) throw new Error(`tests.json differs between machines (${shas.join(', ')}): the shards would not line up`)
  })
}

// ---- run ----------------------------------------------------------------------------------------------------

type Job = { host: string; shard: string; args: string }

// starts one run.ts per machine, detached (setsid -f: a background job that keeps the session's fds holds ssh until it
// ends), so a dropped ssh does not stop it; another LOCK-* on the machine (perf runs, other rigs) is waited out
async function launch(label: string, name: string, jobs: Job[]) {
  await Promise.all(
    jobs.map(async ({ host: h, shard, args }) => {
      await remote(h, `test -x $R/bin/${name}/acdev || { echo "no binary ${name} here: run build first"; exit 1; }
test -f $R/state/work/app${FIRST + WORKERS - 1}/acde.config.jsonc || { echo "worker apps missing: run setup with --workers ${WORKERS}"; exit 1; }
test ! -e $R/state/results/${label} || { echo "label ${label} exists here"; exit 1; }`)
      await remote(h, `cat > $R/logs/${label}.sh <<'EOF'
R=$HOME/${R}
${ENV}
gpu() { lspci -k 2>/dev/null | grep -A3 -i vga | grep -q "driver in use: xe"; }
# our runs on one machine share the worker apps: one at a time
exec 9>$R/run.flock; flock 9
waited=0
while ls $HOME/acde-test/LOCK-* 2>/dev/null | grep -v LOCK-wptq >/dev/null || ! gpu; do
  [ $waited -ge ${Number(values['wait-locks'])} ] && { echo "gave up after $waited min: $(ls $HOME/acde-test/LOCK-* 2>/dev/null) gpu=$(gpu && echo xe || echo gone)"; exit 3; }
  echo "waiting: $(ls $HOME/acde-test/LOCK-* 2>/dev/null | tr '\\n' ' ') gpu=$(gpu && echo xe || echo gone)"; sleep 60; waited=$((waited+1))
done
echo "$$ $(date) wptq ${label} shard ${shard}" > $HOME/acde-test/LOCK-wptq
trap 'rm -f $HOME/acde-test/LOCK-wptq' EXIT
cd $R/src/libacde/scripts/wpt
bun run.ts --runtime $R/bin/${name}/acdev --label ${label} --first ${FIRST} ${args}
echo "run-exit=$?"
EOF
cd $R/logs && setsid -f bash ${label}.sh > ${label}.log 2>&1 < /dev/null; echo started`)
    }),
  )
  const t0 = Date.now()
  const left = new Set(jobs.map((j) => j.host))
  let polls = 0
  while (left.size) {
    await sleep(polls < 4 ? 15000 : 30000)
    polls++
    for (const h of [...left]) {
      const tail = (await remote(h, `tail -2 $R/logs/${label}.log 2>/dev/null; pgrep -f "bash ${label}.sh" > /dev/null && echo RUNNING || echo STOPPED`).catch((e) => `ssh: ${e.message}\nRUNNING`)).trim()
      const lines = tail.split('\n')
      if (lines.at(-1) === 'STOPPED') {
        left.delete(h)
        log(`${h}: ${label} finished: ${lines.slice(0, -1).join(' | ')}`)
      }
    }
    if (left.size && polls % 10 === 0) log(`${label} still running on ${[...left].join(', ')} (${Math.round((Date.now() - t0) / 60000)} min)`)
  }
  log(`${label}: done in ${Math.round((Date.now() - t0) / 60000)} min`)
}

async function runShards() {
  if (!values.name || !values.label) throw new Error('--name and --label are required')
  const { name, label } = values as { name: string; label: string }
  const n = HOSTS.length
  if (existsSync(join(LOCAL, 'results', label))) throw new Error(`${join(LOCAL, 'results', label)} exists: labels are fresh`)
  if (values.quick && values.full) throw new Error('--quick and --full exclude each other')
  if (values.quick) {
    if (!existsSync(QUICK)) throw new Error(`${QUICK} is missing: write the baseline first`)
    values.tests = QUICK
  }
  const skip = !values.full && existsSync(values.baseline!)
  // a binary that cannot be checked against the baseline is refused before the run, not after it
  if (existsSync(values.baseline!)) {
    const run = velloOf((await remote(HOSTS[0]!, `cat $R/bin/${name}/SOURCES`)).trim().split('\n'))
    if (run !== baselineVello()) throw new Error(velloMismatch(name, run, baselineVello()))
  }
  const select = values.tests ? `--tests $R/logs/${label}-tests.json` : `--dirs ${values.dirs}`
  for (const h of HOSTS) {
    // each run its own copy: runs submitted together would otherwise sync into one directory at the same time
    if (skip) await sh(['rsync', RSYNC_PATH, '-rc', '--delete', `${values.baseline}/`, `${at(h)}:${R}/logs/${label}-baseline/`])
    if (values.tests) await sh(['scp', '-q', values.tests!, `${at(h)}:${R}/logs/${label}-tests.json`])
  }
  const jobs = HOSTS.map((host, i) => ({ host, shard: `${i + 1}/${n}`, args: `--workers ${WORKERS} --shard ${i + 1}/${n} ${select} ${skip ? `--skip-slow $R/logs/${label}-baseline` : ''} ${values.extra}` }))
  log(`${label}: ${n} shard(s) of ${name}${skip ? ', known timeouts skipped' : ', full'}${values.quick ? ', quick sample' : ''}`)
  await launch(label, name, jobs)
  const lost = await collect(label, name, jobs)
  if (lost.length) {
    process.exitCode = 1
    return
  }
  if (!existsSync(values.baseline!)) {
    log(`no baseline in ${values.baseline}: nothing to check against (write one with: rigwpt.ts baseline ${label} …)`)
    return
  }
  const first = check(label)
  if (first.regressed.size && Number(values.retries) > 0) await retry(label, name, first)
  else process.exitCode = first.regressed.size || first.missing ? 1 : 0
}

// shard results into _local/wptq-state/results/<label>/{shard-i,…} and merged into results.jsonl / selected.json
async function collect(label: string, name: string, jobs: Job[]): Promise<string[]> {
  const lost: string[] = []
  const out = join(LOCAL, 'results', label)
  mkdirSync(out, { recursive: true })
  const results: string[] = []
  const selected = new Set<string>()
  const shards: unknown[] = []
  for (const [i, { host: h, shard }] of jobs.entries()) {
    const dir = join(out, `shard-${i + 1}`)
    mkdirSync(dir, { recursive: true })
    // a shard that never got as far as its results directory still leaves its log; check() then reports its tests as not run
    if ((await remote(h, `test -d $R/state/results/${label} && echo yes || echo no`)).trim() === 'yes')
      await sh(['rsync', RSYNC_PATH, '-a', `${at(h)}:${R}/state/results/${label}/`, `${dir}/`, '--exclude=wptserve.log'])
    await sh(['rsync', RSYNC_PATH, '-a', `${at(h)}:${R}/logs/${label}.log`, `${at(h)}:${R}/bin/${name}/SOURCES`, `${dir}/`])
    if (existsSync(join(dir, 'results.jsonl'))) results.push(readFileSync(join(dir, 'results.jsonl'), 'utf8'))
    if (existsSync(join(dir, 'selected.json'))) for (const u of JSON.parse(readFileSync(join(dir, 'selected.json'), 'utf8')) as string[]) selected.add(u)
    else lost.push(`${h} (shard ${shard})`)
    const meta = existsSync(join(dir, 'meta.json')) ? JSON.parse(readFileSync(join(dir, 'meta.json'), 'utf8')) : null
    shards.push({ host: h, shard, workers: meta?.workers, seconds: meta?.seconds ?? null })
  }
  writeFileSync(join(out, 'results.jsonl'), results.join(''))
  writeFileSync(join(out, 'selected.json'), JSON.stringify([...selected].sort()) + '\n')
  writeFileSync(join(out, 'meta.json'), JSON.stringify({ label, name, hosts: jobs.map((j) => j.host), full: values.full, quick: values.quick, dirs: values.tests ? null : values.dirs, tests: values.tests || null, shards, sources: readFileSync(join(out, 'shard-1', 'SOURCES'), 'utf8').trim().split('\n') }, null, 2) + '\n')
  log(`collected ${results.join('').split('\n').filter(Boolean).length} results for ${selected.size} selected tests -> ${out}`)
  // a shard that never started has no selected.json, so its tests are not even counted as missing: the run is void
  if (lost.length) log(`FAILED: no selected.json from ${lost.join(', ')}; see its ${label}.log under ${out}`)
  return lost
}

type Verdict = { regressed: Map<string, string[]>; missing: number }

// regressions per test file, read back from expectations.ts's check.md
function check(label: string, quiet = false): Verdict {
  const run = velloOf(JSON.parse(readFileSync(join(LOCAL, 'results', label, 'meta.json'), 'utf8')).sources ?? [])
  if (run !== baselineVello()) throw new Error(velloMismatch(label, run, baselineVello()))
  const p = Bun.spawnSync(['bun', join(values.libacde!, 'scripts', 'wpt', 'expectations.ts'), 'check', label, '--dir', values.baseline!, '--max', quiet ? '0' : values.max!], {
    env: { ...process.env, WPT_STATE: LOCAL },
    stdout: quiet ? 'ignore' : 'inherit',
    stderr: 'inherit',
  })
  const md = readFileSync(join(LOCAL, 'results', label, 'check.md'), 'utf8')
  const section = (title: string) => md.split('\n## ').find((s) => s.startsWith(title))?.split('\n').filter((l) => l.startsWith('- ')).map((l) => l.slice(2)) ?? []
  const regressed = new Map<string, string[]>()
  for (const line of section('Regressions')) {
    const url = line.match(/^(\S+?)(?: \| |: )/)?.[1] ?? line
    if (!regressed.has(url)) regressed.set(url, [])
    regressed.get(url)!.push(line)
  }
  const missing = section('Selected but not run').length
  if (p.exitCode !== 0 && !regressed.size && !missing) throw new Error(`expectations check ${label} failed without a verdict`)
  return { regressed, missing }
}

// Rendering is not deterministic (1–2 pixels off by 1 in about 3% of reftest renders) and some tests depend on timing
// (fonts arriving late): a test that regressed is run again on the machine that ran it, --retries times. Only a test
// that regresses every time is a regression; one that passes on any retry is listed as flaky. Nothing is skipped and
// no pass criterion changes: each retry is checked against the same expectations.
async function retry(label: string, name: string, first: Verdict) {
  const out = join(LOCAL, 'results', label)
  const where = new Map<string, number>()
  for (let i = 1; existsSync(join(out, `shard-${i}`)); i++)
    if (existsSync(join(out, `shard-${i}`, 'results.jsonl')))
      for (const line of readFileSync(join(out, `shard-${i}`, 'results.jsonl'), 'utf8').split('\n')) if (line) where.set(JSON.parse(line).url, i - 1)
  let still = new Set(first.regressed.keys())
  const passedOn = new Map<string, number>()
  for (let k = 1; k <= Number(values.retries) && still.size; k++) {
    const again = `${label}-r${k}`
    const jobs: Job[] = []
    for (const [i, host] of HOSTS.entries()) {
      const urls = [...still].filter((u) => (where.get(u) ?? 0) === i)
      if (!urls.length) continue
      const file = join(tmpdir(), `${again}-${i + 1}.json`)
      writeFileSync(file, JSON.stringify(urls))
      await sh(['scp', '-q', file, `${at(host)}:${R}/logs/${again}-tests.json`])
      rmSync(file)
      jobs.push({ host, shard: `retry ${k} of ${i + 1}/${HOSTS.length}`, args: `--workers ${Math.min(WORKERS, urls.length)} --tests $R/logs/${again}-tests.json` })
    }
    log(`${again}: ${still.size} regressed test files again`)
    await launch(again, name, jobs)
    await collect(again, name, jobs)
    const verdict = check(again, true)
    // only a result that matches the expectation takes a test out: one with no result (a worker died) stays a regression
    const ran = new Set(readFileSync(join(LOCAL, 'results', again, 'results.jsonl'), 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l).url as string))
    for (const u of still) if (ran.has(u) && !verdict.regressed.has(u)) passedOn.set(u, k)
    still = new Set([...still].filter((u) => !passedOn.has(u)))
  }
  // 1–2 pixels off by one level is what the renderer's own nondeterminism looks like (see docs/verification.md): those are
  // still regressions, listed apart so the others are read first
  const tiny = (u: string) => first.regressed.get(u)!.every((l) => /: [12] pixels differ, by up to 1\)/.test(l))
  const hard = [...still].filter((u) => !tiny(u))
  const soft = [...still].filter(tiny)
  const lines = [
    `# ${label}: regressions after ${values.retries} retries`,
    '',
    `${first.regressed.size} test files regressed in the run; ${still.size} regressed on every retry (${hard.length} beyond a 1–2 pixel difference, ${soft.length} only 1–2 pixels off by 1), ${passedOn.size} passed on a retry (flaky).${first.missing ? ` ${first.missing} selected tests have no result.` : ''}`,
    '',
    `## Regressions (${hard.length})`,
    '',
    ...hard.flatMap((u) => first.regressed.get(u)!.map((l) => `- ${l}`)),
    '',
    `## Regressions of 1–2 pixels by 1 level (${soft.length})`,
    '',
    ...soft.flatMap((u) => first.regressed.get(u)!.map((l) => `- ${l}`)),
    '',
    `## Flaky: regressed, then passed on a retry (${passedOn.size})`,
    '',
    ...[...passedOn].map(([u, k]) => `- ${u} (retry ${k}): ${first.regressed.get(u)![0]!.slice(u.length).slice(0, 200)}`),
  ]
  writeFileSync(join(out, 'retry.md'), lines.join('\n') + '\n')
  log(lines[2]!)
  for (const u of [...hard, ...soft].slice(0, Number(values.max))) log(`  regression: ${first.regressed.get(u)![0]!.slice(0, 300)}`)
  log(`details in ${join(out, 'retry.md')}`)
  process.exitCode = still.size || first.missing ? 1 : 0
}

function expectations(args: string[]): number {
  const p = Bun.spawnSync(['bun', join(values.libacde!, 'scripts', 'wpt', 'expectations.ts'), ...args, '--dir', values.baseline!], { env: { ...process.env, WPT_STATE: LOCAL }, stdout: 'inherit', stderr: 'inherit' })
  return p.exitCode ?? 1
}

function baseline(labels: string[]) {
  if (!labels.length) throw new Error('baseline L1 [L2 …]: collected runs of the same binary, best several so flaky tests are marked')
  const vellos = new Set<string>()
  for (const l of labels) {
    const meta = JSON.parse(readFileSync(join(LOCAL, 'results', l, 'meta.json'), 'utf8'))
    if (!meta.full) throw new Error(`${l} skipped the known timeouts: a baseline needs --full runs`)
    vellos.add(velloOf(meta.sources ?? []))
  }
  if (vellos.size > 1) throw new Error(`the runs were built with different vello: ${[...vellos].join(' / ')}`)
  rmSync(values.baseline!, { recursive: true, force: true })
  process.exitCode = expectations(['update', ...labels])
  writeFileSync(VELLO_FILE(values.baseline!), `${[...vellos][0]}\n`)
  quickSample(labels)
}

type Row = { url: string; status: string; ms: number; tests?: { status: number }[] }

// stable and fast in every run; a directory is css/<spec> or the first two path parts elsewhere
function quickSample(labels: string[]) {
  const runs = labels.map((l) => {
    const map = new Map<string, Row>()
    for (const line of readFileSync(join(LOCAL, 'results', l, 'results.jsonl'), 'utf8').split('\n')) if (line) map.set(JSON.parse(line).url, JSON.parse(line))
    return map
  })
  const failing = (r: Row) => (r.tests ?? []).filter((t) => t.status !== 0).length
  const eligible = new Map<string, string[]>()
  for (const [url, first] of runs[0]!) {
    const all = runs.map((m) => m.get(url))
    if (all.some((r) => !r || !['PASS', 'OK'].includes(r.status) || r.status !== first.status || r.ms >= 2000 || failing(r) !== failing(first))) continue
    const dir = url.split('/').slice(1, 3).join('/')
    if (!eligible.has(dir)) eligible.set(dir, [])
    eligible.get(dir)!.push(url)
  }
  const total = [...eligible.values()].reduce((n, l) => n + l.length, 0)
  const share = Math.min(1, Number(values.size) / Math.max(1, total))
  const hash = (s: string) => [...s].reduce((h, c) => (Math.imul(h, 31) + c.charCodeAt(0)) >>> 0, 17)
  const pick: string[] = []
  for (const urls of eligible.values()) {
    urls.sort((a, b) => hash(a) - hash(b) || (a < b ? -1 : 1))
    pick.push(...urls.slice(0, Math.min(urls.length, Math.max(5, Math.round(urls.length * share)))))
  }
  pick.sort()
  writeFileSync(QUICK, JSON.stringify(pick, null, 0).replace(/","/g, '",\n"') + '\n')
  log(`quick sample: ${pick.length} of ${total} stable fast tests from ${eligible.size} directories -> ${QUICK}`)
}

const command = positionals[0]
if (command === 'setup') await setup()
else if (command === 'build') await build()
else if (command === 'runner') await runner()
else if (command === 'sync') await sync()
else if (command === 'run') await runShards()
else if (command === 'go') {
  await build()
  await runShards()
} else if (command === 'retry' && positionals[1]) {
  if (!values.name) throw new Error('retry L --name N: the binary the run used')
  await retry(positionals[1], values.name, check(positionals[1], true))
} else if (command === 'check' && positionals[1]) {
  const v = check(positionals[1])
  process.exitCode = v.regressed.size || v.missing ? 1 : 0
}
else if (command === 'baseline') baseline(positionals.slice(1))
else {
  console.error(readFileSync(import.meta.path, 'utf8').split('\n').filter((l) => l.startsWith('//')).map((l) => l.slice(3)).join('\n'))
  process.exit(2)
}
