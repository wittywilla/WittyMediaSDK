//! The made-up server's remote control: the devices that made themselves known, the channels they listen on, and the
//! others a test makes up. A test sends commands down a channel, and reads back what was answered, said and asked.

use std::collections::HashMap;
use std::io::Write as _;
use std::sync::Mutex;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};

use serde_json::{Value, json};
use tiny_http::{Method, Request};

use crate::{KEEP_ALIVE, Mock, State, body, reply, say};

const BASE: &str = "/api/v2/remote-control";
/// What the server's clock says, always.
const CLOCK: i64 = 1_700_000_000_000;

pub(crate) type Stream = Sender<Option<String>>;

#[derive(Default)]
pub struct Kept {
    /// Set when the server has remote control off, or this profile may not use it.
    off: Mutex<Option<(bool, bool)>>,
    /// What each device made known of itself, in order.
    announced: Mutex<Vec<Value>>,
    forgotten: Mutex<Vec<String>>,
    channels: Mutex<HashMap<String, Stream>>,
    watching: Mutex<Vec<Stream>>,
    /// The other devices.
    others: Mutex<Vec<Value>>,
    states: Mutex<Vec<Value>>,
    answers: Mutex<Vec<Value>>,
    /// What other devices were asked: the device, and the command.
    asked: Mutex<Vec<(String, Value)>>,
    refusal: Mutex<Option<String>>,
}

pub fn handles(path: &str) -> bool {
    path.starts_with(BASE)
}

pub(crate) fn event(name: &str, data: &Value) -> String {
    format!("event: {name}\ndata: {data}\n\n")
}

/// Answers with a stream that starts with one event, and gives what more is written to it by.
pub(crate) fn stream(request: Request, first: String) -> Stream {
    let (send, events) = channel::<Option<String>>();
    let _ = send.send(Some(first));
    std::thread::spawn(move || {
        let mut out = request.into_writer();
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\n\
                    Transfer-Encoding: chunked\r\n\r\n";
        if out.write_all(head.as_bytes()).is_err() {
            return;
        }
        loop {
            let chunk = match events.recv_timeout(KEEP_ALIVE) {
                Ok(Some(event)) => event,
                Err(RecvTimeoutError::Timeout) => ": still here\n\n".to_owned(),
                _ => {
                    let _ = out.write_all(b"0\r\n\r\n").and_then(|()| out.flush());
                    return;
                }
            };
            let chunk = format!("{:x}\r\n{chunk}\r\n", chunk.len());
            if out.write_all(chunk.as_bytes()).and_then(|()| out.flush()).is_err() {
                return;
            }
        }
    });
    send
}

/// What the server says of remote control, in full.
fn told(enabled: bool, can_control: bool) -> Value {
    let limits = json!({"devicesPerAccount": 16, "watchersPerAccount": 8, "commandQueue": 8, "stateBytes": 65536,
        "commandBytes": 65536, "stateEveryMs": 200, "commandEveryMs": 100, "heartbeatSec": 25, "idleSec": 90,
        "reconnectSec": 30, "ackTimeoutMs": 10000, "queueItems": 500});
    json!({"enabled": enabled, "canControl": can_control, "v": 1, "minV": 1, "controlOthers": false, "kinds": [],
        "features": [], "mediaKinds": [], "navigateKeys": [], "limits": limits})
}

