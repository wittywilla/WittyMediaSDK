// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// The page of WittyStudio. It shows what the server says and asks it for things: there is no logic
// about modules here.

const $ = (id) => document.getElementById(id)

/** Makes an element. Text is always text, never markup. */
function el(tag, props = {}, ...inside) {
  const e = document.createElement(tag)
  for (const [k, v] of Object.entries(props)) {
    if (k.startsWith('on')) e.addEventListener(k.slice(2), v)
    else if (k in e && k !== 'list') e[k] = v
    else if (v !== undefined && v !== false) e.setAttribute(k, v === true ? '' : v)
  }
  e.append(...inside.flat(9).filter((x) => x !== null && x !== undefined && x !== false))
  return e
}

let state = { folder: null, templates: [] }
let tab = 'overview'
let entries = []
let tests = null
let draft = null
let person = '1'

class Failed extends Error {}

/** Asks for the person's password, as an app does: what was typed, or nothing. The view never has it. */
function askPassword(why) {
  return new Promise((done) => {
    const field = el('input', { type: 'password', autocomplete: 'off', required: true, 'aria-label': 'Password' })
    const box = el('dialog', { 'aria-label': 'Password' },
      el('form', { method: 'dialog', onsubmit: () => box.close('yes') },
        el('p', {}, why || 'This needs your password.'),
        field,
        el('button', {}, 'Continue'),
        el('button', { type: 'button', onclick: () => box.close('') }, 'Cancel')))
    box.addEventListener('close', () => { box.remove(); done(box.returnValue === 'yes' ? field.value : '') })
    document.body.append(box)
    box.showModal()
  })
}

/** Runs a call, and once more with the person's password when the host says it needs one. */
async function confirmed(why, run) {
  try {
    return await run({})
  } catch (e) {
    if (e.problem?.code !== 'WM4062') throw e
    const password = await askPassword(why)
    if (!password) throw e
    return run({ 'x-wms-confirm-password': password })
  }
}

