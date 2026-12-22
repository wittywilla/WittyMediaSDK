//! The page that holds a view: one sandboxed frame, and the relay between the frame's MessagePort and the app.
//!
//! The bridge runs over a `MessagePort` that the host gives the frame in the handshake (`{"witty": 7}`). The system's
//! web view can't hand a port to Rust, so this page holds the port and relays: each message the view sends goes to the
//! app as text, and each message the app has for the view is posted on the port. Bytes the view hands over (an
//! `ArrayBuffer` or a `Blob`, in a `call` body or a `save`) become base64 on the way out, and bytes the app hands back
//! become an `ArrayBuffer` on the way in. A message to the app starts with a nonce only this page knows, so nothing in
//! the frame (which is in another origin, and can't reach this page) can speak for it.

/// The page, for a view whose files start at `start`. `nonce` lets the page's one script and one style run, and starts
/// every message the page sends to the app.
pub fn shell(start: &str, nonce: &str) -> String {
    SHELL.replace("{START}", &escape(start)).replace("{NONCE}", nonce)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

/// What the page tells the app besides the bridge's own messages.
pub const READY: &str = "ready";
pub const BACK: &str = "back";

/// Splits a message from the page into what it carries, when it starts with the nonce.
pub fn message_of<'a>(nonce: &str, message: &'a str) -> Option<&'a str> {
    let rest = message.strip_prefix(nonce)?;
    rest.strip_prefix('\n')
}

/// The script that posts a message from the app to the view, as one call of the page's function.
pub fn deliver(text: &str) -> String {
    let literal = serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into());
    // U+2028 and U+2029 are line ends in older scripts.
    let literal = literal.replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029");
    format!("window.__witty&&window.__witty.post({literal})")
}

const SHELL: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<style nonce="{NONCE}">html,body{margin:0;height:100%;background:transparent;overflow:hidden}iframe{border:0;display:block;width:100%;height:100%}</style>
</head><body>
<iframe id="view" title="" sandbox="allow-scripts" referrerpolicy="no-referrer" src="{START}"></iframe>
<script nonce="{NONCE}">
(() => {
  const nonce = "{NONCE}";
  const frame = document.getElementById('view');
  const tell = (text) => window.ipc.postMessage(nonce + '\n' + text);
  const b64 = (buffer) => {
    const bytes = new Uint8Array(buffer);
    let out = '';
    for (let i = 0; i < bytes.length; i += 0x8000) out += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
    return btoa(out);
  };
  const unb64 = (text) => Uint8Array.from(atob(text), (c) => c.charCodeAt(0)).buffer;
  // Bytes the view hands over go as base64 beside their length; nothing else in a message is touched.
  const pack = async (v) => {
    if (v instanceof Blob) v = await v.arrayBuffer();
    return v instanceof ArrayBuffer ? { byteLength: v.byteLength, base64: b64(v) } : v;
  };
  let port = null;
  let tries = 0;
  let timer = 0;
  const waiting = [];
  const channels = [];
  const fromView = async (channel, m) => {
    if (!port) {
      // The first channel whose view says hello is the one.
      if (m && m.method === 'hello') {
        port = channel.port1;
        clearInterval(timer);
        channels.length = 0;
        while (waiting.length) toView(waiting.shift());
      } else return;
    } else if (channel.port1 !== port) return;
    try {
      if (m && m.params && (m.method === 'call' || m.method === 'save')) {
        const p = { ...m.params };
        if ('body' in p) p.body = await pack(p.body);
        if ('data' in p) p.data = await pack(p.data);
        m = { ...m, params: p };
      }
      tell(JSON.stringify(m));
    } catch (e) {
      /* a message that can't be written is dropped, as the schema says */
    }
  };
  const toView = (text) => {
    if (!port) { waiting.push(text); return; }
    const m = JSON.parse(text);
    const r = m.result;
    if (r && r.$witty === 'bytes') {
      const data = unb64(r.base64);
      m.result = data;
      port.postMessage(m, [data]);
    } else port.postMessage(m);
  };
  // The frame may not be listening the moment it loads (a view may do something first), so the handshake is offered
  // again until the view says hello, for as long as it would wait.
  const offer = () => {
    if (port || ++tries > 50) { clearInterval(timer); return; }
    const channel = new MessageChannel();
    channels.push(channel);
    channel.port1.onmessage = (e) => fromView(channel, e.data);
    frame.contentWindow.postMessage({ witty: 7 }, '*', [channel.port2]);
  };
  frame.addEventListener('load', () => { offer(); timer = setInterval(offer, 200); });
  addEventListener('message', (e) => {
    if (e.source === frame.contentWindow && e.data && e.data.witty === 'back') tell(JSON.stringify({ shell: 'back' }));
  });
  addEventListener('keydown', (e) => {
    if (e.key === 'Escape' || e.key === 'GoBack' || e.key === 'BrowserBack') { e.preventDefault(); tell(JSON.stringify({ shell: 'back' })); }
  });
  window.__witty = { post: toView, focus: () => frame.focus() };
  tell(JSON.stringify({ shell: 'ready' }));
})();
</script></body></html>
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_has_one_sandboxed_frame_and_one_script_that_only_it_can_run() {
        let page = shell("witty-view://app/madeup/shelf/index.html", "n0nce");
        assert_eq!(page.matches("<iframe").count(), 1);
        assert!(page.contains(r#"sandbox="allow-scripts""#) && !page.contains("allow-same-origin"));
        assert!(page.contains(r#"src="witty-view://app/madeup/shelf/index.html""#));
        assert_eq!(page.matches("nonce=\"n0nce\"").count(), 2);
        assert!(!page.contains("{NONCE}") && !page.contains("{START}"));
    }

    #[test]
    fn an_address_cant_break_out_of_the_attribute() {
        let page = shell("x\"><script>alert(1)</script>", "n");
        assert!(!page.contains("<script>alert"));
        assert!(page.contains("&quot;&gt;&lt;script&gt;"));
    }

    #[test]
    fn only_a_message_with_the_nonce_is_the_pages() {
        assert_eq!(message_of("abc", "abc\n{\"a\":1}"), Some("{\"a\":1}"));
        assert_eq!(message_of("abc", "abd\n{}"), None);
        assert_eq!(message_of("abc", "abc{}"), None);
        assert_eq!(message_of("abc", ""), None);
    }

    #[test]
    fn what_goes_to_the_view_is_one_string_literal() {
        let script = deliver("{\"a\":\"line\u{2028}end\\\"\"}");
        assert!(script.starts_with("window.__witty&&window.__witty.post(\""));
        assert!(!script.contains('\u{2028}'));
        let quote = deliver("\"</script>");
        assert!(quote.ends_with("\")"));
    }
}
