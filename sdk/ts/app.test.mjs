// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Tests of the app's side of the bridge (witty-app), with a made-up view on the other end of the port.
// Run: node --test --test-force-exit sdk/ts/*.test.mjs

import assert from 'node:assert/strict'
import { test } from 'node:test'
import { ACTIONS, connect, takes } from '../../crates/witty-app/web/bridge.js'

const soon = () => new Promise((r) => setImmediate(() => setImmediate(() => setImmediate(r))))

/** An open view: `says` posts to the app, `heard` is what the app posted. */
function open(controls) {
  let port
  const heard = []
  const link = connect({ contentWindow: { postMessage: (_, __, [p]) => (port = p) } }, { state: { module: 'm', person: { id: '1', name: 'A' }, views: { v: {} } }, view: { name: 'v' }, theme: () => ({}), controls, note() {} })
  port.onmessage = ({ data }) => heard.push(data)
  return { link, heard, says: (m) => port.postMessage({ jsonrpc: '2.0', ...m }), close: () => (link.end(), port.close()) }
}

test('a view takes what its last list says, and nothing without one unless it is a player', () => {
  assert.ok(!takes(null, false, 'play') && ACTIONS.every((a) => takes(null, true, a)))
  assert.ok(takes(['play'], false, 'play') && !takes(['play'], true, 'pause') && !takes([], true, 'play'))
})

test('a list of controls replaces the last, and a wrong one is dropped', async () => {
  const lists = []
  const v = open((l) => lists.push(l))
  for (const actions of [['play', 'seek'], ['play', 'play'], ['rewind'], 'play', []]) v.says({ method: 'controls', params: { actions } })
  v.says({ id: 1, method: 'controls', params: { actions: ['next'] } })
  await new Promise((r) => setTimeout(r, 20))
  assert.deepEqual(lists, [['play', 'seek'], []])
  v.close()
})

test('a view that says nothing to stop for 15 seconds is silent, and one that never spoke may be closed', async (t) => {
  const v = open(() => {})
  assert.equal(await v.link.asks('control', { action: 'stop' }), false)
  v.says({ method: 'controls', params: { actions: [] } })
  await new Promise((r) => setTimeout(r, 20))
  t.mock.timers.enable({ apis: ['setTimeout'] })
  let said
  v.link.asks('control', { action: 'stop' }).then((a) => (said = a))
  t.mock.timers.tick(14999)
  await soon()
  assert.equal(said, undefined)
  t.mock.timers.tick(1)
  await soon()
  assert.equal(said, 'silent')
  const pause = v.link.asks('control', { action: 'pause' })
  t.mock.timers.tick(1000)
  assert.equal(await pause, false)
  t.mock.timers.reset()
  const refused = v.link.asks('control', { action: 'stop' })
  await new Promise((r) => setTimeout(r, 20))
  v.says({ id: v.heard.at(-1).id, result: 'refused' })
  assert.equal(await refused, 'refused')
  v.close()
})
