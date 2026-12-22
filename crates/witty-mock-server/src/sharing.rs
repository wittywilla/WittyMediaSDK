//! Share links: `listShares`, `createShare` and `endShare`.

use std::sync::atomic::Ordering;

use serde_json::{Value, json};
use tiny_http::{Method, Request};

use super::{GUEST, KIDS, State, body, refuse, reply, say};

const BASE: &str = "/api/v2/shares";

pub(crate) fn handles(path: &str) -> bool {
    path == BASE || path.starts_with("/api/v2/shares/")
}

pub(crate) fn answer(mut request: Request, path: &str, state: &State, me: &str) {
    if let Some(id) = path.strip_prefix("/api/v2/shares/") {
        let mut shares = state.shares.lock().unwrap();
        let before = shares.len();
        shares.retain(|share| share["id"] != id || share["by"]["name"] != me);
        return if shares.len() == before {
            refuse(request, 404, "No such link.")
        } else {
            reply(request, 204, "", Vec::new())
        };
    }
    if *request.method() == Method::Get {
        let shares = state.shares.lock().unwrap();
        let own: Vec<&Value> = shares.iter().rev().filter(|share| share["by"]["name"] == me).collect();
        return say(request, 200, &json!({"shares": own}));
    }
    let asked = body(&mut request, state);
    if matches!(me, KIDS | GUEST) || state.sharing_off.load(Ordering::Relaxed) {
        return refuse(request, 403, "Links can't be shared.");
    }
    let items = asked["itemIds"].as_array().map_or(0, Vec::len);
    let fits = match asked["kind"].as_str() {
        Some("item") => items == 1 && asked["title"].is_null(),
        Some("photos") => (1..=2000).contains(&items) && asked["title"].is_string(),
        _ => false,
    };
    if !fits || !asked["days"].is_i64() || !asked["allowDownload"].is_boolean() {
        return refuse(request, 422, "That is no link.");
    }
    let number = state.shares_made.fetch_add(1, Ordering::Relaxed) + 1;
    let title = asked["title"].as_str().unwrap_or("Made-up photo");
    let mut share = json!({"id": number.to_string(), "kind": asked["kind"], "title": title, "items": items,
        "allowDownload": asked["allowDownload"], "createdAt": "2026-01-01T00:00:00Z", "opened": 0,
        "by": {"id": format!("made-up-{me}"), "name": me}});
    if asked["days"] != 0 {
        share["expiresAt"] = json!("2036-01-01T00:00:00Z");
    }
    state.shares.lock().unwrap().push(share.clone());
    say(request, 201, &json!({"secret": format!("made-up-secret-{number}"), "share": share}));
}
