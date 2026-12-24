//! The host's side of one open view: what a view may ask, what is answered here, what goes to the server and what is the
//! app's to do. No window, no network and no clock of its own: whoever runs it feeds it what the view said and what the
//! server answered, and does what it asks for. See WittyModule's `docs/VIEWS.md` and `schemas/7/view-bridge.json`.
//!
//! The view holds no token. It asks, and the host makes the call as the person looking. Everything a view says is
//! checked against the schema first ([`crate::wire`]); a call the module owns (`call`, `image`, `media`, `socket`, the
//! person's settings and the reader's calls) is passed to the server as it is, and the answer comes back through
//! [`Session::answer`].

use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Map, Value, json};

use crate::wire::{self, Heard, Problem, Request};

/// How long a view has to answer `back` or `control`. After it, it is taken as false.
pub const ANSWER_WITHIN: Duration = Duration::from_secs(1);

/// What the app runs as, for the view's sake. `Tv` means the 10-foot UI, which a remote's keys drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    Tv,
    Phone,
    Tablet,
    Desktop,
}

impl Device {
    fn name(self) -> &'static str {
        match self {
            Self::Tv => "tv",
            Self::Phone => "phone",
            Self::Tablet => "tablet",
            Self::Desktop => "desktop",
        }
    }
}

/// Who is looking.
#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub profile: Option<String>,
    pub admin: bool,
}

/// The look, as design tokens: every one is always there.
#[derive(Clone, Debug, PartialEq)]
pub struct Tokens {
    pub surface: String,
    pub surface_raised: String,
    pub text: String,
    pub text_muted: String,
    pub accent: String,
    pub on_accent: String,
    pub border: String,
    pub field: String,
    pub danger: String,
    pub focus: String,
    /// In pixels.
    pub radius: f64,
    /// A `font-family` value.
    pub font: String,
}

/// The look a view is given in `hello` and in `theme.changed`.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub dark: bool,
    pub tokens: Tokens,
    /// The room the app's own buttons take at the end of the first row of a view with `ownHeading`, in pixels.
    pub heading_end: f32,
    /// The corner of the look's buttons in pixels, where it isn't `tokens.radius`.
    pub control_radius: Option<f32>,
    /// The `font-family` of the look's headings, where it isn't `tokens.font`.
    pub heading_font: Option<String>,
    /// The values of the theme of the world the view's page is in: plain words, numbers and switches.
    pub values: serde_json::Map<String, Value>,
}

impl Theme {
    pub fn to_json(&self) -> Value {
        let t = &self.tokens;
        let mut look = json!({
            "mode": if self.dark { "dark" } else { "light" },
            "tokens": {
                "surface": t.surface, "surfaceRaised": t.surface_raised, "text": t.text, "textMuted": t.text_muted,
                "accent": t.accent, "onAccent": t.on_accent, "border": t.border, "field": t.field, "danger": t.danger,
                "focus": t.focus, "radius": t.radius, "font": t.font,
            },
        });
        if self.heading_end > 0.0 {
            look["headingEnd"] = f64::from(self.heading_end).into();
        }
        if let Some(radius) = self.control_radius {
            look["controlRadius"] = f64::from(radius).into();
        }
        if let Some(font) = &self.heading_font {
            look["headingFont"] = font.as_str().into();
        }
        // A view gets what a world's theme may hold, and nothing else.
        let plain = |v: &&Value| v.is_string() || v.is_number() || v.is_boolean();
        let values: Map<String, Value> =
            self.values.iter().filter(|(_, v)| plain(v)).take(40).map(|(k, v)| (k.clone(), v.clone())).collect();
        if !values.is_empty() {
            look["values"] = values.into();
        }
        look
    }
}

/// What a view is, and who it is for.
#[derive(Clone, Debug, PartialEq)]
pub struct Identity {
    /// The bridge version the module's views speak.
    pub api: String,
    pub module: String,
    pub view: String,
    pub person: Person,
    pub device: Device,
    /// One of the bridge's platforms: ios, tvos, macos, android, androidtv, windows or linux.
    pub platform: String,
    pub locale: String,
}

