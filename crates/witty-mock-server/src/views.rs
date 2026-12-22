//! What the made-up server does for a module's own views, on the routes the contract has (`api/client/modules.yaml`
//! of the server): the list of views, a view's static files, signed addresses, the person's storage and settings, and
//! the module's own routes. Which view reads a book, and the reader's calls, aren't in the contract yet: those are
//! made-up routes of the item. The views are made up: a shelf, a player and a reader.

use serde_json::{Value, json};
use tiny_http::{Method, Request};

use super::{State, body, reply, say};

/// The made-up module whose views these are.
pub const MODULE: &str = "madeup";
/// A made-up book.
pub const BOOK: &str = "900";

/// The page of the made-up view: it answers the host with the bridge's hello and does nothing else.
const INDEX: &str = "<!doctype html><html><head><meta charset=utf-8><title>Shelf</title></head>\
<body><p id=hello>Shelf</p><script src=\"app.js\"></script></body></html>";
const SCRIPT: &str = "document.getElementById('hello').textContent='A made-up shelf';";

const BASE: &str = "/api/v2/modules/madeup/";

/// How many made-up photos there are: `photo-1` to `photo-4`, in a library; an album holds the last three.
pub const PHOTOS: u32 = 4;

pub(crate) fn handles(path: &str) -> bool {
    path == "/api/v2/views"
        || path == "/api/v2/logos"
        || path.starts_with("/api/v2/items/photo-")
        || path.starts_with(BASE)
        || (path.starts_with("/api/v2/items/") && path.contains("/reader"))
}

/// `GET /api/v2/views`, as the contract's `ViewList`.
fn list() -> Value {
    json!({"modules": [{
        "module": MODULE, "name": "Made-up module", "api": "7",
        "views": [
            {"name": "shelf", "title": "Shelf", "display": "page", "features": []},
            {"name": "player", "title": "Player", "display": "page", "features": ["autoplay"]},
            {"name": "options", "title": "Options", "display": "dialog", "features": []},
            {"name": "reader", "title": "Reader", "display": "page", "features": []}
        ],
        "players": [{"view": "player", "mediaKinds": ["track", "game"]}],
        "readers": [{"view": "reader", "formats": ["epub"]}],
        "operations": [
            {"id": "listShelves", "method": "GET", "path": "/shelves", "bytesBody": false, "socket": false},
            {"id": "renameShelf", "method": "PUT", "path": "/shelves/{id}", "bytesBody": false, "socket": false},
            {"id": "logo", "method": "GET", "path": "/logos/{id}", "bytesBody": false, "socket": false},
            {"id": "live", "method": "GET", "path": "/live", "bytesBody": false, "socket": true}
        ]
    }]})
}

/// A made-up photo as the server's `Item`, or none for a number there isn't.
fn photo(number: u32) -> Option<Value> {
    (1..=PHOTOS).contains(&number).then(|| {
        json!({"id": format!("photo-{number}"), "libraryId": "2", "kind": "photo", "title": format!("Made-up photo {number}"),
            "year": 2020 + number, "overview": "A made-up picture of nothing.", "genres": ["made-up"],
            "addedAt": "2026-01-01T00:00:00Z", "pictures": {"poster": format!("photo-{number}-picture")}})
    })
}

fn photos(request: Request, path: &str) {
    let rest = path.trim_start_matches("/api/v2/items/photo-");
    let (number, tail) = rest.split_once('/').unwrap_or((rest, ""));
    let Some(number) = number.parse::<u32>().ok().filter(|number| photo(*number).is_some()) else {
        return refuse(request, 404, "No such photo.");
    };
    match tail {
        "" => say(request, 200, &photo(number).unwrap_or_default()),
        "neighbours" => {
            let first = if request.url().contains("in=album") { 2 } else { 1 };
            let mut around = serde_json::Map::new();
            if number > first {
                around.insert("previous".into(), photo(number - 1).unwrap_or_default());
            }
            if let Some(next) = photo(number + 1) {
                around.insert("next".into(), next);
            }
            say(request, 200, &Value::Object(around))
        }
        _ => refuse(request, 404, "Not found."),
    }
}

