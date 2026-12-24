// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// The app in a browser or a web view. The app lays every page out with the renderer all apps share, and this puts what it
// says where it says, turns what is selected into calls, and moves focus. It works out no layout itself.

import { ask, connect, saveAs, takes } from './bridge.js'

const $ = (id) => document.getElementById(id)
const app = $('app')
const RTL = ['ar', 'he', 'fa', 'ur', 'ps', 'yi', 'dv', 'ug', 'ckb', 'sd']
const dark = matchMedia('(prefers-color-scheme: dark)')
const still = matchMedia('(prefers-reduced-motion: reduce)')
const contrast = matchMedia('(prefers-contrast: more)')
const touch = matchMedia('(pointer: coarse)')
/** Whether the device has power to spare for a background that moves. */
const strong = (navigator.hardwareConcurrency ?? 4) > 2 && (navigator.deviceMemory ?? 4) > 2
/** How long the lights behind a world's pages take to drift there and back, as `.drifts` has it. */
const DRIFT_MS = 96000

/** What the app is, from /app/state. */
let state
/** The place under everything, and the layers over it. */
let base
let layers = []
const top = () => layers.at(-1) ?? base
/** The one place that is shown alone, in a web view of an app that draws the rest itself. */
const only = new URLSearchParams(location.search).get('only')
/** Tells that app where the place leads, or that it is done. */
const leave = (to = '', as = '') => ask('/app/leave', { route: only, to, as }).catch(failed)

function el(tag, props = {}, ...children) {
  const n = document.createElement(tag)
  for (const [k, v] of Object.entries(props)) {
    if (v === undefined || v === null || v === false) continue
    if (k === 'on') for (const [e, f] of Object.entries(v)) n.addEventListener(e, f)
    else if (k in n && !k.startsWith('aria')) n[k] = v
    else n.setAttribute(k, v === true ? '' : v)
  }
  n.append(...children.flat().filter((c) => c !== null && c !== undefined && c !== false))
  return n
}
/** How many fades were made for shapes: each has a name of its own. */
let shapes = 0
const svg = (box, d, colour) => {
  const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg')
  s.setAttribute('viewBox', box)
  const p = document.createElementNS('http://www.w3.org/2000/svg', 'path')
  p.setAttribute('d', d)
  p.setAttribute('fill', colour)
  p.setAttribute('fill-rule', 'evenodd')
  s.append(p)
  return s
}
const put = (n, r) => Object.assign(n.style, { left: `${r.x}px`, top: `${r.y}px`, width: `${r.w}px`, height: `${r.h}px` })
const isDark = () => (state.look ? state.look === 'dark' : dark.matches)
const isRtl = () => RTL.includes(navigator.language.split('-')[0].toLowerCase())
const key = (node, part) => `${node}\n${part ?? ''}`

// ---- Messages

/** A short message: read out, and gone by itself unless something went wrong. */
function note(n) {
  const { title = '', text = '', tone = '', link = '', detail = '' } = typeof n === 'string' ? { text: n } : n
  const bad = tone === 'danger' || tone === 'error'
  const box = el('div', { className: `note ${bad ? 'danger' : tone}` },
    el('div', {}, title && el('b', {}, title), text && el('span', { title: detail }, text),
      link && el('p', {}, el('button', { type: 'button', on: { click: () => { box.remove(); go({ to: link }) } } }, 'Open'))),
    el('button', { type: 'button', 'aria-label': 'Dismiss', on: { click: () => box.remove() } }, '×'))
  if (bad) box.setAttribute('role', 'alert')
  // A dialog of the system lies over everything else, so what is said while one is open is said in it.
  const over = [...document.querySelectorAll('dialog[open]')].at(-1)
  if (over) over.append($('notes'))
  else if ($('notes').parentNode !== document.body) document.body.append($('notes'))
  $('notes').append(box)
  while ($('notes').children.length > 4) $('notes').firstChild.remove()
  if (!bad) setTimeout(() => box.remove(), 7000)
}
const failed = (e) => note({ title: e.problem?.title ?? '', text: e.problem ? e.problem.detail : e.message, tone: 'danger' })

// ---- Boxes that ask something

/** Opens a box and gives what it closed with; undefined when it was dismissed. */
function box(title, build) {
  return new Promise((done) => {
    let answer
    const before = document.activeElement
    const d = el('dialog', { 'aria-label': title })
    const end = (v) => { answer = v; d.close() }
    d.append(el('div', { className: 'box' }, el('h2', {}, title), build(end)))
    d.addEventListener('close', () => {
      if (d.contains($('notes'))) document.body.append($('notes'))
      d.remove()
      if (before?.isConnected) before.focus({ preventScroll: true })
      done(answer)
    })
    d.addEventListener('click', (e) => { if (e.target === d) d.close() })
    document.body.append(d)
    d.showModal()
    d.querySelector('[autofocus]')?.focus()
  })
}
const button = (label, click, first) => el('button', { type: 'button', className: first ? 'first' : '', on: { click } }, label)

const sure = (question, yes = 'Continue') =>
  box(question, (end) => el('div', { className: 'ends' }, button('Cancel', () => end(false)), button(yes, () => end(true), true)))

const phrase = (words) => box('Are you sure?', (end) => {
  const field = el('input', { autofocus: true, autocomplete: 'off', spellcheck: false })
  const go = button('Continue', () => end(true), true)
  go.disabled = true
  field.addEventListener('input', () => (go.disabled = field.value.trim() !== words))
  field.addEventListener('keydown', (e) => { if (e.key === 'Enter' && !go.disabled) end(true) })
  return [el('label', {}, `Type ${words} to go on.`, field), el('div', { className: 'ends' }, button('Cancel', () => end(false)), go)]
})

const pickOne = (title, options, value) => box(title, (end) => {
  const list = el('div', { className: 'list', role: 'radiogroup', 'aria-label': title }, options.map((o) =>
    el('button', { type: 'button', role: 'radio', 'aria-checked': String(String(o.value) === String(value ?? '')), autofocus: String(o.value) === String(value ?? ''), on: { click: () => end(o.value) } }, o.label || o.value || 'None')))
  list.addEventListener('keydown', (e) => {
    const by = { ArrowDown: 1, ArrowUp: -1 }[e.key]
    if (!by) return
    e.preventDefault()
    const all = [...list.children]
    all[(all.indexOf(document.activeElement) + by + all.length) % all.length].focus()
  })
  return list
})

const letters = () => box('Go to a letter', (end) => el('div', { className: 'letters' }, ['#', ...'ABCDEFGHIJKLMNOPQRSTUVWXYZ'].map((l) => button(l, () => end(l)))))

// ---- The player

/** How often what is on now is asked for, how often the app is told how far it is, and how long before an
 *  address runs out a fresh one is asked for, in seconds. */
const NOW_PLAYING = 15
const TELL = 10
const RENEW_BEFORE = 60
/** What plays: there is one player, and what is played next takes the place of what plays in it. */
let player

const read = async (address) => {
  const r = await fetch(address)
  if (!r.ok) throw new Error(`It answered ${r.status}`)
  return r.json()
}

class Player {
  constructor() {
    this.video = el('video', { controls: true, autoplay: true, autofocus: true })
    this.title = el('b')
    this.subtitle = el('span')
    this.before = button('Previous', () => this.go(-1))
    this.after = button('Next', () => this.go(1))
    const v = this.video
    v.addEventListener('ended', () => this.ended())
    v.addEventListener('pause', () => { if (!v.ended && !this.changing) this.tell() })
    v.addEventListener('error', () => { if (v.getAttribute('src')) this.refused() })
    // One that is played again after its end isn't at its end any more.
    v.addEventListener('playing', () => (this.renewed = this.done = false))
    this.beat = setInterval(() => { if (!v.paused) this.tell() }, TELL * 1000)
    this.news = setInterval(() => { if (!v.paused) this.onNow() }, NOW_PLAYING * 1000)
    this.closed = box('Playing', (end) => {
      this.end = end
      return [v, el('p', { className: 'on', 'aria-live': 'polite' }, this.title, this.subtitle), el('div', { className: 'ends' }, this.before, this.after, button('Close', () => end()))]
    }).then(() => this.close())
    v.closest('.box').classList.add('plays')
  }

  /** Takes what the app says to play: a stream, and the queue it is in when there is one, in the order it plays. */
  take({ stream, queue = [], start = 0 }) {
    this.queue = queue
    this.place = start
    this.load(stream)
  }

  load(stream, at = stream.at ?? 0, paused = false) {
    const v = this.video
    if (this.stream && !(stream.session && this.stream.session === stream.session)) this.tell({ closed: true })
    this.stream = stream
    this.done = false
    this.show()
    clearTimeout(this.renewal)
    if (stream.renew && stream.ttl > 0) this.renewal = setTimeout(() => this.renew(), Math.max(5, stream.ttl - RENEW_BEFORE) * 1000)
    if (stream.contentType && !v.canPlayType(stream.contentType)) return this.cannot()
    this.changing = true
    v.classList.toggle('live', !!stream.live)
    v.muted = !!stream.muted
    v.autoplay = !paused
    v.src = stream.url
    v.addEventListener('loadedmetadata', () => {
      this.changing = false
      if (at > 0 && !stream.live) v.currentTime = at
    }, { once: true })
  }

