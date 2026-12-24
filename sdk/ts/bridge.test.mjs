// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Tests of the bridge's calls and events, with a fake host on the other end of the port.
// Run: node --test --test-force-exit sdk/ts/*.test.mjs

import assert from 'node:assert/strict'
import { test } from 'node:test'
import { applyTokens, connect, tileAddress, WittyError } from './bridge.js'

const TOKENS = { surface: '#111', surfaceRaised: '#222', text: '#eee', textMuted: '#999', accent: '#38f', onAccent: '#fff', border: '#333', field: '#181818', danger: '#e55', focus: '#8cf', radius: 8, font: 'system-ui' }

/** A bridge connected to a fake host that answers with `answer(method, params)` and keeps what it was asked. */
async function bridge(answer = () => ({}), device = 'phone') {
  const asked = []
  const frame = {}
  const listeners = []
  const keys = []
  const style = new Map()
  globalThis.parent = frame
  globalThis.addEventListener = (type, f) => (type === 'keydown' ? keys : listeners).push(f)
  globalThis.removeEventListener = () => {}
  const page = new Map()
  globalThis.document = {
    documentElement: { style: { setProperty: (k, v) => style.set(k, v), removeProperty: (k) => style.delete(k) }, setAttribute: (k, v) => page.set(k, v) },
  }
  const { port1, port2 } = new MessageChannel()
  const toHost = []
  port2.onmessage = ({ data: m }) => {
    if (m.method === undefined) return toHost.push(m)
    asked.push({ method: m.method, params: m.params })
    const done = (x) => port2.postMessage({ jsonrpc: '2.0', id: m.id, ...x })
    if (m.method === 'hello') return done({ result: { api: '7.0', module: 'm', view: 'v', person: { id: '2', name: 'Sam', profile: 'Sam', admin: false }, device, can: ['share'], theme: { mode: 'dark', tokens: TOKENS }, locale: 'en' } })
    Promise.resolve()
      .then(() => answer(m.method, m.params ?? {}))
      .then((result) => done({ result }), (e) => done({ error: { code: -32000, message: e.message, data: e.problem } }))
  }
  const connecting = connect({ timeout: 1000 })
  for (const f of listeners) f({ source: frame, data: { witty: 7 }, ports: [port1] })
  const witty = await connecting
  const tell = (m) => port2.postMessage({ jsonrpc: '2.0', ...m })
  const answers = async (n) => {
    while (toHost.length < n) await new Promise((r) => setTimeout(r, 5))
    return toHost
  }
  /** A key pressed on a node; `used` is a view that prevents its default. */
  const press = async (key, node, used = false) => {
    keys.forEach((f) => f({ key, defaultPrevented: used, composedPath: () => [node] }))
    await new Promise((r) => setTimeout(r, 20))
  }
  return { witty, asked, press, tell, style, page, answers, close: () => (port1.close(), port2.close()) }
}

test('a world’s values are CSS variables when they are plain, and go with the look they came with', async () => {
  const b = await bridge()
  const values = { rows: 7, clock: 'left', bad: 'red; } body { display: none', 'no name': 1 }
  b.tell({ method: 'theme.changed', params: { mode: 'dark', tokens: TOKENS, values } })
  await new Promise((r) => setTimeout(r, 20))
  assert.equal(b.style.get('--v-rows'), '7')
  assert.equal(b.style.get('--v-clock'), 'left')
  assert.deepEqual([b.style.has('--v-bad'), b.style.has('--v-no name')], [false, false])
  b.tell({ method: 'theme.changed', params: { mode: 'dark', tokens: TOKENS } })
  await new Promise((r) => setTimeout(r, 20))
  assert.deepEqual([b.style.has('--v-rows'), b.style.has('--v-clock')], [false, false])
  b.close()
})

