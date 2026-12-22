// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// The screen editor. The file's text is the one truth: every change makes a new text, and the
// outline, the form, the previews and the problems are all made from it again.

const $ = (id) => document.getElementById(id);
const el = (tag, props = {}, ...kids) => {
  const e = Object.assign(document.createElement(tag), props);
  for (const [k, v] of Object.entries(props)) if (k.includes('-') || k === 'role') e.setAttribute(k, v);
  e.append(...kids);
  return e;
};

let home; // what /api/open answered
let text = '';
let saved = '';
let file = null; // the text as an object, or null while it isn't JSON
let chosen = ''; // the pointer of the chosen section
let problems = [];
const past = [];
const future = [];
const shown = new Set(['phone', 'tv']);
const devices = new Map();

async function ask(method, path, body) {
  const r = await fetch(`api/${path}`, { method, headers: body && { 'content-type': 'application/json' }, body: body && JSON.stringify(body) });
  const answer = await r.json().catch(() => ({ message: 'The editor has stopped. Start it again with "witty screens edit".' }));
  if (!r.ok) throw new Error(answer.message ?? 'That failed.');
  return answer;
}

function say(what, bad = false) {
  $('say').textContent = what;
  $('say').classList.toggle('bad', bad);
}

// The file.

const at = (pointer) => pointer.split('/').slice(1).reduce((v, k) => v?.[k], file);
const isModule = () => file && 'module' in file;

/** Where the sections of the page being shown are: one list, or a module's inserts into it. */
function roots() {
  if (!file) return [];
  if (!isModule()) return (file.sections ?? []).map((s, i) => [`/sections/${i}`, s]);
  const i = (file.pages ?? []).findIndex((p) => p.id === $('page').value);
  if (i >= 0) return (file.pages[i].sections ?? []).map((s, k) => [`/pages/${i}/sections/${k}`, s]);
  return (file.inserts ?? []).map((s, k) => [`/inserts/${k}/section`, s.section, s.page]).filter(([, , p]) => p === $('page').value);
}

function* walk(list, level = 1) {
  for (const [pointer, s] of list) {
    yield { pointer, section: s, level };
    yield* walk((s.children ?? []).map((c, i) => [`${pointer}/children/${i}`, c]), level + 1);
  }
}

const sections = () => [...walk(roots())];

/** Changes the file: `change` edits a copy of it. */
function edit(change, keep) {
  const copy = structuredClone(file);
  change(copy);
  setText(JSON.stringify(copy, null, 2), keep);
}

function setText(next, keep = '') {
  if (next === text) return;
  past.push(text);
  if (past.length > 200) past.shift();
  future.length = 0;
  text = next;
  refresh(keep);
}

function step(from, to) {
  if (!from.length) return;
  to.push(text);
  text = from.pop();
  refresh();
}

let timer;
/** Shows the text again everywhere, except in what is being typed in (`keep`). */
function refresh(keep = '') {
  try {
    file = JSON.parse(text);
  } catch {
    file = null;
  }
  if (keep !== 'json') $('text').value = file ? JSON.stringify(file, null, 2) : text;
  if (chosen && !at(chosen)) chosen = '';
  outline();
  if (keep !== 'form') form();
  $('undo').disabled = !past.length;
  $('redo').disabled = !future.length;
  $('save').disabled = !file || same(text, saved);
  document.title = `${same(text, saved) ? '' : '• '}${home.file} – WittyScreens`;
  clearTimeout(timer);
  timer = setTimeout(look, 180);
}

function same(a, b) {
  if (a === b) return true;
  try {
    return JSON.stringify(JSON.parse(a)) === JSON.stringify(JSON.parse(b));
  } catch {
    return false;
  }
}