  show() {
    const s = this.stream
    const picture = s.picture || (s.item ? `/api/app/picture/${encodeURIComponent(s.item)}/poster` : '')
    this.title.textContent = s.title || 'Playing'
    this.subtitle.textContent = s.subtitle ?? ''
    if (this.video.poster !== new URL(picture || 'about:blank', location.href).href) picture ? (this.video.poster = picture) : this.video.removeAttribute('poster')
    this.before.hidden = !this.beside(-1)
    this.after.hidden = !this.beside(1)
    this.after.title = this.beside(1)?.title ?? ''
    this.before.title = this.beside(-1)?.title ?? ''
    if (navigator.mediaSession) navigator.mediaSession.metadata = new MediaMetadata({ title: s.title || 'Playing', artist: s.subtitle ?? '', artwork: picture ? [{ src: picture }] : [] })
  }

  /** What comes after this one or came before it: the queue's, else what the module named. */
  beside(by) {
    if (this.queue.length) return this.queue[this.place + by]
    return by > 0 ? this.stream.next : this.stream.previous
  }

  /** Goes on with what is beside this one. Says whether there was anything. */
  async go(by) {
    const to = this.beside(by)
    if (!to || this.going) return false
    this.going = true
    try {
      if (to.url) this.load(to)
      else {
        // The app gets the queue too, as a view of the module's may play this one, and the queue goes on after it.
        const done = await ask('/app/play', this.queue.length ? { queue: this.queue, start: this.place + by } : to)
        if (this.over) return true
        if (!done.play) {
          this.handed = true
          this.end()
          await top().done(done)
          return true
        }
        this.load(done.play.stream)
      }
      if (this.queue.length) this.place += by
      this.show()
    } catch (e) {
      failed(e)
    } finally {
      this.going = false
    }
    return true
  }

  async ended() {
    this.done = true
    await this.tell()
    if (!this.over) await this.go(1)
  }

  /** Tells the app how far it is, so it goes on from there the next time. */
  tell(more = {}) {
    const s = this.stream
    if (!s || !(s.session || s.keep)) return
    // What was asked for and hasn't begun is still where it was asked to begin.
    const at = this.changing ? (s.at ?? 0) : this.video.currentTime
    return ask('/app/played', { stream: s, at: s.live || !Number.isFinite(at) ? 0 : at, ended: !!this.done, ...more }).catch(() => {})
  }

  async onNow() {
    const s = this.stream
    if (!s?.nowPlaying) return
    const now = await read(s.nowPlaying).catch(() => null)
    if (!now || this.stream !== s) return
    for (const k of ['title', 'subtitle', 'picture']) if (now[k] !== undefined) s[k] = now[k]
    this.show()
  }

  /** Goes on where it is, at a fresh address. */
  async renew() {
    const s = this.stream
    try {
      const fresh = await read(s.renew)
      if (this.over || this.stream !== s) return
      const v = this.video
      this.load(fresh, this.changing ? s.at : v.currentTime, v.paused && !v.error)
    } catch {
      if (this.stream === s && this.video.error) this.cannot()
    }
  }

  /** An address that was refused may have run out: a fresh one is asked for once. */
  refused() {
    if (this.stream.renew && !this.renewed) {
      this.renewed = true
      return this.renew()
    }
    this.cannot()
  }

  cannot() {
    this.changing = false
    note({ title: 'It can’t be played here', text: 'This computer’s web view doesn’t know this kind of media. A server can convert it.', tone: 'danger' })
  }

  close() {
    this.over = true
    if (player === this) player = null
    clearInterval(this.beat)
    clearInterval(this.news)
    clearTimeout(this.renewal)
    this.tell({ closed: true })
    // Closed before its end, the queue waits: with this one, or with the next when this one was over.
    const start = this.place + (this.done ? 1 : 0)
    if (!this.handed && start < this.queue.length && this.queue.length > 1) ask('/app/queue', { do: 'keep', queue: this.queue, start }).catch(() => {})
    this.changing = true
    this.video.pause()
    this.video.removeAttribute('src')
    this.video.load()
    if (navigator.mediaSession) navigator.mediaSession.metadata = null
    systemButtons()
  }
}

/** Plays what the app says to, in the one player. */
const plays = (what) => {
  player ??= new Player()
  systemButtons()
  player.take(what)
}

// ---- What a view takes control of

/** How far Rewind and Fast-forward go, in seconds. */
const SKIP = 10

/** The view that is asked for an action: the one furthest in front that takes it. */
function controlled(action) {
  for (const p of [...layers].reverse().concat(base ?? [])) {
    for (const v of p.views.values()) if (v.link && takes(v.controls, state.players.includes(v.name), action)) return v
  }
}

/** Asks that view. Only what it takes is sent. */
async function control(action, value) {
  const v = controlled(action)
  if (!v) return
  v.last = action
  if ((await v.link.asks('control', { action, ...(value !== undefined && { value }) })) === 'refused') note({ text: `${state.views[v.name]?.title || v.name} can’t do that now.` })
}

/** The media keys. One key for both plays or pauses, whichever the view takes now; with both, the other of the last. */
const MEDIA_KEYS = {
  MediaPlay: () => ['play'],
  MediaPause: () => ['pause'],
  MediaPlayPause: () => {
    const v = controlled('pause')
    return [v && !(v.last === 'pause' && v === controlled('play')) ? 'pause' : 'play']
  },
  MediaStop: () => ['stop'],
  MediaTrackNext: () => ['next'],
  MediaTrackPrevious: () => ['previous'],
  MediaRewind: () => ['skip', -SKIP],
  MediaFastForward: () => ['skip', SKIP],
}

/** Gives a media key to the view that takes it. Says whether there is one; the player's own keys are its own. */
function mediaKey(key) {
  const [action, value] = MEDIA_KEYS[key]?.() ?? []
  if (!action || player || !controlled(action)) return false
  control(action, value)
  return true
}

/** The system's now-playing buttons: the player's while there is one, else what the views take. */
function systemButtons() {
  const session = navigator.mediaSession
  if (!session) return
  const all = {
    play: () => ['play'], pause: () => ['pause'], stop: () => ['stop'], nexttrack: () => ['next'], previoustrack: () => ['previous'],
    seekto: (d) => ['seek', Math.max(0, d.seekTime ?? 0)], seekforward: (d) => ['skip', d.seekOffset || SKIP], seekbackward: (d) => ['skip', -(d.seekOffset || SKIP)],
  }
  for (const [name, what] of Object.entries(all)) {
    const by = { previoustrack: -1, nexttrack: 1 }[name]
    const does = player ? by && (() => player?.go(by)) : controlled(what({})[0]) && ((d) => control(...what(d)))
    try {
      session.setActionHandler(name, does || null)
    } catch {
      // A browser that doesn't know this button.
    }
  }
}

const copy = async (text) => {
  try {
    await navigator.clipboard.writeText(text)
    note({ text: 'Copied', tone: 'success' })
  } catch {
    await box('Copy this', (end) => {
      const field = el('textarea', { readOnly: true, rows: 3, value: text, autofocus: true, on: { focus: (e) => e.target.select() } })
      return [field, el('div', { className: 'ends' }, button('Close', () => end()))]
    })
  }
}

// ---- A place

/** One open place: the page or the view at an address, in the frame or in a layer. */
class Place {
  constructor(root, layer) {
    this.root = root
    this.layer = layer
    this.id = 0
    this.route = ''
    this.at = { page: 0, rows: {}, slides: {}, remembered: {}, menu: {}, frame: {} }
    this.focus = null
    this.asked = new Set()
    this.pictures = new Map()
    this.views = new Map()
    this.turn = 0
    this.scrolls = el('div', { className: 'scrolls', id: layer ? undefined : 'page', tabIndex: -1 })
    this.content = el('div', { className: 'content' })
    this.scrolls.append(this.content)
    this.frame = el('div', { className: 'frame' })
    this.dock = el('div', { className: 'dock' })
    this.shows = el('div', { className: 'shows' })
    root.append(this.frame, this.scrolls, this.dock)
    this.scrolls.addEventListener('scroll', () => this.scrolled(), { passive: true })
  }

  size() {
    return { width: this.width ?? this.root.clientWidth, height: this.height ?? this.root.clientHeight }
  }

  look() {
    return {
      ...this.size(), textScale: parseFloat(getComputedStyle(document.documentElement).fontSize) / 16 || 1,
      rightToLeft: isRtl(), reduceMotion: still.matches, highContrast: contrast.matches, boldText: false,
      dark: isDark(), touch: touch.matches, locale: navigator.language, zone: Intl.DateTimeFormat().resolvedOptions().timeZone,
    }
  }

  /** Asks the app about this place, and gives what it says. */
  say(path, more = {}) {
    return ask(`/app/${path}`, { visit: this.id, look: this.look(), seen: this.at, layer: this.layer || !!only, ...more })
  }

  /** Asks for something that is drawn. Only the last asked for is. */
  async drawn(path, more) {
    const turn = ++this.turn
    const d = await this.say(path, more)
    if (turn === this.turn && !this.ended) this.show(d)
    return d
  }