/// The name of the server the view was opened from, as `hello` gives it: the whole name, and the parts
/// its owner coloured.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerName {
    pub name: String,
    /// In order. None: the whole name in the text colour.
    pub parts: Vec<ServerPart>,
}

/// One part of a server's name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerPart {
    pub text: String,
    /// It is in the theme's brand colour.
    pub accent: bool,
    /// Its own colour, as `#rrggbb`.
    pub color: Option<String>,
}

impl ServerName {
    fn to_json(&self) -> Value {
        let parts: Vec<Value> = self
            .parts
            .iter()
            .map(|p| {
                let mut part = json!({"text": p.text});
                if p.accent {
                    part["accent"] = true.into();
                }
                if let Some(color) = &p.color {
                    part["color"] = color.as_str().into();
                }
                part
            })
            .collect();
        json!({"name": self.name, "parts": parts})
    }
}

/// What opened the view, as `hello` gives it: `params`, at most 16 KB.
pub type Params = Map<String, Value>;

/// What the server answered a call with.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Json(Value),
    /// A route that answers an image, audio, video or `application/octet-stream`: its bytes, which the view gets as an
    /// `ArrayBuffer`.
    Bytes {
        kind: String,
        data: Vec<u8>,
    },
}

/// Which answers are bytes, as `witty_schemas::is_binary_type` says: `image/*`, `audio/*`, `video/*` and
/// `application/octet-stream`, whatever parameters follow.
pub fn is_binary_type(kind: &str) -> bool {
    let essence = kind.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    essence == "application/octet-stream" || ["image/", "audio/", "video/"].iter().any(|p| essence.starts_with(p))
}

/// What the app is asked to do for a view, with nothing to say back.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// The view is done, giving this (any JSON) or nothing.
    Close(Option<Value>),
    /// Open another view of the module, or a page of the app.
    Navigate { view: Option<String>, page: Option<String>, params: Params },
    /// Hand playback to the app's player.
    Play { item: Option<String>, stream: Option<String>, at: f64, mini: bool },
    /// A short message.
    Notify { text: String, tone: String },
    /// For a view inside another page: how tall it wants to be.
    Resize(u32),
}

/// What the app is asked, and answers through [`Session::answer`] with the id.
#[derive(Clone, Debug, PartialEq)]
pub enum Wants {
    /// The device picker. Answer `{device: {id, name}}` or `{cancelled: true}`.
    Cast { item: Option<String>, view: Option<String>, params: Params },
    /// The logo chooser. Answer `{ref}`, `{none: true}` or null.
    PickImage { query: String },
    /// A file the view made, to put where the person chooses. Answer `{saved: true | false}`.
    Save { name: String, kind: String, data: Vec<u8> },
}

/// Something the session needs done.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    /// Text for the view.
    Send(String),
    /// A call the server answers, as the person looking. Whoever asked calls [`Session::answer`] with the same id.
    Forward {
        id: u64,
        method: &'static str,
        params: Map<String, Value>,
    },
    /// A question for the app. Answered through [`Session::answer`] with the same id.
    Ask {
        id: u64,
        wants: Wants,
    },
    Do(Effect),
    /// The view answered `back`: whether it handled it. When it didn't, the host goes back itself.
    Back(bool),
    /// The view answered `control`.
    Control(bool),
}

/// What the player was asked, while the view is the active player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    Play,
    Pause,
    Seek(f64),
    Stop,
    Next,
    Previous,
    Volume(f64),
}

/// One open view, from the host's side.
pub struct Session {
    who: Identity,
    params: Params,
    theme: Theme,
    /// Whether the view was opened for a book, so that its `reader.*` calls have one to be about.
    book: bool,
    next: u64,
    /// The ids of the view's requests that wait for an answer from outside.
    asking: Vec<u64>,
    /// The host's own requests to the view, and when they run out.
    waiting: Vec<(u64, Kind, Instant)>,
    /// The module runs as an app of its own, without a server.
    alone: bool,
    /// The server's name.
    server: Option<ServerName>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Back,
    Control,
}

