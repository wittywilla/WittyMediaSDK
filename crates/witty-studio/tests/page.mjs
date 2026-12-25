// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Opens WittyStudio in a headless Chrome and uses it as a person would. It needs Node 22 or later
// and Chrome, and nothing from npm:
//
//   node crates/witty-studio/tests/page.mjs target/debug/witty path/to/a/view/module [screenshots]
//
// Chrome gets a new profile that is thrown away, and makes no sound.

import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { createInterface } from 'node:readline'

const [witty, module, shots] = process.argv.slice(2)
assert(witty && module, 'say which witty, and which module')
const chrome = [
  process.env.CHROME,
  '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe',
  '/usr/bin/google-chrome',
  '/usr/bin/chromium',
  '/usr/bin/chromium-browser',
].find((f) => f && existsSync(f))
assert(chrome, 'Chrome is missing. Set CHROME to its program.')

const profile = mkdtempSync(join(tmpdir(), 'witty-studio-'))
const running = []
const start = (file, args) => {
  const p = spawn(file, args, { stdio: ['ignore', 'pipe', 'pipe'] })
  running.push(p)
  return p
}
/** The first line of a stream that matches. The rest is read too, so the program never waits. */
const line = (stream, re) =>
  new Promise((ok, no) => {
    const late = setTimeout(() => no(new Error(`nothing said ${re}`)), 180_000)
    createInterface({ input: stream }).on('line', (l) => {
      const m = re.exec(l)
      if (m) {
        clearTimeout(late)
        ok(m[1])
      }
    })
  })

// The whole check has 10 minutes: past that something waits forever, so say so and stop.
let step = 'starting'
const asking = new Map()
process.on('unhandledRejection', (e) => console.error(`not waited for, at ${step}: ${e?.message ?? e}`))
const watchdog = setTimeout(() => {
  console.error(`WittyStudio page check: still running after 10 minutes, at ${step}, so it is stopped`)
  for (const m of asking.values()) console.error(`  still asking: ${m}`)
  for (const p of running) p.kill('SIGKILL')
  process.exit(1)
}, 600_000)
watchdog.unref()

// The view keeps its host to itself, so this copy of it says what it is.
const app = join(resolve(module), 'web/app.js')
const views = readFileSync(app, 'utf8')
const connects = 'const host = await connect()\n'
assert(views.includes(connects), 'the view connects as the template does')
writeFileSync(app, views.replace(connects, `${connects}window.witty = host\n`))