test('the theme tokens are CSS variables in kebab-case, on hello and on theme.changed', async () => {
  const b = await bridge()
  assert.equal(b.style.get('--surface-raised'), '#222')
  assert.equal(b.style.get('--on-accent'), '#fff')
  assert.equal(b.style.get('--text-muted'), '#999')
  assert.equal(b.style.get('--radius'), '8px')
  assert.equal(b.style.get('--font'), 'system-ui')
  assert.equal(b.style.get('--heading-end'), '0px')
  assert.equal(b.style.get('--control-radius'), '8px', 'the tokens’ own, as the look says no other')
  assert.equal(b.style.get('--heading-font'), 'system-ui', 'the tokens’ own, as the look says no other')
  // The 12 tokens, the look's heading-end, control-radius and heading-font, and color-scheme.
  assert.equal(b.style.size, 16)
  assert.deepEqual([b.page.get('data-mode'), b.style.get('color-scheme')], ['dark', 'dark'])
  b.tell({ method: 'theme.changed', params: { mode: 'light', tokens: { ...TOKENS, surface: '#fff', radius: 12 } } })
  await new Promise((r) => setTimeout(r, 20))
  assert.equal(b.style.get('--surface'), '#fff')
  assert.equal(b.style.get('--radius'), '12px')
  assert.deepEqual([b.page.get('data-mode'), b.style.get('color-scheme')], ['light', 'light'])
  assert.equal(b.witty.hello.person.id, '2')
  b.close()
  const own = new Map()
  applyTokens({ onAccent: 'red' }, { setProperty: (k, v) => own.set(k, v) })
  assert.deepEqual([...own], [['--on-accent', 'red']])
  applyTokens(undefined, { setProperty: () => assert.fail() })
})

test('a WittyError carries the whole problem', async () => {
  const b = await bridge(() => Promise.reject(Object.assign(new Error('Full'), { problem: { status: 413, code: 'WM4021', title: 'Full', detail: 'd', fix: 'f' } })))
  const e = await b.witty.storage.set('a', 1).catch((e) => e)
  assert.ok(e instanceof WittyError)
  assert.deepEqual(e.problem, { status: 413, code: 'WM4021', title: 'Full', detail: 'd', fix: 'f' })
  b.close()
})

test('save takes text, an ArrayBuffer or a Blob, and at most 64 MB', async () => {
  const b = await bridge((m) => (m === 'save' ? { saved: true } : {}))
  assert.deepEqual(await b.witty.save({ name: 'a.csv', type: 'text/csv', data: 'a,b' }), { saved: true })
  const bytes = new Uint8Array([1, 2, 3]).buffer
  await b.witty.save({ name: 'a.bin', type: 'application/octet-stream', data: bytes })
  assert.equal(bytes.byteLength, 0, 'it is transferred')
  await b.witty.save({ name: 'a.bin', type: 'application/octet-stream', data: new Blob([new Uint8Array(5)]) })
  const sent = b.asked.filter((a) => a.method === 'save')
  assert.equal(sent.length, 3)
  assert.equal(sent[1].params.data.byteLength, 3)
  assert.ok(sent[2].params.data instanceof Blob)
  const refused = (data) => b.witty.save({ name: 'x', type: 'a/b', data }).then(() => 'taken', (e) => e.message)
  assert.match(await refused(new ArrayBuffer(64 * 1024 * 1024 + 1)), /64 MB/)
  assert.match(await refused('x'.repeat(64 * 1024 * 1024 + 1)), /64 MB/)
  assert.match(await refused('é'.repeat(32 * 1024 * 1024 + 1)), /64 MB/, 'in bytes of UTF-8')
  assert.match(await refused(5), /text, an ArrayBuffer or a Blob/)
  assert.match(await refused(undefined), /text, an ArrayBuffer or a Blob/)
  assert.equal(await refused(new ArrayBuffer(64 * 1024 * 1024)), 'taken')
  b.close()
})

test('save names a route of the module’s own, which the host streams', async () => {
  const b = await bridge((m) => (m === 'save' ? { saved: true } : {}))
  const file = { name: 'game.state', type: 'application/octet-stream', operationId: 'exportState', path: { id: '3', slot: 2 }, query: { raw: true } }
  assert.deepEqual(await b.witty.save(file), { saved: true })
  await b.witty.save({ name: 'all.json', type: 'application/json', operationId: 'exportAll' })
  assert.deepEqual(b.asked.filter((a) => a.method === 'save').map((a) => a.params), [file, { name: 'all.json', type: 'application/json', operationId: 'exportAll' }])
  const refused = (more) => b.witty.save({ name: 'x', type: 'a/b', ...more }).then(() => 'taken', (e) => e.message)
  assert.match(await refused({ operationId: 'exportAll', data: 'x' }), /not both/)
  assert.match(await refused({ data: 'x', query: { a: 1 } }), /go with operationId/)
  b.close()
})