pub(crate) fn answer(mut request: Request, path: &str, state: &State) {
    if path == "/api/v2/views" {
        return say(request, 200, &list());
    }
    if path == "/api/v2/logos" {
        // A picture sent as a logo: the made-up server keeps nothing and answers its reference.
        let mut sent = Vec::new();
        let _ = std::io::Read::read_to_end(request.as_reader(), &mut sent);
        state.sent.lock().unwrap().push(format!("POST /api/v2/logos {} bytes", sent.len()));
        return say(request, 200, &json!({"ref": "logo-1"}));
    }
    if path.starts_with("/api/v2/items/photo-") {
        return photos(request, path);
    }
    if let Some(item) = path.strip_prefix("/api/v2/items/").and_then(|rest| rest.strip_suffix("/reader")) {
        if item == BOOK {
            // What the contract's `getReader` answers.
            return say(
                request,
                200,
                &json!({"format": "epub", "module": MODULE,
                "title": "A Made-up Book", "spine": ["one.xhtml", "two.xhtml"], "words": [120, 80], "language": "en",
                "toc": [{"title": "One", "href": "one.xhtml"}, {"title": "  A lamp", "href": "one.xhtml#lamp"},
                    {"title": "Two", "href": "two.xhtml"}]}),
            );
        }
        return refuse(request, 404, "No reader reads this.");
    }
    if path.ends_with("/reader/chapter") {
        let name = if request.url().contains("two.xhtml") { "Two" } else { "One" };
        let words = "<p>The lamp was lit and the sea was quiet by the made-up shore.</p>".repeat(12);
        let page = format!("<style>p {{ text-indent: 1.2em }}</style><h1>{name}</h1>{words}<p id=\"lamp\">A lamp.</p>");
        return reply(request, 200, "text/html; charset=utf-8", page.into_bytes());
    }
    if path.ends_with("/reader/search") {
        let hit = json!({"chapter": 1, "snippet": "The lamp was lit", "quote": "lamp", "prefix": "The "});
        return say(request, 200, &json!({"hits": [hit]}));
    }
    let rest = path.trim_start_matches(BASE);
    let off = state.games_off.load(std::sync::atomic::Ordering::Relaxed);
    let Some(mut request) = super::games::answer(request, rest, off) else { return };
    let method = request.method().clone();
    if let Some(key) = rest.strip_prefix("storage/") {
        return storage(request, &method, key, state);
    }
    match (rest, &method) {
        ("storage", Method::Get) => {
            let kept = state.settings.lock().unwrap();
            let mut keys: Vec<String> =
                kept.keys().filter(|(owner, _)| owner == "storage").map(|(_, key)| key.clone()).collect();
            keys.sort();
            say(request, 200, &json!({"keys": keys, "bytes": 0}))
        }
        ("settings", Method::Get | Method::Put) => {
            if matches!(method, Method::Put) {
                let sent = body(&mut request, state);
                if let Some(values) = sent["values"].as_object() {
                    let mut kept = state.settings.lock().unwrap();
                    for (key, value) in values {
                        kept.insert(("view-settings".into(), key.clone()), value.clone());
                    }
                }
            }
            let values: serde_json::Map<String, Value> = state
                .settings
                .lock()
                .unwrap()
                .iter()
                .filter(|((owner, _), _)| owner == "view-settings")
                .map(|((_, key), value)| (key.clone(), value.clone()))
                .collect();
            say(request, 200, &json!({"page": {}, "values": values, "set": []}))
        }
        ("shelves", Method::Get) => say(request, 200, &json!({"shelves": ["one", "two"]})),
        ("live", Method::Get) => refuse(request, 400, "Open it as a socket."),
        _ if rest.starts_with("logos/") => reply(request, 200, "image/png", PIXEL.to_vec()),
        _ if rest.starts_with("shelves/") && matches!(method, Method::Put) => {
            let _ = body(&mut request, state);
            say(request, 200, &json!({"renamed": true}))
        }
        _ if rest.starts_with("views/") => views(request, &rest["views/".len()..], state),
        _ => refuse(request, 404, "No such route."),
    }
}

fn storage(mut request: Request, method: &Method, key: &str, state: &State) {
    let owner = "storage".to_owned();
    match method {
        Method::Get => {
            let kept = state.settings.lock().unwrap().get(&(owner, key.to_owned())).cloned();
            match kept {
                Some(json) => say(request, 200, &json!({"json": json})),
                None => refuse(request, 404, "Nothing is kept there."),
            }
        }
        Method::Put => {
            let sent = body(&mut request, state);
            let json = sent["json"].clone();
            if json.as_str().is_none_or(|text| text.len() > 65_536) {
                return refuse(request, 409, "That is too much to keep.");
            }
            state.settings.lock().unwrap().insert((owner, key.to_owned()), json);
            reply(request, 204, "", Vec::new())
        }
        Method::Delete => {
            state.settings.lock().unwrap().remove(&(owner, key.to_owned()));
            reply(request, 204, "", Vec::new())
        }
        _ => refuse(request, 405, "Not that."),
    }
}

/// One white pixel, as a PNG.
const PIXEL: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49,
    0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0xfc, 0xcf, 0xc0, 0xf0, 0x1f, 0x00, 0x05, 0x85, 0x01, 0x80, 0x84, 0xa9, 0x8c,
    0x21, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

fn views(mut request: Request, rest: &str, state: &State) {
    let (view, tail) = rest.split_once('/').unwrap_or((rest, ""));
    if !matches!(view, "shelf" | "player" | "reader") {
        return refuse(request, 404, "No such view.");
    }
    if tail == "sign" {
        let sent = body(&mut request, state);
        return match sent["kind"].as_str().unwrap_or_default() {
            "socket" => {
                say(request, 200, &json!({"url": format!("{BASE}live?sig=once"), "expiresAt": "2026-01-01T00:01:00Z"}))
            }
            "media" => {
                say(request, 200, &json!({"url": format!("{BASE}live?sig=hour"), "expiresAt": "2026-01-01T01:00:00Z"}))
            }
            "image" => {
                let item = sent["item"].as_str().unwrap_or("p1");
                if item.starts_with("missing") {
                    return refuse(request, 404, "No such item.");
                }
                say(
                    request,
                    200,
                    &json!({"url": format!("/api/v2/pictures/{item}?sig=hour"), "expiresAt": "2026-01-01T01:00:00Z"}),
                )
            }
            "files" => {
                say(request, 200, &json!({"url": format!("{BASE}views/{view}/"), "expiresAt": "2026-01-01T01:00:00Z"}))
            }
            _ => refuse(request, 400, "Say what to sign."),
        };
    }
    match tail {
        "" | "index.html" => reply(request, 200, "text/html; charset=utf-8", INDEX.as_bytes().to_vec()),
        "app.js" => reply(request, 200, "text/javascript", SCRIPT.as_bytes().to_vec()),
        _ => refuse(request, 404, "No such file."),
    }
}

fn refuse(request: Request, status: u16, words: &str) {
    let body = json!({"title": "It can't be done", "status": status, "code": "WM5002", "detail": words});
    reply(request, status, "application/problem+json", Value::to_string(&body).into_bytes());
}