pub fn answer(mut request: Request, path: &str, state: &State) {
    let kept = &state.remote;
    let rest: Vec<&str> = path.strip_prefix(BASE).unwrap_or_default().split('/').skip(1).collect();
    let post = *request.method() == Method::Post;
    match rest.as_slice() {
        [] => {
            let info = *kept.off.lock().unwrap();
            let (enabled, can_control) = info.unwrap_or((true, true));
            say(request, 200, &told(enabled, can_control));
        }
        ["events"] => {
            let others = kept.others.lock().unwrap().clone();
            let first = event("snapshot", &json!({"devices": others, "serverTimeMs": CLOCK}));
            kept.watching.lock().unwrap().push(stream(request, first));
        }
        ["devices"] if post => {
            let device = body(&mut request, state);
            let mut announced = kept.announced.lock().unwrap();
            announced.push(device.clone());
            let known = json!({"v": 1, "minV": 1, "deviceId": format!("me-{}", announced.len()), "name": device["name"],
                "kind": device["kind"], "capabilities": device["capabilities"], "heartbeatSec": 25,
                "openWithinSec": 30, "serverTimeMs": CLOCK});
            say(request, 200, &known);
        }
        ["devices", id] if *request.method() == Method::Delete => {
            kept.forgotten.lock().unwrap().push((*id).to_owned());
            if let Some(stream) = kept.channels.lock().unwrap().remove(*id) {
                let _ = stream.send(None);
            }
            reply(request, 204, "application/json", Vec::new());
        }
        ["devices", id, "channel"] => {
            let hello = event("hello", &json!({"v": 1, "deviceId": id, "heartbeatSec": 25}));
            kept.channels.lock().unwrap().insert((*id).to_owned(), stream(request, hello));
        }
        ["devices", _, "state"] if post => {
            let said = body(&mut request, state);
            kept.states.lock().unwrap().push(said);
            say(request, 200, &json!({"serverTimeMs": CLOCK}));
        }
        ["devices", _, "ack"] if post => {
            let said = body(&mut request, state);
            kept.answers.lock().unwrap().push(said);
            reply(request, 204, "application/json", Vec::new());
        }
        ["devices", id, "commands"] if post => {
            let command = body(&mut request, state);
            kept.asked.lock().unwrap().push(((*id).to_owned(), command));
            match kept.refusal.lock().unwrap().clone() {
                Some(words) => {
                    let body =
                        json!({"title": "It can't be done", "status": 409, "code": "unsupported", "detail": words});
                    reply(request, 409, "application/problem+json", body.to_string().into_bytes());
                }
                None => say(request, 200, &json!({"sourceStopped": true})),
            }
        }
        _ => reply(request, 404, "application/json", b"{}".to_vec()),
    }
}

impl Mock {
    /// What the server says of remote control from now on: whether it's on, and whether this profile may use it.
    pub fn remote_allows(&self, enabled: bool, can_control: bool) {
        *self.state.remote.off.lock().unwrap() = Some((enabled, can_control));
        self.send("server");
    }

    /// Makes up another device, or says how one that is there is now.
    pub fn remote_device(&self, device: Value) {
        let kept = &self.state.remote;
        let mut others = kept.others.lock().unwrap();
        others.retain(|one| one["id"] != device["id"]);
        others.push(device.clone());
        let said = event("device", &json!({"device": device}));
        kept.watching.lock().unwrap().retain(|stream| stream.send(Some(said.clone())).is_ok());
    }

    /// Sends a command to the app, on the channel that is open. `false` when none is.
    pub fn remote_command(&self, id: &str, mut command: Value) -> bool {
        command["id"] = json!(id);
        let said = event("command", &command);
        self.state.remote.channels.lock().unwrap().values().any(|stream| stream.send(Some(said.clone())).is_ok())
    }

    /// What came of a command, once it was answered: nothing for a yes, or why not.
    pub fn remote_answer(&self, id: &str) -> Option<Result<(), String>> {
        let answers = self.state.remote.answers.lock().unwrap();
        let found = answers.iter().find(|answer| answer["id"] == id)?;
        Some(if found["ok"] == true { Ok(()) } else { Err(found["error"].as_str().unwrap_or_default().to_owned()) })
    }

    /// What the app last said it does.
    pub fn remote_state(&self) -> Value {
        self.state.remote.states.lock().unwrap().last().cloned().unwrap_or_default()
    }

    pub fn remote_announced(&self) -> Vec<Value> {
        self.state.remote.announced.lock().unwrap().clone()
    }

    pub fn remote_forgotten(&self) -> Vec<String> {
        self.state.remote.forgotten.lock().unwrap().clone()
    }

    /// What other devices were asked to do.
    pub fn remote_asked(&self) -> Vec<(String, Value)> {
        self.state.remote.asked.lock().unwrap().clone()
    }

    /// Other devices refuse everything from now on, in these words.
    pub fn remote_refuses(&self, words: &str) {
        *self.state.remote.refusal.lock().unwrap() = Some(words.to_owned());
    }
}
