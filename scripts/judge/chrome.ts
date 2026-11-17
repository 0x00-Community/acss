import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'

type Pending = { resolve: (value: unknown) => void; reject: (error: Error) => void; timer: ReturnType<typeof setTimeout> }
type Message = { id?: number; method?: string; sessionId?: string; params?: Record<string, unknown>; result?: unknown; error?: { message: string } }

export class Chrome {
  #next = 1
  #pending = new Map<number, Pending>()
  #waiters = new Map<string, (() => void)[]>()

  version = ''
  #session = ''

  private constructor(
    private readonly socket: WebSocket,
    private readonly child: ReturnType<typeof Bun.spawn>,
    private readonly profile: string,
  ) {
    socket.addEventListener('message', (event) => this.#receive(JSON.parse(String(event.data)) as Message))
  }

  static async launch(binary: string): Promise<Chrome> {
    const profile = mkdtempSync(join(tmpdir(), 'acss-judge-chrome-'))
    const child = Bun.spawn(
      [
        binary,
        '--headless=new',
        '--remote-debugging-port=0',
        `--user-data-dir=${profile}`,
        '--no-first-run',
        '--no-default-browser-check',
        '--hide-scrollbars',
        '--force-device-scale-factor=1',
        '--force-color-profile=srgb',
        '--disable-background-networking',
        '--disable-component-update',
        '--password-store=basic',
        '--use-mock-keychain',
        'about:blank',
      ],
      { stdout: 'ignore', stderr: 'pipe' },
    )
    const endpoint = await Chrome.#endpoint(child)
    const socket = new WebSocket(endpoint)
    await new Promise<void>((ok, fail) => {
      socket.addEventListener('open', () => ok(), { once: true })
      socket.addEventListener('error', () => fail(new Error(`Chrome: no connection to ${endpoint}`)), { once: true })
    })
    const chrome = new Chrome(socket, child, profile)
    chrome.version = ((await chrome.call('Browser.getVersion')) as { product: string }).product
    const { targetId } = (await chrome.call('Target.createTarget', { url: 'about:blank' })) as { targetId: string }
    chrome.#session = ((await chrome.call('Target.attachToTarget', { targetId, flatten: true })) as { sessionId: string }).sessionId
    await chrome.call('Page.enable')
    await chrome.call('Runtime.enable')
    return chrome
  }

  async size(width: number, height: number): Promise<void> {
    await this.call('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false })
  }

  static async #endpoint(child: ReturnType<typeof Bun.spawn>): Promise<string> {
    const reader = (child.stderr as ReadableStream<Uint8Array>).getReader()
    const decoder = new TextDecoder()
    let text = ''
    const deadline = Date.now() + 30_000
    while (Date.now() < deadline) {
      const { value, done } = await reader.read()
      if (done) break
      text += decoder.decode(value, { stream: true })
      const found = /DevTools listening on (ws:\/\/\S+)/.exec(text)
      if (found) {
        void (async () => {
          while (!(await reader.read()).done);
        })()
        return found[1]!
      }
    }
    child.kill()
    throw new Error(`Chrome did not print its DevTools endpoint; it said:\n${text.slice(-2000)}`)
  }

  #receive(message: Message) {
    if (message.id !== undefined) {
      const pending = this.#pending.get(message.id)
      if (!pending) return
      this.#pending.delete(message.id)
      clearTimeout(pending.timer)
      if (message.error) pending.reject(new Error(`Chrome: ${message.error.message}`))
      else pending.resolve(message.result)
      return
    }
    if (message.method) for (const wake of this.#waiters.get(message.method)?.splice(0) ?? []) wake()
  }

  call(method: string, params: Record<string, unknown> = {}, ms = 60_000): Promise<unknown> {
    const id = this.#next++
    const session = method.startsWith('Browser.') || method.startsWith('Target.') ? '' : this.#session
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.#pending.delete(id)
        reject(new Error(`Chrome: no answer to ${method} within ${ms} ms`))
      }, ms)
      this.#pending.set(id, { resolve, reject, timer })
      this.socket.send(JSON.stringify({ id, method, params, ...(session ? { sessionId: session } : {}) }))
    })
  }

  #event(method: string, ms: number): Promise<void> {
    return new Promise((ok, fail) => {
      const timer = setTimeout(() => fail(new Error(`Chrome: no ${method} within ${ms} ms`)), ms)
      const list = this.#waiters.get(method) ?? []
      list.push(() => {
        clearTimeout(timer)
        ok()
      })
      this.#waiters.set(method, list)
    })
  }

  async navigate(url: string, ms = 30_000): Promise<void> {
    const loaded = this.#event('Page.loadEventFired', ms)
    loaded.catch(() => null)
    const answer = (await this.call('Page.navigate', { url }, ms)) as { errorText?: string }
    if (answer.errorText) throw new Error(`Chrome: ${url}: ${answer.errorText}`)
    await loaded
  }

  async evaluate<T>(code: string): Promise<T> {
    const answer = (await this.call('Runtime.evaluate', { expression: code, awaitPromise: true, returnByValue: true })) as {
      result: { value?: T }
      exceptionDetails?: { text: string; exception?: { description?: string } }
    }
    if (answer.exceptionDetails) throw new Error(`Chrome: ${answer.exceptionDetails.exception?.description ?? answer.exceptionDetails.text}`)
    return answer.result.value as T
  }

  async screenshot(): Promise<Buffer> {
    const { data } = (await this.call('Page.captureScreenshot', { format: 'png', captureBeyondViewport: false })) as { data: string }
    return Buffer.from(data, 'base64')
  }

  async close(): Promise<void> {
    await Promise.race([this.call('Browser.close').catch(() => null), Bun.sleep(3000)])
    this.child.kill()
    await this.child.exited
    rmSync(this.profile, { recursive: true, force: true })
  }
}
