//! What the made-up server does for connecting: who it says it is and whether it can prove it, the answers that say it
//! can't be used yet, a code that signs a device in, a device waiting to be approved, and a logo. Nothing is kept past
//! the test.

use std::sync::Mutex;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{Value, json};
use tiny_http::Request;

use super::{NAME, State, body, reply, say, signed_in_as};

/// A code that signs a device in, once.
pub const REDEEM_CODE: &str = "K7MP2QRS4T";
/// The PIN the other device shows.
pub const DEVICE_PIN: &str = "246810";
/// The code the server makes to type on another device.
pub const MADE_CODE: &str = "WXYZ2-34567";
/// The code of a device that waits to be approved.
pub const DEVICE_CODE: &str = "135790";
const DEVICE: &str = "made-up-device";
const SIGNED: &str = "WittyMediaServer identity v1";
pub(crate) const SERVER_ID: &str = "made-up-server";

/// How the server answers a challenge for its key.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Challenge {
    /// Signs it with its key.
    Signs,
    /// Answers with a signature that isn't of its key.
    Lies,
}

/// What connecting changed.
pub(crate) struct Link {
    fingerprint: String,
    seed: u8,
    challenge: Challenge,
    api: String,
    setup: bool,
    /// A status and a problem code that the server answers with instead of its own details.
    busy: Option<(u16, String)>,
    logo: Option<(Vec<u8>, String)>,
    image_mark: bool,
    redeem_failure: Option<(u16, String)>,
    redeemed: Vec<String>,
    used: bool,
    answers: Vec<(String, bool)>,
    /// Nobody approves the code a device shows.
    waits: bool,
    needs_confirm: bool,
    calls: usize,
    logo_calls: usize,
}

impl Default for Link {
    fn default() -> Self {
        Self {
            fingerprint: "ABCD-EF01-2345-6789".into(),
            seed: 1,
            challenge: Challenge::Signs,
            api: "2.0.0".into(),
            setup: false,
            busy: None,
            logo: None,
            image_mark: false,
            redeem_failure: None,
            redeemed: Vec::new(),
            used: false,
            answers: Vec::new(),
            waits: false,
            needs_confirm: false,
            calls: 0,
            logo_calls: 0,
        }
    }
}

/// The made-up server's state for connecting, behind the knobs on `Mock`.
#[derive(Default)]
pub(crate) struct Kept(Mutex<Link>);

impl Kept {
    pub(crate) fn change(&self, how: impl FnOnce(&mut Link)) {
        how(&mut self.0.lock().unwrap());
    }

    pub(crate) fn redeemed(&self) -> Vec<String> {
        self.0.lock().unwrap().redeemed.clone()
    }

    pub(crate) fn waits(&self) -> bool {
        self.0.lock().unwrap().waits
    }

    pub(crate) fn set_waits(&self, waits: bool) {
        self.0.lock().unwrap().waits = waits;
    }

    pub(crate) fn answers(&self) -> Vec<(String, bool)> {
        self.0.lock().unwrap().answers.clone()
    }

    pub(crate) fn logo_calls(&self) -> usize {
        self.0.lock().unwrap().logo_calls
    }

    pub(crate) fn calls(&self) -> usize {
        self.0.lock().unwrap().calls
    }

    /// The server's own details, or why it can't give them yet.
    pub(crate) fn server(&self, name: &str, parts: Value, mark: Value) -> (u16, Value) {
        let mut link = self.0.lock().unwrap();
        link.calls += 1;
        if let Some((status, code)) = &link.busy {
            let problem = json!({"title": "Not ready", "status": status, "code": code, "detail": "Not ready."});
            return (*status, problem);
        }
        let mark = if link.image_mark { json!({"kind": "image", "shown": ""}) } else { mark };
        let mut details = json!({"product": "WittyMediaServer", "name": name, "nameParts": parts, "mark": mark,
            "id": SERVER_ID, "api": link.api, "setupRequired": link.setup});
        details["fingerprint"] = json!(link.fingerprint);
        (200, details)
    }
}

impl Link {
    /// What a device that trusted this server's default identity keeps: the content of its `trusted.json`.
    pub(crate) fn trusted_file(&self) -> String {
        let key = SigningKey::from_bytes(&[self.seed; 32]);
        json!({SERVER_ID: {"name": "", "fingerprint": self.fingerprint,
            "key": STANDARD.encode(key.verifying_key().to_bytes())}})
        .to_string()
    }

    pub(crate) fn set_identity(&mut self, fingerprint: &str, seed: u8, challenge: Challenge) {
        self.fingerprint = fingerprint.to_owned();
        self.seed = seed;
        self.challenge = challenge;
    }

    pub(crate) fn set_api(&mut self, api: &str, setup: bool) {
        self.api = api.to_owned();
        self.setup = setup;
    }

    pub(crate) fn set_busy(&mut self, busy: Option<(u16, &str)>) {
        self.busy = busy.map(|(status, code)| (status, code.to_owned()));
    }

    pub(crate) fn set_logo(&mut self, logo: Option<(Vec<u8>, &str)>) {
        self.image_mark = logo.is_some();
        self.logo = logo.map(|(bytes, tag)| (bytes, tag.to_owned()));
    }

