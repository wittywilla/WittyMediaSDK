//! What a view may load, and from where.
//!
//! A view is a static web app. The host serves its files from its own memory (the server sends them, signed, and the
//! token never reaches the page), in a frame with no origin of its own, under a content security policy that lets it
//! reach nothing but those files, the vetted scripts every host serves, and the addresses the bridge hands it: the
//! server's pictures and media, a socket the bridge made, and for a reader its book.

/// Where the view's files, and the page that holds the view, are served from, as the system's web view names them.
///
/// macOS, iOS and Linux give a custom scheme its own origin (`witty-view://app`); Windows and Android serve it as
/// `http://witty-view.app`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origins {
    pub view: String,
    pub shell: String,
}

/// The scheme the view's files come from, and the one the page that holds it comes from.
pub const VIEW_SCHEME: &str = "witty-view";
pub const SHELL_SCHEME: &str = "witty-host";

impl Origins {
    /// For this system.
    pub fn here() -> Self {
        Self::of(cfg!(any(windows, target_os = "android")))
    }

    /// `http_style` for the systems that serve a custom scheme as `http://<scheme>.<host>`.
    pub fn of(http_style: bool) -> Self {
        let make = |scheme: &str| if http_style { format!("http://{scheme}.app") } else { format!("{scheme}://app") };
        Self { view: make(VIEW_SCHEME), shell: make(SHELL_SCHEME) }
    }

    /// Where a module's view starts: `<origin>/<module>/<view>/index.html`.
    pub fn start(&self, module: &str, view: &str) -> String {
        format!("{}/{}", self.files(module, view), "index.html")
    }

    /// The folder a view's own files are in, without the closing slash.
    pub fn files(&self, module: &str, view: &str) -> String {
        format!("{}/{module}/{view}", self.view)
    }

    /// The page that holds the view.
    pub fn page(&self) -> String {
        format!("{}/index.html", self.shell)
    }
}

/// What the content rules are made from.
pub struct Policy<'a> {
    /// The folder the view's own files come from (see [`Origins::files`]), with no closing slash.
    pub files: &'a str,
    /// The server, as `https://host:port`.
    pub server: &'a str,
    /// The module the view is of: its own routes are the one place under the server the view may reach (signed).
    pub module: &'a str,
    /// Whether the view reads books: it may also fetch from, and show pictures from, the folder of readers' addresses.
    pub reader: bool,
    /// The page that holds the view.
    pub shell: &'a str,
    /// What lets the host's own script, injected in each page of the view, run.
    pub nonce: &'a str,
}

/// The content security policy of a view's files. Without `allow-same-origin`, the sandbox gives the page an origin of
/// its own that matches nothing, so it has no cookie and no storage and nothing of the server's.
pub fn csp(policy: &Policy<'_>) -> String {
    let own = format!("{}/", policy.files);
    let server = policy.server.trim_end_matches('/');
    let module = format!("{server}/api/v2/modules/{}/", policy.module);
    let pictures = format!("{server}/api/v2/items/");
    let kit = format!("{server}/api/kit/");
    let readers = format!("{server}/api/reader/");
    let sockets = format!("{}/api/v2/modules/{}/", socket_origin(server), policy.module);
    let book = if policy.reader { format!(" {readers}") } else { String::new() };
    format!(
        "sandbox allow-scripts; default-src 'none'; script-src {own} {kit} 'nonce-{nonce}' 'wasm-unsafe-eval'; style-src {own} 'unsafe-inline'; \
         img-src {own} {module} {pictures}{book} data: blob:; font-src {own}; media-src {own} {module} {pictures} blob:; \
         connect-src {own} {sockets}{book}; worker-src blob:; base-uri 'none'; form-action 'none'; frame-ancestors {shell}",
        nonce = policy.nonce,
        shell = policy.shell,
    )
}

/// The rules of the page that holds the view: its one script, and the one frame.
pub fn shell_csp(view_origin: &str, nonce: &str) -> String {
    format!(
        "default-src 'none'; script-src 'nonce-{nonce}'; style-src 'nonce-{nonce}'; frame-src {view_origin}/; base-uri 'none'; form-action 'none'"
    )
}

/// The server's origin from any address of it: `https://host:port`. Anything but http and https is none.
pub fn server_origin(address: &str) -> Option<String> {
    let (scheme, rest) = address.split_once("://")?;
    if !matches!(scheme, "http" | "https") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    // A name or address that has a user name in it isn't the server's.
    (!authority.is_empty() && !authority.contains('@')).then(|| format!("{scheme}://{authority}"))
}

/// `ws://` for an `http://` origin and `wss://` for an `https://` one.
pub fn socket_origin(server: &str) -> String {
    match server.strip_prefix("https://") {
        Some(rest) => format!("wss://{rest}"),
        None => format!("ws://{}", server.strip_prefix("http://").unwrap_or(server)),
    }
}

