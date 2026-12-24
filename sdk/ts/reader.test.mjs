// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Tests of the reader kit and of the bridge's reader calls, with a fake host on the other end of the
// port. Run: node --test --test-force-exit sdk/ts/*.test.mjs

import assert from 'node:assert/strict'
import { test } from 'node:test'
import { connect, WittyError } from './bridge.js'
import { SAVE_AFTER, readerHost } from './reader.js'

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
    if (m.method === 'hello') return done({ result: { api: '7.0', module: 'm', view: 'v', person: { name: 'Sam', admin: false }, device: 'phone', theme: { mode: 'dark', tokens: {} }, locale: 'en', ...(params && { params }) } })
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
const book = { title: 'A made-up novel', author: 'Nobody', year: null }

test('the bridge sends each reader call as the schema says', async () => {
  const { witty, asked, close } = await bridge({ item: '11' }, () => ({}))
  const r = witty.reader
  await r.info()
  await r.page(3)
  await r.words(3)
  await r.file()
  await r.chapter('text/one.xhtml')
  await r.search('lantern')
  await r.progress(1.5, 12)
  await r.report('warn', 'x'.repeat(300), { stack: 'Failed to fetch', page: 3 })
  await r.report('info', 'fine')
  assert.deepEqual(asked.slice(1), [
    { method: 'reader.info', params: undefined },
    { method: 'reader.page', params: { n: 3 } },
    { method: 'reader.words', params: { n: 3 } },
    { method: 'reader.file', params: undefined },
    { method: 'reader.chapter', params: { path: 'text/one.xhtml' } },
    { method: 'reader.search', params: { q: 'lantern' } },
    { method: 'reader.progress', params: { position: 1.5, total: 12 } },
    { method: 'reader.report', params: { level: 'warn', message: 'x'.repeat(200), detail: { stack: 'Failed to fetch', page: '3' } } },
    { method: 'reader.report', params: { level: 'info', message: 'fine' } },
  ])
  assert.deepEqual(Object.keys(r), ['info', 'page', 'file', 'chapter', 'search', 'words', 'progress', 'report'], 'the rest is the module\'s routes')
  close()
})

test('a reader host for a book of pictures', async () => {
  let pages = 0
  const { witty, asked, close } = await bridge({ item: '9', format: 'cbz', reading: 'rtl', start: 2.5, key: '9', book }, (method, p) => {
    if (method === 'reader.info') return { pages: 5 }
    if (method === 'reader.page') return { url: `http://h/api/reader/9/page/${p.n}?ticket=t${++pages}` }
    return {}
  })
  let t = 1_000
  const timers = new Map()
  const env = { now: () => t, setTimeout: (f, ms) => (timers.set(timers.size + 1, { f, ms }), timers.size), clearTimeout: (id) => timers.has(id) && (timers.get(id).f = null) }
  const host = await readerHost(witty, env)
  assert.deepEqual([host.key, host.book, host.format, host.reading, host.start], ['9', book, 'cbz', 'rtl', 2.5])
  assert.equal(host.comic.pages, 5)
  assert.deepEqual([host.pdf, host.epub], [undefined, undefined])
  // An address is asked for once at a time and kept until it is nearly out.
  const [a, b] = await Promise.all([host.comic.pageUrl(1), host.comic.pageUrl(1)])
  assert.equal(a, b)
  assert.equal(pages, 1)
  t += 7 * 60 * 1000
  assert.equal(await host.comic.pageUrl(1), a)
  t += 2 * 60 * 1000
  assert.notEqual(await host.comic.pageUrl(1), a, 'it asks again before the address runs out')
  assert.equal(await host.comic.pageUrl(0), 'http://h/api/reader/9/page/0?ticket=t3')
  // The place is saved once, a moment after the last turn.
  const saved = () => asked.filter((m) => m.method === 'reader.progress').map((m) => m.params)
  host.saveProgress(2.5, 5)
  host.saveProgress(2.75, 5)
  const live = [...timers.values()].filter((x) => x.f)
  assert.deepEqual(live.map((x) => x.ms), [SAVE_AFTER])
  live[0].f()
  await new Promise((r) => setTimeout(r, 20))
  assert.deepEqual(saved(), [{ position: 2.75, total: 5 }])
  host.saveProgress(4, 5)
  host.toast('Page saved')
  host.report('error', 'a page could not be loaded', { page: '3' })
  host.close()
  await new Promise((r) => setTimeout(r, 50))
  const sent = asked.map((m) => m.method)
  for (const m of ['reader.progress', 'notify', 'reader.report', 'close']) assert.ok(sent.includes(m), m)
  assert.deepEqual(saved(), [{ position: 2.75, total: 5 }, { position: 4, total: 5 }], 'closing the book saves a place that waits')
  assert.ok(sent.lastIndexOf('reader.progress') < sent.indexOf('close'))
  close()
})