let asked = 0;
async function look() {
  const mine = ++asked;
  try {
    const r = await ask('POST', 'lint', { text });
    if (mine !== asked) return;
    problems = r.problems;
    pages(r.pages);
    list();
    if (!$('say').classList.contains('bad')) say(count());
  } catch (e) {
    say(e.message, true);
  }
  for (const d of devices.values()) d.draw();
}

const count = () => {
  const n = (s) => problems.filter((p) => p.severity === s).length;
  const part = (k, word) => `${k} ${word}${k === 1 ? '' : 's'}`;
  return problems.length ? `${part(n('error'), 'error')}, ${part(n('warning'), 'warning')}.` : 'No problems.';
};

function pages(found) {
  if (!found.length && $('page').options.length) return; // a mistake hides them for a moment
  const was = $('page').value;
  $('page').replaceChildren(...found.map((p) => el('option', { value: p.id, textContent: p.title || p.id })));
  $('page').value = found.some((p) => p.id === was) ? was : (found[0]?.id ?? '');
  if ($('page').value !== was) outline();
}

// The outline.

function outline() {
  const all = sections();
  if (!all.some((s) => s.pointer === chosen) && all.length && !chosen) chosen = '';
  $('tree').replaceChildren(
    ...all.map(({ pointer, section, level }, i) => {
      const on = pointer === chosen;
      const name = section.props?.title || section.props?.label || section.props?.text || section.id;
      const item = el('li', { role: 'treeitem', tabIndex: on || (!chosen && i === 0) ? 0 : -1, 'aria-level': level, 'aria-selected': on });
      item.dataset.pointer = pointer;
      item.append(String(name).slice(0, 60), el('span', { className: 'kind', textContent: `${section.component} · ${section.id}` }));
      return item;
    }),
  );
  for (const b of document.querySelectorAll('[data-do]')) b.disabled = !chosen;
}

function choose(pointer, focus = false) {
  chosen = pointer;
  outline();
  form();
  mark();
  if (focus) document.querySelector('#tree [aria-selected=true]')?.focus();
}

$('tree').addEventListener('click', (e) => {
  const li = e.target.closest('li');
  if (li) choose(li.dataset.pointer, true);
});
$('tree').addEventListener('keydown', (e) => {
  const items = [...$('tree').children];
  const i = items.indexOf(document.activeElement);
  const to = { ArrowDown: i + 1, ArrowUp: i - 1, Home: 0, End: items.length - 1 }[e.key];
  if (e.altKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) {
    e.preventDefault();
    act(e.key === 'ArrowUp' ? 'up' : 'down');
  } else if (to !== undefined && items[to]) {
    e.preventDefault();
    choose(items[to].dataset.pointer, true);
  } else if (e.key === 'Enter' || e.key === ' ') {
    e.preventDefault();
    if (items[i]) choose(items[i].dataset.pointer, true);
  } else if (e.key === 'Delete') act('delete');
});

/** The list a section is in, and its place there. An insert's list is the inserts. */
function holder(f, pointer) {
  const parts = pointer.split('/').slice(1);
  if (parts.at(-1) === 'section') parts.pop();
  const i = Number(parts.pop());
  return [parts.reduce((v, k) => v[k], f), i, `/${parts.join('/')}`];
}

function act(what) {
  if (!chosen || !file) return;
  const insert = chosen.endsWith('/section');
  let next = chosen;
  edit((f) => {
    const [l, i, base] = holder(f, chosen);
    const go = (k) => (next = `${base}/${k}${insert ? '/section' : ''}`);
    if (what === 'delete') {
      l.splice(i, 1);
      if (l.length) go(Math.min(i, l.length - 1));
      else next = '';
    } else if (what === 'copy') {
      const c = structuredClone(l[i]);
      for (const { section } of walk([['', insert ? c.section : c]])) section.id = freeId(section.id);
      l.splice(i + 1, 0, c);
      go(i + 1);
    } else {
      const to = i + (what === 'up' ? -1 : 1);
      if (to < 0 || to >= l.length) return;
      l.splice(to, 0, ...l.splice(i, 1));
      go(to);
    }
  });
  choose(next, true);
}
document.querySelector('.tools').addEventListener('click', (e) => e.target.dataset.do && act(e.target.dataset.do));