/// A path the web view asked for, made safe: no `..`, no backslash, no empty or hidden-from-the-folder parts, and
/// percent-escapes read first, so `%2e%2e` is `..`. `None` for what leaves the folder, or isn't a path.
pub fn clean(path: &str) -> Option<String> {
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let decoded = percent_decode(path)?;
    if decoded.contains(['\\', '\0']) || decoded.chars().any(char::is_control) {
        return None;
    }
    let mut parts = Vec::new();
    for part in decoded.trim_start_matches('/').split('/') {
        match part {
            "" => {}
            "." | ".." => return None,
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let pair = text.get(at + 1..at + 3)?;
            out.push(u8::from_str_radix(pair, 16).ok()?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// What a file is, by its name.
pub fn mime(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).as_deref().unwrap_or_default() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "txt" => "text/plain; charset=utf-8",
        "mp3" => "audio/mpeg",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

/// The script the host puts in every HTML page of a view, so that the keys that mean "back" reach the host even though
/// the page is a frame with no way to reach it: it hands them to the page around it, and the page tells the app. The
/// view hears about going back through the bridge's `back`, not as a key.
pub const KEYS: &str = "addEventListener('keydown',function(e){\
if(e.key==='Escape'||e.key==='GoBack'||e.key==='BrowserBack'||e.key==='XF86Back'||(e.key==='ArrowLeft'&&e.altKey)){\
e.preventDefault();e.stopImmediatePropagation();parent.postMessage({witty:'back'},'*')}},true)";

/// Moving about a page with arrows and OK, the second script the host puts in every page it shows.
pub const NAV: &str = include_str!("nav.js");

/// An HTML page of a view with the host's script put in it, at the start of its `<head>`, or at the start when there
/// is none.
pub fn inject(html: &str, nonce: &str) -> String {
    let script = format!("<script nonce=\"{nonce}\">{KEYS};{NAV}</script>");
    let lower = html.to_ascii_lowercase();
    let at = lower.find("<head").and_then(|head| lower[head..].find('>').map(|close| head + close + 1)).unwrap_or(0);
    let mut out = String::with_capacity(html.len() + script.len());
    out.push_str(&html[..at]);
    out.push_str(&script);
    out.push_str(&html[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins_are_what_the_system_calls_them() {
        let mac = Origins::of(false);
        assert_eq!(mac.start("madeup", "shelf"), "witty-view://app/madeup/shelf/index.html");
        assert_eq!(mac.page(), "witty-host://app/index.html");
        let win = Origins::of(true);
        assert_eq!(win.files("madeup", "shelf"), "http://witty-view.app/madeup/shelf");
    }

    fn policy(reader: bool) -> Policy<'static> {
        Policy {
            files: "witty-view://app/madeup/shelf",
            server: "https://server.example:8443",
            module: "madeup",
            reader,
            shell: "witty-host://app",
            nonce: "abc123",
        }
    }

    #[test]
    fn a_view_reaches_its_files_and_what_the_bridge_hands_it_and_nothing_else() {
        let csp = csp(&policy(false));
        for part in [
            "sandbox allow-scripts",
            "default-src 'none'",
            "script-src witty-view://app/madeup/shelf/ https://server.example:8443/api/kit/ 'nonce-abc123' 'wasm-unsafe-eval'",
            "img-src witty-view://app/madeup/shelf/ https://server.example:8443/api/v2/modules/madeup/ https://server.example:8443/api/v2/items/ data: blob:",
            "connect-src witty-view://app/madeup/shelf/ wss://server.example:8443/api/v2/modules/madeup/;",
            "frame-ancestors witty-host://app",
        ] {
            assert!(csp.contains(part), "{part} in {csp}");
        }
        // No view may fetch from anywhere but its own files and a socket, and none may use another's frame.
        assert!(!csp.contains("/api/reader/"));
        assert!(
            !csp.contains("allow-same-origin")
                && !csp.contains("'unsafe-eval'")
                && !csp.contains("allow-top-navigation")
        );
    }

    #[test]
    fn a_reader_may_also_fetch_its_book() {
        let csp = csp(&policy(true));
        assert!(csp.contains("img-src") && csp.contains("https://server.example:8443/api/reader/"));
        assert!(csp.contains(
            "connect-src witty-view://app/madeup/shelf/ wss://server.example:8443/api/v2/modules/madeup/ https://server.example:8443/api/reader/;"
        ));
    }

    #[test]
    fn the_servers_origin_is_found_in_any_address_of_it() {
        assert_eq!(server_origin("https://s.example:8443/api/v2/x?y"), Some("https://s.example:8443".into()));
        assert_eq!(server_origin("http://192.168.1.4:8096"), Some("http://192.168.1.4:8096".into()));
        assert_eq!(server_origin("ftp://s.example"), None);
        assert_eq!(server_origin("https://user@s.example"), None);
        assert_eq!(socket_origin("http://a:1"), "ws://a:1");
        assert_eq!(socket_origin("https://a"), "wss://a");
    }

    #[test]
    fn a_path_never_leaves_the_folder() {
        assert_eq!(clean("/app.js").as_deref(), Some("app.js"));
        assert_eq!(clean("/a/b/c.css?x=1").as_deref(), Some("a/b/c.css"));
        assert_eq!(clean("//a//b").as_deref(), Some("a/b"));
        for bad in [
            "/../x",
            "/a/../../x",
            "/%2e%2e/x",
            "/a/%2E%2E/x",
            "/a\\b",
            "/a%5Cb",
            "/%00",
            "/a/./b",
            "",
            "/",
            "/%zz",
            "/a%0Ab",
        ] {
            assert_eq!(clean(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn types_follow_the_name() {
        assert_eq!(mime("a/index.HTML"), "text/html; charset=utf-8");
        assert_eq!(mime("x.mjs"), "text/javascript; charset=utf-8");
        assert_eq!(mime("x.wasm"), "application/wasm");
        assert_eq!(mime("x.unknown"), "application/octet-stream");
        assert_eq!(mime("noext"), "application/octet-stream");
    }

    #[test]
    fn the_hosts_script_goes_first_in_the_head() {
        let page = "<!doctype html><html><HEAD lang=x><title>t</title></HEAD><body></body></html>";
        let out = inject(page, "n1");
        assert!(out.contains("<HEAD lang=x><script nonce=\"n1\">addEventListener('keydown'"));
        assert!(out.ends_with("</body></html>"));
        assert!(inject("<p>no head</p>", "n1").starts_with("<script nonce=\"n1\">"));
    }
}