  redraw() {
    this.wants = true
    this.busy ??= (async () => {
      while (this.wants && !this.ended) {
        this.wants = false
        await this.drawn('draw')
      }
    })().catch((e) => (e.problem?.status === 410 ? this.open(this.route) : failed(e))).finally(() => (this.busy = null))
    return this.busy
  }

  async open(route) {
    this.at = { page: 0, rows: {}, slides: {}, remembered: {}, menu: {}, frame: {} }
    this.focus = null
    this.asked.clear()
    const d = await this.drawn('open', { route })
    this.scrolls.scrollTop = 0
    // A file the app's own player plays starts as its page opens.
    if (d.plays) this.act(d.plays, { node: '', part: '' })
    return d
  }

  /** The page again, as something changed. What is being typed stays. */
  again() {
    if (!this.d || this.d.view) return this.redraw()
    this.asked.clear()
    return this.drawn('again').catch(failed)
  }

  /** What is due now: the live parts that show, and what counts down. */
  async tick() {
    clearTimeout(this.timer)
    if (this.ended || !this.id) return
    if (document.hidden) return void (this.late = true)
    // A field that is being typed in lies over the page, which waits until it is done.
    if (this.content.querySelector('.typed')) return void (this.timer = setTimeout(() => this.tick(), 1000))
    try {
      const { asks } = await this.drawn('tick')
      for (const { node, action } of asks) if (!this.ended) await this.act(action, { node, part: '' })
    } catch (e) {
      // It was closed, or the app is busy: what is there stays, and is brought up to date the next time.
      if (e.problem?.status === 410) return this.redraw()
      this.timer = setTimeout(() => this.tick(), 15000)
    }
  }

  end() {
    this.ended = true
    clearTimeout(this.timer)
    for (const v of this.views.values()) v.link?.end()
    this.views.clear()
    systemButtons()
  }

  // -- Painting

  show(d) {
    const same = this.id === d.visit
    const old = same && this.at.page > 0 && this.d?.page
    if (old && d.page && old.height !== d.page.height) {
      // Sections above may have come in and be higher or lower: what is at the top of the window stays there.
      const kept = old.stops.find((s) => s.rect.y >= this.at.page)
      const now = kept && d.page.stops.find((s) => s.node === kept.node && s.part === kept.part)
      if (now) this.at.page = Math.max(0, this.at.page + now.rect.y - kept.rect.y)
    }
    this.id = d.visit
    this.route = d.route
    this.d = d
    if (!same) {
      this.scrolls.replaceChildren(this.content)
      this.whole?.remove()
      for (const v of this.views.values()) v.link?.end()
      this.views.clear()
      this.shows.replaceChildren()
    }
    colours(d)
    this.keepFocus(() => {
      if (d.frame) this.paint(this.frame, d.frame, 'frame')
      else this.frame.replaceChildren()
      this.dock.hidden = !d.dock
      if (d.dock) {
        put(this.dock, d.dock.at)
        this.paint(this.dock, d.dock.scene, 'dock')
      }
      if (d.view) this.showView(d)
      else {
        this.scrolls.hidden = false
        // The page keeps its height until it is painted, so it doesn't jump.
        this.content.style.height = `${d.page.height}px`
        this.paint(this.content, d.page, 'page')
        this.content.append(this.shows)
        this.placeViews(d.page)
        if (Math.abs(this.scrolls.scrollTop - this.at.page) > 1) this.scrolls.scrollTop = this.at.page
      }
    })
    if (!this.layer) {
      document.title = d.title === state.name ? d.title : `${d.title} · ${state.name}`
      document.documentElement.dir = isRtl() ? 'rtl' : 'ltr'
      if (d.language) document.documentElement.lang = d.language
    }
    this.sized?.(d)
    if (d.note) note(d.note)
    if (d.reread) this.asked.clear()
    clearTimeout(this.timer)
    // The page has nothing going while nothing on it counts down and no part of it is due.
    if (d.next !== undefined && d.next !== null) this.timer = setTimeout(() => this.tick(), Math.min(Math.max(d.next, 0.2), 86400) * 1000)
    this.fetch()
  }

  /** Asks for the rest of what is near the window, once each. */
  async fetch() {
    const wanted = (this.d.page?.wanted ?? []).filter((w) => !this.asked.has(w.url))
    if (!wanted.length || this.fetching) return
    wanted.forEach((w) => this.asked.add(w.url))
    this.fetching = true
    try {
      await this.drawn('more', { wanted })
    } catch (e) {
      failed(e)
    } finally {
      this.fetching = false
      this.fetch()
    }
  }

  paint(host, s, area) {
    const paint = el('div', { className: 'paint', 'aria-hidden': 'true' })
    const told = el('div', { className: 'told' })
    const stops = el('div', { className: 'stops' })
    const whens = []
    // What scrolls has a box that clips it, with a little room for the focus ring around what is in it.
    const rows = (s.scrollers ?? []).map((r) => {
      const inside = el('div', { className: 'in' })
      const n = el('div', { className: `row${r.down ? ' down' : ''}`, tabIndex: -1 }, inside)
      // A carousel rests with a card in the middle: at every multiple of its step.
      const { every, apart } = s.snaps?.find((x) => s.scrollers[x.scroller] === r) ?? {}
      if (every) {
        n.classList.add('snaps')
        for (let at = 0; at <= r.content - r.rect.w + 1; at += every) {
          const rest = el('div', { className: 'rest' })
          rest.style.insetInlineStart = `${at}px`
          inside.append(rest)
        }
        // Where the row is for a stop to be in the middle: beside that one in a cover flow, they stand further out.
        if (apart) n.restOf = (stop) => {
          const left = stop.offsetLeft - 12 + stop.offsetWidth / 2
          const at = (r.from_right ? Math.max(r.content, r.rect.w) - left : left) - r.rect.w / 2
          const by = at - Math.round(Math.abs(n.scrollLeft) / every) * every
          const to = Math.round((at - (Math.abs(by) > apart ? Math.sign(by) * apart : 0)) / every) * every
          return r.from_right ? -to : to
        }
      }
      put(n, { x: r.rect.x - 12, y: r.rect.y - 12, w: r.rect.w + 24, h: r.rect.h + 24 })
      Object.assign(inside.style, r.down ? { height: `${r.content + 24}px` } : { width: `${Math.max(r.content, r.rect.w) + 24}px`, height: '100%' })
      if (r.from_right) n.dir = 'rtl'
      else n.dir = 'ltr'
      const kept = area === 'frame' ? this.at.menu : this.at.rows
      n.addEventListener('scroll', () => {
        const to = Math.abs(r.down ? n.scrollTop : n.scrollLeft)
        if (Math.abs((kept[r.node] ?? 0) - to) < 1) return
        kept[r.node] = to
        if (area !== 'frame' && ((to < r.covers[0] && r.covers[0] > 0) || (to > r.covers[1] && r.covers[1] < r.content - r.rect.w))) this.redraw()
      }, { passive: true })
      return { r, n, inside, at: kept[r.node] ?? 0 }
    })
    const place = (n, rect, i, into) => {
      const row = rows[i]
      if (!row) {
        put(n, rect)
        into.append(n)
        return
      }
      if (!row.n.parentNode) into.append(row.n)
      const { r } = row
      // A row that starts at the right has its content's right end at its own.
      const x = r.from_right ? rect.x - (r.rect.x + r.rect.w - Math.max(r.content, r.rect.w)) : rect.x - r.rect.x
      put(n, { ...rect, x: x + 12, y: rect.y - r.rect.y + 12 })
      row.inside.append(n)
    }
    const pictures = new Map()
    // Some pieces are turned together: a cover that leans, and those of a cover flow, which stand by where their row is.
    const turns = new Map()
    for (const t of s.turns ?? []) for (let i = t.pieces[0]; i < t.pieces[1]; i++) turns.set(i, t)
    const turned = []
    const turn = () => {
      for (const { n, p, t, last } of turned) {
        const row = rows[p.scroller]?.r
        const at = row ? Math.abs(rows[p.scroller].n.scrollLeft) * (row.from_right ? -1 : 1) : 0
        const by = t.flow ? Math.max(-1, Math.min(1, (t.about[0] - (row.rect.x + row.rect.w / 2 + at)) / t.flow.every)) : 0
        n.style.transformOrigin = `${t.about[0] - p.rect.x}px ${t.about[1] - p.rect.y}px`
        n.style.transform = (t.flow ? `translateX(${by * t.flow.apart}px) perspective(${t.flow.eye}px) rotateY(${-by * t.flow.yaw}deg) scale(${1 - (1 - t.flow.size) * Math.abs(by)}) ` : '') + `rotate(${t.tilt ?? 0}deg)`
        if (last) n.style.opacity = Math.abs(by)
      }
    }
    for (const [i, p] of s.pieces.entries()) {
      if (p.paint.kind === 'view') continue
      const n = this.piece(p, pictures)
      if (!n) continue
      if (p.when !== 'always') {
        n.classList.add('when')
        whens.push([p, n])
      }
      n.dataset.node = p.node
      place(n, p.rect, p.scroller, paint)
      const t = turns.get(i)
      if (t) turned.push({ n, p, t, last: t.shaded && i === t.pieces[1] - 1 })
    }
    for (const i of new Set(turned.filter((x) => x.t.flow).map((x) => x.p.scroller))) rows[i].n.addEventListener('scroll', turn, { passive: true })
    if (area === 'page') this.pictures = pictures
    // The rows hold what is painted in them and what is selected in them, so neither is hidden from a
    // screen reader as a whole: what is painted is, piece by piece.
    paint.removeAttribute('aria-hidden')
    for (const n of paint.querySelectorAll('.p')) n.setAttribute('aria-hidden', 'true')

    const byKey = new Map()
    s.stops.forEach((stop, i) => {
      const n = this.stop(stop, s, area)
      n.style.zIndex = String(s.stops.length - i)
      byKey.set(key(stop.node, stop.part), n)
      n.on = (when, on) => {
        for (const [p, w] of whens) if (p.when === when && p.node === stop.node && (p.part ?? '') === (stop.part ?? '')) w.classList.toggle('on', on)
      }
      place(n, stop.rect, stop.scroller, stops)
    })
    this.describe(s, byKey, told, area)
    host.replaceChildren(...[paint, told, stops].map((x) => x))
    // A row was put where its first piece is, and what is selected in it lies over what is painted.
    for (const { n, r, at } of rows) if (at) r.down ? (n.scrollTop = at) : (n.scrollLeft = r.from_right ? -at : at)
    turn()
    this[`${area}Stops`] = byKey
  }

