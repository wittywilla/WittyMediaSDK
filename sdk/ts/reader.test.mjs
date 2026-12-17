// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Tests of the reader kit and of the bridge's reader calls, with a fake host on the other end of the
// port. Run: node --test sdk/ts/

import assert from 'node:assert/strict'
import { test } from 'node:test'
import { connect, WittyError } from './bridge.js'
import { readerHost } from './reader.js'

/** A bridge connected to a fake host, which answers with `answer(method, params)` and keeps what it was asked. */
async function bridge(params, answer) {
  const asked = []
  const frame = {}
  const listeners = []
  globalThis.parent = frame
  globalThis.addEventListener = (type, f) => listeners.push(f)
  globalThis.removeEventListener = () => {}
  const { port1, port2 } = new MessageChannel()
  port2.onmessage = ({ data: m }) => {
    asked.push({ method: m.method, params: m.params })
    const done = (x) => port2.postMessage({ jsonrpc: '2.0', id: m.id, ...x })
    if (m.method === 'hello') return done({ result: { api: '7.0', module: 'm', view: 'v', person: { name: 'Sam', admin: false }, theme: { mode: 'dark', tokens: {} }, locale: 'en', ...(params && { params }) } })
    Promise.resolve()
      .then(() => answer(m.method, m.params ?? {}))
      .then((result) => done({ result }), (e) => done({ error: { code: -32000, message: e.message, data: e.problem } }))
  }
  const connecting = connect({ timeout: 1000 })
  for (const f of listeners) f({ source: frame, data: { witty: 7 }, ports: [port1] })
  const witty = await connecting
  return { witty, asked, close: () => (port1.close(), port2.close()) }
}

const problem = (code, status = 404) => Object.assign(new Error(code), { problem: { code, status, title: code } })
const ann = (id, more = {}) => ({ id, kind: 'highlight', chapter: 0, pos: 0, quote: '', prefix: '', suffix: '', color: '', note: '', created: 1, ...more })
const book = { title: 'A made-up novel', author: 'Nobody', year: null }

test('the bridge sends each reader call as the schema says', async () => {
  const { witty, asked, close } = await bridge({ item: 'item-11' }, () => ({}))
  const r = witty.reader
  await r.info()
  await r.page(3)
  await r.file()
  await r.chapter('text/one.xhtml')
  await r.search('lantern')
  await r.annotations.list()
  await r.annotations.add({ kind: 'bookmark', chapter: 1 })
  await r.annotations.update(4, { note: 'x' })
  await r.annotations.remove(4)
  await r.progress(1.5, 12)
  await r.define('fog')
  await r.settings.get()
  await r.settings.save({ font: 'serif' })
  await r.report('warn', 'x'.repeat(300), { stack: 'Failed to fetch', page: 3 })
  await r.report('info', 'fine')
  assert.deepEqual(asked.slice(1), [
    { method: 'reader.info', params: undefined },
    { method: 'reader.page', params: { n: 3 } },
    { method: 'reader.file', params: undefined },
    { method: 'reader.chapter', params: { path: 'text/one.xhtml' } },
    { method: 'reader.search', params: { q: 'lantern' } },
    { method: 'reader.annotations.list', params: undefined },
    { method: 'reader.annotations.add', params: { annotation: { kind: 'bookmark', chapter: 1 } } },
    { method: 'reader.annotations.update', params: { id: 4, patch: { note: 'x' } } },
    { method: 'reader.annotations.remove', params: { id: 4 } },
    { method: 'reader.progress', params: { position: 1.5, total: 12 } },
    { method: 'reader.define', params: { word: 'fog' } },
    { method: 'reader.settings.get', params: undefined },
    { method: 'reader.settings.save', params: { values: { font: 'serif' } } },
    { method: 'reader.report', params: { level: 'warn', message: 'x'.repeat(200), detail: { stack: 'Failed to fetch', page: '3' } } },
    { method: 'reader.report', params: { level: 'info', message: 'fine' } },
  ])
  // The bridge refuses what a host would, before it sends anything.
  const before = asked.length
  await assert.rejects(r.settings.save({ x: 'y'.repeat(16 * 1024) }), /16 KB/)
  assert.equal(asked.length, before)
  close()
})

test('a reader host has the shape of the old one, made from a comic', async () => {
  let pages = 0
  const { witty, asked, close } = await bridge({ item: 'item-9', format: 'cbz', reading: 'rtl', start: 2.5, key: 'item-9', book }, (method, p) => {
    if (method === 'reader.info') return { pages: 5 }
    if (method === 'reader.page') return { url: `http://h/api/reader/item-9/page/${p.n}?ticket=t${++pages}` }
    if (method === 'reader.settings.get') return { values: { theme: 'sepia' } }
    if (method === 'reader.define') throw problem('WM4017')
    return {}
  })
  let t = 1_000
  const host = await readerHost(witty, { now: () => t })
  assert.deepEqual([host.key, host.book, host.format, host.reading, host.start], ['item-9', book, 'cbz', 'rtl', 2.5])
  assert.equal(host.comic.pages, 5)
  assert.deepEqual([host.pdf, host.epub], [undefined, undefined])
  assert.equal(host.define, undefined, 'a host with no dictionary has no define')
  // An address is asked for once at a time and kept until it is nearly out.
  const [a, b] = await Promise.all([host.comic.pageUrl(1), host.comic.pageUrl(1)])
  assert.equal(a, b)
  assert.equal(pages, 1)
  t += 7 * 60 * 1000
  assert.equal(await host.comic.pageUrl(1), a)
  t += 2 * 60 * 1000
  assert.notEqual(await host.comic.pageUrl(1), a, 'it asks again before the address runs out')
  assert.equal(await host.comic.pageUrl(0), 'http://h/api/reader/item-9/page/0?ticket=t3')
  // The settings are there at once, and what is saved merges, one save after another.
  assert.deepEqual(host.settings.get('WittyComics'), { theme: 'sepia' })
  host.settings.save('WittyComics', { fit: 'width' })
  host.settings.save('WittyComics', { theme: 'dark' })
  assert.deepEqual(host.settings.get('anything'), { theme: 'dark', fit: 'width' }, 'shared, so the module isn\'t used')
  host.saveProgress(2.75, 5)
  host.toast('Page saved')
  host.report('error', 'a page could not be loaded', { page: '3' })
  host.close()
  await new Promise((r) => setTimeout(r, 50))
  const sent = asked.map((m) => m.method)
  assert.deepEqual(sent.filter((m) => m === 'reader.settings.save').length, 2)
  assert.deepEqual(asked.filter((m) => m.method === 'reader.settings.save').at(-1).params, { values: { theme: 'dark', fit: 'width' } })
  for (const m of ['reader.progress', 'notify', 'reader.report', 'close']) assert.ok(sent.includes(m), m)
  assert.deepEqual(asked.find((m) => m.method === 'reader.progress').params, { position: 2.75, total: 5 })
  close()
})

