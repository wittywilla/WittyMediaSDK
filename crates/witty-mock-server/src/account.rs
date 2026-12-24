//! What the made-up server does for the settings screens: your password, two-step sign-in, the server's name and badge,
//! its network, and the password asked for again before the things that matter. Nothing is kept past the test.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};
use tiny_http::Request;

use super::{CODE, NAME, PASSWORD, State, body, reply, say};

/// The secret an authenticator app is given, and the otpauth address that carries it.
pub const SECRET: &str = "JBSWY3DPEHPK3PXP";
/// The recovery codes a new two-step sign-in is given, made up.
pub const CODES: [&str; 8] = [
    "made-up-code-1",
    "made-up-code-2",
    "made-up-code-3",
    "made-up-code-4",
    "made-up-code-5",
    "made-up-code-6",
    "made-up-code-7",
    "made-up-code-8",
];

/// What the settings screens changed.
pub(crate) struct Kept {
    password: Mutex<String>,
    /// Whether the password was given again lately.
    confirmed: AtomicBool,
    pub(crate) two_factor: AtomicBool,
    settings: Mutex<Value>,
    /// The name's parts and badge as the server serves them, once they were changed.
    pub(crate) name: Mutex<Option<(String, Value, Value)>>,
    /// The port the server answers on now, and the one it will after it starts again.
    port: Mutex<(i64, i64)>,
    /// A restart that was asked for, and the port to come back on.
    pub(crate) restart_to: Mutex<Option<u16>>,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            password: Mutex::new(PASSWORD.to_owned()),
            confirmed: AtomicBool::new(false),
            two_factor: AtomicBool::new(false),
            settings: Mutex::new(json!({
                "serverName": "Test server", "nameColouring": "auto", "nameSpans": [],
                "nameMark": {"kind": "letter"}, "adultsManageKids": true, "pairingPin": true, "pagePersonalisation": true, "episodeLayout": "cards", "signInScreen": "profiles",
                "profilesAway": false, "parentsPinSet": false, "ratingCountry": "US", "saveMetadata": false,
                "saveWittyinfo": false, "noPoster": "frame", "offlineCacheGb": 0, "tmdbKeySet": false, "tvdbKeySet": false, "tvdbPinSet": false,
                "guideKeySet": false, "updateCheck": true, "hwEncoders": "auto", "remoteControl": true,
                "remoteStreaming": "standard", "syncplayCreate": "everyone",
                "lyricsOnline": false, "findCredits": false, "musicInfoOnline": false, "lanDiscovery": true,
                "uiLanguage": "en", "activityViewers": "admins", "ownerNotice": "", "ownerContact": "",
                "values": {}, "secretsSet": [], "timeZoneNow": "UTC", "timeZoneComputer": "UTC",
                "timeZoneRestart": false,
                "playback": {"directPlay": true, "maxHeight": 0, "maxKbps": 0, "remoteMaxHeight": 0,
                    "remoteMaxKbps": 0, "qualityMode": "easy", "qualityProfile": "balanced", "preset": "veryfast",
                    "crf": 23, "videoMaxKbps": 0, "audioKbps": 192, "soundCodec": "aac", "videoArgs": "",
                    "outputArgs": "", "gpuPathsOff": [], "lowPower": false, "maxSpeedPercent": 0,
                    "audioLanguage": "", "subtitleLanguage": ""}})),
            name: Mutex::new(None),
            port: Mutex::new((0, 0)),
            restart_to: Mutex::new(None),
        }
    }
}

impl Kept {
    /// Says which port the server listens on, when it starts.
    pub(crate) fn listening(&self, port: u16) {
        *self.port.lock().unwrap() = (i64::from(port), i64::from(port));
    }

    /// The password, for the sign-in.
    pub(crate) fn password(&self) -> String {
        self.password.lock().unwrap().clone()
    }
}