  piece(p, pictures) {
    const { paint, rect } = p
    const n = el('div', { className: 'p' })
    switch (paint.kind) {
      case 'box':
        n.style.background = paint.fill
        if (paint.thick > 0) n.style.border = `${paint.thick}px solid ${paint.line}`
        n.style.borderRadius = `${paint.corner}px`
        return n
      case 'fade':
        n.style.background = `linear-gradient(${paint.down ? 'to bottom' : isRtl() ? 'to left' : 'to right'}, ${paint.from}, ${paint.to})`
        n.style.borderRadius = `${paint.corner}px`
        return n
      case 'glow': {
        const [r, g, b, a] = [1, 3, 5, 7].map((i) => parseInt(paint.colour.slice(i, i + 2), 16))
        const stops = [[0, 1], [25, 0.78], [50, 0.4], [75, 0.11], [100, 0]].map(([at, part]) => `rgb(${r} ${g} ${b} / ${((a / 255) * part).toFixed(3)}) ${at}%`)
        n.style.background = `radial-gradient(closest-side, ${stops.join(', ')})`
        if (this.d?.world?.background?.moves && strong) {
          n.classList.add('drifts')
          // Where it would be by now, so painting the page again doesn't start it anew.
          n.style.animationDelay = `${-(performance.now() % DRIFT_MS)}ms`
        }
        return n
      }
      case 'shape': {
        const s = svg(`0 0 ${rect.w} ${rect.h}`, paint.path, paint.fill)
        s.style.overflow = 'visible'
        const path = s.lastChild
        if (paint.to) {
          const id = `to${++shapes}`
          const make = (name, more) => {
            const x = document.createElementNS('http://www.w3.org/2000/svg', name)
            for (const [k, v] of Object.entries(more)) x.setAttribute(k, v)
            return x
          }
          const fade = make('linearGradient', { id, gradientUnits: 'userSpaceOnUse', x2: paint.down ? 0 : rect.w, y2: paint.down ? rect.h : 0 })
          fade.append(make('stop', { 'stop-color': paint.fill }), make('stop', { offset: 1, 'stop-color': paint.to }))
          s.prepend(fade)
          path.setAttribute('fill', `url(#${id})`)
        }
        if (paint.thick > 0) {
          path.setAttribute('stroke', paint.line)
          path.setAttribute('stroke-width', paint.thick)
        }
        n.append(s)
        return n
      }
      case 'text': {
        const { size, line, weight, font, italic } = paint.style
        Object.assign(n.style, { color: paint.colour, font: `${italic ? 'italic ' : ''}${weight} ${size}px/${line}px "${font}", sans-serif` })
        const side = { start: isRtl() ? 'right' : 'left', centre: 'center', end: isRtl() ? 'left' : 'right' }[paint.align]
        paint.text.forEach((t, i) => {
          const l = el('div', { className: 'line', dir: 'auto' }, t)
          Object.assign(l.style, { top: `${i * line}px`, left: 0, width: `${rect.w}px`, textAlign: side })
          n.append(l)
        })
        return n
      }
      case 'picture': {
        n.style.background = paint.before
        n.style.borderRadius = `${paint.corner}px`
        // The same picture is the same element from one painting to the next, so it never blinks.
        const at = `${paint.url} ${p.node} ${p.part ?? ''}`
        const img = this.pictures.get(at) ?? el('img', { alt: '', decoding: 'async', draggable: false, src: paint.url, on: { error: (e) => (e.target.hidden = true) } })
        img.style.objectFit = paint.fill ? 'cover' : 'contain'
        pictures.set(at, img)
        n.append(img)
        return n
      }
      case 'icon':
        if (!paint.path) return null
        n.append(svg('0 0 24 24', paint.path, paint.colour))
        return n
      case 'code':
        if (!paint.path) return null
        n.style.background = '#fff'
        n.append(svg(`-2 -2 ${paint.side + 4} ${paint.side + 4}`, paint.path, '#000'))
        return n
      default:
        return null
    }
  }

  /** What can be selected: a button of the system's, with nothing to see. */
  stop(stop, s, area) {
    const at = { area, node: stop.node, part: stop.part ?? '' }
    if (stop.does?.search) return this.searchField(stop, at)
    const n = el('div', { className: 'stop', tabIndex: 0, role: stop.action?.type === 'navigate' ? 'link' : 'button' })
    const over = (on) => n.on('hovered', on)
    n.addEventListener('pointerenter', () => over(true))
    n.addEventListener('pointerleave', () => { over(false); n.on('pressed', false) })
    n.addEventListener('pointerdown', () => n.on('pressed', true))
    n.addEventListener('pointerup', () => n.on('pressed', false))
    n.addEventListener('focus', () => {
      this.focus = at
      const group = stop.focus?.group
      if (group) this.at.remembered[group] = stop.node
      if (n.matches(':focus-visible')) n.on('focused', true)
    })
    n.addEventListener('blur', () => n.on('focused', false))
    n.addEventListener('click', () => this.select(stop, at, n))
    n.addEventListener('keydown', (e) => {
      if ((e.key === 'Enter' || e.key === ' ') && !e.repeat) {
        e.preventDefault()
        n.click()
      }
      if (e.key === 'F2') {
        const i = s.stops.indexOf(stop)
        const rename = (s.renames ?? []).find((r) => r.stop === i)
        if (rename) this.act(rename.action, at)
      }
    })
    n.at = at
    return n
  }

  searchField(stop, at) {
    const p = stop.does.search
    let n = this.search
    if (!n || n.dataset.node !== stop.node) {
      n = el('input', { className: 'stop search', type: 'search', value: p.query ?? '', placeholder: p.placeholder ?? '', autocomplete: 'off', spellcheck: false })
      n.dataset.node = stop.node
      n.addEventListener('input', () => {
        clearTimeout(this.typing)
        this.typing = setTimeout(() => {
          const words = n.value.trim()
          if (words && words.length < (p.minLength ?? 0)) return
          this.asked.clear()
          this.drawn('param', { set: { q: n.value } }).catch(failed)
        }, p.debounceMs ?? 250)
      })
      n.addEventListener('focus', () => (this.focus = n.at))
      this.search = n
    }
    n.at = at
    const line = 24
    n.style.paddingInlineStart = `${line + 20}px`
    n.style.color = 'var(--fg)'
    return n
  }

  /** The page for a screen reader: the renderer's own tree. What can be selected has its words, and the
   *  rest (headings, lists, what a picture shows) is there with nothing to see. */
  describe(s, stops, told, area) {
    const ids = `${this.layer ? `l${layers.indexOf(this)}` : 'b'}-${area}`
    const made = s.access.map((a, i) => {
      const own = stops.get(key(a.node, a.part)) ?? (a.part === 'control' ? stops.get(key(a.node, '')) : undefined)
      const [role, level] = a.role.split(' ')
      const acts = own && !['listitem', 'group', 'heading', 'text', 'list', 'main', 'img', 'region'].includes(role)
      const n = acts ? own : el('div')
      n.owns ??= []
      n.id ||= `${ids}-${i}`
      if (own && !acts) (own.setAttribute('aria-label', a.label), (own.id ||= `${ids}-s${i}`), n.owns.push(own.id))
      if (role === 'text') n.textContent = a.label
      else {
        n.setAttribute('role', role === 'main' && this.layer ? 'group' : { select: 'combobox', field: 'textbox', secret: 'textbox', toggle: 'switch' }[role] ?? role)
        if (a.label) n.setAttribute('aria-label', a.label)
      }
      if (level) n.setAttribute('aria-level', level)
      if (a.place) (n.setAttribute('aria-posinset', a.place[0]), n.setAttribute('aria-setsize', a.place[1]))
      if (a.selected) n.setAttribute(role === 'tab' ? 'aria-selected' : 'aria-current', role === 'tab' ? 'true' : 'page')
      else if (role === 'tab') n.setAttribute('aria-selected', 'false')
      if (a.expanded !== undefined) n.setAttribute('aria-expanded', a.expanded)
      if (a.checked !== undefined) n.setAttribute('aria-checked', a.mixed ? 'mixed' : a.checked)
      if (a.disabled) n.setAttribute('aria-disabled', 'true')
      if (a.progress !== undefined) n.setAttribute('aria-description', `${a.progress}%`)
      if (a.range) for (const [k, v] of [['valuemin', a.range.min], ['valuemax', a.range.max], ['valuenow', a.range.now], ['valuetext', a.range.text]]) n.setAttribute(`aria-${k}`, v)
      if (!acts) {
        put(n, a.rect)
        told.append(n)
      }
      if (a.place?.[1] > 1 && role === 'group' && area === 'page') this.slides(a, stops, told)
      return n
    })
    s.access.forEach((a, i) => { if (a.parent !== undefined && made[a.parent] !== made[i]) made[a.parent].owns.push(made[i].id) })
    for (const n of made) if (n.owns.length) n.setAttribute('aria-owns', [...new Set(n.owns)].join(' '))
  }