test('storage asks by key, and keeps its limits before it asks', async () => {
  const kept = new Map()
  const b = await bridge((m, p) => {
    if (m === 'storage.get') return kept.has(p.key) ? { value: kept.get(p.key) } : {}
    if (m === 'storage.set') return kept.set(p.key, p.value) && {}
    if (m === 'storage.remove') return kept.delete(p.key) && {}
    if (m === 'storage.keys') return { keys: [...kept.keys()] }
  })
  const s = b.witty.storage
  assert.equal(await s.get('a'), undefined)
  await s.set('a', { n: [1, 2] })
  await s.set('b', null)
  assert.deepEqual(await s.get('a'), { n: [1, 2] })
  assert.equal(await s.get('b'), null)
  assert.deepEqual(await s.keys(), ['a', 'b'])
  await s.remove('a')
  assert.deepEqual(await s.keys(), ['b'])
  const before = b.asked.length
  assert.match(await s.set('big', 'x'.repeat(64 * 1024)).then(() => 'taken', (e) => e.message), /64 KB/)
  assert.equal(b.asked.length, before, 'nothing was sent')
  b.close()
})

test('navigate takes exactly one of view and page, and small params', async () => {
  const b = await bridge()
  const w = b.witty
  const no = (p) => p.then(() => 'taken', (e) => e.message)
  await w.navigate({ view: 'detail', params: { id: '4', n: 2, on: true } })
  await w.navigate({ page: 'home' })
  assert.match(await no(w.navigate({})), /exactly one/)
  assert.match(await no(w.navigate({ view: 'a', page: 'b' })), /exactly one/)
  assert.match(await no(w.navigate({ item: 'a' })), /exactly one/)
  assert.match(await no(w.navigate({ view: 'a', params: { x: [1] } })), /text, numbers/)
  assert.match(await no(w.navigate({ view: 'a', params: { x: 'y'.repeat(4096) } })), /4 KB/)
  assert.match(await no(w.navigate({ view: 'a', params: [1] })), /object/)
  assert.deepEqual(b.asked.filter((a) => a.method === 'navigate').map((a) => Object.keys(a.params)), [['view', 'params'], ['page']])
  b.close()
})

test('play and cast', async () => {
  const b = await bridge((m) => (m === 'cast' ? { device: { id: 'tv', name: 'TV' } } : {}))
  const w = b.witty
  const no = (p) => p.then(() => 'taken', (e) => e.message)
  await w.play({ item: '1', at: 30, mini: true })
  await w.play({ stream: 'https://example.com/live.m3u8' })
  await w.play({ key: 'station/7' })
  await w.play({ stream: 'https://example.com/a', title: 'A', live: true })
  assert.match(await no(w.play({ item: 'a', key: 'b' })), /exactly one/)
  assert.match(await no(w.play({ key: 'a', title: 'b' })), /for a stream/)
  assert.match(await no(w.play({})), /exactly one/)
  assert.match(await no(w.play({ item: 'a', stream: 'b' })), /exactly one/)
  assert.deepEqual(b.asked.filter((a) => a.method === 'play').map((a) => a.params), [{ item: '1', at: 30, mini: true }, { stream: 'https://example.com/live.m3u8' }, { key: 'station/7' }, { stream: 'https://example.com/a', title: 'A', live: true }])
  assert.deepEqual(await w.cast({ item: '1' }), { device: { id: 'tv', name: 'TV' } })
  await w.cast()
  assert.match(await no(w.cast({ item: 'a', view: 'b' })), /not both/)
  assert.match(await no(w.cast({ view: 'b', params: { a: null } })), /text, numbers/)
  b.close()
})