impl Session {
    /// A view that was opened. `params` is what opened it, which the
    /// host never makes bigger than 16 KB; a reader's has its `item`.
    pub fn new(who: Identity, params: Params, theme: Theme) -> Result<Self, String> {
        if wire::written(&Value::Object(params.clone())) > wire::MAX_OPEN_PARAMS {
            return Err("What opens a view is at most 16 KB.".into());
        }
        let book = params.get("item").is_some_and(Value::is_string);
        Ok(Self {
            who,
            params,
            theme,
            book,
            next: 0,
            asking: Vec::new(),
            waiting: Vec::new(),
            alone: false,
            server: None,
        })
    }

    /// Says that the module runs as an app of its own, without a server: `hello` has its id as `app`.
    pub fn set_alone(&mut self) {
        self.alone = true;
    }

    /// The name of the server the view was opened from. Said before the view's first `hello`, or it isn't in it.
    pub fn set_server(&mut self, server: ServerName) {
        self.server = Some(server);
    }

    pub fn identity(&self) -> &Identity {
        &self.who
    }

    /// What the view says first, and what a new view must be answered with: the whole of `hello`.
    pub fn hello(&self) -> Value {
        let mut person = Map::new();
        person.insert("id".into(), self.who.person.id.clone().into());
        person.insert("name".into(), self.who.person.name.clone().into());
        if let Some(profile) = &self.who.person.profile {
            person.insert("profile".into(), profile.clone().into());
        }
        person.insert("admin".into(), self.who.person.admin.into());
        let mut hello = json!({
            "api": self.who.api,
            "module": self.who.module,
            "view": self.who.view,
            "params": self.params,
            "person": person,
            "device": self.who.device.name(),
            "platform": self.who.platform,
            "theme": self.theme.to_json(),
            "locale": self.who.locale,
        });
        if self.alone {
            hello["app"] = self.who.module.as_str().into();
        }
        if let Some(server) = &self.server {
            hello["server"] = server.to_json();
        }
        hello
    }

    /// Reads what the view said, and says what is to be done about it.
    pub fn receive(&mut self, raw: &str, now: Instant) -> Vec<Out> {
        match wire::hear(raw) {
            Heard::Nothing => Vec::new(),
            Heard::Refused { id, code, problem } => {
                vec![Out::Send(wire::failure(
                    id,
                    code,
                    problem.detail.as_deref().unwrap_or(&problem.title),
                    Some(&problem),
                ))]
            }
            Heard::Answer { id, handled } => {
                let Some(at) = self.waiting.iter().position(|(waiting, _, _)| *waiting == id) else {
                    return Vec::new();
                };
                let (_, kind, _) = self.waiting.remove(at);
                vec![if kind == Kind::Back { Out::Back(handled) } else { Out::Control(handled) }]
            }
            Heard::Request(request) => self.request(request, now),
        }
    }

