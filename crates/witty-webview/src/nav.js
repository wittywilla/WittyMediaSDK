(function () {
  // Moving about a page with a remote, a controller or arrow keys: focus goes between what can be focused, by where
  // it is. A page that handles a key itself (preventDefault) keeps it. Nothing further up, down or aside is said to the
  // app, which takes focus back to its own controls.
  if (window.__wittyNav) return;
  var WHAT = 'a[href],area[href],button,input:not([type=hidden]),select,textarea,summary,video[controls],audio[controls],' +
    '[contenteditable=""],[contenteditable=true],[tabindex]:not([tabindex="-1"]),[role=button],[role=link],[role=tab],' +
    '[role=menuitem],[role=option],[role=checkbox],[role=switch]';
  var WAYS = { ArrowUp: 'up', ArrowDown: 'down', ArrowLeft: 'left', ArrowRight: 'right' };
  function tell(what, way) {
    if (window.__wittyTell) window.__wittyTell(what, way);
    else if (window.parent !== window) window.parent.postMessage({ witty: what, way: way }, '*');
  }
  function seen(el) {
    if (el.disabled || el.closest('[inert],[aria-hidden=true]')) return false;
    var box = el.getBoundingClientRect();
    if (box.width < 1 || box.height < 1) return false;
    var style = getComputedStyle(el);
    return style.visibility !== 'hidden' && style.display !== 'none';
  }
  function all() { return Array.prototype.filter.call(document.querySelectorAll(WHAT), seen); }
  function mark(el) {
    var was = document.querySelector('[data-witty-focus]');
    if (was) was.removeAttribute('data-witty-focus');
    if (!document.getElementById('witty-focus-style')) {
      var style = document.createElement('style');
      style.id = 'witty-focus-style';
      style.textContent = '[data-witty-focus]{outline:3px solid Highlight!important;outline-offset:2px!important}';
      (document.head || document.documentElement).appendChild(style);
    }
    el.setAttribute('data-witty-focus', '');
    el.focus({ preventScroll: true });
    el.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }
  function score(from, to, way) {
    var level = way === 'left' || way === 'right';
    var fx = from.left + from.width / 2, fy = from.top + from.height / 2;
    var tx = to.left + to.width / 2, ty = to.top + to.height / 2;
    var ahead = way === 'left' ? tx < fx - 1 : way === 'right' ? tx > fx + 1 : way === 'up' ? ty < fy - 1 : ty > fy + 1;
    if (!ahead) return null;
    var gap = way === 'left' ? from.left - to.right : way === 'right' ? to.left - from.right
      : way === 'up' ? from.top - to.bottom : to.top - from.bottom;
    var aside = level ? Math.max(0, Math.max(from.top, to.top) - Math.min(from.bottom, to.bottom))
      : Math.max(0, Math.max(from.left, to.left) - Math.min(from.right, to.right));
    // The same weights as the app's own screens (`nav.weights`).
    var centre = level ? Math.abs(ty - fy) : Math.abs(tx - fx);
    return Math.max(0, gap) + aside * (level ? 4 : 1.2) + (level && aside > 0 ? 4000 : 0) + centre * (level ? 0.1 : 0.3);
  }
  function held() {
    var el = document.activeElement;
    return el && el !== document.body && el !== document.documentElement && seen(el) ? el : null;
  }
  // Whether the field or slider that has focus uses this arrow itself.
  function uses(el, way) {
    var level = way === 'left' || way === 'right';
    if (el.tagName === 'INPUT' && (el.type === 'range' || el.type === 'number')) return el.type === 'range' ? level : !level;
    if (el.tagName === 'SELECT') return !level;
    var text = el.tagName === 'TEXTAREA' || el.isContentEditable ||
      (el.tagName === 'INPUT' && /^(text|search|url|tel|password|email|)$/.test(el.getAttribute('type') || ''));
    if (!text) return false;
    var at = el.selectionStart, end = el.selectionEnd, length = (el.value || el.textContent || '').length;
    if (typeof at !== 'number') return level;
    if (way === 'left') return at > 0 || end > 0;
    if (way === 'right') return at < length;
    return el.tagName === 'TEXTAREA' && (way === 'up' ? el.value.lastIndexOf('\n', at - 1) >= 0 : el.value.indexOf('\n', end) >= 0);
  }
  function scrolls(way) {
    var page = document.scrollingElement || document.documentElement;
    var up = way === 'up' || way === 'left';
    var level = way === 'left' || way === 'right';
    var at = level ? page.scrollLeft : page.scrollTop;
    var most = level ? page.scrollWidth - window.innerWidth : page.scrollHeight - window.innerHeight;
    if (up ? at <= 1 : at >= most - 1) return false;
    var by = (up ? -0.6 : 0.6) * (level ? window.innerWidth : window.innerHeight);
    window.scrollBy(level ? by : 0, level ? 0 : by);
    return true;
  }
  // `true` when the key did something here or was passed on to the app.
  function move(way) {
    var stops = all();
    var from = held();
    if (!from) {
      var first = stops.filter(function (el) { return el.getBoundingClientRect().top >= 0; })[0] || stops[0];
      var auto = stops.filter(function (el) { return el.autofocus; })[0];
      if (auto || first) { mark(auto || first); return true; }
      if (scrolls(way)) return true;
      tell('edge', way);
      return false;
    }
    var here = from.getBoundingClientRect(), best = null, least = Infinity;
    stops.forEach(function (el) {
      if (el === from || el.contains(from)) return;
      var value = score(here, el.getBoundingClientRect(), way);
      if (value !== null && value < least) { least = value; best = el; }
    });
    if (best) mark(best);
    else if (!scrolls(way)) tell('edge', way);
    return true;
  }
  function ok() {
    var el = held();
    if (el) el.click();
    else move('down');
  }
  window.__wittyNav = function (way) { if (way === 'ok') ok(); else move(way); };
  window.addEventListener('message', function (e) {
    if (e.source === window.parent && e.data && e.data.witty === 'nav') window.__wittyNav(e.data.way);
  });
  window.addEventListener('keydown', function (e) {
    if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey) return;
    var way = WAYS[e.key];
    var el = held();
    if (way) {
      if (el && uses(el, way)) return;
      // A page with nothing to focus (a game, a canvas) keeps its arrows.
      if (!el && !all().length && !scrolls(way)) return;
      if (move(way)) e.preventDefault();
    } else if (e.key === 'Enter' && el && !/^(A|BUTTON|INPUT|SELECT|TEXTAREA|SUMMARY|VIDEO|AUDIO)$/.test(el.tagName)) {
      e.preventDefault();
      el.click();
    }
  });
})();