test('person settings are asked for and saved, and a change is heard', async () => {
  const b = await bridge((m, p) => (m === 'settings.get' ? { values: { a: 1 } } : m === 'settings.save' ? { values: p.values } : {}))
  assert.deepEqual(await b.witty.settings.get(), { values: { a: 1 } })
  assert.deepEqual(await b.witty.settings.save({ a: 2 }), { values: { a: 2 } })
  const heard = []
  const off = b.witty.on('settings', (v) => heard.push(v))
  b.tell({ method: 'settings', params: { values: { a: 3 } } })
  await new Promise((r) => setTimeout(r, 20))
  off()
  b.tell({ method: 'settings', params: { values: { a: 4 } } })
  await new Promise((r) => setTimeout(r, 20))
  assert.deepEqual(heard, [{ values: { a: 3 } }])
  b.close()
})

test('back and control are asked of the view, which says whether it handled them', async () => {
  const b = await bridge()
  assert.equal((await (async () => { b.tell({ id: 1, method: 'back' }); return b.answers(1) })())[0].result, false, 'no listener, not handled')
  const seen = []
  b.witty.on('back', () => false)
  b.witty.on('back', async () => true)
  b.witty.on('control', (c) => (seen.push(c), c.action === 'seek'))
  b.tell({ id: 2, method: 'back' })
  b.tell({ id: 3, method: 'control', params: { action: 'seek', value: 30 } })
  b.tell({ id: 4, method: 'control', params: { action: 'pause' } })
  const got = await b.answers(4)
  const result = (id) => got.find((m) => m.id === id).result
  assert.deepEqual([result(2), result(3), result(4)], [true, true, false])
  assert.deepEqual(seen, [{ action: 'seek', value: 30 }, { action: 'pause' }])
  b.witty.on('control', () => { throw new Error('broken') })
  b.tell({ id: 5, method: 'control', params: { action: 'stop' } })
  assert.equal((await b.answers(5)).find((m) => m.id === 5).result, false, 'a listener that throws did not handle it')
  b.witty.on('control', async () => true)
  b.witty.on('control', async (c) => (c.action === 'stop' ? 'refused' : false))
  b.witty.on('back', () => 'refused')
  b.tell({ id: 6, method: 'control', params: { action: 'stop' } })
  b.tell({ id: 7, method: 'back' })
  const last = await b.answers(7)
  assert.equal(last.find((m) => m.id === 6).result, 'refused', 'it stays open while one of them still saves')
  assert.equal(last.find((m) => m.id === 7).result, true, 'back is handled or not')
  b.close()
})

test('controls says what the view takes, and the buttons of the system follow it', async () => {
  const set = new Map()
  Object.defineProperty(globalThis, 'navigator', { configurable: true, value: { mediaSession: { setActionHandler: (n, f) => { if (n === 'seekto') throw new TypeError('unknown'); set.set(n, f) } } } })
  const b = await bridge()
  const seen = []
  b.witty.on('control', (c) => (seen.push(c), true))
  b.witty.controls(['pause', 'skip', 'seek'])
  assert.deepEqual([...set.keys()], ['pause', 'seekforward', 'seekbackward'], 'and one the browser lacks is left out')
  set.get('pause')({})
  set.get('seekbackward')({ seekOffset: 5 })
  await new Promise((r) => setTimeout(r, 20))
  assert.deepEqual(seen, [{ action: 'pause' }, { action: 'skip', value: -5 }])
  b.witty.controls([])
  assert.deepEqual([...set.values()], [null, null, null])
  for (const bad of [undefined, 'play', ['play', 'play'], ['rewind']]) assert.throws(() => b.witty.controls(bad), WittyError)
  await new Promise((r) => setTimeout(r, 20))
  assert.deepEqual(b.asked.filter((m) => m.method === 'controls').map((m) => m.params.actions), [['pause', 'skip', 'seek'], []])
  b.close()
})

test('call answers an ArrayBuffer as it is given', async () => {
  const b = await bridge(() => new Uint8Array([137, 80, 78, 71]).buffer)
  const got = await b.witty.call('logo')
  assert.ok(got instanceof ArrayBuffer && got.byteLength === 4)
  b.close()
})

