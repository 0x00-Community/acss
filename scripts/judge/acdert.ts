import { mkdirSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { Acde } from 'acdev/driver'

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))

export type Host = { acdert: string; app: string; work: string }

export function hostEnv(host: Host, name: string): Record<string, string> {
  const data = join(host.work, 'data', name)
  rmSync(data, { recursive: true, force: true })
  mkdirSync(data, { recursive: true })
  // a current runtime bundles its page files; ACDE_APP is only for an older one
  return { ACDEV_RUNTIME: host.acdert, ...(host.app ? { ACDE_APP: host.app } : {}), XDG_DATA_HOME: data, XDG_CONFIG_HOME: join(data, 'config'), XDG_CACHE_HOME: join(data, 'cache'), XDG_STATE_HOME: join(data, 'state') }
}

export async function poll<T>(read: () => Promise<T>, until: (value: T) => boolean, ms: number, what: string): Promise<T> {
  const end = Date.now() + ms
  let last: unknown = null
  while (Date.now() < end) {
    try {
      const value = await read()
      if (until(value)) return value
      last = value
    } catch (e) {
      last = e
    }
    await sleep(50)
  }
  throw new Error(`${what}: not within ${ms} ms (last: ${String(last).slice(0, 300)})`)
}

export class Acdert {
  #visits = 0

  private constructor(
    readonly acde: Acde,
    readonly web: string,
    private readonly control: string,
  ) {}

  static async launch(host: Host): Promise<Acdert> {
    const dir = join(host.work, 'app')
    const blank = join(host.work, 'blank')
    const control = join(host.work, 'root')
    rmSync(dir, { recursive: true, force: true })
    mkdirSync(dir, { recursive: true })
    mkdirSync(blank, { recursive: true })
    writeFileSync(join(blank, 'index.html'), '<!doctype html><meta charset="utf-8"><title>judge</title>')
    writeFileSync(control, blank + '\n')
    writeFileSync(join(dir, 'acde.config.jsonc'), JSON.stringify({ type: 'app', id: 'judge', label: 'judge', icon: 'app', entry: '/', frame: false, size: [800, 600] }) + '\n')
    writeFileSync(join(dir, 'package.json'), JSON.stringify({ name: 'judge', private: true, type: 'module' }) + '\n')
    writeFileSync(join(dir, 'server.ts'), `import { backend } from ${JSON.stringify(join(import.meta.dir, 'serve.ts'))}\nexport default backend(${JSON.stringify(control)})\n`)
    const acde = await Acde.launch({ dirs: [dir], headless: true, force: true, timeout: 20000, env: hostEnv(host, 'judge') })
    const web = (await acde.webs()).find((w) => w.app === 'judge')
    if (!web) {
      await acde.close().catch(() => null)
      throw new Error('acdert: the judge app has no page after launch')
    }
    return new Acdert(acde, web.name, control)
  }

  evaluate<T>(code: string): Promise<T> {
    return this.acde.evaluate<T>(this.web, code)
  }

  async size(width: number, height: number): Promise<void> {
    await this.acde.resize(this.web, width, height)
    await poll(() => this.evaluate<[number, number]>('[innerWidth, innerHeight]'), ([w, h]) => w === width && h === height, 10_000, `acdert: viewport ${width}x${height}`)
  }

  async navigate(root: string, path: string, ms = 30_000): Promise<void> {
    writeFileSync(this.control, root + '\n')
    const mark = `judge=${++this.#visits}`
    const url = `${path}${path.includes('?') ? '&' : '?'}${mark}`
    await this.evaluate(`window.__judgeOld = 1; location.href = ${JSON.stringify(url)}; 1`)
    await poll(() => this.evaluate<number>(`window.__judgeOld !== 1 && document.readyState === 'complete' && location.search.includes(${JSON.stringify(mark)}) ? 1 : 0`), (v) => v === 1, ms, `acdert: load ${path}`)
  }

  async screenshot(): Promise<Buffer> {
    return (await this.acde.screenshot(this.web)).png
  }

  async close(): Promise<void> {
    await Promise.race([this.acde.close().catch(() => null), sleep(15_000)])
  }
}