  /** The buttons that turn a banner's slides. */
  slides(a, _stops, told) {
    const [now, count] = a.place
    const turn = (by) => () => {
      this.at.slides[a.node] = (now - 1 + by + count) % count
      this.redraw()
    }
    for (const [by, label, side] of [[-1, 'The one before', 'left'], [1, 'The next one', 'right']]) {
      const n = el('button', { className: 'turn', type: 'button', 'aria-label': label, on: { click: turn(isRtl() ? -by : by) } }, side === 'left' ? '‹' : '›')
      Object.assign(n.style, { top: `${a.rect.y + a.rect.h / 2 - 20}px`, left: side === 'left' ? `${a.rect.x + 8}px` : `${a.rect.x + a.rect.w - 48}px`, color: '#fff', zIndex: 5 })
      told.append(n)
    }
  }

  // -- Focus

  /** Paints without losing what has focus, or where it is in a field. */
  keepFocus(paint) {
    const had = this.root.contains(document.activeElement) ? document.activeElement : null
    const typing = had === this.search && had ? [had.selectionStart, had.selectionEnd] : null
    const visible = had?.matches(':focus-visible')
    paint()
    if (!had || had === this.scrolls || this.root.contains(document.activeElement)) return
    const n = typing ? this.search : this.focus && this.found(this.focus)
    if (!n?.isConnected) return this.scrolls.focus({ preventScroll: true })
    n.focus({ preventScroll: true, focusVisible: visible })
    if (typing) n.setSelectionRange(...typing)
  }

  found(at) {
    return this[`${at.area}Stops`]?.get(key(at.node, at.part))
  }

  focusOn(at) {
    const n = this.found(at)
    if (!n) return false
    n.focus({ preventScroll: true, focusVisible: true })
    const row = n.closest('.row')
    if (row?.restOf) {
      const behavior = still.matches ? 'auto' : 'smooth'
      row.scrollTo({ left: row.restOf(n), behavior })
      row.scrollIntoView({ block: 'nearest', behavior })
    } else row && n.scrollIntoView({ block: 'nearest', inline: row.classList.contains('snaps') ? 'center' : 'nearest', behavior: still.matches ? 'auto' : 'smooth' })
    return true
  }

  async move(towards) {
    if (this.d?.view) return
    for (let i = 0; i < 6; i++) {
      const from = this.focus ?? { area: 'page', node: '', part: '' }
      const to = await this.say('move', { ...from, towards })
      if (!to) return
      if (Math.abs(to.page - this.at.page) > 1) {
        this.at.page = to.page
        this.scrolls.scrollTo({ top: to.page, behavior: still.matches || to.scroll ? 'auto' : 'smooth' })
      }
      if (to.scroll) {
        await this.redraw()
        continue
      }
      if (!this.focusOn(to)) {
        this.focus = to
        await this.redraw()
        this.focusOn(to)
      }
      return
    }
  }

  /** Goes through the guide the focus is in. Says whether the key did anything there. */
  async guide(k, shift) {
    const at = this.focus
    if (at?.area !== 'page') return false
    const went = await this.say('guide', { node: at.node, key: k, shift })
    if (!went) return false
    if (went.act) {
      await this.act(went.act, at)
      return true
    }
    this.at.page = went.to.page
    this.scrolls.scrollTo({ top: went.to.page, behavior: 'auto' })
    this.focus = went.to
    if (!this.focusOn(went.to)) {
      await this.redraw()
      this.focusOn(went.to)
    }
    return true
  }

  scrolled() {
    const y = this.scrolls.scrollTop
    this.at.page = y
    const [from, to] = this.d?.page?.covers ?? [0, Infinity]
    const over = y > 4
    if (over !== !!this.at.frame.scrolled) {
      this.at.frame.scrolled = over
      this.redraw()
    } else if (y < from && from > 0 || y > to && to < this.d.page.height) this.redraw()
  }

  // -- Selecting

  async select(stop, at, n) {
    if (n.getAttribute('aria-disabled') === 'true') return
    if (at.area === 'frame') {
      const { action, frame } = await this.say('pick', at)
      this.at.frame = frame
      if (action) return this.act(action, at)
      return this.redraw()
    }
    const does = stop.does
    if (does?.control) return this.control(does.control, does.title, stop, at)
    if (does?.choice) return this.choose(does.choice)
    if (does?.more) return this.drawn('more', { wanted: [{ node: stop.node, url: does.more.url }] }).catch(failed)
    if (at.part === 'clear') {
      this.search.value = ''
      return this.drawn('param', { set: { q: '' } }).catch(failed)
    }
    if (stop.action) return this.act(stop.action, at)
  }

  async choose(c) {
    const value = await pickOne(c.label, c.options ?? [], c.value)
    if (value === undefined) return
    const set = { [c.name]: String(value) }
    // The order that is chosen already is turned round.
    if (c.name === 'sort') set.desc = String(value) === String(c.value) ? (c.desc ? '0' : '1') : ''
    this.asked.clear()
    this.at.page = 0
    return this.drawn('param', { set }).catch(failed)
  }

  /** Does what something on the page says. */
  async act(action, at) {
    if (action.confirm && !(await sure(action.confirm))) return
    if (action.phrase && !(await phrase(action.phrase))) return
    // There is no one else to ask for a password: the app is the person's own, on their own computer.
    if (action.reauth && !action.confirm && !(await sure('Do this now?'))) return
    if (action.type === 'upload') {
      const file = await this.file(action.params ?? {})
      if (!file) return
      try {
        const { upload } = await ask(`/app/upload?${new URLSearchParams({ name: file.name })}`, file, { 'content-type': file.type || 'application/octet-stream' })
        action = { ...action, params: { ...action.params, upload } }
      } catch (e) {
        return failed(e)
      }
    }
    const under = this.layer ? (layers[layers.indexOf(this) - 1] ?? base).id : null
    try {
      await this.done(await this.say('act', { under, node: at.node, part: at.part, action }), at)
    } catch (e) {
      failed(e)
    }
  }

  file({ accept = [], maxMb = 0 }) {
    return new Promise((done) => {
      const n = el('input', { type: 'file', accept: accept.join(','), hidden: true })
      n.addEventListener('change', () => {
        const f = n.files[0]
        n.remove()
        const most = Math.min(maxMb || 512, 512)
        if (f && f.size > most * 1024 * 1024) (note({ text: `That file is more than ${most} MB.`, tone: 'danger' }), done(null))
        else done(f)
      })
      n.addEventListener('cancel', () => (n.remove(), done(null)))
      document.body.append(n)
      n.click()
    })
  }

  /** Does what the app answered: what is wrong first, then the page, then where to go, then the word. */
  async done(a) {
    if (a.wrong) {
      await this.redraw()
      const bad = this.d.page?.stops.find((s) => s.does?.control?.error)
      if (bad) this.focusOn({ area: 'page', node: bad.node, part: bad.part ?? '' })
      return
    }
    if (a.play) return plays(a.play)
    if (a.copy !== undefined) return copy(a.copy)
    if (a.download) return saveAs(a.download.url, a.download.name || 'download')
    if (a.back) return back()
    if (a.choices) {
      if (!a.choices.length) return note('This page has nothing to choose here.')
      const which = a.choices.length === 1 ? 0 : await pickOne('Filter by', a.choices.map((c, i) => ({ value: i, label: c.choice.label })))
      if (which !== undefined) await this.choose(a.choices[which].choice)
      return
    }
    if (a.letters !== undefined) {
      const letter = await letters()
      if (!letter) return
      const { node } = await this.say('jump', { list: a.letters, letter })
      await this.redraw()
      const there = this.d.page.stops.find((s) => s.node === node)
      if (there) (this.scrolls.scrollTo({ top: Math.max(0, there.rect.y - 120) }), this.focusOn({ area: 'page', node, part: '' }))
      else note(`Nothing starts with ${letter}.`)
      return
    }
    if (a.close && this.layer) closeLayer(this)
    if (!this.ended) await this.redraw()
    if (a.close) await top().redraw()
    if (a.go) await go(a.go)
    if (a.note) note(a.note)
  }