test('hello says what the view runs on, and pickImage asks the host for a logo', async () => {
  const answers = [{ ref: 'logo-1' }, { none: true }, null]
  const b = await bridge((m) => (m === 'pickImage' ? answers.shift() : {}))
  const w = b.witty
  assert.equal(w.hello.device, 'phone')
  assert.deepEqual([w.can('share'), w.can('cast')], [true, false])
  assert.deepEqual(await w.pickImage({ kind: 'logo', query: 'sample' }), { ref: 'logo-1' })
  assert.deepEqual(await w.pickImage({ kind: 'logo' }), { none: true })
  assert.equal(await w.pickImage({ kind: 'logo' }), null, 'cancelled')
  assert.deepEqual(b.asked.filter((a) => a.method === 'pickImage').map((a) => a.params), [{ kind: 'logo', query: 'sample' }, { kind: 'logo' }, { kind: 'logo' }])
  b.close()
})

test('a view that is open already hears the params it is opened with again', async () => {
  const b = await bridge()
  const heard = []
  b.witty.on('params', (p) => heard.push(p))
  b.tell({ method: 'params', params: { params: { id: '5' } } })
  await new Promise((r) => setTimeout(r, 20))
  assert.deepEqual(heard, [{ id: '5' }])
  assert.deepEqual(b.witty.params, { id: '5' })
  b.close()
})

test('share takes an item or items, and cast one thing', async () => {
  const no = (p) => p.then(() => 'it went', (e) => e.message)
  const b = await bridge((m) => (m === 'share' ? { result: 'cancelled' } : {}))
  const w = b.witty
  assert.deepEqual(await w.share({ items: ['1', '2', '1'], title: 'Album' }), { result: 'cancelled' })
  assert.deepEqual(b.asked.at(-1).params, { items: ['1', '2'], title: 'Album' })
  assert.match(await no(w.share({})), /exactly one/)
  assert.match(await no(w.share({ item: '1', items: ['2'] })), /exactly one/)
  assert.match(await no(w.share({ items: [] })), /1 to 500/)
  assert.match(await no(w.cast({ item: 'a', key: 'b' })), /not both/)
  b.close()
})

test('a tile has its address, spread over the names', () => {
  const t = 'https://{s:a,b}.tiles.example.org/{z}/{x}/{y}.png'
  assert.equal(tileAddress(t, { z: 3, x: 1, y: 2 }), 'https://b.tiles.example.org/3/1/2.png')
  assert.equal(tileAddress(t, { z: 3, x: 2, y: 2 }), 'https://a.tiles.example.org/3/2/2.png')
})

test('on a television an arrow with nothing left to do goes back to the app', async () => {
  const node = (more = {}) => ({ nodeType: 1, matches: () => false, scrollTop: 0, clientHeight: 100, scrollHeight: 100, scrollLeft: 0, clientWidth: 100, scrollWidth: 100, ...more })
  globalThis.getComputedStyle = () => ({ overflowX: 'auto', overflowY: 'auto', direction: 'ltr' })
  const tv = await bridge(undefined, 'tv')
  const handed = () => tv.asked.filter((a) => a.method === 'key').map((a) => a.params.key)
  await tv.press('ArrowUp', node(), true)
  await tv.press('ArrowLeft', node({ matches: () => true }))
  await tv.press('ArrowDown', node({ parentNode: node({ scrollHeight: 300 }) }))
  assert.deepEqual(handed(), [], 'used by the view, by a field, or by what still scrolls')
  await tv.press('ArrowUp', node({ parentNode: node({ scrollHeight: 300 }) }))
  await tv.press('ArrowDown', node({ parentNode: node({ scrollHeight: 300, scrollTop: 200 }) }))
  await tv.press('ArrowLeft', node())
  assert.deepEqual(handed(), ['ArrowUp', 'ArrowDown', 'ArrowLeft'])
  tv.close()
  const phone = await bridge()
  await phone.press('ArrowUp', node())
  await phone.press('Escape', node())
  assert.deepEqual(phone.asked.filter((a) => a.method === 'key').map((a) => a.params.key), ['Escape'])
  phone.close()
})