test('a reader host for a PDF holds the address of its file', async () => {
  const { witty, close } = await bridge({ item: '10', format: 'pdf', start: 0, key: 'k', book: { title: 'T' } }, (method) =>
    method === 'reader.file' ? { url: 'http://h/api/reader/10/file?ticket=t', size: 605 } : {},
  )
  const host = await readerHost(witty)
  assert.deepEqual(host.pdf, { url: 'http://h/api/reader/10/file?ticket=t' })
  assert.equal(host.reading, undefined)
  assert.equal(host.comic, undefined)
  close()
})

test('a book of chapters is read by fetch, and asks again when an address ran out', async () => {
  const fetched = []
  let n = 0
  const { witty, close } = await bridge({ item: '11', format: 'fb2', start: 1, key: 'k', book }, (method, p) => {
    if (method === 'reader.info') return { spine: ['a.xhtml', 'b.xhtml'], toc: [{ title: 'A', href: 'a.xhtml' }], words: [10, 20], language: 'en' }
    if (method === 'reader.chapter') return { url: `http://h/chapter?path=${p.path}&ticket=t${++n}` }
    if (method === 'reader.search') return { hits: [{ chapter: 1, snippet: 's', quote: 'q', prefix: 'p' }] }
    return {}
  })
  const fetchIt = async (url) => {
    fetched.push(url)
    // The first address of b.xhtml has run out.
    return url.endsWith('t2') ? { ok: false, status: 404 } : { ok: true, status: 200, text: async () => `<p>${url}</p>` }
  }
  const host = await readerHost(witty, { fetch: fetchIt })
  assert.deepEqual(host.epub.info, { spine: ['a.xhtml', 'b.xhtml'], toc: [{ title: 'A', href: 'a.xhtml' }], words: [10, 20], language: 'en' }, 'whatever its format is called')
  assert.equal(await host.epub.chapterHtml('a.xhtml'), '<p>http://h/chapter?path=a.xhtml&ticket=t1</p>')
  assert.equal(await host.epub.chapterHtml('b.xhtml'), '<p>http://h/chapter?path=b.xhtml&ticket=t3</p>', 'asked again, once')
  assert.deepEqual(fetched.length, 3)
  assert.equal(await host.epub.chapterUrl('a.xhtml'), 'http://h/chapter?path=a.xhtml&ticket=t1', 'kept')
  assert.deepEqual(await host.epub.search('q'), [{ chapter: 1, snippet: 's', quote: 'q', prefix: 'p' }])
  close()
  // A chapter that stays gone is an error, not a loop.
  const gone = await bridge({ item: '11', format: 'epub', start: 0, key: 'k', book }, (m) => (m === 'reader.info' ? { spine: ['a'] } : m === 'reader.chapter' ? { url: 'http://h/x' } : {}))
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

test('a book that can\'t be read says why', async () => {
  const p = { code: 'WM4030', status: 422, title: 'It is damaged', fix: 'Replace the file.' }
  const { witty, close } = await bridge({ item: '9', format: 'djvu', start: 0, key: 'k', book }, () => { throw Object.assign(new Error('It is damaged'), { problem: p }) })
  const host = await readerHost(witty)
  assert.equal(host.failure.code, 'WM4030')
  assert.equal(host.failure.fix, 'Replace the file.')
  assert.deepEqual([host.comic, host.pdf, host.epub], [undefined, undefined, undefined])
  assert.equal(host.book.title, book.title, 'what it knows is there')
  close()
})