  /** Changes a control, with a field of the system where something is typed. */
  async control(c, title, stop, at) {
    const set = async (value) => {
      const under = this.layer ? (layers[layers.indexOf(this) - 1] ?? base).id : null
      try {
        await this.done(await this.say('set', { under, node: stop.node, value }))
      } catch (e) {
        failed(e)
      }
    }
    switch (c.type) {
      case 'switch':
      case 'check':
        return set(!c.value)
      case 'radio':
        return set(true)
      case 'select': {
        const v = await pickOne(title, c.options ?? [], c.value)
        return v === undefined ? undefined : set(v)
      }
      case 'slider': {
        const v = await box(title, (end) => {
          const n = el('input', { type: 'range', autofocus: true, min: c.min ?? 0, max: c.max ?? 100, step: c.step || 1, value: c.value ?? c.min ?? 0, 'aria-label': title })
          const shown = el('output', {}, `${n.value} ${c.unit ?? ''}`)
          n.addEventListener('input', () => (shown.textContent = `${n.value} ${c.unit ?? ''}`))
          return [el('label', {}, shown, n), el('div', { className: 'ends' }, button('Cancel', () => end()), button('OK', () => end(Number(n.value)), true))]
        })
        return v === undefined ? undefined : set(v)
      }
      case 'colour': {
        const v = await box(title, (end) => {
          const n = el('input', { type: 'color', autofocus: true, value: /^#[0-9a-f]{6}/i.test(c.value ?? '') ? c.value.slice(0, 7) : '#808080', 'aria-label': title })
          return [el('label', {}, 'Colour ', n), el('div', { className: 'ends' }, button('Cancel', () => end()), c.allowEmpty && button('No colour', () => end('')), button('OK', () => end(n.value), true))]
        })
        return v === undefined ? undefined : set(v)
      }
      default:
        return c.multiline || c.type === 'list' || Array.isArray(c.value) ? this.lines(c, title, set) : this.typed(c, title, stop, at, set)
    }
  }

  async lines(c, title, set) {
    const list = Array.isArray(c.value)
    const v = await box(title, (end) => {
      const n = el('textarea', { rows: 8, autofocus: true, spellcheck: false, value: list ? c.value.join('\n') : (c.value ?? ''), placeholder: c.placeholder ?? '', 'aria-label': title })
      if (c.maxLength) n.maxLength = c.maxLength
      return [el('label', {}, c.placeholder ?? '', n), el('div', { className: 'ends' }, button('Cancel', () => end()), button('OK', () => end(n.value), true))]
    })
    if (v !== undefined) await set(list ? v.split('\n').map((l) => l.trim()).filter(Boolean) : v)
  }

  /** A field over the box the page drew for it. */
  typed(c, title, stop, at, set) {
    const line = this.d.page.pieces.filter((p) => p.node === stop.node && p.paint.kind === 'box' && p.paint.thick > 0 && p.when === 'always' && p.rect.w > 60 && p.rect.w < stop.rect.w).sort((a, b) => b.rect.w - a.rect.w)[0]
    const secret = c.type === 'secret'
    const pin = c.input === 'pin'
    const kind = secret ? 'password' : ({ url: 'url', email: 'email', time: 'time', date: 'date' }[c.input] ?? 'text')
    const n = el('input', { className: 'typed', type: kind, value: secret ? '' : (c.value ?? ''), placeholder: secret && c.hasValue ? 'Type a new one' : (c.placeholder ?? ''), 'aria-label': title, 'aria-invalid': c.error ? 'true' : undefined, autocomplete: c.autocomplete || 'off', spellcheck: false })
    if (c.input === 'number') n.inputMode = 'decimal'
    if (pin) n.inputMode = 'numeric'
    if (c.maxLength) n.maxLength = c.maxLength
    put(n, line?.rect ?? stop.rect)
    const show = secret && c.reveal ? el('button', { type: 'button', className: 'plain', 'aria-pressed': 'false' }, 'Show') : null
    let over = false
    const end = async (keep) => {
      if (over) return
      over = true
      const value = n.value
      n.remove()
      show?.remove()
      const changed = secret ? value !== '' : value !== String(c.value ?? '')
      if (keep && changed) {
        const number = c.input === 'number' && value.trim() !== '' && Number.isFinite(Number(value))
        await set(number ? Number(value) : value)
      }
    }
    const next = async (keep) => (await end(keep), this.focusOn(at))
    n.addEventListener('blur', (e) => { if (e.relatedTarget !== show) end(true) })
    n.addEventListener('keydown', (e) => {
      e.stopPropagation()
      if (e.key === 'Enter') next(true)
      if (e.key === 'Escape') (e.preventDefault(), next(false))
    })
    this.content.append(n)
    if (show) {
      const r = line?.rect ?? stop.rect
      Object.assign(show.style, { position: 'absolute', left: `${r.x}px`, top: `${r.y + r.h + 4}px`, zIndex: 5 })
      show.addEventListener('click', () => {
        n.type = n.type === 'password' ? 'text' : 'password'
        show.textContent = n.type === 'password' ? 'Show' : 'Hide'
        show.setAttribute('aria-pressed', String(n.type !== 'password'))
        n.focus()
      })
      this.content.append(show)
    }
    n.style.zIndex = '4'
    n.focus()
    n.select()
  }

  // -- The module's views

  link(frame, view, size) {
    const held = { frame, link: null, name: view.name, controls: null }
    frame.addEventListener('load', () => {
      held.link?.end()
      held.controls = null
      held.link = connect(frame, {
        state, view, theme: viewLook, note, go: (route) => go({ to: route }), play: (s) => plays({ stream: s }),
        plays: async (what) => { const done = await ask('/app/play', what); if (done.note) throw new Error(done.note.text || done.note.title); await top().done(done) },
        key: (k) => { if (['Escape', 'GoBack', 'BrowserBack'].includes(k)) back(true); else mediaKey(k) }, size,
        controls: (actions) => { held.controls = actions; systemButtons() },
        close: (result) => this.closed(result),
      })
      systemButtons()
    })
    return held
  }

  makeFrame(view) {
    const features = { fullscreen: 'fullscreen', autoplay: 'autoplay', gamepad: 'gamepad', 'clipboard-write': 'clipboard-write', motion: ['accelerometer', 'gyroscope'] }
    const meta = state.views[view.name] ?? {}
    const allowed = (meta.features ?? []).flatMap((f) => features[f] ?? [])
    const box = `allow-scripts${(meta.features ?? []).includes('pointer-lock') ? ' allow-pointer-lock' : ''}`
    return el('iframe', { title: meta.title || view.name, sandbox: box, allow: allowed.map((a) => `${a} *`).join('; '), allowFullscreen: allowed.includes('fullscreen'), src: `${state.viewsAt}${view.name}/index.html` })
  }

  /** The views a page has in it. One stays as it is while the page around it is painted again. */
  placeViews(s) {
    const seen = new Set()
    for (const p of s.pieces.filter((p) => p.paint.kind === 'view')) {
      const name = p.paint.name.replace(`${state.module}.`, '')
      if (!state.views[name]) continue
      seen.add(p.node)
      let v = this.views.get(p.node)
      if (!v) {
        const view = { name, params: { ...p.paint.params, ...(p.paint.library && { library: p.paint.library }) } }
        const frame = this.makeFrame(view)
        v = this.link(frame, view, (h) => (frame.style.height = `${Math.min(h, v.most)}px`))
        this.views.set(p.node, v)
        this.shows.append(frame)
      }
      v.most = p.rect.h
      put(v.frame, p.rect)
    }
    for (const [node, v] of this.views) {
      if (seen.has(node)) continue
      v.link?.end()
      v.frame.remove()
      this.views.delete(node)
      systemButtons()
    }
  }

  /** A view that is the whole place. */
  showView(d) {
    this.scrolls.hidden = true
    const [t, r, b, l] = d.view.whole ? [0, 0, 0, 0] : d.insets
    if (!this.whole?.isConnected) {
      const frame = this.makeFrame(d.view)
      const bar = d.view.whole && !only && el('div', { className: 'bar' }, el('button', { type: 'button', className: 'plain', on: { click: () => back() } }, 'Back'), el('h1', {}, d.title))
      this.whole = el('div', { className: 'whole' }, bar, el('div', { className: 'fills' }, frame))
      this.views.set('', this.link(frame, d.view, (h) => this.tall?.(h)))
      this.root.append(this.whole)
      frame.addEventListener('load', () => frame.focus(), { once: true })
    }
    this.frame.hidden = d.view.whole
    Object.assign(this.whole.style, { top: `${t}px`, right: `${r}px`, bottom: `${b}px`, left: `${l}px`, zIndex: d.view.whole ? 3 : 1 })
  }

  async closed(result) {
    if (only && !this.layer) return leave()
    const next = this.layer ? null : await after(this)
    if (this.layer) closeLayer(this)
    else if (next?.go) {
      // It closed itself, so it isn't asked to stop on the way.
      for (const v of this.views.values()) {
        v.link?.end()
        v.link = null
      }
      return go({ ...next.go, as: 'replace' })
    }
    else back(true, true)
    if (next) await top().done(next)
    // The folders a view found are added as if they were chosen one by one.
    for (const path of result?.folders ?? []) await base.act({ type: 'command', op: 'wittyapp:add', params: { values: { path } } }, { node: '', part: '' })
  }

  /** Whether a view here used Back itself. */
  async took() {
    for (const v of this.views.values()) if (v.link && (await v.link.asks('back'))) return true
    return false
  }

  /**
   * Whether the views here may be closed: each is asked to stop first, and one that still saves, or that
   * says nothing for 15 seconds, stays open unless the person closes it all the same. While they are asked,
   * a second Back or link does nothing.
   */
  async stopped() {
    if (this.stopping) return false
    this.stopping = true
    try {
      return await this.mayClose()
    } finally {
      this.stopping = false
    }
  }

  async mayClose() {
    const anyway = () => sure('This isn’t finished, and what isn’t saved is lost. Close it anyway?', 'Close anyway')
    for (const v of this.views.values()) {
      if (!v.link) continue
      const answer = v.link.asks('control', { action: 'stop' })
      let said = await Promise.race([answer, new Promise((ok) => setTimeout(ok, 500, 'busy'))])
      if (said === 'busy') {
        said = await box('One moment', (end) => {
          answer.then(end)
          return el('div', {}, el('p', { role: 'status' }, 'It is finishing what it was doing.'), el('div', { className: 'ends' }, button('Keep open', () => end('stay')), button('Close anyway', () => end('ask'))))
        })
        if (said === undefined || said === 'stay') return false
      }
      if (said === 'silent') {
        const title = `${state.views[v.name]?.title || state.name} isn’t answering`
        const close = await box(title, (end) => el('div', {}, el('p', { role: 'alert' }, 'What it hasn’t saved may be lost if you close it.'),
          el('div', { className: 'ends' }, button('Keep open', () => end(false), true), button('Close anyway', () => end(true)))))
        if (!close) return false
      }
      if ((said === 'refused' || said === 'ask') && !(await anyway())) return false
    }
    return true
  }
}

/** Closes a layer when what is in it may be closed. */
async function endLayer(p) {
  if (!p.ended && (await p.stopped())) closeLayer(p)
}

// ---- The look

function colours(d) {
  const s = document.documentElement.style
  for (const [k, v] of Object.entries(d.colours)) s.setProperty(`--${k}`, v)
  for (const [k, v] of Object.entries(d.corners)) s.setProperty(`--${k}`, `${v}px`)
  s.colorScheme = isDark() ? 'dark' : 'light'
  s.fontSize = ''
}

/** The families a world's theme may name. */
const FAMILIES = { plain: '"Inter", system-ui, sans-serif', narrow: '"Witty Narrow", sans-serif', mono: '"Witty Mono", monospace', serif: '"Witty Serif", serif' }

function viewLook() {
  const world = top()?.d?.world ?? base?.d?.world
  const c = top()?.d?.colours ?? base?.d?.colours ?? {}
  return {
    mode: world?.scheme ?? (isDark() ? 'dark' : 'light'),
    ...(world?.values && { values: world.values }),
    ...(world?.shape && { controlRadius: world.shape.button }),
    ...(world?.heading && { headingFont: FAMILIES[world.heading] }),
    tokens: {
      surface: c.bg, surfaceRaised: c.bg2, text: c.fg, textMuted: c.fg2, accent: c.accent, onAccent: c.accentFg, border: c.border, field: c.bg3,
      danger: c.danger, focus: c.focus, radius: world?.shape?.field ?? base?.d?.corners?.field ?? 8, font: FAMILIES[world?.body] ?? FAMILIES.plain,
    },
  }
}

async function everything(what) {
  for (const p of [base, ...layers]) await p[what]()
}

async function relook() {
  await everything('redraw')
  for (const p of [base, ...layers]) for (const v of p.views.values()) v.link?.tells('theme.changed', viewLook())
}

// ---- Going places

/** Opens a place: over the page as a layer, in place of this one, or as the next. */
async function go({ to, as = '' }) {
  if (only) return (await base.stopped()) && leave(to, as)
  const view = /^\/view\/([^/?]+)/.exec(to)?.[1]
  const layer = as === 'layer' || (view && state.views[decodeURIComponent(view)]?.display === 'dialog')
  try {
    if (layer) return await openLayer(to)
    // What a layer leads to is under it, unless it goes on inside it.
    if (as === 'replace' && layers.length) {
      const l = layers.at(-1)
      return (await l.stopped()) && (await l.open(to))
    }
    for (const p of [...layers, base]) if (!(await p.stopped())) return
    while (layers.length) closeLayer(layers.at(-1))
    keepPlace()
    if (as !== 'replace') history.pushState({ n: (history.state?.n ?? 0) + 1 }, '')
    await base.open(to)
    keepPlace()
    if (!base.d.view) base.scrolls.focus({ preventScroll: true })
  } catch (e) {
    failed(e)
  }
}

/** Notes where the page is, for when it is come back to. */
function keepPlace() {
  if (!base?.id) return
  history.replaceState({ n: history.state?.n ?? 0, visit: base.id, route: base.route, at: base.at, focus: base.focus }, '')
}

/** Tells the app that a view which played or read something is closed, and gives what comes next in its queue. */
async function after(p) {
  if (only || !p.d?.view?.whole || !p.route) return null
  const next = await ask('/app/closed', { route: p.route }).catch(() => null)
  return next && Object.keys(next).length ? next : null
}

async function comeBack(s) {
  while (layers.length) closeLayer(layers.at(-1))
  const next = await after(base)
  await shows(s)
  if (next) await base.done(next)
}

async function shows(s) {
  if (!s?.route) return base.open('/').catch(failed)
  Object.assign(base, { id: s.visit, at: s.at, focus: s.focus })
  base.asked.clear()
  // What was there before is drawn as it was, and then brought up to date.
  try {
    await base.drawn('draw')
  } catch {
    await base.open(s.route).catch(failed)
    return
  }
  if (!base.d.view) base.scrolls.scrollTop = s.at.page
  if (s.focus) base.focusOn(s.focus)
  await base.again()
}

/** Goes back: out of a view that uses it, out of a layer, out of an open menu, or to the place before. */
/** Goes back. `asked`: the view in front didn't use Back. `done`: it closed itself, so it isn't asked to stop. */
async function back(asked = false, done = false) {
  const p = top()
  if (!asked && p.views.size && (await p.took())) return
  if (p.layer) return done ? closeLayer(p) : endLayer(p)
  const f = p.at.frame
  if (f.more || f.group || (f.drawer !== undefined && f.drawer !== null)) {
    Object.assign(f, { more: false, group: '', drawer: null })
    return p.redraw()
  }
  if (!only && !(history.state?.n > 0)) return
  if (!done && !(await p.stopped())) return
  if (only) return leave()
  agreed = true
  history.back()
}

async function openLayer(route) {
  const before = document.activeElement
  const title = el('h1', {}, '')
  const holds = el('div', { className: 'holds' })
  const d = el('dialog', { className: 'layer' }, el('div', { className: 'bar' }, title, el('button', { type: 'button', className: 'plain', on: { click: () => endLayer(p) } }, 'Close')), holds)
  const root = el('div', { className: 'place' })
  holds.append(root)
  const p = new Place(root, true)
  p.dialog = d
  p.before = before
  const fit = (high) => {
    p.width = Math.min(640, innerWidth - 24)
    p.height = Math.max(200, Math.min(high ?? 720, innerHeight - 100))
    Object.assign(holds.style, { width: `${p.width}px`, height: `${p.height}px` })
  }
  fit()
  p.fit = fit
  p.tall = (h) => fit(h)
  p.sized = (x) => {
    title.textContent = x.title
    d.setAttribute('aria-label', x.title)
    // As high as what is in it, up to what fits.
    if (x.page) holds.style.height = `${Math.max(200, Math.min(x.page.height + (x.dock?.at.h ?? 0), innerHeight - 100))}px`
  }
  d.addEventListener('cancel', (e) => { e.preventDefault(); back() })
  layers.push(p)
  document.body.append(d)
  d.showModal()
  try {
    await p.open(route)
    if (!p.d.view) p.move('down')
  } catch (e) {
    closeLayer(p)
    throw e
  }
}

function closeLayer(p) {
  if (p.ended) return
  p.end()
  layers = layers.filter((l) => l !== p)
  if (p.dialog.contains($('notes'))) document.body.append($('notes'))
  p.dialog.close()
  p.dialog.remove()
  const under = top()
  if (p.before?.isConnected) p.before.focus({ preventScroll: true })
  else if (under.focus) under.focusOn(under.focus)
}

// ---- Keys, sizes and what the app tells

/** The keys a page may give something to do, as a remote and a keyboard name them. */
const PAGE_KEYS = {
  ColorF0Red: 'red', ColorF1Green: 'green', ColorF2Yellow: 'yellow', ColorF3Blue: 'blue',
  MediaPlay: 'play', MediaPlayPause: 'play', Info: 'info', ContextMenu: 'menu',
}

/** The letters that stand for a controller's keys, where the page has a use for them and nobody types. */
const LETTER_KEYS = { x: 'x', y: 'y', '[': 'l1', ']': 'r1', m: 'start', i: 'select' }

/** The keys that go through a guide by pages, by days and to now, which the app knows the way of. */
const GUIDE_KEYS = ['PageUp', 'PageDown', 'ChannelUp', 'ChannelDown', 'Home', 'End', 'MediaRewind', 'MediaFastForward', 'MediaTrackPrevious', 'MediaTrackNext', 'Guide']

/** What a key does to a page that has no guide around the focus. */
const scrollBy = (p, k) => {
  const s = p.scrolls
  const top = { PageUp: s.scrollTop - s.clientHeight * 0.9, PageDown: s.scrollTop + s.clientHeight * 0.9, Home: 0, End: s.scrollHeight }[k]
  if (top !== undefined) s.scrollTo({ top, behavior: still.matches ? 'auto' : 'smooth' })
}

addEventListener('keydown', (e) => {
  if (e.defaultPrevented || !base) return
  const boxed = document.querySelector('dialog[open]:not(.layer)')
  if (boxed) return
  const typing = e.target.matches?.('input, textarea, select')
  if (e.key === 'Tab') {
    // In the order the page is read in: what is in a row that scrolls is elsewhere in the document.
    const p = top()
    const all = [p.frameStops, p.pageStops, p.dockStops].flatMap((m) => [...(m?.values() ?? [])]).filter((n) => n.isConnected)
    const next = all[all.indexOf(document.activeElement) + (e.shiftKey ? -1 : 1)]
    if (all.includes(document.activeElement) && next) {
      e.preventDefault()
      next.focus({ focusVisible: true })
    }
    return
  }
  // In a guide these go through its pages and days.
  if (!typing && !(top().d?.guide && GUIDE_KEYS.includes(e.key)) && mediaKey(e.key)) return e.preventDefault()
  const own = PAGE_KEYS[e.key]
  if (own && !typing) {
    e.preventDefault()
    const p = top()
    const at = p.focus ?? { area: 'page', node: '', part: '' }
    p.say('key', { node: at.area === 'page' ? at.node : '', key: own }).then((action) => action && p.act(action, at)).catch(failed)
    return
  }
  const letter = !typing && !e.altKey && !e.ctrlKey && !e.metaKey && !e.repeat && LETTER_KEYS[e.key.toLowerCase()]
  if (letter) {
    const p = top()
    const at = p.focus ?? { area: 'page', node: '', part: '' }
    p.say('key', { node: at.area === 'page' ? at.node : '', key: letter }).then((action) => action && p.act(action, at)).catch(failed)
    return
  }
  const guided = GUIDE_KEYS.includes(e.key) || (e.shiftKey && (e.key === 'ArrowLeft' || e.key === 'ArrowRight'))
  if (guided && !typing && !e.altKey && !e.ctrlKey && !e.metaKey && top().d?.guide) {
    e.preventDefault()
    const p = top()
    const { key: k, shiftKey } = e
    p.moving ??= p.guide(k, shiftKey).then((did) => did || scrollBy(p, k)).catch(failed).finally(() => (p.moving = null))
    return
  }
  const arrow = { ArrowUp: 'up', ArrowDown: 'down', ArrowLeft: 'left', ArrowRight: 'right' }[e.key]
  if (arrow && !e.altKey && !e.ctrlKey && !e.metaKey && !(typing && (arrow === 'left' || arrow === 'right'))) {
    e.preventDefault()
    const p = top()
    // One step at a time, however long the key is held.
    p.moving ??= p.move(arrow).catch(failed).finally(() => (p.moving = null))
  } else if (e.key === 'Escape' || e.key === 'BrowserBack' || (e.altKey && e.key === 'ArrowLeft') || (e.metaKey && e.key === '[')) {
    e.preventDefault()
    back()
  } else if ((e.ctrlKey || e.metaKey) && e.key === ',') {
    e.preventDefault()
    go({ to: '/settings' })
  } else if ((e.ctrlKey || e.metaKey) && e.key === 'f' && base.d?.frame?.stops.some((s) => s.action?.to === '/search' || s.node === 'search')) {
    e.preventDefault()
    go({ to: '/search' }).then(() => base.search?.focus())
  }
})
/** Whether what is open was already asked to stop, by the app's own Back. */
let agreed = false
addEventListener('popstate', async (e) => {
  if (!base) return
  const stay = async () => {
    for (const p of [...layers].reverse().concat(base)) if (!(await p.stopped())) return true
    return false
  }
  if (!agreed && (await stay())) return history.pushState({ n: (e.state?.n ?? 0) + 1 }, '')
  agreed = false
  comeBack(e.state)
})
$('skip').addEventListener('click', (e) => { e.preventDefault(); base.scrolls.focus() })

let sizing
addEventListener('resize', () => {
  sizing ??= requestAnimationFrame(() => {
    sizing = null
    layers.forEach((l) => l.fit())
    everything('redraw')
  })
})
for (const m of [still, contrast, touch]) m.addEventListener('change', () => base && everything('redraw'))
dark.addEventListener('change', () => base && relook())
document.addEventListener('visibilitychange', () => {
  if (document.hidden || !base) return
  for (const p of [base, ...layers]) {
    if (p.stale) p.again()
    else if (p.late) p.tick()
    p.stale = p.late = false
  }
})
addEventListener('pagehide', keepPlace)

const scans = new Map()
let refreshed = 0
let later
function changed(wait) {
  clearTimeout(later)
  later = setTimeout(() => {
    refreshed = Date.now()
    if (document.hidden) for (const p of [base, ...layers]) p.stale = true
    else everything('again')
  }, wait)
}

function scan(n) {
  if (n.running) scans.set(n.library, n)
  else scans.delete(n.library)
  const all = [...scans.values()]
  const box = $('scan')
  box.hidden = !all.length
  // Said once as it starts and once as it ends, and only shown in between.
  if (all.length) {
    const done = all.reduce((s, x) => s + x.done, 0)
    const text = `Reading ${all.length === 1 ? (all[0].name ?? 'a folder') : `${all.length} folders`}${done ? `: ${done.toLocaleString()} files` : ''}`
    box.setAttribute('aria-live', done ? 'off' : 'polite')
    box.textContent = text
  } else note({ text: `${n.name ?? 'The folder'} is read.`, tone: 'success' })
  if (!n.running) changed(100)
  else if (Date.now() - refreshed > 5000) changed(500)
}

/** The queue that stopped before its end: how much is left, a way to go on, and one to let it go. */
function queue(waiting) {
  const box = $('queue')
  box.hidden = !waiting
  if (!waiting) return box.replaceChildren()
  const does = (what) => ask('/app/queue', { do: what }).then((done) => top().done(done)).catch(failed)
  const rest = waiting.left > 1 ? `${waiting.left} left in the queue` : 'The last of the queue'
  box.replaceChildren(
    el('p', {}, el('b', {}, waiting.title || 'Queue'), el('span', {}, rest)),
    button('Continue', () => does('go'), true),
    button('Clear', () => does('forget')),
  )
}

function gone(why) {
  news.close()
  base?.end()
  document.querySelectorAll('dialog').forEach((d) => d.remove())
  document.body.append(el('div', { className: 'gone', role: 'alert' }, el('div', {}, el('h1', {}, why), el('p', {}, 'You can close this. Start the app again to go on.'))))
}

let news
function listen() {
  news = new EventSource('/app/news')
  let lost = 0
  news.onopen = () => (lost = 0)
  news.onerror = () => { if (++lost >= 3) gone(`${state.name} isn’t running`) }
  news.onmessage = ({ data }) => {
    const n = JSON.parse(data)
    if (n.type === 'scan') scan(n)
    else if (n.type === 'changed') changed(100)
    else if (n.type === 'live') everything('tick')
    else if (n.type === 'note') note(n)
    else if (n.type === 'queue') { if (!only) queue(n.waiting) }
    else if (n.type === 'go') { if (!only) go({ to: n.route, as: n.as }) }
    else if (n.type === 'look') (state.look = n.look, relook())
    else if (n.type === 'quit' && !n.asked) gone(`${state.name} has stopped`)
    else if (n.type === 'settings') {
      ask('/api/view/settings', { person: state.person.id }).then((v) => { for (const p of [base, ...layers]) for (const x of p.views.values()) x.link?.tells('settings', v) }, () => {})
    }
  }
}

async function start() {
  // The words are measured with these, so they are there before anything is painted.
  await Promise.allSettled([document.fonts.load('400 16px Inter'), document.fonts.load('700 16px Inter')])
  const r = await fetch('/app/state')
  if (!r.ok) throw new Error(await r.text())
  state = await r.json()
  document.title = state.name
  listen()
  if (!only) queue(state.queue)
  const root = el('div', { className: 'place' })
  app.append(root)
  base = new Place(root, false)
  if (history.state?.route) await comeBack(history.state)
  else {
    history.replaceState({ n: 0 }, '')
    await base.open(only ?? '/')
    keepPlace()
  }
  state.notes.forEach((text) => note({ text, tone: 'danger' }))
}

start().catch((e) => document.body.append(el('div', { className: 'gone', role: 'alert' }, el('div', {}, el('h1', {}, 'The app can’t open this page'), el('p', {}, e.message)))))
