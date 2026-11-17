import { existsSync, readFileSync, statSync } from 'node:fs'
import { extname, join, normalize, sep } from 'node:path'

const TYPES: Readonly<Record<string, string>> = {
  '.html': 'text/html; charset=utf-8',
  '.htm': 'text/html; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.json': 'application/json',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.gif': 'image/gif',
  '.webp': 'image/webp',
  '.avif': 'image/avif',
  '.ico': 'image/x-icon',
  '.woff': 'font/woff',
  '.woff2': 'font/woff2',
  '.ttf': 'font/ttf',
  '.otf': 'font/otf',
  '.txt': 'text/plain; charset=utf-8',
}

export const TYPES_FILE = '_types.json'

function recorded(root: string): Record<string, string> {
  const file = join(root, TYPES_FILE)
  if (!existsSync(file)) return {}
  try {
    return JSON.parse(readFileSync(file, 'utf8')) as Record<string, string>
  } catch {
    return {}
  }
}

export function respond(root: string, request: Request): Response {
  const headers = { 'cache-control': 'no-store', 'access-control-allow-origin': '*' }
  let path: string
  try {
    path = decodeURIComponent(new URL(request.url).pathname)
  } catch {
    return new Response('bad path', { status: 400, headers })
  }
  if (path.endsWith('/')) path += 'index.html'
  const file = normalize(join(root, path))
  if (file !== root && !file.startsWith(root.endsWith(sep) ? root : root + sep)) return new Response('outside the root', { status: 403, headers })
  if (!existsSync(file) || !statSync(file).isFile()) return new Response(`no ${path}`, { status: 404, headers })
  const type = recorded(root)[path] ?? TYPES[extname(file).toLowerCase()] ?? 'application/octet-stream'
  return new Response(readFileSync(file), { headers: { ...headers, 'content-type': type } })
}

export function rootFrom(control: string): string {
  return readFileSync(control, 'utf8').trim()
}

export function backend(control: string) {
  return { fetch: (request: Request) => respond(rootFrom(control), request) }
}
