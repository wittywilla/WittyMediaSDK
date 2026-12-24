// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// The app's side of the bridge to one of the module's views. The view runs in a frame with no origin of
// its own, and has nothing but the port it is given here.

const MAX_PARAMS = 16 * 1024
const MAX_RESULT = 64 * 1024
const MAX_SAVE = 64 * 1024 * 1024
const READER = ['info', 'page', 'file', 'chapter', 'search', 'progress', 'report']
const FILE_NAME = /^[^/\\:*?"<>|\u0000-\u001f]{1,120}$/

/** What a view can take control of. */
export const ACTIONS = ['play', 'pause', 'seek', 'skip', 'stop', 'next', 'previous', 'volume']

/**
 * Whether a view takes this action: it is in the list the view sent last (`controls`). One that sent none
 * since it loaded takes nothing, unless it is a `player`, a view of an `extends.players` entry, which takes all.
 */
export const takes = (controls, player, action) => (controls ?? (player ? ACTIONS : [])).includes(action)

const bytes = (v) => new TextEncoder().encode(typeof v === 'string' ? v : JSON.stringify(v)).length

/** A refusal, with the problem the host gave when there is one. */
class Refused extends Error {
  constructor(message, problem) {
    super(message)
    this.problem = problem
  }
}

/** Posts to the app and gives its answer, or throws why not. */
export async function ask(path, body, headers = { 'content-type': 'application/json' }) {
  const r = await fetch(path, { method: 'POST', headers, body: headers['content-type'] === 'application/json' ? JSON.stringify(body) : body })
  const kind = r.headers.get('content-type') ?? ''
  if (r.ok && kind && !kind.includes('json')) return r.arrayBuffer()
  const a = r.status === 204 ? null : await r.json().catch(() => null)
  if (!r.ok) throw new Refused(a?.detail || a?.title || `It answered ${r.status}`, a ?? undefined)
  return a
}

function badParams(p) {
  if (p === undefined) return null
  if (p === null || typeof p !== 'object' || Array.isArray(p) || !Object.values(p).every((v) => ['string', 'number', 'boolean'].includes(typeof v))) return 'params is an object of text, numbers and true or false'
  return bytes(p) > 4096 ? 'params is more than 4 KB' : null
}

/** Gives a file to the person, as the browser or the window saves one. */
export function saveAs(href, name) {
  const a = document.createElement('a')
  a.href = href
  a.download = name
  a.hidden = true
  document.body.append(a)
  a.click()
  a.remove()
}

const badName = (name) => typeof name !== 'string' || !FILE_NAME.test(name) || name === '.' || name === '..'

/**
 * Connects a frame that has loaded to the app.
 *
 * `o`: `state` (what the app is), `view` {name, params, reads}, `theme()` the look for views, and what the
 * page does for it: `go(route)`, `play(stream)`, `plays({item | key, at})`, `note(text, tone)`, `key(key)`, `controls(actions)`, `close(result)`, `size(height)`.
 */
export function connect(frame, o) {
  const { port1: port, port2 } = new MessageChannel()
  const person = o.state.person.id
  const name = o.view.name
  const waiting = new Map()
  // What the view asked for that isn't answered yet: how far the person got may be among it.
  const asked = new Set()
  let last = 0

  const call = async (p) => {
    const raw = p.body instanceof ArrayBuffer || p.body instanceof Blob
    const a = raw
      ? await ask(`/api/call/raw?${new URLSearchParams({ person, operation: p.operation, path: JSON.stringify(p.path ?? {}), query: JSON.stringify(p.query ?? {}) })}`, p.body, { 'content-type': 'application/octet-stream' })
      : await ask('/api/call', { person, operation: p.operation, path: p.path ?? null, query: p.query ?? {}, body: p.body ?? null })
    if (a instanceof ArrayBuffer) return a
    if (a.status < 400) return a.body
    throw new Refused(a.body?.title ?? `The call answered ${a.status}`, a.body)
  }

  const does = {
    hello: async () => {
      const hello = {
        api: '7.0', module: o.state.module, app: o.state.module, view: name,
        person: { id: person, name: o.state.person.name, ...(o.state.person.profile && { profile: o.state.person.profile }), admin: true },
        device: 'desktop', platform: 'web', theme: o.theme(), locale: navigator.language,
      }
      if (o.view.reads) hello.params = await ask('/api/reader/open', { person, view: name, item: o.view.reads })
      else if (Object.keys(o.view.params ?? {}).length) {
        if (bytes(o.view.params) > MAX_PARAMS) throw new Refused('What the view is given is more than 16 KB')
        hello.params = o.view.params
      }
      return hello
    },
    call,
    theme: () => o.theme(),
    notify: (p) => o.note(String(p.text)),
    key: (p) => (o.key(String(p.key)), {}),
    navigate: (p) => {
      const why = ('view' in p) === ('page' in p) ? 'exactly one of view and page' : badParams(p.params)
      if (why) throw new Refused(why)
      if (p.view && !o.state.views[p.view]) throw new Refused(`The module has no view ${p.view}`)
      const q = new URLSearchParams(Object.entries(p.params ?? {}).map(([k, v]) => [k, String(v)]))
      o.go(`${p.view ? `/view/${encodeURIComponent(p.view)}` : `/page/${encodeURIComponent(p.page)}`}${q.size ? `?${q}` : ''}`)
    },
    play: (p) => {
      if (['item', 'key', 'stream'].filter((k) => p[k] !== undefined).length !== 1) throw new Refused('exactly one of item, key and stream')
      const at = p.at === undefined ? undefined : Math.max(0, Number(p.at) || 0)
      if (p.stream === undefined) return o.plays({ ...(p.item !== undefined ? { item: String(p.item) } : { key: String(p.key) }), at })
      if (typeof p.stream !== 'string' || p.stream.length > 2048 || !/^https?:\/\/\S+$/.test(p.stream)) throw new Refused('stream is an http or https address')
      o.play({ url: p.stream, title: String(p.title ?? ''), subtitle: String(p.subtitle ?? ''), live: p.live === true, at })
    },
    // There is no other device to play on without a server. The view is told so as when no device is picked.
    cast: () => (o.note('Playing on another device needs WittyMediaServer.'), { cancelled: true }),
    'storage.get': (p) => ask('/api/view/storage', { person, op: 'get', key: p.key }),
    'storage.set': (p) => ask('/api/view/storage', { person, op: 'set', key: p.key, value: p.value }),
    'storage.remove': (p) => ask('/api/view/storage', { person, op: 'remove', key: p.key }),
    'storage.keys': () => ask('/api/view/storage', { person, op: 'keys' }),
    'settings.get': () => ask('/api/view/settings', { person }),
    'settings.save': (p) => ask('/api/view/settings', { person, values: p.values }),
    image: (p) => ask('/api/image', { person, item: p.item, kind: p.kind, width: p.width }),
    images: async (p) => ({
      images: await Promise.all(p.items.map((item) => ask('/api/image', { person, item, kind: p.kind, width: p.width }).then(
        ({ url }) => ({ item, url }),
        (e) => ({ item, error: { code: e.problem?.code ?? 'WM4001', message: e.message } }),
      ))),
    }),
    // The logos are a server's. Nothing is picked.
    pickImage: () => (o.note('Choosing a logo needs WittyMediaServer.'), null),
    media: (p) => ask('/api/media', p.stream === undefined ? { person, view: name, operationId: p.operationId, path: p.path ?? {}, query: p.query ?? {} } : { person, view: name, stream: p.stream }),
    socket: (p) => ask('/api/socket', { person, view: name, operationId: p.operationId, path: p.path ?? {}, query: p.query ?? {} }),
    copy: async (p) => {
      if (typeof p.text !== 'string' || bytes(p.text) > 1024 * 1024) throw new Refused('text is a string of at most 1 MiB')
      try {
        await navigator.clipboard.writeText(p.text)
        return { copied: true }
      } catch {
        return { copied: false }
      }
    },
    open: (p) => ask('/app/external', { url: String(p.url) }),
    save: (p) => {
      if (badName(p.name)) throw new Refused('the name has to be a file name with no folder, at most 120 characters')
      if (p.operationId !== undefined) {
        if (p.data !== undefined) throw new Refused('give data or operationId, not both')
        saveAs(`/api/save?${new URLSearchParams({ person, operation: p.operationId, path: JSON.stringify(p.path ?? {}), query: JSON.stringify(p.query ?? {}), name: p.name })}`, p.name)
        return { saved: true }
      }
      const known = typeof p.data === 'string' || p.data instanceof ArrayBuffer || p.data instanceof Blob
      if (!known) throw new Refused('the data has to be text, an ArrayBuffer or a Blob')
      const size = typeof p.data === 'string' ? bytes(p.data) : (p.data.byteLength ?? p.data.size)
      if (size > MAX_SAVE) throw new Refused('the file is more than 64 MB')
      if (!/^[a-z]+\/[a-z0-9.+-]+(; charset=utf-8)?$/.test(p.type)) throw new Refused('the type has to be a media type such as text/csv; charset=utf-8')
      const url = URL.createObjectURL(new Blob([p.data], { type: p.type }))
      saveAs(url, p.name)
      setTimeout(() => URL.revokeObjectURL(url), 60000)
      return { saved: true }
    },
    resize: (p) => o.size(Math.min(20000, Math.max(0, Number(p.height) || 0))),
    close: async (p) => {
      if (p.result !== undefined && bytes(p.result) > MAX_RESULT) throw new Refused('the result is more than 64 KB')
      const gives = o.state.views[name]?.gives
      if (gives === 'folders' && p.result !== undefined) {
        const list = p.result?.folders
        if (!Array.isArray(list) || !list.every((f) => typeof f === 'string' && f.length > 0 && f.length <= 4096)) throw new Refused('a view that gives folders closes with {"folders": [paths]}')
      }
      await Promise.race([Promise.allSettled([...asked]), new Promise((ok) => setTimeout(ok, 3000))])
      o.close(gives ? p.result : undefined)
    },
  }
  // The book is the one the page opened the view for: a view can't name another.
  for (const m of READER) does[`reader.${m}`] = (p) => ask('/api/reader', { person, view: name, item: o.view.reads ?? null, method: `reader.${m}`, params: p })

  let spoke = false
  port.onmessage = async ({ data: q }) => {
    spoke = true
    if (q?.jsonrpc === '2.0' && q.method === undefined && waiting.has(q.id)) {
      waiting.get(q.id)(q.result)
      waiting.delete(q.id)
      return
    }
    if (q?.jsonrpc === '2.0' && q.method === 'controls' && q.id === undefined) {
      const list = q.params?.actions
      if (Array.isArray(list) && new Set(list).size === list.length && list.every((a) => ACTIONS.includes(a))) o.controls?.(list)
      return
    }
    if (q?.jsonrpc !== '2.0' || !Number.isInteger(q.id) || !Object.hasOwn(does, q.method)) return
    // What it asks for as it closes doesn't wait for itself.
    const keep = q.method === 'call' || q.method.startsWith('reader.') || q.method.startsWith('storage.')
    const answer = (async () => does[q.method](q.params ?? {}))()
    if (keep) {
      asked.add(answer)
      answer.catch(() => {}).finally(() => asked.delete(answer))
    }
    try {
      port.postMessage({ jsonrpc: '2.0', id: q.id, result: (await answer) ?? null })
    } catch (e) {
      port.postMessage({ jsonrpc: '2.0', id: q.id, error: { code: -32000, message: e.message, ...(e.problem?.code && { data: e.problem }) } })
    }
  }
  // The frame has no origin to name. Only it gets the port.
  frame.contentWindow.postMessage({ witty: 7 }, '*', [port2])

  return {
    /**
     * Asks the view something (back, control). `true` when it did it, `false` when it isn't the view's, and for
     * control 'refused' when it can't now. One that says nothing within a second didn't do it; a stop has 15
     * seconds, and is 'silent' then: the view may still be saving, so the person decides. A page that never spoke to the app is
     * asked nothing.
     */
    asks: (method, params) => new Promise((ok) => {
      if (!spoke) return ok(false)
      const id = ++last
      const stop = method === 'control' && params?.action === 'stop'
      const late = setTimeout(() => (waiting.delete(id), ok(stop ? 'silent' : false)), stop ? 15000 : 1000)
      waiting.set(id, (r) => (clearTimeout(late), ok(method === 'control' && r === 'refused' ? r : r === true)))
      port.postMessage({ jsonrpc: '2.0', id, method, ...(params && { params }) })
    }),
    /** Tells the view something happened. */
    tells: (method, params) => port.postMessage({ jsonrpc: '2.0', method, params }),
    end: () => port.close(),
  }
}