    pub(crate) fn set_redeem_failure(&mut self, failure: Option<(u16, &str)>) {
        self.redeem_failure = failure.map(|(status, code)| (status, code.to_owned()));
    }

    pub(crate) fn set_confirm(&mut self, needed: bool) {
        self.needs_confirm = needed;
    }
}

/// Whether these addresses are answered before anyone signs in.
pub(crate) fn opens(path: &str) -> bool {
    matches!(path, "/api/v2/identity" | "/api/v2/pairings/redeem" | "/api/v2/server/logo")
}

/// Whether these are answered once someone has signed in.
pub(crate) fn handles(path: &str) -> bool {
    matches!(path, "/api/v2/pairings/find" | "/api/v2/pairings/invites")
        || path == format!("/api/v2/pairings/{DEVICE}/answer")
}

fn problem(request: Request, status: u16, code: &str, detail: &str) {
    let body = json!({"title": "It can't be done", "status": status, "code": code, "detail": detail});
    reply(request, status, "application/problem+json", body.to_string().into_bytes());
}

pub(crate) fn answer(mut request: Request, path: &str, state: &State) {
    let link = &state.link;
    match path {
        "/api/v2/identity" => {
            let asked = body(&mut request, state);
            let (seed, kind, print) = {
                let held = link.0.lock().unwrap();
                (held.seed, held.challenge, held.fingerprint.clone())
            };
            let key = SigningKey::from_bytes(&[seed; 32]);
            let nonce = asked["nonce"].as_str().unwrap_or_default();
            // A liar signs with another key than the one it shows.
            let signer = if kind == Challenge::Lies {
                SigningKey::from_bytes(&[seed.wrapping_add(100); 32])
            } else {
                key.clone()
            };
            let signature = signer.sign(format!("{SIGNED}\n{SERVER_ID}\n{nonce}").as_bytes());
            say(
                request,
                200,
                &json!({"serverId": SERVER_ID, "publicKey": STANDARD.encode(key.verifying_key().to_bytes()),
                    "fingerprint": print, "signature": STANDARD.encode(signature.to_bytes())}),
            );
        }
        "/api/v2/pairings/redeem" => {
            let asked = body(&mut request, state);
            let code = asked["code"].as_str().unwrap_or_default().to_owned();
            let mut held = link.0.lock().unwrap();
            held.redeemed.push(code.clone());
            if let Some((status, why)) = held.redeem_failure.clone() {
                drop(held);
                return problem(request, status, &why, "That code can't be used.");
            }
            if code != REDEEM_CODE {
                drop(held);
                return problem(request, 404, "not_found", "Not found.");
            }
            if std::mem::replace(&mut held.used, true) {
                drop(held);
                return problem(request, 404, "not_found", "Not found.");
            }
            drop(held);
            say(request, 201, &signed_in_as(NAME));
        }
        "/api/v2/server/logo" => {
            let tag_sent =
                request.headers().iter().find(|h| h.field.equiv("If-None-Match")).map(|h| h.value.to_string());
            let mut held = link.0.lock().unwrap();
            held.logo_calls += 1;
            let Some((bytes, tag)) = held.logo.clone() else {
                drop(held);
                return problem(request, 404, "not_found", "There is no logo.");
            };
            drop(held);
            if tag_sent.as_deref() == Some(tag.as_str()) {
                return reply(request, 304, "image/png", Vec::new());
            }
            let response = tiny_http::Response::from_data(bytes)
                .with_header(tiny_http::Header::from_bytes("Content-Type", "image/png").expect("a header"))
                .with_header(tiny_http::Header::from_bytes("ETag", tag).expect("a header"));
            let _ = request.respond(response);
        }
        "/api/v2/pairings/invites" => {
            let confirm = link.0.lock().unwrap().needs_confirm;
            if confirm {
                return problem(request, 403, "confirm_needed", "Give your password again first.");
            }
            say(request, 201, &json!({"code": MADE_CODE, "expiresAt": "2030-01-01T00:00:00Z"}));
        }
        "/api/v2/pairings/find" => {
            let asked = body(&mut request, state);
            if asked["code"] != DEVICE_CODE {
                return problem(request, 404, "not_found", "No device is waiting with that code.");
            }
            say(
                request,
                200,
                &json!({"id": DEVICE, "device": "Living room TV", "platform": "tv", "address": "192.168.1.40", "pinNeeded": true,
                    "expiresAt": "2030-01-01T00:00:00Z"}),
            );
        }
        _ => {
            let asked = body(&mut request, state);
            let mut held = link.0.lock().unwrap();
            if held.needs_confirm {
                drop(held);
                return problem(request, 403, "confirm_needed", "Give your password again first.");
            }
            if asked["approve"] == true && asked["pin"] != DEVICE_PIN {
                drop(held);
                return problem(request, 400, "invalid", "That isn't the PIN the device is showing now.");
            }
            held.answers.push((asked["code"].as_str().unwrap_or_default().to_owned(), asked["approve"] == true));
            drop(held);
            reply(request, 204, "application/json", Vec::new());
        }
    }
}
