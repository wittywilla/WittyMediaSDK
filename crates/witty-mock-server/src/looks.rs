//! The looks and themes the made-up server has, and what was chosen of them. A look that is chosen is the one the menu
//! and the pages are drawn with, as on a real server.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};
use tiny_http::Request;

use crate::{LOOKS, State, reply};

#[derive(Default)]
pub struct Kept {
    /// Each choice, as `{for, formFactor?, look, theme?}`.
    chosen: Mutex<Vec<Value>>,
    /// Whether the account is new, and so never chose. An account that isn't chose what it is drawn with now.
    pub newcomer: AtomicBool,
}

/// The themes: an ID, a name, dark or light, and its background and accent.
const THEMES: [(&str, &str, &str, &str, &str); 3] = [
    ("default", "House", "dark", "#0f1115", "#6334ff"),
    ("dawn", "Dawn", "light", "#fdf6ee", "#b3541e"),
    ("forest", "Forest", "dark", "#0c1a12", "#2f9e5a"),
];

pub fn handles(path: &str) -> bool {
    path == "/api/v2/looks"
        || path == "/api/v2/looks/current"
        || path == "/api/v2/setup/look-preview"
        || path == "/api/v2/theme"
        || path.starts_with("/api/v2/themes")
}

fn tokens((id, name, scheme, bg, accent): (&str, &str, &str, &str, &str)) -> Value {
    let mut theme: Value = serde_json::from_str(include_str!("sample-theme.json")).expect("the house theme");
    (theme["id"], theme["name"], theme["scheme"]) = (json!(id), json!(name), json!(scheme));
    theme["colors"]["bg"] = json!(bg);
    theme["colors"]["accent"] = json!(accent);
    if scheme == "light" {
        theme["colors"]["fg"] = json!("#1c1410");
        theme["colors"]["fg2"] = json!("#51443b");
    }
    if id == "forest" {
        // It brings letters of its own.
        theme["type"]["display"] = json!(["Forest Letters", "serif"]);
        theme["type"]["body"] = json!(["Forest Letters", "serif"]);
        theme["fonts"] = json!([{"family": "Forest Letters", "file": "fonts/forest.woff2"}]);
    }
    theme
}

fn scope(value: &Value) -> (Value, Value) {
    (value["for"].clone(), value["formFactor"].clone())
}

pub fn answer(mut request: Request, path: &str, query: &str, state: &State) {
    let say = |request: Request, status: u16, body: &Value| {
        reply(request, status, "application/json", body.to_string().into_bytes());
    };
    let done = |request: Request| {
        reply(request, 204, "application/json", Vec::new());
        state.send("me");
    };
    let kept = &state.looks.chosen;
    match (request.method().as_str(), path) {
        ("GET", "/api/v2/looks") => {
            let looks: Vec<Value> = LOOKS
                .iter()
                .map(|look| {
                    json!({"id": look, "name": look, "tagline": format!("How {look} is laid out."), "icon": "palette",
                        "allowed": true, "theme": "default"})
                })
                .collect();
            let mut chosen = kept.lock().unwrap().clone();
            if chosen.is_empty() && !state.looks.newcomer.load(Ordering::Relaxed) {
                // Long ago, on another kind of device.
                chosen.push(json!({"for": "me", "formFactor": "tablet", "look": LOOKS[0]}));
            }
            say(request, 200, &json!({"looks": looks, "chosen": chosen}));
        }
        ("PUT", "/api/v2/looks/current") => {
            let choice = crate::body(&mut request, state);
            let mut all = kept.lock().unwrap();
            all.retain(|one| scope(one) != scope(&choice));
            *state.look.lock().unwrap() = choice["look"].as_str().unwrap_or_default().to_owned();
            all.push(choice);
            drop(all);
            done(request);
        }
        ("DELETE", "/api/v2/looks/current") => {
            let value = |name: &str| {
                query
                    .split('&')
                    .find_map(|part| part.strip_prefix(name)?.strip_prefix('='))
                    .map_or(Value::Null, Value::from)
            };
            let gone = (value("for"), value("formFactor"));
            kept.lock().unwrap().retain(|one| scope(one) != gone);
            done(request);
        }
        ("GET", "/api/v2/setup/look-preview") => {
            let value = |name: &str| query.split('&').find_map(|part| part.strip_prefix(name)?.strip_prefix('='));
            let form = value("formFactor").filter(|form| matches!(*form, "tv" | "phone")).unwrap_or("desktop");
            let Some(menu) = value("look").and_then(|look| crate::menu(form, look)) else {
                return crate::refuse(request, 404, "No such look.");
            };
            let menu: Value = serde_json::from_slice(&menu).expect("the menu");
            let mut document = crate::home(form, None).expect("Home");
            document["layout"]["shell"] = menu["shell"].clone();
            say(request, 200, &json!({"look": value("look"), "document": document, "menu": menu}));
        }
        ("GET", "/api/v2/themes") => {
            let themes: Vec<Value> = THEMES
                .iter()
                .map(|theme| {
                    json!({"id": theme.0, "name": theme.1, "scheme": theme.2, "builtin": true, "own": false, "size": 0,
                        "design": {"colors": {"bg": theme.3, "accent": theme.4}}})
                })
                .collect();
            say(request, 200, &json!({"themes": themes}));
        }
        ("GET", "/api/v2/theme") => {
            // The theme somebody chose, or the house's.
            let kept = kept.lock().unwrap().last().and_then(|one| one["theme"].as_str().map(str::to_owned));
            let theme = THEMES.iter().find(|theme| kept.as_deref() == Some(theme.0)).unwrap_or(&THEMES[0]);
            let worn = json!({"id": theme.0, "tokens": tokens(*theme)["colors"]});
            say(request, 200, &json!({"id": theme.0, "scheme": theme.2, "variants": {theme.2: worn}}));
        }
        ("GET", "/api/v2/themes/forest/file") if query.contains("forest.woff2") => {
            let [.., (_, _, letters)] = witty_screens_assets::GUIDE_WOFF2;
            reply(request, 200, "application/octet-stream", letters.to_vec());
        }
        ("GET", _) => match THEMES.iter().find(|theme| path.strip_prefix("/api/v2/themes/") == Some(theme.0)) {
            Some(theme) => say(request, 200, &tokens(*theme)),
            None => crate::refuse(request, 404, "There's no such theme."),
        },
        _ => crate::refuse(request, 405, "Not that way."),
    }
}
