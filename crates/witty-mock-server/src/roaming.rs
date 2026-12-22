//! The made-up server's private connections: whether they are on, the devices on its list, and invites. Nothing here
//! connects to anything: the addresses are on this machine and no node listens at them.

use std::sync::Mutex;

use serde_json::{Value, json};
use tiny_http::{Method, Request};

use crate::{Mock, State, account_json, body, reply, say};

const BASE: &str = "/api/v2/p2p";
/// The password an administrator gives again to make an invite.
pub const PASSWORD: &str = "made-up-password";
/// The server's connection ID, which is made up too.
pub const SERVER: &str = "12D3KooWMadeUpServerForTestsOnlyNobodyListensHere";

#[derive(Default)]
pub struct Kept {
    on: Mutex<bool>,
    devices: Mutex<Vec<Value>>,
    /// The codes of televisions that were typed.
    joined: Mutex<Vec<String>>,
}

pub fn handles(path: &str) -> bool {
    path.starts_with(BASE)
}

fn refuse(request: Request, (status, code, words): (u16, &str, &str)) {
    let problem = json!({"title": words, "status": status, "code": code, "detail": words});
    reply(request, status, "application/problem+json", problem.to_string().into_bytes());
}

const OFF: (u16, &str, &str) = (409, "p2p_off", "Private connections are turned off on this server.");
const CONFIRM: (u16, &str, &str) = (403, "wrong_password", "That password isn't right.");

pub fn answer(mut request: Request, path: &str, query: &str, state: &State) {
    let kept = &state.roaming;
    let on = *kept.on.lock().unwrap();
    let post = *request.method() == Method::Post;
    let given = if post { body(&mut request, state) } else { Value::Null };
    let rest: Vec<&str> = path.strip_prefix(BASE).unwrap_or_default().split('/').skip(1).collect();
    let mut devices = kept.devices.lock().unwrap();
    match rest.as_slice() {
        [] if !on => say(request, 200, &json!({"enabled": false})),
        [] => {
            let asked = query.split('&').find_map(|part| part.strip_prefix("device="));
            let layers = json!({"dht": false, "relay": false, "holePunch": false, "portMap": false, "ipv6": false});
            let enrolled = asked.map(|id| devices.iter().any(|one| one["id"] == id));
            say(
                request,
                200,
                &json!({"enabled": true, "serverId": SERVER, "addrs": ["/ip4/127.0.0.1/udp/9/quic-v1"],
                    "devicesOnly": true, "layers": layers, "staticRelays": [], "serverName": "Made up",
                    "enrolled": enrolled}),
            );
        }
        ["devices"] if !post => say(request, 200, &json!({"devices": *devices})),
        ["devices", id] if *request.method() == Method::Delete => {
            let before = devices.len();
            devices.retain(|one| one["id"] != *id);
            if devices.len() == before {
                return refuse(request, (404, "not_found", "There's no such device."));
            }
            reply(request, 204, "application/json", Vec::new());
        }
        _ if !on => refuse(request, OFF),
        ["devices"] => {
            let device = json!({"id": given["id"], "accountId": "1", "name": given["name"], "platform": given["platform"],
                "how": "signed-in", "createdAt": "2026-01-02T03:04:05Z", "connected": false, "pending": true,
                "mine": true});
            devices.retain(|one| one["id"] != device["id"]);
            devices.insert(0, device.clone());
            say(request, 200, &device);
        }
        ["invite" | "join"] if given["password"] != PASSWORD => refuse(request, CONFIRM),
        ["invite"] => {
            let link = format!(
                "wittymedia://p2p/{SERVER}?s=made-up-secret&n=Made+up&a=%2Fip4%2F127.0.0.1%2Fudp%2F9%2Fquic-v1"
            );
            let ending = &SERVER[SERVER.len() - 6..];
            say(
                request,
                200,
                &json!({"link": link, "expiresInSec": 900, "user": account_json(crate::NAME), "idEnding": ending}),
            );
        }
        ["join"] => {
            kept.joined.lock().unwrap().push(given["code"].as_str().unwrap_or_default().to_owned());
            say(request, 200, &json!({"expiresInSec": 900, "user": account_json(crate::NAME)}));
        }
        _ => refuse(request, (404, "not_found", "There's nothing here.")),
    }
}

impl Mock {
    /// Turns private connections on or off.
    pub fn roaming_allows(&self, on: bool) {
        *self.state.roaming.on.lock().unwrap() = on;
        self.send("server");
    }

    /// The devices on the list.
    pub fn roaming_devices(&self) -> Vec<Value> {
        self.state.roaming.devices.lock().unwrap().clone()
    }

    /// The codes of televisions that were typed.
    pub fn roaming_joined(&self) -> Vec<String> {
        self.state.roaming.joined.lock().unwrap().clone()
    }
}