    fn request(&mut self, request: Request, _now: Instant) -> Vec<Out> {
        let Request { id, method, params } = request;
        let done = |result: Value| vec![Out::Send(wire::success(id, &result))];
        match method {
            "hello" => done(self.hello()),
            "theme" => done(self.theme.to_json()),
            "close" => {
                let result = params.get("result").cloned();
                vec![Out::Send(wire::success(id, &json!({}))), Out::Do(Effect::Close(result))]
            }
            "navigate" => {
                let text = |key: &str| params.get(key).and_then(Value::as_str).map(str::to_owned);
                let effect = Effect::Navigate {
                    view: text("view"),
                    page: text("page"),
                    params: params.get("params").and_then(Value::as_object).cloned().unwrap_or_default(),
                };
                vec![Out::Send(wire::success(id, &json!({}))), Out::Do(effect)]
            }
            "play" => {
                let text = |key: &str| params.get(key).and_then(Value::as_str).map(str::to_owned);
                let effect = Effect::Play {
                    item: text("item"),
                    stream: text("stream"),
                    at: params.get("at").and_then(Value::as_f64).unwrap_or(0.0),
                    mini: params.get("mini").and_then(Value::as_bool).unwrap_or(false),
                };
                vec![Out::Send(wire::success(id, &json!({}))), Out::Do(effect)]
            }
            "notify" => {
                let text = params.get("text").and_then(Value::as_str).unwrap_or_default().to_owned();
                let tone = params.get("tone").and_then(Value::as_str).unwrap_or("info").to_owned();
                vec![Out::Send(wire::success(id, &json!({}))), Out::Do(Effect::Notify { text, tone })]
            }
            "resize" => {
                let height =
                    params.get("height").and_then(Value::as_u64).and_then(|h| u32::try_from(h).ok()).unwrap_or(0);
                vec![Out::Send(wire::success(id, &json!({}))), Out::Do(Effect::Resize(height))]
            }
            "cast" => {
                let text = |key: &str| params.get(key).and_then(Value::as_str).map(str::to_owned);
                self.asking.push(id);
                vec![Out::Ask {
                    id,
                    wants: Wants::Cast {
                        item: text("item"),
                        view: text("view"),
                        params: params.get("params").and_then(Value::as_object).cloned().unwrap_or_default(),
                    },
                }]
            }
            "pickImage" => {
                self.asking.push(id);
                let query = params.get("query").and_then(Value::as_str).unwrap_or_default().to_owned();
                vec![Out::Ask { id, wants: Wants::PickImage { query } }]
            }
            "save" => match saved(&params) {
                Ok((name, kind, data)) => {
                    self.asking.push(id);
                    vec![Out::Ask { id, wants: Wants::Save { name, kind, data } }]
                }
                Err(problem) => vec![Out::Send(wire::problem_failure(id, &problem))],
            },
            reader if reader.starts_with("reader.") && !self.book => {
                vec![Out::Send(wire::problem_failure(id, &Problem::not_a_reader()))]
            }
            // The module's own routes, pictures, sockets, media and settings, and the book: the server's, for this person.
            _ => {
                self.asking.push(id);
                vec![Out::Forward { id, method, params }]
            }
        }
    }

    /// The answer to a [`Out::Forward`] or [`Out::Ask`].
    pub fn answer(&mut self, id: u64, answer: Result<Reply, Problem>) -> Vec<Out> {
        let Some(at) = self.asking.iter().position(|asking| *asking == id) else { return Vec::new() };
        self.asking.remove(at);
        vec![Out::Send(match answer {
            Ok(Reply::Json(result)) => wire::success(id, &result),
            Ok(Reply::Bytes { kind, data }) => {
                wire::success(id, &json!({"$witty": "bytes", "type": kind, "base64": STANDARD.encode(data)}))
            }
            Err(problem) => wire::problem_failure(id, &problem),
        })]
    }

    /// Asks the view whether it handled the person going back. Its answer comes as [`Out::Back`], or after
    /// [`ANSWER_WITHIN`] as `Back(false)` from [`Session::expire`]. Another ask while one waits does nothing.
    pub fn ask_back(&mut self, now: Instant) -> Vec<Out> {
        if self.waiting.iter().any(|(_, kind, _)| *kind == Kind::Back) {
            return Vec::new();
        }
        self.next += 1;
        self.waiting.push((self.next, Kind::Back, now + ANSWER_WITHIN));
        vec![Out::Send(wire::host_request(self.next, "back", &json!({})))]
    }

    /// Tells the view what the person asked of the player (a remote's key, a headset, the lock screen).
    pub fn control(&mut self, what: Control, now: Instant) -> Vec<Out> {
        let params = match what {
            Control::Play => json!({"action": "play"}),
            Control::Pause => json!({"action": "pause"}),
            Control::Stop => json!({"action": "stop"}),
            Control::Next => json!({"action": "next"}),
            Control::Previous => json!({"action": "previous"}),
            Control::Seek(to) => json!({"action": "seek", "value": to.max(0.0)}),
            Control::Volume(to) => json!({"action": "volume", "value": to.clamp(0.0, 1.0)}),
        };
        self.next += 1;
        self.waiting.push((self.next, Kind::Control, now + ANSWER_WITHIN));
        vec![Out::Send(wire::host_request(self.next, "control", &params))]
    }

    /// When the host should look at [`Session::expire`]: the soonest a view's answer is overdue.
    pub fn due(&self) -> Option<Instant> {
        self.waiting.iter().map(|(_, _, due)| *due).min()
    }