/// Whether the settings screens' calls include this address.
pub(crate) fn handles(path: &str) -> bool {
    matches!(path, "/api/v2/me/password" | "/api/v2/me/confirm" | "/api/v2/settings" | "/api/v2/network")
        || path.starts_with("/api/v2/me/two-factor")
        || path == "/api/v2/network/restart"
}

fn problem(request: Request, status: u16, code: &str, detail: &str) {
    let body = json!({"title": "It can't be done", "status": status, "code": code, "detail": detail});
    reply(request, status, "application/problem+json", body.to_string().into_bytes());
}

fn nothing(request: Request) {
    reply(request, 204, "application/json", Vec::new());
}

/// Answers a call of the settings screens. `admin`: whether the token is an administrator's. Only what the real server
/// asks the password again for answers 403 `confirm_needed` here: starting and turning off two-step sign-in (and, where
/// the app has them, creating, deleting and resetting the password of an account, and approving a pairing, as an
/// administrator). Changing the port and restarting don't.
pub(crate) fn answer(mut request: Request, path: &str, state: &State, admin: bool) {
    let kept = &state.kept;
    let method = request.method().as_str().to_owned();
    let confirmed = kept.confirmed.load(Ordering::Relaxed);
    let wants_confirm = |request: Request| problem(request, 403, "confirm_needed", "Give your password again first.");
    match (method.as_str(), path) {
        ("PUT", "/api/v2/me/password") => {
            let asked = body(&mut request, state);
            let (current, new) =
                (asked["current"].as_str().unwrap_or_default(), asked["new"].as_str().unwrap_or_default());
            if current != *kept.password.lock().unwrap() {
                return problem(request, 403, "wrong_password", "That isn't your password.");
            }
            if !(8..=256).contains(&new.chars().count()) {
                return problem(request, 400, "invalid", "A password has 8 to 256 characters.");
            }
            *kept.password.lock().unwrap() = new.to_owned();
            nothing(request);
        }
        ("POST", "/api/v2/me/confirm") => {
            let asked = body(&mut request, state);
            if asked["password"].as_str() != Some(kept.password.lock().unwrap().as_str()) {
                return problem(request, 403, "wrong_password", "That isn't your password.");
            }
            if kept.two_factor.load(Ordering::Relaxed) {
                match asked["code"].as_str() {
                    None => return problem(request, 401, "code_needed", "A code is needed."),
                    Some(code) if code != CODE && !CODES.contains(&code) => {
                        return problem(request, 403, "code_wrong", "That code isn't right.");
                    }
                    Some(_) => {}
                }
            }
            kept.confirmed.store(true, Ordering::Relaxed);
            state.link.confirm();
            nothing(request);
        }
        ("GET", "/api/v2/me/two-factor") => {
            let on = kept.two_factor.load(Ordering::Relaxed);
            say(request, 200, &json!({"on": on, "recoveryLeft": if on { CODES.len() } else { 0 }, "available": true}));
        }
        ("POST", "/api/v2/me/two-factor/setup") => {
            if !confirmed {
                return wants_confirm(request);
            }
            let uri = format!("otpauth://totp/Test%20server:{NAME}?secret={SECRET}&issuer=Test%20server");
            say(request, 200, &json!({"secret": SECRET, "uri": uri}));
        }
        ("POST", "/api/v2/me/two-factor") => {
            let asked = body(&mut request, state);
            if asked["code"].as_str() != Some(CODE) {
                return problem(request, 403, "code_wrong", "That code isn't right.");
            }
            kept.two_factor.store(true, Ordering::Relaxed);
            say(request, 200, &json!({"codes": CODES}));
        }
        ("DELETE", "/api/v2/me/two-factor") => {
            if !confirmed {
                return wants_confirm(request);
            }
            kept.two_factor.store(false, Ordering::Relaxed);
            nothing(request);
        }
        (_, "/api/v2/settings" | "/api/v2/network" | "/api/v2/network/restart") if !admin => {
            problem(request, 403, "forbidden", "Only an administrator may.");
        }
        ("GET", "/api/v2/settings") => say(request, 200, &kept.settings.lock().unwrap().clone()),
        ("PATCH", "/api/v2/settings") => {
            let asked = body(&mut request, state);
            let mut settings = kept.settings.lock().unwrap();
            for (key, value) in asked.as_object().into_iter().flatten() {
                if key == "parentsPin" {
                    settings["parentsPinSet"] = json!(value.as_str().is_some_and(|pin| !pin.is_empty()));
                } else {
                    settings[key] = value.clone();
                }
            }
            let kept_now = settings.clone();
            drop(settings);
            *kept.name.lock().unwrap() = Some(served_name(&kept_now));
            say(request, 200, &kept_now);
            state.send("server");
        }
        ("GET", "/api/v2/network") => {
            let (port, next) = *kept.port.lock().unwrap();
            say(request, 200, &json!({"port": port, "setBy": "default", "nextPort": next}));
        }
        ("PUT", "/api/v2/network") => {
            let asked = body(&mut request, state);
            let Some(port) = asked["port"].as_i64().filter(|port| (1..=65535).contains(port)) else {
                return problem(request, 400, "invalid", "A port is 1 to 65535.");
            };
            let mut ports = kept.port.lock().unwrap();
            ports.1 = port;
            say(request, 200, &json!({"port": ports.0, "setBy": "default", "nextPort": ports.1}));
        }
        ("POST", "/api/v2/network/restart") => {
            let (port, next) = *kept.port.lock().unwrap();
            if next != port {
                *kept.restart_to.lock().unwrap() = u16::try_from(next).ok();
            }
            nothing(request);
        }
        _ => problem(request, 405, "made-up", "The made-up server doesn't do that."),
    }
}