async function ask(method, path, body) {
  const r = await fetch(path, {
    method,
    headers: body === undefined ? {} : { 'content-type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  })
  const text = await r.text()
  let v = null
  try {
    v = JSON.parse(text)
  } catch {
    /* it isn't JSON */
  }
  if (r.ok) return v
  const e = new Failed(v?.problems?.map((p) => `${p.code}: ${p.message}`).join('\n') ?? (v?.title ? `${v.title}${v.detail ? `: ${v.detail}` : ''}${v.fix ? `. ${v.fix}` : ''}` : text || `${r.status}`))
  e.problem = v
  e.status = r.status
  throw e
}

let hide
function toast(text) {
  $('toast').textContent = text
  $('toast').hidden = false
  clearTimeout(hide)
  hide = setTimeout(() => ($('toast').hidden = true), 8000)
}

/** Runs what a button does, with the button off meanwhile. */
const doing = (f) => async (e) => {
  const b = e.currentTarget.tagName === 'FORM' ? e.currentTarget.querySelector('button.main') : e.currentTarget
  e.preventDefault()
  b.disabled = true
  try {
    await f(e)
  } catch (x) {
    toast(x.message)
  } finally {
    b.disabled = false
  }
}

async function look() {
  state = await ask('GET', '/api/state')
  draw()
}

// ---- The parts

const TABS = {
  overview: ['Overview', overview],
  manifest: ['Manifest', manifest],
  try: ['Try it', tryIt],
  screens: ['Screens', screens],
  views: ['Views', views],
  activity: ['Activity', activity],
  test: ['Test', testing],
  package: ['Package', packaging],
}

function problems(list) {
  const fine = list.some((p) => p.severity !== 'info') ? [] : [el('p', { className: 'good' }, 'Nothing is wrong.')]
  // A note, such as that the module is unfinished, is nothing wrong.
  return fine.concat(list.map((p) =>
    el('div', { className: 'card' },
      el('strong', { className: { error: 'bad', info: 'quiet' }[p.severity] ?? 'warn' }, `${p.code} `),
      p.message,
      el('div', { className: 'quiet' }, [p.file, p.line && `line ${p.line}`, p.pointer].filter(Boolean).join(' · ')),
      p.fix && el('div', {}, p.fix))))
}

const mb = (b) => (b === undefined || b === null ? '' : `${(b / 1048576).toFixed(1)} MB`)

function overview() {
  const m = state.manifest
  return [
    m && el('h2', {}, `${m.name} ${m.version}`),
    m?.summary && el('p', {}, m.summary),
    el('h2', {}, 'Problems'),
    problems(state.problems),
    el('h2', {}, 'Processes'),
    state.processes.length
      ? el('table', {},
          el('thead', {}, el('tr', {}, ['Process', 'State', 'Memory', 'Budget', 'CPU time'].map((t) => el('th', { scope: 'col' }, t)))),
          el('tbody', {}, state.processes.map((p) =>
            el('tr', {},
              el('td', {}, p.name),
              el('td', {}, p.state, p.why && el('div', { className: 'quiet' }, p.why)),
              el('td', {}, mb(p.memory)),
              el('td', {}, m?.processes?.[p.name]?.limits?.memory ?? ''),
              el('td', {}, p.cpuMs === null ? '' : `${p.cpuMs} ms`)))))
      : el('p', { className: 'quiet' }, state.running ? 'The module runs no process.' : 'Start the module to see them.'),
    el('button', { type: 'button', onclick: doing(look) }, 'Measure again'),
    el('h2', {}, 'Another module'),
    starting(),
  ]
}

function starting() {
  const open = el('form', { className: 'row', onsubmit: doing(async () => { entries = []; tests = draft = null; state = await ask('POST', '/api/open', { folder: folder.value }); draw() }) })
  const folder = el('input', { required: true, size: 46, placeholder: '/path/to/module' })
  open.append(el('label', {}, 'Folder of a module', folder), el('button', { className: 'main' }, 'Open'))

  const at = el('input', { required: true, size: 46, placeholder: '/path/to/mymodule' })
  const name = el('input', { placeholder: 'My module' })
  const by = el('input', { required: true, pattern: '[a-z0-9][a-z0-9\\-]{1,38}', placeholder: 'my-name' })
  const from = el('select', {}, state.templates.map((t) => el('option', { value: t.name }, `${t.name}: ${t.about}`)))
  const make = el('form', { className: 'card', onsubmit: doing(async () => {
    entries = []; tests = draft = null
    state = await ask('POST', '/api/new', { folder: at.value, template: from.value, name: name.value, publisher: by.value })
    draw()
  }) },
    el('label', {}, 'New folder. Its name becomes the module’s id', at),
    el('label', {}, 'Name people see', name),
    el('label', {}, 'Your publisher id', by),
    el('label', {}, 'Start from', from),
    el('button', { className: 'main' }, 'Make the module'))
  return [el('h3', {}, 'Open one'), open, el('h3', {}, 'Make a new one'), make]
}

function manifest() {
  const text = el('textarea', { rows: 28, spellcheck: false, value: draft ?? state.text, 'aria-label': 'witty.json' })
  const found = el('div', { 'aria-live': 'polite' }, draft === null ? problems(state.problems) : [])
  const asked = el('div')
  let wait
  const check = () => {
    clearTimeout(wait)
    wait = setTimeout(async () => {
      found.replaceChildren(...[problems((await ask('POST', '/api/check', { text: text.value })).problems)].flat())
    }, 250)
  }
  const put = (change) => {
    const m = JSON.parse(text.value)
    change(m)
    text.value = draft = `${JSON.stringify(m, null, 2)}\n`
    check()
    permissions()
  }
  const permissions = () => {
    let m
    try {
      m = JSON.parse(text.value)
    } catch {
      asked.replaceChildren(el('p', { className: 'quiet' }, 'Fix the JSON to change permissions here.'))
      return
    }
    const have = new Map((m.permissions ?? []).map((p) => [p.capability, p]))
    asked.replaceChildren(...state.capabilities.map((c) => {
      const p = have.get(c.name)
      const id = `cap-${c.name}`
      return el('div', { className: 'card' },
        el('div', { className: 'row' },
          el('input', { id, type: 'checkbox', checked: !!p, onchange: (e) => {
            const on = e.target.checked
            put((m) => {
              m.permissions = (m.permissions ?? []).filter((x) => x.capability !== c.name)
              if (on) m.permissions.push({ capability: c.name, why: '' })
            })
            $(id)?.focus()
          } }),
          el('label', { htmlFor: id }, el('strong', {}, `${c.name} `), el('span', { className: c.risk === 'high' ? 'bad' : 'quiet' }, `${c.risk} risk. ${c.summary}`))),
        p && el('label', {}, 'Why, as the administrator will read it',
          el('input', { value: p.why, minLength: 10, maxLength: 200, onchange: (e) => put((m) => (m.permissions.find((x) => x.capability === c.name).why = e.target.value)) })))
    }))
  }
  text.addEventListener('input', () => { draft = text.value; check() })
  text.addEventListener('change', permissions)
  permissions()
  if (draft !== null) check()
  return [
    el('h2', {}, 'witty.json'),
    el('div', { className: 'row' },
      el('button', { className: 'main', type: 'button', onclick: doing(async () => { state = await ask('PUT', '/api/manifest', { text: text.value }); draft = null; draw(); toast('Saved') }) }, 'Save'),
      el('button', { type: 'button', onclick: () => { draft = null; draw() } }, 'Undo changes')),
    text,
    found,
    el('h2', {}, 'Permissions'),
    asked,
  ]
}

const json = (v) => el('pre', { tabIndex: 0 }, typeof v === 'string' ? v : JSON.stringify(v, null, 2))

function who() {
  return el('label', {}, 'As', el('select', { onchange: (e) => (person = e.target.value) },
    state.people.map((p) => el('option', { value: p.id, selected: p.id === person }, p.name)),
    el('option', { value: '', selected: person === '' }, 'Nobody')))
}

function tryIt() {
  if (!state.running) return el('p', {}, 'Start the module first.')
  const m = state.manifest
  return [
    el('h2', {}, 'Routes'),
    state.routes.length ? who() : el('p', { className: 'quiet' }, 'The module has no routes.'),
    state.routes.map((o) => {
      const out = el('div', { 'aria-live': 'polite' })
      const params = o.params.map((name) => [name, el('input', {})])
      const body = o.body && el('textarea', { rows: 4, value: '{}' })
      return el('form', { className: 'card', onsubmit: doing(async () => {
        const given = Object.fromEntries(params.filter(([, i]) => i.value).map(([n, i]) => [n, i.value]))
        const inPath = (n) => o.path.includes(`{${n}}`)
        const split = (want) => Object.fromEntries(Object.entries(given).filter(([n]) => inPath(n) === want))
        try {
          const a = await ask('POST', '/api/call', { person, operation: o.id, path: split(true), query: split(false), body: body ? JSON.parse(body.value) : null })
          out.replaceChildren(el('p', { className: a.status < 400 ? 'good' : 'bad' }, `Answered ${a.status}`), json(a.body))
        } catch (e) {
          out.replaceChildren(el('p', { className: 'bad' }, e.message))
        }
      }) },
        el('div', {}, el('code', {}, `${o.method} ${o.path}`), ' ', el('span', { className: 'quiet' }, `${o.summary} For: ${o.auth}.`)),
        params.map(([name, i]) => el('label', {}, name, i)),
        body && el('label', {}, 'Body', body),
        el('button', { className: 'main' }, 'Call'),
        out)
    }),
    el('h2', {}, 'Jobs'),
    m?.extends?.jobs?.length
      ? m.extends.jobs.map((j) => el('div', { className: 'card row' }, el('span', {}, j.label), el('button', { type: 'button', onclick: doing(async () => { await ask('POST', '/api/job', { id: j.id }); toast(`${j.label}: done`) }) }, 'Run')))
      : el('p', { className: 'quiet' }, 'The module has no jobs.'),
    el('h2', {}, 'Checks'),
    m?.extends?.checks?.length
      ? m.extends.checks.map((c) => el('div', { className: 'card row' }, el('span', {}, c.label), el('button', { type: 'button', onclick: doing(async () => { const r = await ask('POST', '/api/run-check', { id: c.id }); toast(`${c.label}: ${r.ok ? 'fine' : 'not fine'}${r.detail ? `. ${r.detail}` : ''}${r.fix ? ` ${r.fix}` : ''}`) }) }, 'Run')))
      : el('p', { className: 'quiet' }, 'The module has no checks.'),
    el('h2', {}, 'Players'),
    m?.extends?.players?.length
      ? m.extends.players.map((x) => {
          const r = state.routes.find((o) => o.id === x.stream)
          return el('div', { className: 'card' },
            el('div', {}, `Plays ${x.mediaKinds.join(', ')} in the view ${x.view}.`),
            el('div', { className: 'quiet' }, x.stream
              ? (r ? `The app's own player keeps playing from ${r.method} ${r.path} (item, and Range) when the view closes.` : `Its stream route ${x.stream} isn't in the module's routes.`)
              : 'It has no stream route, so playback stops when the view closes.'))
        })
      : el('p', { className: 'quiet' }, 'The module adds no players.'),
    el('h2', {}, 'Events'),
    events(m),
    el('h2', {}, 'Settings'),
    settings(),
    state.personSettings && [el('h2', {}, 'Your settings'), yourSettings()],
  ]
}

function events(m) {
  const mine = (m?.events?.subscribe ?? []).map((s) => s.type ?? s)
  if (!mine.length) return el('p', { className: 'quiet' }, 'The module subscribes to no events.')
  const kind = el('select', {}, mine.map((t) => el('option', {}, t)))
  const data = el('textarea', { rows: 4, value: '{"user": 2}' })
  return el('form', { className: 'card', onsubmit: doing(async () => { await ask('POST', '/api/event', { type: kind.value, data: JSON.parse(data.value) }); toast('Sent. Activity shows how it went.') }) },
    el('label', {}, 'Event', kind), el('label', {}, 'Its data', data), el('button', { className: 'main' }, 'Send'))
}

function settings() {
  const text = el('textarea', { rows: 5, value: JSON.stringify(state.settings ?? {}, null, 2) })
  return el('form', { className: 'card', onsubmit: doing(async () => { state = await ask('PUT', '/api/settings', JSON.parse(text.value)); toast('Saved') }) },
    el('label', {}, 'As an administrator would set them', text), el('button', { className: 'main' }, 'Save'))
}

function yourSettings() {
  const pick = el('label', {}, 'As', el('select', { onchange: (e) => { person = e.target.value; draw() } },
    state.people.map((p) => el('option', { value: p.id, selected: p.id === person }, p.name)),
    el('option', { value: '', selected: person === '' }, 'Nobody')))
  const mine = state.personSettings[person]
  if (!mine) return [pick, el('p', { className: 'quiet' }, 'Nobody has settings of their own: choose a person.')]
  const text = el('textarea', { rows: 5, value: JSON.stringify(mine, null, 2) })
  return [pick, el('form', { className: 'card', onsubmit: doing(async () => { state = await ask('PUT', '/api/settings/me', { person, values: JSON.parse(text.value) }); toast('Saved') }) },
    el('label', {}, 'As this person would set them. A null puts the default back', text), el('button', { className: 'main' }, 'Save'))]
}

// ---- Views

const FRAMES = { phone: [390, 844], tablet: [820, 1180], desktop: [1440, 900], tv: [1920, 1080] }
const PLATFORM = { phone: 'ios', tablet: 'ios', desktop: 'web', tv: 'androidtv' }
// What hello's device says. tv is the 10-foot UI, which a remote's keys drive.
const DEVICE_KINDS = ['tv', 'phone', 'tablet', 'desktop', 'web']
let device = 'desktop'
// The logos the host's chooser offers, made up. The select picks what the person "chose".
const LOGOS = [{ ref: 'logo-1', name: 'Sample logo one' }, { ref: 'logo-2', name: 'Sample logo two' }, { ref: 'logo-3', name: 'Sample logo three' }]
// What the chooser answers: '' is cancelled, 'none' is none, anything else is a logo's ref.
let logoPick = 'logo-1'
let frame = 'phone'
let mode = 'dark'
let openFrame = null
// The view being looked at (a function's own name can't be set).
let shownView = ''
// What each view is given when it opens (hello's params: at most 16 KB), and what it closed with.
const MAX_PARAMS = 16 * 1024
const MAX_RESULT = 64 * 1024
const bytes = (v) => new TextEncoder().encode(JSON.stringify(v)).length
const given = {}
// The book each reader view is opened for in Studio (view name to item id), when it is opened as a reader.
const reading = {}
const READER_CALLS = ['info', 'page', 'file', 'chapter', 'search', 'progress', 'report'].map((m) => `reader.${m}`)
let closed = null
// The last file a view asked to save, which Studio downloads itself: a view's frame can't.
const MAX_SAVE = 64 * 1024 * 1024
let saved = null
// The made-up devices the device picker offers, and the one the person "picks" (none: it is cancelled).
const DEVICES = [{ id: 'living-room', name: 'Living room TV' }, { id: 'kitchen', name: 'Kitchen speaker' }]
let castTo = ''
// The last thing the host asked the view (back, control), and whether the view handled it.
let hostAsked = ''
// What the open view says it takes control of (controls), or null when it said nothing since it loaded.
let controls = null
const CONTROLS = ['play', 'pause', 'seek', 'skip', 'stop', 'next', 'previous', 'volume']
/** Shows what the view takes. Only that can be asked, and stop, which an app asks before it closes any view. */
function showControls(name) {
  const player = (state.manifest.extends?.players ?? []).some((p) => p.view === name)
  const list = controls ?? (player ? CONTROLS : [])
  const line = $('controls')
  if (line) line.textContent = `It takes control of: ${list.join(', ') || 'nothing'}${controls ? '' : player ? ' (a player that sent no list takes all)' : ' (it sent no list)'}`
  for (const b of document.querySelectorAll('button.control')) b.disabled = b.dataset.action !== 'stop' && !list.includes(b.dataset.action)
}
// Asks the open view something: set by bridge().
let askView = async () => false
/** Goes back as an app does: the view first, then what it was given before, then the page under it. */
async function goBack(name) {
  const handled = await askView('back')
  const before = handled ? undefined : earlier.pop()
  if (before !== undefined) {
    shownView = name
    opened(before)
  }
  hostAsked = `back: ${handled ? 'the view handled it' : before === undefined ? 'not handled, the host goes back' : 'not handled, the view has what it was given before'}`
  $('host-asked').textContent = hostAsked
}
// Tells the open view new params, as an app does when it opens the view that is open already.
let tellView = () => {}
// What the open view had before, for going back.
let earlier = []
const opened = (text) => {
  try {
    tellView('params', { params: JSON.parse(text.trim() || '{}') })
  } catch (e) {
    return toast(`What the view is given isn't JSON: ${e.message}`)
  }
  given[shownView] = text
  if ($('params')) $('params').value = text
  return true
}
const said = (answer) => (answer === 'silent' ? 'no answer in 15 s: it stays open, and the person may close it anyway' : answer === 'refused' ? 'refused, it can’t now' : answer ? 'handled' : 'not handled')

/** The look of each mode, as the tokens of witty-schemas' themeTokens, for a view to set as CSS variables. */
const THEMES = {
  dark: { surface: '#12141a', surfaceRaised: '#1c1f28', text: '#eceef4', textMuted: '#9aa1b2', accent: '#6ea8ff', onAccent: '#0b1220', border: '#2c3140', field: '#171a22', danger: '#ff6b6b', focus: '#9cc2ff', radius: 8, font: 'system-ui, -apple-system, "Segoe UI", sans-serif' },
  light: { surface: '#ffffff', surfaceRaised: '#f3f5f9', text: '#161a22', textMuted: '#5a6275', accent: '#1f5fd1', onAccent: '#ffffff', border: '#d5dae4', field: '#ffffff', danger: '#c62828', focus: '#1f5fd1', radius: 8, font: 'system-ui, -apple-system, "Segoe UI", sans-serif' },
}

/** What `navigate` and `cast` take as params: at most 4 KB of text, numbers and true or false. */
function badParams(p) {
  if (p === undefined) return null
  if (p === null || typeof p !== 'object' || Array.isArray(p) || !Object.values(p).every((v) => ['string', 'number', 'boolean'].includes(typeof v))) return 'params is an object of text, numbers and true or false'
  return bytes(p) > 4096 ? 'params is more than 4 KB' : null
}
const needOne = (p, a, b) => (a in p) === (b in p) ? `exactly one of ${a} and ${b}` : null

/** What a view that gives something has to close with; the same as witty-schemas' check_gives_folders. */
function badResult(gives, result) {
  if (gives !== 'folders') return null
  const list = result?.folders
  if (!Array.isArray(list)) return 'a view that gives folders closes with {"folders": [paths]}'
  if (!list.every((p) => typeof p === 'string' && p.length > 0 && p.length <= 4096)) return 'each folder is a path, a text of 1 to 4096 characters'
  if (Object.keys(result).length > 1) return 'only folders is given'
  return null
}

function showClosed() {
  const box = $('closed')
  if (!box) return
  box.replaceChildren(...(closed
    ? [el('h2', {}, `${closed.view} closed`), el('p', { className: closed.problem ? 'bad' : 'quiet' }, closed.problem ?? (closed.gives ? `It gives ${closed.gives}, and this is what it closed with:` : 'It gives nothing in its manifest, so a host would ignore this:')),
      el('pre', { id: 'closed-result' }, JSON.stringify(closed.result, null, 2))]
    : []))
}

function screens() {
  const all = state.screens ?? []
  if (!all.length) return el('p', {}, 'The module has no screens. Add a file of them to ui.documents in the manifest.')
  return [
    el('h2', {}, 'Screens'),
    el('p', {}, 'Change a screen and see it on a phone, a tablet, a television and a desktop. The same as: witty screens edit'),
    all.map((file) =>
      el('div', { className: 'card' },
        el('a', { href: `/screens/${encodeURIComponent(file)}/`, target: '_blank' }, `Edit ${file}`),
        problems(state.problems.filter((p) => p.file === file)))),
  ]
}

function views() {
  const all = Object.keys(state.manifest?.views ?? {})
  if (!all.length) return el('p', {}, 'The module has no views of its own.')
  const name = all.includes(shownView) ? shownView : all[0]
  const pick = (label, value, options, set) =>
    el('label', {}, label, el('select', { onchange: (e) => { set(e.target.value); draw() } }, options.map((o) => el('option', { selected: o === value }, o))))
  const [w, h] = FRAMES[frame]
  const scale = Math.min(1, (Math.min(innerWidth, 1200) - 64) / w)
  const f = el('iframe', { className: 'frame', title: `${name} on a ${frame}`, sandbox: 'allow-scripts', width: w, height: h, src: `${state.views}${name}/index.html` })
  f.style.transform = `scale(${scale})`
  f.style.marginBottom = `${-h * (1 - scale)}px`
  f.style.marginRight = `${-w * (1 - scale)}px`
  f.addEventListener('load', () => bridge(f, name))
  openFrame = f
  const v = state.manifest.views[name]
  // A view that extends.readers names can be opened for a book, as the app opens a reader.
  const reads = (state.manifest.extends?.readers ?? []).filter((r) => r.view === name)
  const books = (state.books ?? []).filter((b) => reads.some((r) => (r.formats ?? []).some((x) => x.toLowerCase() === b.format)))
  const text = el('textarea', { id: 'params', rows: 3, spellcheck: false, 'aria-label': 'What the view is given when it opens, as JSON', value: given[name] ?? '' })
  text.addEventListener('input', () => (given[name] = text.value))
  return [
    !state.running && el('p', { className: 'warn' }, 'Start the module, or the view’s calls will fail.'),
    el('div', { className: 'row' },
      pick('View', name, all, (v) => (shownView = v)),
      pick('Screen', frame, Object.keys(FRAMES), (v) => (frame = v)),
      pick('Device', device, DEVICE_KINDS, (v) => (device = v)),
      pick('Look', mode, ['dark', 'light'], (v) => (mode = v)),
      who(),
      el('button', { type: 'button', onclick: draw }, 'Load again')),
    el('div', { className: 'row' },
      el('label', {}, 'Logo chooser picks', el('select', { id: 'logo-pick', onchange: (e) => (logoPick = e.target.value) },
        el('option', { value: '', selected: logoPick === '' }, 'Nothing (cancelled)'),
        el('option', { value: 'none', selected: logoPick === 'none' }, 'None'),
        LOGOS.map((l) => el('option', { value: l.ref, selected: l.ref === logoPick }, l.name)))),
      el('label', {}, 'Device picker picks', el('select', { id: 'cast-to', onchange: (e) => (castTo = e.target.value) },
        el('option', { value: '', selected: !castTo }, 'Nothing (cancelled)'),
        DEVICES.map((d) => el('option', { value: d.id, selected: d.id === castTo }, d.name)))),
      el('button', { type: 'button', id: 'ask-back', onclick: () => goBack(name) }, 'Go back'),
      ['play', 'pause', 'stop', 'next', 'previous'].map((action) =>
        el('button', { type: 'button', className: 'control', 'data-action': action, onclick: async () => { hostAsked = `${action}: ${said(await askView('control', { action }))}`; $('host-asked').textContent = hostAsked } }, action)),
      el('button', { type: 'button', className: 'control', 'data-action': 'skip', onclick: async () => { hostAsked = `skip 10: ${said(await askView('control', { action: 'skip', value: 10 }))}`; $('host-asked').textContent = hostAsked } }, 'skip 10 s'),
      el('button', { type: 'button', className: 'control', 'data-action': 'seek', onclick: async () => { hostAsked = `seek 30: ${said(await askView('control', { action: 'seek', value: 30 }))}`; $('host-asked').textContent = hostAsked } }, 'seek 30 s'),
      el('button', { type: 'button', className: 'control', 'data-action': 'volume', onclick: async () => { hostAsked = `volume 0.5: ${said(await askView('control', { action: 'volume', value: 0.5 }))}`; $('host-asked').textContent = hostAsked } }, 'volume 50%')),
    el('p', { id: 'controls', className: 'quiet', role: 'status' }),
    el('p', { id: 'host-asked', className: 'quiet', role: 'status' }, hostAsked),
    v.display === 'dialog' || v.gives
      ? el('p', { className: 'quiet' }, `It opens as a dialog${v.gives ? ` and gives ${v.gives}` : ''}.`)
      : null,
    reads.length
      ? el('label', {}, 'Open as a reader for',
          el('select', { id: 'book', onchange: (e) => { if (e.target.value) reading[name] = e.target.value; else delete reading[name]; draw() } },
            el('option', { value: '', selected: !reading[name] }, 'No book (a plain view)'),
            books.map((b) => el('option', { value: b.item, selected: b.item === reading[name] }, `${b.title} (${b.format})`))))
      : null,
    reading[name]
      ? el('p', { className: 'quiet' }, `It is opened for ${reading[name]}, so its params are what a host gives a reader: the item, format, saved place, key and book. Its reader.* calls are about that book only.`)
      : el('label', {}, 'What it is given (JSON, at most 16 KB), by the page that places it', text,
          el('button', { type: 'button', id: 'open-again', onclick: () => { shownView = name; opened(text.value) } }, 'Give it to the open view')),
    el('div', { className: 'stage' }, f),
    el('section', { id: 'closed' }),
    el('p', { id: 'saved', className: 'quiet', role: 'status' }, saved ? `${saved.view} saved ${saved.name} (${typeof saved.size === 'number' ? `${saved.size} bytes` : saved.size}, ${saved.type})` : ''),
  ]
}

/** What the server answered a call with: the route's bytes as an ArrayBuffer when it gave bytes (images, audio, video, octet-stream), or its JSON. */
async function answered(r) {
  const kind = r.headers.get('content-type') ?? ''
  if (r.ok && !kind.startsWith('application/json')) return r.arrayBuffer()
  return r.json()
}

/** The host's side of the view bridge. The view says which operation; this makes the call. */
function bridge(f, name) {
  const { port1: port, port2 } = new MessageChannel()
  const look = { mode, tokens: THEMES[mode] }
  let last = 0
  const waiting = new Map()
  const does = {
    hello: async () => {
      const p = state.people.find((p) => p.id === person)
      const hello = { api: '7.0', can: ['share', 'people'], module: state.manifest.id, view: name, person: { id: person, name: p?.name ?? '', ...(p?.profile && { profile: p.profile }), admin: !!p?.admin }, device, platform: PLATFORM[frame], theme: look, locale: navigator.language }
      if (reading[name]) {
        try {
          hello.params = await ask('POST', '/api/reader/open', { person, view: name, item: reading[name] })
        } catch (e) {
          toast(`The host can't open it as a reader: ${e.message}`)
        }
        return hello
      }
      const text = (given[name] ?? '').trim()
      if (!text) return hello
      let params
      try {
        params = JSON.parse(text)
      } catch (e) {
        toast(`What the view is given isn't JSON: ${e.message}`)
        return hello
      }
      if (params === null || typeof params !== 'object' || Array.isArray(params)) toast('What the view is given has to be an object')
      else if (bytes(params) > MAX_PARAMS) toast('What the view is given is more than 16 KB')
      else hello.params = params
      return hello
    },
    call: (p) => confirmed(p.confirm, async (password) => {
      // Bytes go as the request's own body, which the server streams to the module.
      if (p.body instanceof ArrayBuffer || p.body instanceof Blob) {
        const q = new URLSearchParams({ person, operation: p.operation, path: JSON.stringify(p.path ?? {}), query: JSON.stringify(p.query ?? {}) })
        const r = await fetch(`/api/call/raw?${q}`, { method: 'POST', headers: { 'content-type': 'application/octet-stream', ...password }, body: p.body })
        const a = await answered(r)
        if (a instanceof ArrayBuffer) return a
        if (!r.ok) throw Object.assign(new Failed(a.title ?? `${r.status}`), { problem: a })
        if (a.status < 400) return a.body
        throw Object.assign(new Failed(a.body?.title ?? `The call answered ${a.status}`), { problem: a.body })
      }
      const r = await fetch('/api/call', { method: 'POST', headers: { 'content-type': 'application/json', ...password }, body: JSON.stringify({ person, operation: p.operation, path: p.path ?? null, query: p.query ?? {}, body: p.body ?? null }) })
      const a = await answered(r)
      if (a instanceof ArrayBuffer) return a
      if (!r.ok) throw Object.assign(new Failed(a.title ?? `${r.status}`), { problem: a })
      if (a.status < 400) return a.body
      const e = new Failed(a.body?.title ?? `The call answered ${a.status}`)
      e.problem = a.body
      throw e
    }),
    theme: () => look,
    notify: (p) => toast(String(p.text)),
    key: (p) => (toast(`The view handed back ${p.key}`), {}),
    navigate: (p) => {
      const why = needOne(p, 'view', 'page') ?? badParams(p.params)
      if (why) throw new Failed(`A host refuses this: ${why}`)
      if (p.view && !state.manifest.views[p.view]) throw new Failed(`The module has no view ${p.view}`)
      if (p.view === name && !reading[name]) {
        // It is open already, so it stays, and hears what it is given now.
        shownView = name
        const before = given[name] ?? ''
        if (opened(JSON.stringify(p.params ?? {}))) earlier.push(before)
      } else if (p.view) { shownView = p.view; given[p.view] = JSON.stringify(p.params ?? {}); draw() }
      else toast(`It opens the page ${p.page}${p.params ? ` with ${JSON.stringify(p.params)}` : ''}`)
    },
    play: async (p) => {
      if (['item', 'key', 'stream'].filter((k) => k in p).length !== 1) throw new Failed('A host refuses this: exactly one of item, key and stream')
      if ('key' in p) {
        const { at, playing } = await ask('POST', '/api/view/play', { person, key: p.key, at: p.at ?? null })
        return toast(`It plays ${playing.title || p.key}${at ? ` from ${at} s` : ''}`)
      }
      toast(`It plays ${p.item ?? p.stream}${p.at ? ` from ${p.at} s` : ''}${p.mini ? ' in the corner' : ''}`)
    },
    share: async (p) => {
      const why = needOne(p, 'item', 'items')
      if (why) throw new Failed(`A host refuses this: ${why}`)
      const { items } = await ask('POST', '/api/view/share', { person, items: p.items ?? [p.item] })
      toast(`It opens the share dialog for ${p.title ?? (items.length === 1 ? items[0].title : `${items.length} items`)}`)
      return { result: 'done' }
    },
    cast: (p) => {
      if (['item', 'key', 'view'].filter((k) => k in p).length > 1) throw new Failed('A host refuses this: cast takes one of an item, a key and a view')
      const why = badParams(p.params)
      if (why) throw new Failed(`A host refuses this: ${why}`)
      const device = DEVICES.find((d) => d.id === castTo)
      toast(device ? `It casts to ${device.name}` : 'The device picker was closed')
      return device ? { device } : { cancelled: true }
    },
    'storage.get': (p) => ask('POST', '/api/view/storage', { person, op: 'get', key: p.key }),
    'storage.set': (p) => ask('POST', '/api/view/storage', { person, op: 'set', key: p.key, value: p.value }),
    'storage.remove': (p) => ask('POST', '/api/view/storage', { person, op: 'remove', key: p.key }),
    'storage.keys': () => ask('POST', '/api/view/storage', { person, op: 'keys' }),
    'settings.get': () => ask('POST', '/api/view/settings', { person }),
    'settings.save': async (p) => {
      const a = await ask('POST', '/api/view/settings', { person, values: p.values })
      state = await ask('GET', '/api/state')
      return a
    },
    image: (p) => ask('POST', '/api/image', { person, item: p.item, kind: p.kind, width: p.width }),
    images: async (p) => ({
      images: await Promise.all(
        p.items.map((item) =>
          ask('POST', '/api/image', { person, item, kind: p.kind, width: p.width }).then(
            ({ url }) => ({ item, url }),
            (e) => ({ item, error: { code: e.problem?.code ?? 'WM4001', message: e.message } }),
          ),
        ),
      ),
    }),
    pickImage: (p) => {
      // The same limits as witty-schemas' pickImageParams, which a host checks too.
      if (p.kind !== 'logo') throw new Failed('A host chooses only logos for now: kind is "logo"')
      if (p.query !== undefined && (typeof p.query !== 'string' || p.query.length > 100)) throw new Failed('The query is text of at most 100 characters')
      if (logoPick === '') return null
      return logoPick === 'none' ? { none: true } : { ref: logoPick }
    },
    media: (p) => ask('POST', '/api/media', p.stream === undefined ? { person, view: name, operationId: p.operationId, path: p.path ?? {}, query: p.query ?? {} } : { person, view: name, stream: p.stream }),
    socket: (p) => ask('POST', '/api/socket', { person, view: name, operationId: p.operationId, path: p.path ?? {}, query: p.query ?? {} }),
    copy: async (p) => {
      if (typeof p.text !== 'string' || new TextEncoder().encode(p.text).length > 1024 * 1024) throw new Failed('A host refuses this: text is a string of at most 1 MiB')
      try { await navigator.clipboard.writeText(p.text); return { copied: true } } catch { return { copied: false } }
    },
    open: (p) => {
      if (typeof p.url !== 'string' || p.url.length > 2048 || !/^(https?:\/\/|mailto:)\S+$/.test(p.url)) throw new Failed('A host refuses this: url is an http:, https: or mailto: address of at most 2 KiB')
      window.open(p.url, '_blank', 'noopener')
      return { opened: true }
    },
    save: (p) => {
      // The same limits as witty-schemas' saveParams, which a host checks too.
      if (p.operationId !== undefined) {
        // A route of the module's own: the browser downloads it as it comes, with no size cap.
        if (p.data !== undefined) throw new Failed('A host refuses this file: give data or operationId, not both')
        if (!/^[^/\\:*?"<>|\u0000-\u001f]{1,120}$/.test(p.name) || p.name === '.' || p.name === '..') throw new Failed('A host refuses this file: the name has to be a file name with no folder, at most 120 characters')
        const q = new URLSearchParams({ person, operation: p.operationId, path: JSON.stringify(p.path ?? {}), query: JSON.stringify(p.query ?? {}), name: p.name })
        saved = { view: name, name: p.name, type: p.type, size: 'streamed' }
        const a = el('a', { href: `/api/save?${q}`, download: p.name })
        a.style.display = 'none'
        document.body.append(a)
        a.click()
        a.remove()
        toast(`It saves ${p.name} from ${p.operationId}`)
        return { saved: true }
      }
      const text = typeof p.data === 'string'
      const size = text ? new TextEncoder().encode(p.data).length : (p.data?.byteLength ?? p.data?.size)
      const why = !/^[^/\\:*?"<>|\u0000-\u001f]{1,120}$/.test(p.name) || p.name === '.' || p.name === '..' ? 'the name has to be a file name with no folder, at most 120 characters'
        : !/^[a-z]+\/[a-z0-9.+-]+(; charset=utf-8)?$/.test(p.type) ? 'the type has to be a media type such as text/csv; charset=utf-8'
        : !(text || p.data instanceof ArrayBuffer || p.data instanceof Blob) ? 'the data has to be text, an ArrayBuffer or a Blob' : size > MAX_SAVE ? 'the file is more than 64 MB' : null
      if (why) throw new Failed(`A host refuses this file: ${why}`)
      saved = { view: name, name: p.name, type: p.type, size }
      const a = el('a', { href: URL.createObjectURL(new Blob([p.data], { type: p.type })), download: p.name })
      a.style.display = 'none'
      document.body.append(a)
      a.click()
      a.remove()
      setTimeout(() => URL.revokeObjectURL(a.href), 10000)
      const note = $('saved')
      if (note) note.textContent = `${name} saved ${p.name} (${size} bytes, ${p.type})`
      toast(`It saves ${p.name}`)
      return { saved: true }
    },
    resize: (p) => (f.height = Math.min(20000, Math.max(0, Number(p.height) || 0))),
    close: (p) => {
      const gives = state.manifest.views[name]?.gives
      if (p.result === undefined) {
        closed = { view: name, gives, result: null, problem: 'It closed without giving anything.' }
        showClosed()
        return toast('It closes itself')
      }
      const problem = bytes(p.result) > MAX_RESULT ? 'The result is more than 64 KB, so a host refuses it.' : gives ? badResult(gives, p.result) : null
      closed = { view: name, gives, result: p.result, problem: problem && `A host refuses this result: ${problem}` }
      showClosed()
      if (problem) throw new Failed(problem)
      toast('It closes itself, with a result')
    },
  }
  // The reader calls go to the host, with the book the page opened the view for: a view can't name another.
  for (const method of READER_CALLS) does[method] = (p) => ask('POST', '/api/reader', { person, view: name, item: reading[name] ?? null, method, params: p })
  // The host asks the view (back, control), and the view answers true when it handled it, or to control
  // 'refused' when it can't now. One that doesn't answer in time didn't handle it; after a stop it stays open.
  askView = (method, params) => new Promise((ok) => {
    const id = ++last
    const stop = method === 'control' && params?.action === 'stop'
    const late = setTimeout(() => (waiting.delete(id), ok(stop ? 'silent' : false)), stop ? 15000 : 1000)
    waiting.set(id, (r) => (clearTimeout(late), ok(method === 'control' && r === 'refused' ? r : r === true)))
    port.postMessage({ jsonrpc: '2.0', id, method, ...(params && { params }) })
  })
  port.onmessage = async ({ data: q }) => {
    if (q?.jsonrpc === '2.0' && q.method === undefined && waiting.has(q.id)) {
      waiting.get(q.id)(q.result)
      waiting.delete(q.id)
      return
    }
    if (q?.jsonrpc === '2.0' && q.method === 'controls' && q.id === undefined) {
      const list = q.params?.actions
      if (!Array.isArray(list) || new Set(list).size !== list.length || !list.every((a) => CONTROLS.includes(a))) return toast(`A host drops this list of controls: it has only ${CONTROLS.join(', ')}, each at most once`)
      controls = list
      return showControls(name)
    }
    if (q?.jsonrpc !== '2.0' || !Number.isInteger(q.id) || !Object.hasOwn(does, q.method)) return
    try {
      port.postMessage({ jsonrpc: '2.0', id: q.id, result: (await does[q.method](q.params ?? {})) ?? null })
    } catch (e) {
      port.postMessage({ jsonrpc: '2.0', id: q.id, error: { code: -32000, message: e.message, ...(e.problem?.code && { data: e.problem }) } })
    }
  }
  // The frame has no origin to name. Only it gets the port. A new view starts with nothing closed.
  closed = null
  earlier = []
  controls = null
  showControls(name)
  tellView = (method, params) => port.postMessage({ jsonrpc: '2.0', method, params })
  f.contentWindow.postMessage({ witty: 7 }, '*', [port2])
}

// ---- Activity

const KINDS = { log: 'Log', state: 'State', 'host-call': 'Host calls', 'route-call': 'Route calls', event: 'Events', emitted: 'Events sent', job: 'Jobs', check: 'Checks', network: 'Network', notification: 'Notifications', tool: 'Tools' }
const hidden = new Set()
let filter = ''

function line(e) {
  const d = e.data
  switch (e.kind) {
    case 'log': return `${d.level}: ${d.text}${d.fields && Object.keys(d.fields).length ? ` ${JSON.stringify(d.fields)}` : ''}`
    case 'state': return [d.state, d.why].filter(Boolean).join(': ')
    case 'host-call': return `${d.operation} ${d.path}${d.for ? ` for ${d.for}` : ''}${d.refused ? `, refused: ${d.refused}` : ''}`
    case 'route-call': return `${d.method} ${d.path} → ${d.status} in ${d.ms} ms${d.for ? ` for ${d.for}` : ''}${d.problem ? `: ${d.problem}` : ''}`
    case 'network': return `${d.host}:${d.port}${d.refused ? `, refused: ${d.refused}` : ''}`
    case 'tool': return d
    default: return JSON.stringify(d)
  }
}

const shown = (e) => !hidden.has(e.kind) && (!filter || line(e).toLowerCase().includes(filter))
const row = (e) => el('li', { className: e.data.problem || e.data.refused || ['error', 'warn'].includes(e.data.level) ? 'bad' : '' },
  el('span', { className: 'quiet' }, new Date(e.time).toLocaleTimeString()), el('span', {}, KINDS[e.kind]), el('span', {}, e.process ?? ''), el('span', {}, line(e)))

function activity() {
  const list = el('ol', { id: 'entries' }, entries.filter(shown).map(row))
  const again = () => $('entries').replaceChildren(...entries.filter(shown).map(row))
  return [
    el('div', { className: 'row' },
      el('label', {}, 'Only with', el('input', { type: 'search', value: filter, oninput: (e) => { filter = e.target.value.toLowerCase(); again() } })),
      Object.entries(KINDS).map(([k, name]) => el('label', {}, name, el('input', { type: 'checkbox', checked: !hidden.has(k), onchange: (e) => { if (e.target.checked) hidden.delete(k); else hidden.add(k); again() } }))),
      el('button', { type: 'button', onclick: () => { entries = []; again() } }, 'Clear')),
    el('div', { className: 'entries', tabIndex: 0, role: 'region', 'aria-label': 'What happened' }, list),
  ]
}

function add(e) {
  entries.push(e)
  if (entries.length > 3000) entries.splice(0, 500)
  const list = $('entries')
  if (!list || !shown(e)) return
  const box = list.parentElement
  const end = box.scrollHeight - box.scrollTop - box.clientHeight < 40
  list.append(row(e))
  if (end) box.scrollTop = box.scrollHeight
}

// ---- Testing and packaging

function testing() {
  return [
    el('h2', {}, 'Conformance'),
    el('p', {}, 'Builds the module as it is released, tries everything a host counts on, and measures what it uses. The same as: witty test'),
    el('button', { className: 'main', type: 'button', onclick: doing(async () => {
      tests = { tests: [] }
      draw()
      try {
        tests = await ask('POST', '/api/test')
      } finally {
        draw()
      }
    }) }, 'Run the tests'),
    tests && el('table', {}, el('tbody', {}, tests.tests.map((t) =>
      el('tr', {},
        el('td', { className: { passed: 'good', failed: 'bad', warned: 'warn', skipped: 'quiet' }[t.outcome] }, t.outcome),
        el('td', {}, t.title, (t.found ?? []).map((f) => el('div', { className: 'quiet' }, f))),
        el('td', { className: 'quiet' }, `${t.ms} ms`))))),
    tests?.used && Object.entries(tests.used).map(([name, u]) =>
      el('p', {}, `${name}: ${mb(u.idle_memory)} with nothing to do, ${mb(u.peak_memory)} at most, of ${mb(u.budget)}. ${u.start_cpu_ms} ms of CPU to start.`)),
    tests?.used && el('p', { className: tests.ok ? 'good' : 'bad' }, tests.ok ? 'Every host can count on it.' : 'It isn’t ready: see what failed.'),
  ]
}

function packaging() {
  const out = el('div', { 'aria-live': 'polite' })
  const channel = el('select', { id: 'pack-channel', 'aria-describedby': 'pack-about', onchange: () => show() },
    el('option', { value: '' }, 'A release: the version in witty.json'),
    el('option', { value: 'testing' }, 'Testing: today’s build, for people to try'),
    el('option', { value: 'nightly' }, 'Nightly: today’s build, as it is now'))
  const build = el('input', { id: 'pack-build', type: 'number', min: '1', step: '1', value: '1', required: true, oninput: () => show() })
  const which = el('label', { hidden: true }, 'Which build of today, from 1', build)
  const version = el('output', { id: 'pack-version', htmlFor: 'pack-channel pack-build', 'aria-live': 'polite' })
  const what = () => (channel.value ? { channel: channel.value, build: build.valueAsNumber } : {})
  let asked = 0
  // The server says the version, so what is shown is what the package gets.
  async function show() {
    const mine = ++asked
    which.hidden = !channel.value
    if (channel.value && !build.checkValidity()) {
      version.textContent = 'The builds of a day are counted from 1.'
      return
    }
    try {
      const v = await ask('GET', `/api/pack?${new URLSearchParams(what())}`)
      if (mine === asked) version.textContent = v.inProgress ? `${v.shown}, a build in progress on the way to ${v.line}. In files: ${v.version}` : `${v.shown}, on the channel ${v.channel}`
    } catch (e) {
      if (mine === asked) version.textContent = e.message
    }
  }
  show()
  return [
    el('h2', {}, 'Package'),
    el('p', { id: 'pack-about' }, 'Makes the package people install, for this computer’s platform. The same as: witty pack, with --channel and --build for a testing or nightly build. A date is written into the package only: your witty.json keeps its version.'),
    el('form', { className: 'card', onsubmit: doing(async () => {
      const r = await ask('POST', '/api/pack', what())
      out.replaceChildren(el('p', { className: 'good' }, `Made ${r.file} (${mb(r.size)})`))
    }) },
      el('label', {}, 'What to make', channel),
      which,
      el('p', {}, 'Its version: ', version),
      el('button', { className: 'main' }, 'Make the package')),
    out,
    el('h2', {}, 'Sign it, and make the others'),
    el('p', {}, 'Your key stays out of this page. In a terminal:'),
    json('witty keygen ~/witty.key\nwitty pack --all --key ~/witty.key\nwitty verify dist/*.wmod'),
  ]
}

// ---- The page

const status = () => (!state.folder ? '' : state.busy ? 'Building' : state.running ? 'Running' : 'Stopped')

function draw() {
  const open = !!state.folder
  $('folder').textContent = state.folder ?? ''
  $('run').hidden = !open
  $('run').textContent = state.running ? 'Stop' : 'Start'
  $('status').textContent = status()
  $('status').className = state.running ? 'good' : 'quiet'
  $('tabs').hidden = !open
  if (open) {
    $('tabs').replaceChildren(...Object.entries(TABS).map(([id, [name]]) =>
      el('button', { role: 'tab', type: 'button', id: `tab-${id}`, 'aria-selected': String(id === tab), 'aria-controls': 'main', tabIndex: id === tab ? 0 : -1, onclick: () => go(id) }, name)))
    $('main').setAttribute('role', 'tabpanel')
    $('main').setAttribute('aria-labelledby', `tab-${tab}`)
  }
  openFrame = null
  $('main').replaceChildren(...[open ? TABS[tab][1]() : [el('h2', {}, 'Start with a module'), starting()]].flat(9).filter(Boolean))
}

function go(id) {
  tab = id
  draw()
  $(`tab-${id}`).focus()
}

$('tabs').addEventListener('keydown', (e) => {
  const ids = Object.keys(TABS)
  const by = { ArrowRight: 1, ArrowLeft: -1 }[e.key]
  if (by) go(ids[(ids.indexOf(tab) + by + ids.length) % ids.length])
  else if (e.key === 'Home') go(ids[0])
  else if (e.key === 'End') go(ids.at(-1))
})

$('run').addEventListener('click', doing(async () => {
  if (!state.running) $('status').textContent = 'Building'
  try {
    state = await ask('POST', state.running ? '/api/stop' : '/api/start')
  } finally {
    draw()
  }
}))

/** Looks again, unless that would take away what someone is typing. */
async function changed() {
  const typing = $('main').contains(document.activeElement) && document.activeElement.matches('input, textarea, select')
  const s = await ask('GET', '/api/state')
  state = s
  if (!typing && tab !== 'test') draw()
  else {
    $('run').textContent = s.running ? 'Stop' : 'Start'
    $('status').textContent = status()
  }
}

const news = new EventSource('/api/news')
// What is kept comes again after the line was cut, so it starts from nothing.
news.onopen = () => {
  entries = []
  if (tab === 'activity') draw()
}
news.onmessage = ({ data }) => {
  const { what, is } = JSON.parse(data)
  if (what === 'entry') add(is)
  else if (what === 'say') add({ time: Date.now(), kind: 'tool', data: is })
  else if (what === 'changed') void changed()
  else if (what === 'reload' && openFrame) draw()
  else if (what === 'problems') {
    state.problems = is
    if (tab === 'overview') draw()
  } else if (what === 'test' && tests) {
    tests.tests.push(is)
    if (tab === 'test') draw()
  }
}

look().catch((e) => ($('main').textContent = e.message))