    /// Takes the host's requests the view didn't answer in time as false.
    pub fn expire(&mut self, now: Instant) -> Vec<Out> {
        let mut out = Vec::new();
        self.waiting.retain(|(_, kind, due)| {
            let late = *due <= now;
            if late {
                out.push(if *kind == Kind::Back { Out::Back(false) } else { Out::Control(false) });
            }
            !late
        });
        out
    }

    /// The look changed.
    pub fn restyle(&mut self, theme: Theme) -> Vec<Out> {
        if self.theme == theme {
            return Vec::new();
        }
        self.theme = theme;
        vec![Out::Send(wire::notification("theme.changed", &self.theme.to_json()))]
    }

    /// The view came into sight, or went out of it.
    pub fn visibility(&self, visible: bool) -> Vec<Out> {
        vec![Out::Send(wire::notification("visibility", &json!({"visible": visible})))]
    }

    /// The person's own settings of the module changed, from the settings page, another view, or this one.
    pub fn settings_changed(&self, values: Map<String, Value>) -> Vec<Out> {
        vec![Out::Send(wire::notification("settings", &json!({"values": values})))]
    }

    /// Something the module's own code sent the view.
    pub fn message(&self, message: Value) -> Vec<Out> {
        vec![Out::Send(wire::notification("message", &json!({"message": message})))]
    }
}