test('a reader host for a PDF holds the address of its file', async () => {
  const { witty, close } = await bridge({ item: 'item-10', format: 'pdf', start: 0, key: 'k', book: { title: 'T' } }, (method) =>
    method === 'reader.file' ? { url: 'http://h/api/reader/item-10/file?ticket=t', size: 605 } : method === 'reader.define' ? { definitions: [{ word: 'a' }] } : {},
  )
  const host = await readerHost(witty)
  assert.deepEqual(host.pdf, { url: 'http://h/api/reader/item-10/file?ticket=t' })
  assert.equal(host.reading, undefined)
  assert.equal(host.comic, undefined)
  assert.deepEqual(await host.define('a'), [{ word: 'a' }], 'a host with a dictionary has define')
  close()
})

test('a reader host for an EPUB reads chapters by fetch, and asks again when an address ran out', async () => {
  const fetched = []
  let n = 0
  const { witty, close } = await bridge({ item: 'item-11', format: 'epub', start: 1, key: 'k', book }, (method, p) => {
    if (method === 'reader.info') return { spine: ['a.xhtml', 'b.xhtml'], toc: [{ title: 'A', href: 'a.xhtml' }], words: [10, 20] }
    if (method === 'reader.chapter') return { url: `http://h/chapter?path=${p.path}&ticket=t${++n}` }
    if (method === 'reader.search') return { hits: [{ chapter: 1, snippet: 's', quote: 'q', prefix: 'p' }] }
    if (method === 'reader.annotations.list') return { annotations: [ann(1), ann(2)] }
    if (method === 'reader.annotations.add') return { annotation: ann(3, p.annotation) }
    return {}
  })
  const fetchIt = async (url) => {
    fetched.push(url)
    // The first address of b.xhtml has run out.
    return url.endsWith('t2') ? { ok: false, status: 404 } : { ok: true, status: 200, text: async () => `<p>${url}</p>` }
  }
  const host = await readerHost(witty, { fetch: fetchIt })
  assert.deepEqual(host.epub.info, { spine: ['a.xhtml', 'b.xhtml'], toc: [{ title: 'A', href: 'a.xhtml' }], words: [10, 20] })
  assert.equal(await host.epub.chapterHtml('a.xhtml'), '<p>http://h/chapter?path=a.xhtml&ticket=t1</p>')
  assert.equal(await host.epub.chapterHtml('b.xhtml'), '<p>http://h/chapter?path=b.xhtml&ticket=t3</p>', 'asked again, once')
  assert.deepEqual(fetched.length, 3)
  assert.equal(await host.epub.chapterUrl('a.xhtml'), 'http://h/chapter?path=a.xhtml&ticket=t1', 'kept')
  assert.deepEqual(await host.epub.search('q'), [{ chapter: 1, snippet: 's', quote: 'q', prefix: 'p' }])
  // Annotations are what WittyInk's were: whole ones back, the host's id and time never sent.
  assert.deepEqual((await host.annotations.list()).map((a) => a.id), [1, 2])
  const added = await host.annotations.add({ id: 99, created: 5, kind: 'highlight', quote: 'q' })
  assert.deepEqual([added.id, added.kind, added.quote], [3, 'highlight', 'q'])
  await host.annotations.update(added, { note: 'n', id: 7, kind: 'ink', created: 9 })
  await host.annotations.remove(added)
  close()
  // A chapter that stays gone is an error, not a loop.
  const gone = await bridge({ item: 'item-11', format: 'epub', start: 0, key: 'k', book }, (m) => (m === 'reader.info' ? { spine: ['a'] } : m === 'reader.chapter' ? { url: 'http://h/x' } : {}))
  const h2 = await readerHost(gone.witty, { fetch: async () => ({ ok: false, status: 404 }) })
  await assert.rejects(h2.epub.chapterHtml('a'), /HTTP 404/)
  gone.close()
})

test('a view that was not opened for a book has no reader host', async () => {
  const { witty, close } = await bridge({ library: '12' }, () => ({}))
  await assert.rejects(readerHost(witty), /not opened for a book/)
  close()
  const none = await bridge(undefined, () => ({}))
  await assert.rejects(readerHost(none.witty), /not opened for a book/)
  none.close()
  // A refusal of the host reaches the caller as a WittyError with its code.
  const refused = await bridge({ item: 'x', format: 'cbz', start: 0, key: 'k', book }, () => { throw problem('WM4015', 403) })
  await assert.rejects(readerHost(refused.witty), (e) => e instanceof WittyError && e.problem.code === 'WM4015')
  refused.close()
})
