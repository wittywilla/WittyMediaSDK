// Which frames get the controllers, with `pads.js` run in made-up windows. Run by a test in `src/pads.rs`.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'

const script = readFileSync(process.argv[2], 'utf8').replace('{KEY}', 'k3y')
const PAD = { id: 'Pad', index: 0, axes: [0, 0, 0, 0], buttons: [1], rumbles: true }

/** A window at an address. `frame` is the element it is in, as `{ allow, src, srcdoc }`, in the window `parent`. */
function open(at, { parent, frame, sandboxed = false, policy } = {}) {
  const location = new URL(at)
  const listeners = []
  const frames = []
  const w = { location, origin: sandboxed ? 'null' : location.origin, heard: [], said: [], frames }
  w.parent = parent ?? w
  w.addEventListener = (type, run) => listeners.push([type, run])
  w.dispatchEvent = (e) => {
    let stopped = false
    e.stopImmediatePropagation = () => (stopped = true)
    for (const [type, run] of listeners) if (type === e.type && !stopped) run(e)
  }
  w.postMessage = (data, _, ports = []) => w.dispatchEvent({ type: 'message', data, ports, origin: w.from.origin, source: w.from })
  if (!parent) w.ipc = { postMessage: (text) => w.said.push(text) }
  if (frame) {
    const attributes = Object.fromEntries(Object.entries(frame).filter(([, v]) => v !== undefined))
    parent.frames.push({
      contentWindow: w, isConnected: true, getAttribute: (n) => attributes[n] ?? null, hasAttribute: (n) => n in attributes,
    })
    parent.from = w
  }
  class MessageChannel {
    constructor() {
      const port = () => ({ postMessage(data) { this.other.onmessage?.({ data }) } })
      Object.assign(this, { port1: port(), port2: port() })
      this.port1.other = this.port2
      this.port2.other = this.port1
    }
  }
  w.navigator = {
    getGamepads() {
      if (policy === 'denied') throw new DOMException('no', 'SecurityError')
      return []
    },
  }
  const document = { baseURI: at, visibilityState: 'visible', querySelectorAll: () => frames }
  new Function('window', 'navigator', 'document', 'location', 'MessageChannel', script)(w, w.navigator, document, location, MessageChannel)
  // The document's own scripts come after, and hear what the window hears.
  w.addEventListener('message', (e) => w.heard.push(e.data))
  return w
}

const HOST = 'https://server.example/view'
const ELSEWHERE = 'https://other.example/x'
const gets = (at, options) => {
  const page = open(HOST)
  const w = open(at, { ...options, parent: page })
  page.__wittyPads([PAD])
  assert.deepEqual([page.heard, w.heard], [[], []], 'no script of a page sees it go by')
  assert.equal(page.navigator.getGamepads()[0].id, 'Pad')
  try {
    return w.navigator.getGamepads()[0]?.id === 'Pad'
  } catch {
    return false
  }
}

// A module's view: sandboxed, so of no origin.
const view = { sandboxed: true }
assert(gets('https://server.example/m/', { ...view, frame: { allow: 'fullscreen *; gamepad *', src: '/m/' } }))
assert(gets('https://server.example/m/', { ...view, frame: { allow: 'gamepad', src: '/m/' } }))
assert(!gets('https://server.example/m/', { ...view, frame: { allow: 'fullscreen', src: '/m/' } }), 'it did not ask')
assert(!gets('https://server.example/m/', { ...view, frame: { src: '/m/' } }))
assert(!gets(ELSEWHERE, { ...view, frame: { allow: 'gamepad', src: '/m/' } }), 'it went elsewhere')
assert(!gets('https://server.example/m/', { ...view, frame: { allow: "gamepad 'none'", src: '/m/' } }))

// Other frames.
assert(gets('https://server.example/a', { frame: { src: '/a' } }), 'the page’s own origin')
assert(!gets(ELSEWHERE, { frame: { src: ELSEWHERE } }), 'another origin')
assert(!gets(ELSEWHERE, { frame: { src: ELSEWHERE, allow: "gamepad 'self'; fullscreen" } }))
assert(gets(ELSEWHERE, { frame: { src: ELSEWHERE, allow: 'gamepad https://other.example' } }))
assert(!gets(ELSEWHERE, { frame: { src: ELSEWHERE, allow: 'gamepad https://third.example' } }))
assert(!gets('https://server.example/a', { policy: 'denied', frame: { src: '/a', allow: 'gamepad *' } }), 'the browser says no')

// One that asks by itself, without the key, gets nothing.
{
  const page = open(HOST)
  const w = open(ELSEWHERE, { parent: page, frame: { src: ELSEWHERE } })
  let got = 0
  page.from = w
  page.postMessage({ wittyPads: 'guess', at: 'https://server.example' }, '*', [{ postMessage: () => got++ }])
  page.__wittyPads([PAD])
  assert.equal(got, 0)
}

// What a frame shakes reaches the app through the page, within limits.
{
  const page = open(HOST)
  const w = open('https://server.example/m/', { ...view, parent: page, frame: { allow: 'gamepad', src: '/m/' } })
  page.__wittyPads([PAD])
  const motor = w.navigator.getGamepads()[0].vibrationActuator
  page.said.length = 0
  await assert.rejects(motor.playEffect('dual-rumble', { duration: 5001 }), TypeError)
  await assert.rejects(motor.playEffect('dual-rumble', { duration: 10, strongMagnitude: 2 }), TypeError)
  await assert.rejects(motor.playEffect('trigger-rumble', { duration: 10 }), { name: 'NotSupportedError' })
  assert.deepEqual(page.said, [])
  const first = motor.playEffect('dual-rumble', { duration: 5000, strongMagnitude: 1 })
  assert.equal(await motor.playEffect('dual-rumble', { duration: 5, weakMagnitude: 0.5 }), 'complete')
  assert.equal(await first, 'preempted')
  await motor.reset()
  assert.deepEqual(page.said.map((s) => JSON.parse(s.replace('k3y', ''))), [
    { pad: 0, strong: 1, weak: 0, ms: 5000 },
    { pad: 0, strong: 0, weak: 0.5, ms: 5 },
    { pad: 0, strong: 0, weak: 0, ms: 0 },
  ])
}