function freeId(like) {
  const base = like.replace(/-\d+$/, '').toLowerCase();
  const used = new Set((text.match(/"id":\s*"[^"]+"/g) ?? []).map((m) => m.split('"')[3]));
  let id = base;
  for (let n = 2; used.has(id); n++) id = `${base}-${n}`;
  return id;
}

// Adding.

$('add').addEventListener('click', () => {
  $('find').value = '';
  parts();
  $('palette').showModal();
  $('find').focus();
});
$('find').addEventListener('input', parts);

function parts() {
  const want = $('find').value.toLowerCase();
  const fits = home.components.filter((c) => `${c.label} ${c.type} ${c.description}`.toLowerCase().includes(want));
  $('parts').replaceChildren(
    ...fits.map((c) => {
      const b = el('button', { type: 'button' }, el('strong', { textContent: c.label }), el('span', { textContent: c.description }));
      b.addEventListener('click', () => {
        $('palette').close();
        add(c);
      });
      return b;
    }),
  );
}

function add(c) {
  if (!file) return say('Fix the JSON first.', true);
  const s = structuredClone(c.example ?? { component: c.type, props: {} });
  delete s.when;
  for (const { section } of walk([['', s]])) section.id = freeId(section.id ?? c.type.toLowerCase());
  let next = '';
  edit((f) => {
    const on = chosen && chosen.split('/').slice(1).reduce((v, k) => v?.[k], f);
    if (on && home.components.find((k) => k.type === on.component)?.container) {
      on.children = [...(on.children ?? []), s];
      next = `${chosen}/children/${on.children.length - 1}`;
    } else if (chosen && !chosen.endsWith('/section')) {
      const [l, i, base] = holder(f, chosen);
      l.splice(i + 1, 0, s);
      next = `${base}/${i + 1}`;
    } else if (f.module === undefined) {
      f.sections = [...(f.sections ?? []), s];
      next = `/sections/${f.sections.length - 1}`;
    } else {
      const p = (f.pages ?? []).findIndex((p) => p.id === $('page').value);
      if (p >= 0) {
        f.pages[p].sections = [...(f.pages[p].sections ?? []), s];
        next = `/pages/${p}/sections/${f.pages[p].sections.length - 1}`;
      } else {
        f.inserts = [...(f.inserts ?? []), { page: $('page').value || 'home', section: s }];
        next = `/inserts/${f.inserts.length - 1}/section`;
      }
    }
  });
  choose(next, true);
}

// The form: one field for each property the catalogue gives the component.

function form() {
  const f = $('form');
  const s = chosen && at(chosen);
  if (!s) {
    f.replaceChildren(el('p', { className: 'help', textContent: 'Choose a section in the list or in a preview to change it.' }));
    return;
  }
  const c = home.components.find((c) => c.type === s.component);
  const set = (path, value) =>
    edit((f) => {
      const keys = path.split('/');
      const last = keys.pop();
      let o = chosen.split('/').slice(1).reduce((v, k) => v[k], f);
      for (const k of keys) o = o[k] ??= {};
      if (value === undefined) delete o[last];
      else o[last] = value;
    }, 'form');
  const kids = [el('p', { className: 'help', textContent: c?.description ?? `${s.component} isn't in the catalogue.` })];
  kids.push(field({ name: 'id', label: 'ID', type: 'string', help: 'Its name in the file. Lower-case letters, digits, - and _.' }, s.id, (v) => set('id', v ?? '')));
  for (const p of c?.props ?? []) kids.push(field(p, s.props?.[p.name], (v) => set(`props/${p.name}`, v)));
  if (c && c.data !== 'none') {
    const box = el('fieldset', {}, el('legend', { textContent: 'Where its items come from' }));
    const fits = home.sources.filter((x) => !c.accepts?.length || c.accepts.includes(x.type));
    const kind = field({ name: 'source', label: 'Data', type: 'enum', options: fits.map((x) => ({ value: x.type, label: x.label })) }, s.source?.type, (v) => {
      edit((f) => {
        const o = chosen.split('/').slice(1).reduce((v, k) => v[k], f);
        if (v) o.source = { type: v };
        else delete o.source;
      });
    });
    box.append(kind);
    const spec = home.sources.find((x) => x.type === s.source?.type);
    if (spec) box.append(el('p', { className: 'help', textContent: spec.description }));
    for (const p of spec?.params ?? []) box.append(field(p, s.source?.[p.name], (v) => set(`source/${p.name}`, v)));
    kids.push(box);
  }
  f.replaceChildren(...kids);
}

let fields = 0;
function field(p, value, change) {
  const id = `f${++fields}`;
  const help = [p.help, p.default !== undefined && p.default !== null ? `Usually ${JSON.stringify(p.default)}.` : '', p.formFactors?.length ? `Only on: ${p.formFactors.join(', ')}.` : ''].filter(Boolean).join(' ');
  const note = el('span', { className: 'help', id: `${id}-h`, textContent: help });
  const name = el('span', { textContent: p.required ? `${p.label} (needed)` : p.label });
  let input;
  if (p.type === 'bool') {
    input = el('input', { type: 'checkbox', id, checked: value ?? p.default ?? false });
    input.addEventListener('change', () => change(input.checked === (p.default ?? false) ? undefined : input.checked));
  } else if (p.type === 'enumList' && p.options?.length) {
    const box = el('fieldset', {}, el('legend', { textContent: p.label }));
    const now = () => [...box.querySelectorAll('input:checked')].map((i) => i.value);
    for (const o of p.options) {
      const i = el('input', { type: 'checkbox', value: o.value, checked: (value ?? []).includes(o.value) });
      i.addEventListener('change', () => change(now().length ? now() : undefined));
      box.append(el('label', { className: 'check' }, i, o.label || o.value));
    }
    if (help) box.append(note);
    return box;
  } else if ((p.type === 'enum' && p.options?.length) || p.type === 'icon') {
    const options = p.type === 'icon' ? home.icons.map((i) => ({ value: i, label: i })) : p.options;
    input = el('select', { id }, el('option', { value: '', textContent: p.required ? 'Choose' : 'As usual' }), ...options.map((o) => el('option', { value: o.value, textContent: o.label || o.value })));
    input.value = value ?? '';
    input.addEventListener('change', () => change(input.value || undefined));
  } else if (p.type === 'int' || p.type === 'number') {
    input = el('input', { type: 'number', id, value: value ?? '' });
    if (p.min != null) input.min = p.min;
    if (p.max != null) input.max = p.max;
    input.addEventListener('input', () => input.validity.valid && change(input.value === '' ? undefined : Number(input.value)));
  } else if (['object', 'list', 'any', 'action', 'enumList', 'stringList'].includes(p.type)) {
    input = el('textarea', { id, value: value === undefined ? '' : JSON.stringify(value, null, 1), spellcheck: false });
    input.addEventListener('change', () => {
      try {
        change(input.value.trim() ? JSON.parse(input.value) : undefined);
        input.setCustomValidity('');
      } catch (e) {
        input.setCustomValidity(`This isn't JSON: ${e.message}`);
        input.reportValidity();
      }
    });
  } else {
    input = p.type === 'text' || p.type === 'markdown' ? el('textarea', { id, value: value ?? '' }) : el('input', { type: 'text', id, value: value ?? '', autocomplete: 'off' });
    if (p.maxLength) input.maxLength = p.maxLength;
    input.addEventListener('input', () => change(input.value === '' ? undefined : input.value));
  }
  if (help) input.setAttribute('aria-describedby', `${id}-h`);
  const label = p.type === 'bool' ? el('label', { className: 'check' }, input, name) : el('label', {}, name, input);
  return el('div', { className: 'field' }, label, ...(help ? [note] : []));
}

// The previews. Each is a window on the page: it scrolls, a click chooses a section, and the
// arrow keys move focus as a remote does.

class Device {
  constructor(f) {
    this.frame = f;
    this.rows = {};
    this.focus = null;
    this.screen = el('div', { className: 'screen', tabIndex: 0, role: 'group', 'aria-label': `${f.label} preview. The arrow keys move as a remote does.` });
    this.docked = el('div', { className: 'docked' });
    this.note = el('figcaption', { textContent: f.label });
    this.root = el('figure', { className: 'device' }, this.note, el('div', { className: 'glass' }, this.screen, this.docked));
    this.width = { phone: 260, tablet: 360, tv: 620, desktop: 620 }[f.id];
    this.scale = this.width / f.width;
    this.screen.style.width = `${this.width}px`;
    this.docked.style.width = `${this.width}px`;
    this.screen.style.height = `${Math.round(f.height * this.scale)}px`;
    this.screen.addEventListener('scroll', () => this.scrolled(), { passive: true });
    this.screen.addEventListener('click', (e) => this.clicked(e));
    this.screen.addEventListener('keydown', (e) => this.key(e));
    this.screen.addEventListener('blur', () => this.ring(null));
    this.screen.addEventListener('focus', () => this.ring(this.start()));
  }

  async draw() {
    if (!shown.has(this.frame.id)) return;
    const mine = (this.asked = (this.asked ?? 0) + 1);
    this.root.classList.add('busy');
    try {
      const who = $('who').value;
      const a = await ask('POST', 'draw', {
        text, page: $('page').value, frame: this.frame.id, scroll: this.screen.scrollTop / this.scale, rows: this.rows,
        options: { state: $('state').value, profile: who === 'admin' ? 'adult' : who, admin: who === 'admin', look: $('look').value },
        largeText: $('large').checked, rightToLeft: $('rtl').checked,
        boldText: $('bold').checked, highContrast: $('contrast').checked, reduceMotion: $('still').checked,
      });
      if (mine !== this.asked) return;
      this.scene = a;
      const space = el('div');
      space.style.height = `${a.height * this.scale}px`;
      this.screen.replaceChildren(space, picture(a.svg));
      this.screen.lastChild.style.top = `${a.top * this.scale}px`;
      this.docked.replaceChildren(...(a.dock && !a.dock.sheet ? [picture(a.dock.svg)] : []));
      this.note.textContent = `${this.frame.label} · ${(a.bytes / 1024).toFixed(1)} KB${a.dock?.sheet ? ' · an Options button opens its controls' : ''}`;
      if (this.focus) this.ring(a.stops.findIndex((s) => s.node === this.focus.node && s.part === this.focus.part));
      mark();
    } catch (e) {
      if (mine === this.asked) this.screen.replaceChildren(el('p', { className: 'why', textContent: e.message }));
    } finally {
      if (mine === this.asked) this.root.classList.remove('busy');
    }
  }

  scrolled() {
    const [from, to] = this.scene?.covers ?? [0, 0];
    const now = this.screen.scrollTop / this.scale;
    if (this.scene && (now < from || now > to)) this.draw();
  }

  clicked(e) {
    const node = e.target.closest?.('[data-node]')?.dataset.node;
    if (node) choose(sectionOf(node) ?? chosen);
  }

  start() {
    const all = this.scene?.stops ?? [];
    const i = all.findIndex((s) => s.start);
    return i < 0 && all.length ? 0 : i;
  }

  key(e) {
    const way = { ArrowLeft: 0, ArrowRight: 1, ArrowUp: 2, ArrowDown: 3 }[e.key];
    const all = this.scene?.stops;
    if (way === undefined || !all?.length) return;
    e.preventDefault();
    const i = this.focus ? all.findIndex((s) => s.node === this.focus.node && s.part === this.focus.part) : -1;
    const to = i < 0 ? this.start() : all[i].next[way];
    if (to !== null) this.ring(to, true);
  }

  /** Moves the focus ring, and what is scrolled so that it is seen. */
  ring(i, follow = false) {
    for (const o of this.screen.querySelectorAll('.on')) o.classList.remove('on');
    const s = i === null || i < 0 ? null : this.scene?.stops[i];
    this.focus = s && { node: s.node, part: s.part };
    if (!s) return;
    for (const o of this.screen.querySelectorAll('.focused')) if (o.dataset.node === s.node && (o.dataset.part ?? '') === s.part) o.classList.add('on');
    if (!follow) return;
    const { width, height } = this.frame;
    const top = this.screen.scrollTop / this.scale;
    const foot = this.scene.dock && !this.scene.dock.sheet ? this.scene.dock.height : 0;
    if (s.rect.y < top + 60) this.screen.scrollTop = Math.max(0, s.rect.y - 120) * this.scale;
    else if (s.rect.y + s.rect.h > top + height - foot - 60) this.screen.scrollTop = (s.rect.y + s.rect.h - height + foot + 120) * this.scale;
    if (s.row) {
      const was = this.rows[s.row] ?? 0;
      const start = $('rtl').checked ? width - s.rect.x - s.rect.w : s.rect.x;
      const row = this.scene.rows.findIndex((r) => r.node === s.row);
      const most = (this.scene.rows[row]?.content ?? width) - width;
      const every = this.scene.snaps.find((x) => x.scroller === row)?.every;
      let now = was;
      // A carousel brings what has focus to its middle.
      if (every) now = Math.round((start + s.rect.w / 2 - width / 2) / every) * every;
      else if (start - was < 40) now = start - 90;
      else if (start + s.rect.w - was > width - 40) now = start + s.rect.w - width + 90;
      now = Math.max(0, Math.min(now, most));
      if (now !== was) {
        this.rows[s.row] = now;
        this.draw();
      }
    }
  }
}

function picture(svg) {
  return document.importNode(new DOMParser().parseFromString(svg, 'image/svg+xml').documentElement, true);
}

/** The section a node came from: a card is "section:item", a repeated copy "section-key". */
function sectionOf(node) {
  const fits = sections().filter(({ section: { id } }) => node === id || node.startsWith(`${id}:`) || node.startsWith(`${id}-`));
  return fits.sort((a, b) => b.section.id.length - a.section.id.length)[0]?.pointer;
}

/** Outlines the chosen section in every preview. */
function mark() {
  for (const d of devices.values()) {
    const svg = d.screen.querySelector('svg');
    svg?.querySelector('.chosen')?.remove();
    if (!svg || !chosen) continue;
    const mine = [...svg.querySelectorAll('[data-node]:not(.focused):not(.hovered):not(.pressed)')].filter((n) => sectionOf(n.dataset.node) === chosen || n.dataset.node === at(chosen)?.id);
    const boxes = mine.map((n) => n.getBBox()).filter((b) => b.width && b.height);
    if (!boxes.length) continue;
    const x = Math.max(4, Math.min(...boxes.map((b) => b.x)) - 8);
    const y = Math.min(...boxes.map((b) => b.y)) - 8;
    const r = document.createElementNS('http://www.w3.org/2000/svg', 'rect');
    const right = Math.min(d.frame.width - 4, Math.max(...boxes.map((b) => b.x + b.width)) + 8);
    for (const [k, v] of Object.entries({ class: 'chosen', x, y, width: right - x, height: Math.max(...boxes.map((b) => b.y + b.height)) - y + 8, 'stroke-width': 3 / d.scale })) r.setAttribute(k, v);
    svg.append(r);
  }
}

// The problems.

function list() {
  $('h-problems').textContent = `Problems (${problems.length})`;
  $('found').replaceChildren(
    ...problems.map((p) => {
      const b = el('button', { type: 'button' }, el('span', { className: p.severity, textContent: `${p.severity === 'error' ? 'Error' : 'Warning'} ${p.code} ` }), p.message, el('span', { className: 'fix', textContent: p.fix ?? '' }));
      b.addEventListener('click', () => {
        const near = sections().filter((s) => (p.pointer ?? '').startsWith(s.pointer)).sort((a, b) => b.pointer.length - a.pointer.length)[0];
        if (near) return choose(near.pointer, true);
        $('as-json').checked = true;
        panel();
        const start = text.split('\n').slice(0, Math.max(0, (p.line ?? 1) - 1)).join('\n').length;
        $('text').focus();
        $('text').setSelectionRange(start, start);
      });
      return el('li', {}, b);
    }),
  );
}

// The rest.

function panel() {
  $('json').hidden = !$('as-json').checked;
  $('form').hidden = $('as-json').checked;
  $('form').style.display = $('as-json').checked ? 'none' : '';
}

async function save() {
  try {
    const r = await ask('PUT', 'file', { text, was: saved });
    saved = r.text;
    text = r.text;
    refresh();
    say('Saved.');
  } catch (e) {
    say(e.message, true);
  }
}

async function open() {
  home = await ask('GET', 'open');
  saved = home.text;
  $('file').textContent = home.file;
  text = home.text || JSON.stringify({ id: 'my-page', kind: 'custom', title: 'My page', sections: [] }, null, 2);
}

$('as-json').addEventListener('change', panel);
$('text').addEventListener('input', () => setText($('text').value, 'json'));
$('undo').addEventListener('click', () => step(past, future));
$('redo').addEventListener('click', () => step(future, past));
$('save').addEventListener('click', save);
for (const id of ['state', 'who', 'look', 'large', 'rtl', 'bold', 'contrast', 'still']) $(id).addEventListener('change', () => devices.forEach((d) => d.draw()));
$('page').addEventListener('change', () => {
  chosen = '';
  outline();
  form();
  for (const d of devices.values()) {
    d.rows = {};
    d.screen.scrollTop = 0;
    d.draw();
  }
});
addEventListener('keydown', (e) => {
  if (!(e.metaKey || e.ctrlKey)) return;
  const key = e.key.toLowerCase();
  if (key === 's') {
    e.preventDefault();
    if (!$('save').disabled) save();
  } else if (key === 'z' && !e.target.matches('input, textarea')) {
    e.preventDefault();
    if (e.shiftKey) step(future, past);
    else step(past, future);
  }
});
addEventListener('beforeunload', (e) => !same(text, saved) && e.preventDefault());

await open();
for (const l of home.looks) $('look').append(el('option', { value: l.id, textContent: l.label }));
for (const f of home.frames) {
  const d = new Device(f);
  devices.set(f.id, d);
  const box = el('input', { type: 'checkbox', checked: shown.has(f.id) });
  box.addEventListener('change', () => {
    shown[box.checked ? 'add' : 'delete'](f.id);
    d.root.hidden = !box.checked;
    d.draw();
  });
  $('which').append(el('label', { className: 'check' }, box, f.label));
  d.root.hidden = !shown.has(f.id);
  $('devices').append(d.root);
}
refresh();

new EventSource('api/changes').addEventListener('message', async () => {
  const now = await ask('GET', 'open').catch(() => null);
  if (!now || now.text === saved) return devices.forEach((d) => d.draw()); // the sample data, or our own save
  if (!same(text, saved)) return say('The file changed on disk too. Save will refuse until you reload this page.', true);
  home = now;
  saved = now.text;
  past.push(text);
  text = now.text;
  refresh();
  say('Loaded the change that was made on disk.');
});