/// The file a `save` brings, and its name and type: text as UTF-8, or bytes the relay made into base64.
fn saved(params: &Map<String, Value>) -> Result<(String, String, Vec<u8>), Problem> {
    let name = params.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
    let kind = params.get("type").and_then(Value::as_str).unwrap_or_default().to_owned();
    let data = match params.get("data") {
        Some(Value::String(text)) => text.clone().into_bytes(),
        Some(Value::Object(bytes)) => {
            let size = bytes.get("byteLength").and_then(Value::as_u64).unwrap_or(0);
            let encoded = bytes
                .get("base64")
                .and_then(Value::as_str)
                .ok_or_else(|| Problem::mismatch("The file's bytes didn't come."))?;
            let data = STANDARD.decode(encoded).map_err(|_| Problem::mismatch("The file's bytes can't be read."))?;
            if data.len() as u64 != size {
                return Err(Problem::mismatch("The file isn't as long as it said."));
            }
            data
        }
        _ => return Err(Problem::mismatch("data is text or bytes.")),
    };
    if data.len() > wire::MAX_SAVE {
        return Err(Problem::mismatch("The file is more than 64 MB."));
    }
    Ok((name, kind, data))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens() -> Tokens {
        let c = |s: &str| s.to_owned();
        Tokens {
            surface: c("#101010"),
            surface_raised: c("#202020"),
            text: c("#f0f0f0"),
            text_muted: c("#a0a0a0"),
            accent: c("#3080ff"),
            on_accent: c("#ffffff"),
            border: c("#303030"),
            field: c("#181818"),
            danger: c("#ff4040"),
            focus: c("#ffcc00"),
            radius: 6.0,
            font: c("system-ui, sans-serif"),
        }
    }

    fn session(params: Params) -> Session {
        let who = Identity {
            api: "7.0".into(),
            module: "madeup".into(),
            view: "shelf".into(),
            person: Person { id: "7".into(), name: "Sam".into(), profile: None, admin: true },
            device: Device::Desktop,
            platform: "linux".into(),
            locale: "en-GB".into(),
        };
        Session::new(
            who,
            params,
            Theme {
                dark: true,
                tokens: tokens(),
                heading_end: 0.0,
                control_radius: None,
                heading_font: None,
                values: Default::default(),
            },
        )
        .unwrap()
    }

    fn ask(session: &mut Session, id: u64, method: &str, params: Value) -> Vec<Out> {
        let text = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string();
        session.receive(&text, Instant::now())
    }

    fn sent(out: &Out) -> Value {
        let Out::Send(text) = out else { panic!("{out:?} isn't a message") };
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn hello_says_who_is_looking_what_it_runs_on_and_the_look() {
        let mut s = session(Params::new());
        let reply = sent(&ask(&mut s, 1, "hello", json!({}))[0]);
        let hello = &reply["result"];
        assert_eq!(hello["api"], "7.0");
        assert_eq!((hello["module"].as_str(), hello["view"].as_str()), (Some("madeup"), Some("shelf")));
        assert_eq!(hello["person"], json!({"id": "7", "name": "Sam", "admin": true}));
        assert_eq!((hello["device"].as_str(), hello["platform"].as_str()), (Some("desktop"), Some("linux")));
        assert_eq!(hello["theme"]["mode"], "dark");
        assert_eq!(hello["theme"]["tokens"]["surfaceRaised"], "#202020");
        assert_eq!(hello["params"], json!({}));
        assert_eq!(hello.get("app"), None, "it is on a server");
        assert_eq!(hello.get("server"), None, "nobody said its name");
        let part = |text: &str, accent, color: Option<&str>| ServerPart {
            text: text.into(),
            accent,
            color: color.map(Into::into),
        };
        s.set_server(ServerName {
            name: "River side".into(),
            parts: vec![part("River ", false, None), part("si", true, None), part("de", false, Some("#ff8800"))],
        });
        assert_eq!(
            s.hello()["server"],
            json!({"name": "River side", "parts": [
                {"text": "River "}, {"text": "si", "accent": true}, {"text": "de", "color": "#ff8800"}
            ]})
        );
        s.set_alone();
        assert_eq!(s.hello()["app"], "madeup", "it is an app of its own");
        // No sign-in anywhere in it (the theme's design tokens are not one).
        let said = hello.to_string().to_lowercase().replace("tokens", "");
        for word in ["token", "bearer", "secret", "password", "authorization"] {
            assert!(!said.contains(word), "{word}");
        }
    }

    #[test]
    fn what_opened_the_view_is_its_params_and_no_more_than_16_kb() {
        let mut params = Params::new();
        params.insert("library".into(), "12".into());
        let s = session(params);
        assert_eq!(s.hello()["params"], json!({"library": "12"}));
        let mut big = Params::new();
        big.insert("k".into(), "x".repeat(wire::MAX_OPEN_PARAMS).into());
        let who = s.identity().clone();
        assert!(
            Session::new(
                who,
                big,
                Theme {
                    dark: false,
                    tokens: tokens(),
                    heading_end: 0.0,
                    control_radius: None,
                    heading_font: None,
                    values: Default::default()
                }
            )
            .is_err()
        );
    }

    #[test]
    fn the_apps_own_effects_are_answered_at_once_and_handed_on() {
        let mut s = session(Params::new());
        let out = ask(&mut s, 2, "navigate", json!({"view": "detail", "params": {"id": 4}}));
        assert_eq!(sent(&out[0])["result"], json!({}));
        let Out::Do(Effect::Navigate { view, page, params }) = &out[1] else { panic!("{out:?}") };
        assert_eq!((view.as_deref(), page.as_deref()), (Some("detail"), None));
        assert_eq!(params["id"], 4);
        let out = ask(&mut s, 3, "play", json!({"item": "104", "at": 30.5, "mini": true}));
        assert_eq!(out[1], Out::Do(Effect::Play { item: Some("104".into()), stream: None, at: 30.5, mini: true }));
        let out = ask(&mut s, 4, "notify", json!({"text": "Saved"}));
        assert_eq!(out[1], Out::Do(Effect::Notify { text: "Saved".into(), tone: "info".into() }));
        let out = ask(&mut s, 5, "close", json!({"result": {"folders": ["/a"]}}));
        assert_eq!(out[1], Out::Do(Effect::Close(Some(json!({"folders": ["/a"]})))));
        let out = ask(&mut s, 6, "close", json!({}));
        assert_eq!(out[1], Out::Do(Effect::Close(None)));
        let out = ask(&mut s, 7, "resize", json!({"height": 480}));
        assert_eq!(out[1], Out::Do(Effect::Resize(480)));
    }

    #[test]
    fn the_modules_own_calls_go_to_the_server_and_the_answer_comes_back() {
        let mut s = session(Params::new());
        let out = ask(&mut s, 9, "call", json!({"operation": "listShelves", "query": {"sort": "new"}}));
        let [Out::Forward { id: 9, method: "call", params }] = &out[..] else { panic!("{out:?}") };
        assert_eq!(params["operation"], "listShelves");
        let back = s.answer(9, Ok(Reply::Json(json!({"shelves": []}))));
        assert_eq!(sent(&back[0])["result"], json!({"shelves": []}));
        // Answered once.
        assert!(s.answer(9, Ok(Reply::Json(json!({})))).is_empty());
        // A route that answers a picture comes back as bytes for the relay to make an ArrayBuffer of.
        ask(&mut s, 10, "call", json!({"operation": "logo", "path": {"id": 4}}));
        let back = s.answer(10, Ok(Reply::Bytes { kind: "image/png".into(), data: vec![1, 2, 3] }));
        assert_eq!(sent(&back[0])["result"], json!({"$witty": "bytes", "type": "image/png", "base64": "AQID"}));
        // A problem keeps its code, so the view's WittyError has it.
        ask(&mut s, 11, "image", json!({"item": "7", "kind": "motion"}));
        let back = s.answer(11, Err(Problem::new(404, "WM4008", "No clip.")));
        assert_eq!(sent(&back[0])["error"]["data"]["code"], "WM4008");
    }

    #[test]
    fn an_answer_nobody_asked_for_is_ignored() {
        let mut s = session(Params::new());
        assert!(s.answer(77, Ok(Reply::Json(json!({})))).is_empty());
    }

    #[test]
    fn reader_calls_need_a_book() {
        let mut s = session(Params::new());
        let out = ask(&mut s, 1, "reader.info", json!({}));
        assert_eq!(sent(&out[0])["error"]["data"]["code"], "WM4015");
        let mut params = Params::new();
        params.insert("item".into(), "9".into());
        let mut s = session(params);
        let out = ask(&mut s, 1, "reader.page", json!({"n": 2}));
        assert!(matches!(&out[..], [Out::Forward { method: "reader.page", .. }]));
    }

    #[test]
    fn storage_is_the_servers_and_goes_on_as_it_is() {
        let mut s = session(Params::new());
        for method in ["storage.get", "storage.set", "storage.remove", "storage.keys", "settings.get"] {
            let params = match method {
                "storage.set" => json!({"key": "filter", "value": {"sort": "new"}}),
                "storage.get" | "storage.remove" => json!({"key": "filter"}),
                _ => json!({}),
            };
            let out = ask(&mut s, 1, method, params);
            assert!(matches!(&out[..], [Out::Forward { id: 1, .. }]), "{method}: {out:?}");
            s.answer(1, Ok(Reply::Json(json!({}))));
        }
    }

    #[test]
    fn a_file_the_view_made_goes_to_the_app_whole() {
        let mut s = session(Params::new());
        let out = ask(&mut s, 1, "save", json!({"name": "a.csv", "type": "text/csv; charset=utf-8", "data": "a,b"}));
        assert_eq!(
            out,
            [Out::Ask {
                id: 1,
                wants: Wants::Save {
                    name: "a.csv".into(),
                    kind: "text/csv; charset=utf-8".into(),
                    data: b"a,b".to_vec()
                }
            }]
        );
        let said = s.answer(1, Ok(Reply::Json(json!({"saved": true}))));
        assert_eq!(sent(&said[0])["result"], json!({"saved": true}));
        let out = ask(
            &mut s,
            2,
            "save",
            json!({"name": "a.png", "type": "image/png", "data": {"byteLength": 3, "base64": "AQID"}}),
        );
        let [Out::Ask { wants: Wants::Save { data, .. }, .. }] = &out[..] else { panic!("{out:?}") };
        assert_eq!(data, &[1, 2, 3]);
        // Bytes that aren't as long as they said are refused.
        let out = ask(
            &mut s,
            3,
            "save",
            json!({"name": "a.png", "type": "image/png", "data": {"byteLength": 9, "base64": "AQID"}}),
        );
        assert_eq!(sent(&out[0])["error"]["data"]["code"], "WM3002");
    }

    #[test]
    fn cast_and_the_logo_chooser_wait_for_the_app() {
        let mut s = session(Params::new());
        let out = ask(&mut s, 1, "cast", json!({"item": "5"}));
        assert_eq!(
            out,
            [Out::Ask { id: 1, wants: Wants::Cast { item: Some("5".into()), view: None, params: Params::new() } }]
        );
        let said = s.answer(1, Ok(Reply::Json(json!({"cancelled": true}))));
        assert_eq!(sent(&said[0])["result"], json!({"cancelled": true}));
        let out = ask(&mut s, 2, "pickImage", json!({"kind": "logo", "query": "a"}));
        assert_eq!(out, [Out::Ask { id: 2, wants: Wants::PickImage { query: "a".into() } }]);
        assert_eq!(sent(&s.answer(2, Ok(Reply::Json(Value::Null)))[0])["result"], Value::Null);
    }

    #[test]
    fn back_waits_a_second_for_the_view_and_then_takes_it_as_no() {
        let mut s = session(Params::new());
        let start = Instant::now();
        let out = s.ask_back(start);
        let request = sent(&out[0]);
        assert_eq!(request["method"], "back");
        // A second press while one waits asks nothing more.
        assert!(s.ask_back(start).is_empty());
        let id = request["id"].as_u64().unwrap();
        // The view handled it.
        let out = s.receive(&json!({"jsonrpc": "2.0", "id": id, "result": true}).to_string(), start);
        assert_eq!(out, [Out::Back(true)]);
        assert_eq!(s.due(), None);
        // The next one isn't answered at all.
        s.ask_back(start);
        assert_eq!(s.due(), Some(start + ANSWER_WITHIN));
        assert!(s.expire(start + Duration::from_millis(999)).is_empty());
        assert_eq!(s.expire(start + ANSWER_WITHIN), [Out::Back(false)]);
        assert_eq!(s.due(), None);
    }

    #[test]
    fn control_says_what_the_remote_asked() {
        let mut s = session(Params::new());
        let out = s.control(Control::Seek(61.5), Instant::now());
        let request = sent(&out[0]);
        assert_eq!(
            (request["method"].as_str(), request["params"].clone()),
            (Some("control"), json!({"action": "seek", "value": 61.5}))
        );
        let out = s.control(Control::Volume(3.0), Instant::now());
        assert_eq!(sent(&out[0])["params"]["value"], 1.0);
        let id = sent(&out[0])["id"].as_u64().unwrap();
        assert_eq!(
            s.receive(&json!({"jsonrpc": "2.0", "id": id, "result": false}).to_string(), Instant::now()),
            [Out::Control(false)]
        );
    }

    #[test]
    fn the_look_changing_is_told_once() {
        let mut s = session(Params::new());
        assert!(
            s.restyle(Theme {
                dark: true,
                tokens: tokens(),
                heading_end: 0.0,
                control_radius: None,
                heading_font: None,
                values: Default::default(),
            })
            .is_empty()
        );
        let mut light = tokens();
        light.surface = "#ffffff".into();
        let out = s.restyle(Theme {
            dark: false,
            tokens: light,
            heading_end: 0.0,
            control_radius: None,
            heading_font: None,
            values: Default::default(),
        });
        let told = sent(&out[0]);
        assert_eq!((told["method"].as_str(), told["params"]["mode"].as_str()), (Some("theme.changed"), Some("light")));
        assert!(told["params"].get("headingEnd").is_none(), "no room is asked for when the app has no buttons there");
        let out = s.restyle(Theme {
            dark: false,
            tokens: tokens(),
            heading_end: 96.0,
            control_radius: Some(22.0),
            heading_font: Some("Serif".into()),
            values: Default::default(),
        });
        assert!(
            ["headingEnd", "controlRadius", "headingFont"].iter().all(|k| format!("{out:?}").contains(k)),
            "{out:?}"
        );
        assert!(told.get("id").is_none());
        assert_eq!(sent(&s.visibility(false)[0])["params"], json!({"visible": false}));
    }

    #[test]
    fn bytes_are_the_types_the_contract_lists() {
        for kind in ["image/png", "audio/mpeg", "video/mp4; codecs=avc1", "application/octet-stream", "IMAGE/JPEG"] {
            assert!(is_binary_type(kind), "{kind}");
        }
        for kind in ["application/json", "text/plain", "application/pdf"] {
            assert!(!is_binary_type(kind), "{kind}");
        }
    }
}
