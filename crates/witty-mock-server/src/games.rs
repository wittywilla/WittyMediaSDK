//! What the made-up module does for a game that is played on the app's own screen, up to starting it: it has no games, so
//! it says what is missing.

use serde_json::json;
use tiny_http::{Method, Request};

use super::{reply, say};

/// Answers a game's route, or gives the request back when it isn't one. `off`: the profile may not play.
pub(crate) fn answer(request: Request, rest: &str, off: bool) -> Option<Request> {
    let refuse = |request, status, body: serde_json::Value| {
        reply(request, status, "application/json", body.to_string().into_bytes());
    };
    let Some(game) = rest.strip_prefix("games/") else { return Some(request) };
    if off {
        refuse(request, 403, json!({"error": "Games are turned off for this profile.", "code": "PLAY403"}));
        return None;
    }
    match (game.split_once('/').map_or("", |(_, what)| what), request.method()) {
        ("", Method::Get) if game == "settings" => say(request, 200, &json!({"resolved": {"values": {}}})),
        ("", Method::Get) => {
            say(
                request,
                200,
                &json!({"id": 7, "title": "A made-up game", "console": "madeup", "consoleName": "Made-up"}),
            );
        }
        ("prepare", Method::Post) => say(request, 200, &json!({"state": "ready", "done": 0, "total": 0})),
        ("play", Method::Post) => {
            refuse(
                request,
                422,
                json!({"error": "A made-up file is missing from the system folder.", "needBios": true}),
            );
        }
        _ => refuse(request, 404, json!({"error": "Not found."})),
    }
    None
}