/// The name, its coloured parts and its badge, as the server serves them for these settings.
fn served_name(settings: &Value) -> (String, Value, Value) {
    let name = settings["serverName"].as_str().unwrap_or_default().to_owned();
    let letters: Vec<char> = name.chars().collect();
    let text =
        |from: usize, to: usize| letters[from.min(letters.len())..to.min(letters.len())].iter().collect::<String>();
    let spans = settings["nameSpans"].as_array().cloned().unwrap_or_default();
    let mut parts = Vec::new();
    if spans.is_empty() {
        if settings["nameColouring"] == "auto" {
            let mut at = 0;
            for (number, word) in name.split(' ').enumerate() {
                let (shown, to) =
                    (if number > 0 { format!(" {word}") } else { word.to_owned() }, at + word.chars().count());
                let _ = to;
                at = to + 1;
                let kind = if number % 2 == 1 { "accent" } else { "fg" };
                parts.push(json!({"text": shown, "color": {"kind": kind}}));
            }
        } else {
            parts.push(json!({"text": name, "color": {"kind": "fg"}}));
        }
    } else {
        let mut at = 0;
        for span in &spans {
            let (from, to) = (span["from"].as_u64().unwrap_or(0) as usize, span["to"].as_u64().unwrap_or(0) as usize);
            if from > at {
                parts.push(json!({"text": text(at, from), "color": {"kind": "fg"}}));
            }
            let mut part = json!({"text": text(from, to), "color": span["color"]});
            if span["bold"] == true {
                part["bold"] = json!(true);
            }
            parts.push(part);
            at = to;
        }
        if at < letters.len() {
            parts.push(json!({"text": text(at, letters.len()), "color": {"kind": "fg"}}));
        }
    }
    let mark = &settings["nameMark"];
    let kind = mark["kind"].as_str().unwrap_or("letter");
    let shown = match kind {
        "text" | "image" if mark["text"].as_str().is_some_and(|text| !text.is_empty()) => {
            mark["text"].as_str().unwrap_or_default().to_owned()
        }
        "initials" => {
            name.split(' ').filter_map(|word| word.chars().next()).take(2).flat_map(char::to_uppercase).collect()
        }
        _ => name.chars().next().into_iter().flat_map(char::to_uppercase).collect(),
    };
    (name, Value::Array(parts), json!({"kind": kind, "shown": shown}))
}
