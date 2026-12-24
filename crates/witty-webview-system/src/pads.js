(function () {
  // Gives a page the controllers the app reads, as the browser's Gamepad API would, and the frames in it that may have
  // them. It runs in every document before the document's own scripts. The app tells the top one, and each document
  // tells the frames in it over a port that ends with the frame's document, so no other document hears of it.
  'use strict';
  var KEY = '{KEY}';
  var LONGEST = 5000;
  var top = window.parent === window;
  var list = [], pads = [null, null, null, null], motors = [null, null, null, null], frames = [];
  var on = top, up = null;

  function place(url) { return url.protocol + '//' + url.host; }

  // What the frame's `allow` says of controllers, as the browser reads it. `origin` is the browser's word for who asks,
  // and `at` is where its document is from, which a sandboxed one has no origin to say with.
  function allowed(frame, origin, at) {
    var same = origin !== 'null' && origin === window.origin;
    var rule = (frame.getAttribute('allow') || '').split(';').map(function (r) { return r.trim().split(/\s+/); })
      .find(function (r) { return r[0].toLowerCase() === 'gamepad'; });
    if (!rule) return same;
    var to = rule.length > 1 ? rule.slice(1) : ["'src'"];
    return to.some(function (t) {
      var word = t.toLowerCase();
      if (word === '*') return true;
      if (word === "'self'") return same;
      try {
        if (word !== "'src'") return origin !== 'null' && place(new URL(t)) === at;
        if (frame.hasAttribute('srcdoc')) return at === 'about://';
        return place(new URL(frame.getAttribute('src') || 'about:blank', document.baseURI)) === at;
      } catch (e) { return false; }
    });
  }

  // Whether the browser itself keeps this document from controllers. One that has none of its own can't say.
  function denied() {
    try { if (navigator.getGamepads) navigator.getGamepads(); } catch (e) { return e.name === 'SecurityError'; }
    return false;
  }

  function rumble(what) {
    if (top) window.ipc.postMessage(KEY + JSON.stringify(what));
    else up.postMessage(what);
  }

  function motor(index) {
    var done = null, timer = 0;
    function end(how) { clearTimeout(timer); var d = done; done = null; if (d) d(how); }
    return {
      type: 'dual-rumble',
      effects: ['dual-rumble'],
      canPlayEffectType: function (type) { return type === 'dual-rumble'; },
      playEffect: function (type, params) {
        if (type !== 'dual-rumble') return Promise.reject(new DOMException('Only dual-rumble is played.', 'NotSupportedError'));
        var p = params || {};
        var ms = Number(p.duration || 0), wait = Number(p.startDelay || 0);
        var strong = Number(p.strongMagnitude || 0), weak = Number(p.weakMagnitude || 0);
        if (!(ms >= 0 && wait >= 0 && ms + wait <= LONGEST && strong >= 0 && strong <= 1 && weak >= 0 && weak <= 1)) {
          return Promise.reject(new TypeError('An effect lasts at most 5 seconds, with magnitudes from 0 to 1.'));
        }
        end('preempted');
        if (document.visibilityState === 'hidden') return Promise.resolve('preempted');
        return new Promise(function (resolve) {
          done = resolve;
          function play() {
            rumble({ pad: index, strong: strong, weak: weak, ms: ms });
            timer = setTimeout(function () { end('complete'); }, ms);
          }
          if (wait) timer = setTimeout(play, wait); else play();
        });
      },
      reset: function () {
        end('preempted');
        rumble({ pad: index, strong: 0, weak: 0, ms: 0 });
        return Promise.resolve('complete');
      }
    };
  }

  function make(p, i) {
    if (p.rumbles && !motors[i]) motors[i] = motor(i);
    return {
      id: p.id, index: p.index, connected: true, mapping: 'standard', timestamp: performance.now(), axes: p.axes,
      buttons: p.buttons.map(function (v) { return { pressed: v > 0.5, touched: v > 0, value: v }; }),
      hapticActuators: [], vibrationActuator: p.rumbles ? motors[i] : null
    };
  }

  function send(type, pad) {
    var e = new Event(type);
    e.gamepad = pad;
    window.dispatchEvent(e);
  }

  function show(now) {
    list = now;
    frames = frames.filter(function (f) { return f.frame.isConnected; });
    frames.forEach(function (f) { f.port.postMessage(list); });
    for (var i = 0; i < 4; i++) {
      var p = list[i], had = pads[i];
      if (p) {
        pads[i] = make(p, i);
        if (!had) send('gamepadconnected', pads[i]);
      } else if (had) {
        pads[i] = motors[i] = null;
        send('gamepaddisconnected', had);
      }
    }
  }

  // In place of the browser's own, whose events would come beside these.
  function install() {
    Object.defineProperty(navigator, 'getGamepads', { value: function () { return pads.slice(); }, configurable: true });
    ['gamepadconnected', 'gamepaddisconnected'].forEach(function (type) {
      window.addEventListener(type, function (e) { if (e.isTrusted) e.stopImmediatePropagation(); }, true);
    });
  }

  // A frame's document asks for the controllers. The page's own scripts never see it ask.
  window.addEventListener('message', function (e) {
    if (!e.data || e.data.wittyPads !== KEY) return;
    e.stopImmediatePropagation();
    var frame = Array.prototype.find.call(document.querySelectorAll('iframe'), function (f) { return f.contentWindow === e.source; });
    if (!frame) return;
    frames = frames.filter(function (f) { return f.frame !== frame; });
    if (!on || !e.ports[0] || !allowed(frame, e.origin, e.data.at)) return;
    var port = e.ports[0];
    port.onmessage = function (m) { rumble(m.data); };
    frames.push({ frame: frame, port: port });
    port.postMessage(list);
  }, true);

  if (top) {
    install();
    Object.defineProperty(window, '__wittyPads', { value: show });
    if (window.ipc) window.ipc.postMessage(KEY + '{"ready":true}');
  } else if (!denied()) {
    var channel = new MessageChannel();
    up = channel.port1;
    up.onmessage = function (e) {
      if (!on) { on = true; install(); }
      show(e.data);
    };
    window.parent.postMessage({ wittyPads: KEY, at: place(location) }, '*', [channel.port2]);
  }
})();