try {
  const studio = start(witty, ['-C', resolve(module), 'studio', '--ci'])
  studio.stderr.resume()
  const page = await line(studio.stdout, /(http:\S+)/)
  const browser = start(chrome, ['--headless=new', '--mute-audio', '--no-first-run', '--remote-debugging-port=0', `--user-data-dir=${profile}`, '--window-size=1280,900', 'about:blank'])
  const ws = new WebSocket(await line(browser.stderr, /(ws:\S+)/))
  await new Promise((ok, no) => {
    ws.onopen = ok
    ws.onerror = no
  })

  let last = 0
  const waiting = new Map()
  const bad = []
  const frames = new Map()
  // Every call has an answer within 30 s, or fails saying which: a page that never answers
  // (a frame that went away, a promise that never settles) must not hang the test.
  const send = (method, params = {}, sessionId) =>
    new Promise((ok, no) => {
      const id = ++last
      asking.set(id, `${method} ${params.expression ? String(params.expression).slice(0, 120) : ''}`)
      const late = setTimeout(() => {
        waiting.delete(id)
        asking.delete(id)
        no(new Error(`${method} had no answer in 30 s${params.expression ? `: ${String(params.expression).slice(0, 120)}` : ''}`))
      }, 30_000)
      waiting.set(id, (m) => {
        clearTimeout(late)
        asking.delete(id)
        m.error ? no(new Error(`${method}: ${m.error.message}`)) : ok(m.result)
      })
      ws.send(JSON.stringify({ id, method, params, sessionId }))
    })
  const ready = (s) =>
    Promise.all([
      send('Runtime.enable', {}, s),
      send('Log.enable', {}, s),
      send('Target.setAutoAttach', { autoAttach: true, waitForDebuggerOnStart: false, flatten: true }, s),
    ])
  ws.onmessage = ({ data }) => {
    const m = JSON.parse(data)
    if (m.id) {
      waiting.get(m.id)?.(m)
      waiting.delete(m.id)
      return
    }
    const p = m.params
    if (m.method === 'Runtime.exceptionThrown') bad.push(p.exceptionDetails.exception?.description ?? p.exceptionDetails.text)
    if (m.method === 'Log.entryAdded' && p.entry.level === 'error') bad.push(`${p.entry.text} ${p.entry.url ?? ''}`)
    if (m.method === 'Runtime.executionContextCreated') frames.set(p.context.auxData.frameId, { session: m.sessionId, context: p.context.id })
    if (m.method === 'Target.attachedToTarget') ready(p.sessionId).catch(() => {}) // it may be gone already
  }
  const { targetInfos } = await send('Target.getTargets')
  const { sessionId } = await send('Target.attachToTarget', { targetId: targetInfos.find((t) => t.type === 'page').targetId, flatten: true })
  await ready(sessionId)

  const run = async (expression, at = { session: sessionId }) => {
    const r = await send('Runtime.evaluate', { expression, contextId: at.context, awaitPromise: true, returnByValue: true }, at.session)
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text)
    return r.result.value
  }
  const until = async (what, f, ms = 60_000) => {
    step = what
    const end = Date.now() + ms
    for (;;) {
      const v = await f().catch(() => null)
      if (v) return v
      if (Date.now() > end) throw new Error(`it never came: ${what}\n${bad.join('\n')}`)
      await new Promise((r) => setTimeout(r, 100))
    }
  }
  const shot = async (name) => {
    if (!shots) return
    const { data } = await send('Page.captureScreenshot', {}, sessionId)
    writeFileSync(join(shots, `${name}.png`), Buffer.from(data, 'base64'))
  }
  const text = () => run('document.body.innerText')
  const open = (tab) => run(`document.getElementById('tab-${tab}').click()`)
  const status = (want) => async () => (await run("document.getElementById('status').textContent")) === want

  await send('Page.navigate', { url: page }, sessionId)
  await until('the module runs', status('Running'), 180_000)
  assert(!(await run('location.href')).includes('key='), 'the key stays out of the address')
  await shot('overview')

  await open('views')
  const top = (await send('Page.getFrameTree', {}, sessionId)).frameTree.frame.id
  const view = await until('the view says hello', async () => {
    for (const [id, at] of frames) {
      if (id !== top && /Hello, /.test(await run('document.body.innerText', at).catch(() => ''))) return at
    }
    return null
  })
  const times = () => run("document.getElementById('times').textContent", view)
  const before = await times()
  await run("document.getElementById('say').click()", view)
  await until('the view counts', async () => (await times()) !== before)
  await shot('views')
  assert.deepEqual(bad, [], 'the view loads without an error')
  assert.equal(await run('origin', view), 'null', 'a view has no origin')
  assert.equal(await run("fetch('/api/state').then(() => 'let in', () => 'refused')", view), 'refused', 'a view reaches nothing itself')
  assert.equal(await run("(() => { try { return parent.document.title } catch { return 'refused' } })()", view), 'refused')
  // The device is desktop until the person picks another, and the logo chooser answers what Studio is set to.
  assert.equal(await run('witty.hello.device', view), 'desktop', 'a view is told the device')
  assert.equal(await run('witty.pickImage({ kind: "logo", query: "sample" }).then((r) => JSON.stringify(r))', view), '{"ref":"logo-1"}', 'the chooser answers a logo')
  assert.equal(await run('witty.pickImage({ kind: "poster" }).then(() => "answered", () => "refused")', view), 'refused', 'only a logo is chosen for now')
  // A picture of the server loads in the view, from the address the bridge gives, and another address doesn't.
  const picture = await run("fetch('/api/image', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ person: '2', item: '1', kind: 'thumbnail', width: 120 }) }).then((r) => r.json()).then((j) => j.url)")
  const loads = (src) =>
    run(`new Promise((ok) => { const i = new Image(); i.onload = () => ok(i.naturalWidth); i.onerror = () => ok(0); i.src = ${JSON.stringify(src)} })`, view)
  assert.equal(await loads(picture), 120, 'a view shows its item picture')
  assert.equal(await loads(picture.replace('/1/', '/2/')), 0, 'and not one for another item')
  assert.equal(await loads('http://localhost:9/other.png'), 0, 'nor one from another host')
  // A motion clip loads in a <video> of the view, from its address, and not from another item.
  const ask = (item) => run(`fetch('/api/image', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ person: '2', item: ${JSON.stringify(item)}, kind: 'motion' }) }).then((r) => r.json())`)
  const clip = (await ask('5')).url
  assert.match(clip, /\/api\/items\/5\/motion\?ticket=/, 'a photo has a motion address')
  assert.equal((await ask('1')).code, 'WM4008', 'an item with no clip gets the error')
  const plays = (src) =>
    run(`new Promise((ok) => { const v = document.createElement('video'); v.muted = true; v.onloadeddata = () => ok(v.videoWidth); v.onerror = () => ok(0); v.src = ${JSON.stringify(src)} })`, view)
  assert.ok((await plays(clip)) > 0 || (await run("document.createElement('video').canPlayType('video/mp4; codecs=\"avc1.42E01E\"')", view)) === '', 'a view plays its item clip')
  assert.equal(await plays(clip.replace('/5/', '/4/')), 0, 'and not one for another item')
  bad.length = 0 // the refused pictures were on purpose
  // The log starts again with the module, which the next parts restart.
  await open('activity')
  await until('the log has the call the view made', async () => /GET \/hello → 200/.test(await text()))

  // A dialog that gives folders: what it is given reaches it, and what it closes with shows, or is refused.
  const original = readFileSync(join(resolve(module), 'witty.json'), 'utf8')
  const extra = join(resolve(module), 'pickcheck')
  mkdirSync(extra, { recursive: true })
  copyFileSync(join(dirname(fileURLToPath(import.meta.url)), '../../../sdk/ts/bridge.js'), join(extra, 'witty.js'))
  writeFileSync(join(extra, 'index.html'), '<!doctype html><title>pick</title><p>A dialog.</p><script type="module" src="main.js"></script>')
  writeFileSync(join(extra, 'main.js'), "import { connect } from './witty.js'\nconst witty = await connect()\nwindow.witty = witty\ndocument.body.append('Given ' + JSON.stringify(witty.params))\n")
  try {
    const withDialog = JSON.parse(original)
    withDialog.views.pickcheck = { root: 'pickcheck', display: 'dialog', gives: 'folders', fallback: false }
    await run(`fetch('/api/manifest', { method: 'PUT', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ text: ${JSON.stringify(JSON.stringify(withDialog))} }) }).then((r) => r.ok || Promise.reject(new Error('the manifest was refused')))`)
    await send('Page.navigate', { url: page }, sessionId)
    await until('the page has the new manifest', async () => (await run("fetch('/api/state').then((r) => r.json()).then((s) => Object.keys(s.manifest.views).includes('pickcheck'))")) && (await run("document.getElementById('status').textContent")) === 'Running')
    await open('views')
    await run("(() => { const l = [...document.querySelectorAll('label')].find((l) => l.firstChild.textContent === 'View'); const s = l.querySelector('select'); s.value = 'pickcheck'; s.dispatchEvent(new Event('change', { bubbles: true })) })()")
    await until('it says it is a dialog', async () => /It opens as a dialog and gives folders/.test(await text()))
    // What the page that places the view gives it reaches it as witty.params.
    await run("(() => { const t = document.getElementById('params'); t.value = '{\"library\":\"12\"}'; t.dispatchEvent(new Event('input', { bubbles: true })); [...document.querySelectorAll('button')].find((b) => b.textContent === 'Load again').click() })()")
    const dialog = async () => {
      for (const [id, at] of frames) if (id !== top && /^Given|A dialog/.test(await run('document.body.innerText', at).catch(() => ''))) return at
      return null
    }
    const pick = await until('the dialog connects', async () => {
      const at = await dialog()
      return at && (await run('typeof witty !== "undefined"', at).catch(() => false)) ? at : null
    })
    assert.equal(await run('JSON.stringify(witty.params)', pick), '{"library":"12"}', 'the view is given what the page placed')
    // It closes with folders.
    await run("witty.close({ folders: ['/media/films', 'C:\\\\Movies'] }).then(() => 'closed')", pick)
    // The page shows the result a moment later, so wait for it rather than read at once.
    await until('the page shows what it closed with', async () => /\/media\/films/.test(await run("document.getElementById('closed-result').textContent")))
    await until('the page says it closed', async () => /pickcheck closed/.test(await text()))
    assert.doesNotMatch(await text(), /A host refuses/, 'a good result is taken')
    // Not the shape a view that gives folders closes with, and too much: a host refuses both, and so does Studio.
    for (const bad of ["{ folders: '/media' }", "{ paths: ['/media'] }", "{ folders: [''] }", "{ folders: ['/a'], more: 1 }", `{ folders: ['/${'x'.repeat(5000)}'] }`]) {
      const said = await run(`witty.close(${bad}).then(() => 'taken', (e) => e.message)`, pick)
      assert.notEqual(said, 'taken', bad.slice(0, 40))
      await until('the page says a host refuses it', async () => /A host refuses this result/.test(await text()))
    }
    const huge = await run("witty.close({ folders: [], note: 'x'.repeat(70000) }).then(() => 'taken', (e) => e.message)", pick)
    assert.match(huge, /64 KB/, 'a result over 64 KB is refused by the bridge itself')
    // A file a view made is saved by Studio, since the frame can't download; a bad one is refused.
    assert.deepEqual(await run("witty.save({ name: 'stats-cpu.csv', type: 'text/csv; charset=utf-8', data: 'a,b\\n1,2\\n' })", pick), { saved: true })
    await until('the page says it saved', async () => /pickcheck saved stats-cpu\.csv \(8 bytes, text\/csv; charset=utf-8\)/.test(await run("document.getElementById('saved').textContent")))
    for (const [name, type] of [['../x.csv', 'text/csv'], ['a/b.csv', 'text/csv'], ['', 'text/csv'], ['a.csv', 'text/html<script>']]) {
      const said = await run(`witty.save({ name: ${JSON.stringify(name)}, type: ${JSON.stringify(type)}, data: 'x' }).then(() => 'taken', (e) => e.message)`, pick)
      assert.match(said, /A host refuses this file/, `${name} ${type}`)
    }
    assert.match(await run("witty.save({ name: 'big.csv', type: 'text/csv', data: 'x'.repeat(64 * 1024 * 1024 + 1) }).then(() => 'taken', (e) => e.message)", pick), /64 MB/, 'the bridge itself refuses a file over 8 MB')
    // Copying and opening a link: refused unless they are what the bridge allows.
    for (const bad of ["witty.copy({ text: 'x'.repeat(1024 * 1024 + 1) })", "witty.copy({})", "witty.open({ url: 'javascript:alert(1)' })", "witty.open({ url: 'ftp://example.com/a' })", "witty.open({ url: 'https://example.com/' + 'a'.repeat(2048) })"]) {
      assert.match(await run(`${bad}.then(() => 'taken', (e) => e.message)`, pick), /refuse|is a string|address of at most|more than 1 MiB/i, bad.slice(0, 40))
    }
    assert.equal(typeof (await run("witty.copy({ text: 'hello' })", pick)).copied, 'boolean', 'copy answers copied')
    await run("window.open = () => null", undefined).catch(() => {})
    assert.deepEqual(await run("witty.open({ url: 'mailto:someone@example.com' })", pick), { opened: true })
    assert.match(await run("witty.close().then(() => 'closed')", pick), /closed/)
    assert.match(await text(), /closed without giving anything/)
    // A text that isn't an object is not given.
    await run("(() => { const t = document.getElementById('params'); t.value = '[1]'; t.dispatchEvent(new Event('input', { bubbles: true })); [...document.querySelectorAll('button')].find((b) => b.textContent === 'Load again').click() })()")
    const again = await until('the dialog connects again', async () => {
      const at = await dialog()
      return at && (await run('typeof witty !== "undefined"', at).catch(() => false)) ? at : null
    })
    assert.equal(await run('JSON.stringify(witty.params)', again), '{}', 'what is not an object is not given')
    await shot('dialog')
  } finally {
    writeFileSync(join(resolve(module), 'witty.json'), original)
    rmSync(extra, { recursive: true, force: true })
  }
  bad.length = 0 // refused on purpose
  await send('Page.navigate', { url: page }, sessionId)
  await until('the module runs again', status('Running'), 180_000)

  // A reader view: opened for a book it gets the reader calls, and reads pages, a file and chapters only from the host's own addresses.
  const here = dirname(fileURLToPath(import.meta.url))
  const reader = join(resolve(module), 'readcheck')
  mkdirSync(reader, { recursive: true })
  copyFileSync(join(here, '../../../sdk/ts/bridge.js'), join(reader, 'witty.js'))
  copyFileSync(join(here, '../../../sdk/ts/reader.js'), join(reader, 'witty-reader.js'))
  writeFileSync(join(reader, 'index.html'), '<!doctype html><title>read</title><p>A reader.</p><script type="module" src="main.js"></script>')
  writeFileSync(
    join(reader, 'main.js'),
    "import { connect } from './witty.js'\nimport { readerHost } from './witty-reader.js'\nconst witty = await connect()\nwindow.witty = witty\ntry {\n  window.host = await readerHost(witty)\n  document.body.append('Reading ' + host.book.title)\n} catch (e) {\n  document.body.append('No book')\n}\n",
  )
  try {
    const withReader = JSON.parse(original)
    withReader.views.readcheck = { root: 'readcheck', fallback: false }
    withReader.extends = { ...withReader.extends, readers: [{ formats: ['cbz', 'pdf', 'epub'], view: 'readcheck' }] }
    await run(`fetch('/api/manifest', { method: 'PUT', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ text: ${JSON.stringify(JSON.stringify(withReader))} }) }).then((r) => r.ok || Promise.reject(new Error('the manifest was refused')))`)
    await send('Page.navigate', { url: page }, sessionId)
    await until('the page has the reader view', async () => (await run("fetch('/api/state').then((r) => r.json()).then((s) => Object.keys(s.manifest.views).includes('readcheck'))")) && (await run("document.getElementById('status').textContent")) === 'Running')
    await open('views')
    const choose = (label, value) =>
      run(`(() => { const l = [...document.querySelectorAll('label')].find((l) => l.firstChild.textContent === ${JSON.stringify(label)}); const s = l.querySelector('select'); s.value = ${JSON.stringify(value)}; s.dispatchEvent(new Event('change', { bubbles: true })) })()`)
    const inView = async (pattern) =>
      until(`the reader view says ${pattern}`, async () => {
        for (const [id, at] of frames) {
          if (id !== top && pattern.test(await run('document.body.innerText', at).catch(() => '')) && (await run('typeof witty !== "undefined"', at).catch(() => false))) return at
        }
        return null
      })
    await choose('View', 'readcheck')
    // Not opened for a book: the calls are refused.
    const plain = await inView(/No book/)
    assert.equal(await run("witty.reader.info().then(() => 'answered', (e) => e.problem?.code)", plain), 'WM4015', 'a reader view that no book was opened for has no reader calls')
    assert.equal(await run("witty.reader.file().then(() => 'answered', (e) => e.problem?.code)", plain), 'WM4015')
    const bookOptions = await run("[...document.querySelectorAll('#book option')].map((o) => o.textContent)")
    assert.deepEqual(bookOptions, ['No book (a plain view)', 'Sample comic (cbz)', 'Sample paper (pdf)', 'Sample novel (epub)'])

    // An EPUB: chapters are fetched, and read into a frame of the view's own.
    await choose('Open as a reader for', '11')
    const epub = await inView(/Reading Sample novel/)
    assert.equal(await run('JSON.stringify([host.format, host.epub.info.spine.length, host.key])', epub), '["epub",2,"11"]')
    const chapter = JSON.parse(await run(`(async () => {
      const html = await host.epub.chapterHtml('text/one.xhtml')
      // The chapter goes into the view's own document, in a shadow root so that its styles stay its own.
      const box = document.createElement('div')
      document.body.append(box)
      const root = box.attachShadow({ mode: 'open' })
      root.innerHTML = html
      const p = root.querySelector('p')
      const mark = document.createElement('mark')
      p.firstChild.splitText(3)
      p.firstChild.after(mark)
      // A chapter in a frame of its own, even from srcdoc, is a stranger the view can't read into.
      const f = document.createElement('iframe')
      f.srcdoc = html
      await new Promise((ok) => { f.onload = ok; document.body.append(f) })
      let frame = 'read'
      try { frame = f.contentDocument ? 'read' : 'null' } catch { frame = 'blocked' }
      return JSON.stringify({ text: root.textContent, script: html.includes('<script') || html.includes('onclick'), heading: root.querySelector('h1')?.textContent, marked: root.querySelectorAll('mark').length, scripts: root.querySelectorAll('script').length, frame })
    })()`, epub))
    assert.equal(chapter.heading, 'The harbour lantern')
    const url = await run("host.epub.chapterUrl('text/two.xhtml')", epub)
    assert.match(url, /\/api\/reader\/11\/chapter\?path=text%2Ftwo\.xhtml&ticket=/)
    // The address as a frame's own source isn't allowed by the view's rules, which is why the text is fetched.
    assert.equal(await run(`(async () => { const f = document.createElement('iframe'); f.src = ${JSON.stringify(url)}; await new Promise((ok) => { f.onload = ok; f.onerror = ok; document.body.append(f); setTimeout(ok, 1500) }); try { return f.contentDocument?.body?.textContent?.includes('long way') ? 'read' : 'empty' } catch { return 'blocked' } })()`, epub).then((v) => v !== 'read'), true, 'a frame can\'t load the chapter by address')
    assert.equal(await run("fetch('http://localhost:9/x').then(() => 'reached', () => 'refused')", epub), 'refused', 'fetch reaches the readers\' addresses only')
    const picture = await run("fetch('/api/image', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ person: '2', item: '1' }) }).then((r) => r.json()).then((j) => j.url)")
    assert.equal(await run(`fetch(${JSON.stringify(picture)}).then(() => 'reached', () => 'refused')`, epub), 'refused', 'not the server\'s other addresses')
    assert.equal(await run("host.epub.search('fog').then((h) => h.length)", epub), 2)
    await run("host.report('warn', 'a chapter could not be loaded', { page: '2' }); host.saveProgress(1.5, 2)", epub)

    // A comic: pages load as pictures, and only the page the address was made for.
    await choose('Open as a reader for', '9')
    const comic = await inView(/Reading Sample comic/)
    assert.equal(await run('host.comic.pages', comic), 5)
    const page2 = await run('host.comic.pageUrl(2)', comic)
    const loads2 = (src) => run(`new Promise((ok) => { const i = new Image(); i.onload = () => ok(i.naturalWidth); i.onerror = () => ok(0); i.src = ${JSON.stringify(src)} })`, comic)
    assert.equal(await loads2(page2), 800, 'a page loads as a picture')
    assert.equal(await loads2(page2.replace('/page/2', '/page/3')), 0, 'not another page')
    assert.equal(await loads2(page2.replace('/9/', '/10/')), 0, 'nor another book')
    assert.equal(await run("host.comic.pageUrl(9).then(() => 'answered', (e) => e.problem?.code)", comic), 'WM4001')

    // A PDF: its file is read in parts, and the view may read how long it is.
    await choose('Open as a reader for', '10')
    const pdf = await inView(/Reading Sample paper/)
    const part = await run(`fetch(host.pdf.url, { headers: { Range: 'bytes=0-4' } }).then(async (r) => JSON.stringify([r.status, r.headers.get('content-range'), await r.text()]))`, pdf)
    assert.equal(part, '[206,"bytes 0-4/605","%PDF-"]', 'a viewer asks for a part of the file')
    assert.equal(await run("fetch(host.pdf.url.replace('/10/', '/11/')).then((r) => (r.ok ? 'served' : 'refused'), () => 'refused')", pdf), 'refused', 'the address is for this book')
    await shot('reader')
  } finally {
    writeFileSync(join(resolve(module), 'witty.json'), original)
    rmSync(reader, { recursive: true, force: true })
  }
  bad.length = 0 // refused on purpose
  await send('Page.navigate', { url: page }, sessionId)
  await until('the module runs once more', status('Running'), 180_000)

  // Your settings: a person's own value stays theirs.
  await open('try')
  const section = (f) => run(`(() => { const h = [...document.querySelectorAll('h2')].find((h) => h.textContent === 'Your settings'); if (!h) return null; const label = h.nextElementSibling; const select = label.querySelector('select'); const form = label.nextElementSibling; ${f} })()`)
  assert(await section('return true'), 'the module has a setting each person sets, so Your settings shows')
  const asPerson = async (name) => {
    await section(`select.value = [...select.options].find((o) => o.textContent.startsWith(${JSON.stringify(name)})).value; select.dispatchEvent(new Event('change', { bubbles: true }))`)
  }
  const mine = async () => JSON.parse(await section('return form.querySelector("textarea").value'))
  await asPerson('Sam')
  assert.equal((await mine()).shout, false)
  await section(`const t = form.querySelector('textarea'); t.value = '{"shout": true}'; form.querySelector('button.main').click()`)
  await until('it is saved', async () => /Saved/.test(await run("document.getElementById('toast').textContent")))
  await asPerson('Robin')
  assert.equal((await mine()).shout, false, 'what Sam set is not Robin’s')
  await asPerson('Sam')
  assert.equal((await mine()).shout, true, 'and is still Sam’s')
  await asPerson('Alex')
  assert.equal((await mine()).shout, false)

  await open('activity')
  bad.length = 0 // the view was just refused, on purpose
  assert.match(await text(), /a chapter could not be loaded/, 'what a reader reports is in the host\'s log')

  await shot('activity')
  await open('manifest')
  await run("(() => { const t = document.querySelector('textarea'); t.value = '{'; t.dispatchEvent(new Event('input', { bubbles: true })) })()")
  await until('the mistake shows', async () => /WM1002/.test(await text()))
  await open('overview')
  await run("document.getElementById('run').click()")
  await until('the module stops', status('Stopped'))
  assert.deepEqual(bad, [], 'nothing failed on the page')
  console.log('WittyStudio works')
} finally {
  for (const p of running) p.kill('SIGINT')
  await Promise.all(running.map((p) => p.exitCode ?? p.signalCode ?? new Promise((r) => p.on('exit', r))))
  writeFileSync(app, views)
  rmSync(profile, { recursive: true, force: true, maxRetries: 5 })
}
