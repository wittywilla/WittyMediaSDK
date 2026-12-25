//! Answers enough of the client API for tests: capabilities, signing in, Home, a title's page, a library's page,
//! pictures, and a film that is a test pattern. Every title is made up, and nothing is read from or sent to anywhere else.
#![recursion_limit = "256"]

use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

mod account;
mod connect;
mod disc;
mod games;
mod looks;
mod search;
mod sharing;
pub mod views;
pub use connect::{Challenge, DEVICE_CODE, DEVICE_PIN, MADE_CODE, REDEEM_CODE};
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};
use witty_screens::Personal;

mod party;
pub mod queue;
mod remote;
mod roaming;

/// An administrator.
pub const NAME: &str = "Sam";
pub const PASSWORD: &str = "made-up-password";
/// An account that isn't an administrator.
pub const ADULT: &str = "Kim";
/// An administrator whose sign-in wants a code as well: [`CODE`] any time, or [`RECOVERY`] once.
pub const TWO_FACTOR: &str = "Robin";
/// A kids profile: no password, a tap signs in. Leaving it takes [`PIN`] once [`Mock::kids_pin`] is on.
pub const KIDS: &str = "Kit";
pub const PIN: &str = "2468";
/// A guest profile: no password either.
pub const GUEST: &str = "Gus";
pub const CODE: &str = "123456";
pub const RECOVERY: &str = "made-up-recovery";
const TOKEN: &str = "made-up-token";
const TOKEN_ADULT: &str = "made-up-token-for-an-adult";
const TOKEN_KIDS: &str = "made-up-token-for-kids";
const TOKEN_GUEST: &str = "made-up-token-for-a-guest";
const STREAM: &str = "made-up-stream";
/// A real server's line is every 30 seconds. Tests needn't wait that long.
const KEEP_ALIVE: Duration = Duration::from_secs(5);

/// What the made-up server is doing that tests may change.
#[derive(Default)]
struct State {
    /// How much of a library's page a television offers: empty (all), `view` or `desktopOnly`.
    tv_level: Mutex<String>,
    /// A way into each open live stream: an event to send, or `None` to close it.
    streams: Mutex<Vec<Sender<Option<String>>>>,
    next_event: AtomicU64,
    /// Where every title was left, in milliseconds, and the sound the server picks (-1 for none, kept one higher).
    left_at: AtomicU64,
    picked_sound: AtomicU64,
    /// Once set, the token isn't taken any more.
    revoked: AtomicBool,
    /// What `Last-Event-ID` said at each connection to the live stream.
    resumed: Mutex<Vec<Option<String>>>,
    /// The body of each page asked for, with the page's name.
    bodies: Mutex<Vec<(String, Value)>>,
    /// How each account arranged each page, and how everyone did: `(who, page)`, where who is empty for everyone.
    arranged: Mutex<HashMap<(String, String), Personal>>,
    /// Every body that was sent and read, as text, with the request's method and address.
    sent: Mutex<Vec<String>>,
    /// What a module's settings page keeps, by the account that set it (empty for the server's), then the key.
    settings: Mutex<HashMap<(String, String), Value>>,
    /// What the settings screens changed.
    kept: account::Kept,
    /// What connecting changed.
    link: connect::Kept,
    /// Whether the recovery code has been used.
    recovery_used: AtomicBool,
    /// Once set, keeping an arrangement fails, as a busy server's does.
    arranging_fails: AtomicBool,
    /// The look the menu and the pages are made for.
    look: Mutex<String>,
    /// What was chosen of looks and themes.
    looks: looks::Kept,
    /// Once set, every page has a dock of two buttons.
    dock: AtomicBool,
    /// A module's view that is all of Home, as `<module>.<name>` in a `NativeView` section.
    view_in_page: Mutex<Option<String>>,
    /// Once set, the look puts the dock at the side, as a column at the end edge.
    dock_side: AtomicBool,
    /// Once set, the sign-in screen lists no profiles.
    profiles_hidden: AtomicBool,
    /// Once set, leaving the kids profile takes the parents' PIN.
    kids_pin: AtomicBool,
    /// Once set, the limits don't say the kids profile is kept on its device, though it is.
    limits_stale: AtomicBool,
    /// 0: copies are ready when asked for; 1: the server is making them; 2: they wait in a line.
    making: AtomicU8,
    /// Movies come with what a title can mark: scenes, parts to skip, what to filter, and where the credits begin.
    marked: AtomicBool,
    /// Once set, the profile may not keep downloads.
    downloads_off: AtomicBool,
    /// Once set, the profile may not play games.
    games_off: AtomicBool,
    /// Once set, the server lets nobody make share links.
    sharing_off: AtomicBool,
    /// The share links there are, and how many were ever made.
    shares: Mutex<Vec<Value>>,
    shares_made: AtomicU64,
    /// Milliseconds the film waits between its pieces, so that a download can be stopped half way.
    throttle_ms: AtomicU64,
    /// What `Range` said at each request of the film.
    ranges: Mutex<Vec<String>>,
    /// How many seconds a kept copy lasts from when it is asked about, or 0 for no end.
    licence_secs: AtomicU64,
    /// Titles the server takes back.
    taken_back: Mutex<Vec<String>>,
    /// Once set, the menu has an entry for the Downloads screen.
    menu_downloads: AtomicBool,
    /// The play queue of each sign-in.
    queues: Mutex<queue::Queues>,
    /// What the made-up disc says, and what was asked of it.
    disc: disc::Kept,
    /// What was searched for, and how searching goes.
    search: search::Kept,
    /// Playing on other devices.
    remote: remote::Kept,
    party: party::Kept,
    roaming: roaming::Kept,
}

impl State {
    /// Tells every open live stream that something changed.
    fn send(&self, kind: &str) {
        self.send_event(json!({"kind": kind}));
    }

    /// The same, with the event's own id: the queue's version.
    fn send_with(&self, kind: &str, id: &str) {
        self.send_event(json!({"kind": kind, "id": id}));
    }

    fn send_event(&self, data: Value) {
        let id = self.next_event.fetch_add(1, Ordering::Relaxed) + 1;
        let event = format!("id: {id}\ndata: {data}\n\n");
        self.streams.lock().unwrap().retain(|stream| stream.send(Some(event.clone())).is_ok());
    }
}

/// The looks the made-up server offers, and what each makes of the menu on a desktop: a bar along the top, a sidebar, a
/// rail that opens a drawer, and a rail that doesn't. On a phone they are all a bar of tabs along the foot, and on a
/// television the first is a menu across the top and the third one down the side.
pub const LOOKS: [&str; 4] = ["lumen", "classic", "rail", "compact"];
/// The colour of the server's name's second part, as it's written.
pub const NAME_COLOUR: &str = "#3b82f6";
/// The two ends of the gradient the last part of the name is drawn in.
pub const NAME_GRADIENT: [&str; 2] = ["#ff5f6d", "#ffc371"];

/// The server's name in coloured parts: the text colour, a colour of its own, the theme's accent and a gradient.
fn name_parts() -> Value {
    json!([
        {"text": "Test ", "color": {"kind": "fg"}},
        {"text": "se", "color": {"kind": "static", "hex": NAME_COLOUR}, "bold": true},
        {"text": "r", "color": {"kind": "accent"}},
        {"text": "ver", "color": {"kind": "gradient", "stops": NAME_GRADIENT, "angle": 90}}
    ])
}

/// How the made-up server's look draws the frame on a device: `desktop`, `phone` or `tv`.
fn shell(look: &str, form: &str) -> Option<Value> {
    let look = witty_screens::catalogue::experience(look)?;
    let mut shell = serde_json::to_value(witty_screens::shell_for(look, form)).ok()?;
    // A television shows the time.
    if form == "tv" {
        shell["placements"]["clock"]["visible"] = json!(true);
    }
    Some(shell)
}

/// Puts the dock in a look's shell at the side.
fn dock_to_side(shell: &mut Value) {
    shell["placements"]["dock"] = json!({"position": "side", "visible": true});
}

/// The main menu as the server sends it to a device, for a look: Home, two libraries, Search and Settings. `None` for a
/// look the server doesn't have.
pub fn menu(form: &str, look: &str) -> Option<Vec<u8>> {
    let view = |library: u32, id: &str, label: &str, icon: &str, sort: &str| {
        let route = format!("/library/{library}?sort={sort}");
        json!({"id": id, "label": label, "icon": icon, "route": route,
            "params": {"library": library.to_string(), "sort": sort}})
    };
    let library = |number: u32, label: &str, icon: &str| {
        json!({"id": format!("library-{number}"), "label": label, "icon": icon, "kind": "page",
            "route": format!("/library/{number}"), "placement": "primary", "page": "library",
            "params": {"library": number.to_string()},
            "drawer": {"title": label, "icon": icon, "count": LIBRARY, "views": [
                view(number, "recent", "Recently added", "plus", "added"),
                view(number, "all", "All", "list", "title")]}})
    };
    let page = json!({"version": witty_screens::VERSION, "formFactor": form, "overflow": "more", "shell": shell(look, form)?,
        "items": [
            {"id": "home", "label": "Home", "icon": "home", "kind": "page", "route": "/", "placement": "primary",
                "page": "home"},
            library(1, "Movies", "movie"),
            library(2, "Shows", "show"),
            {"id": "search", "label": "Search", "icon": "search", "kind": "page", "route": "/search",
                "placement": "primary", "page": "search"},
            {"id": "settings", "label": "Settings", "icon": "settings", "kind": "native", "route": "/settings",
                "placement": "end", "screen": "settings"},
            {"id": "profiles", "label": "Profiles", "icon": "user", "kind": "native", "route": "/profiles",
                "placement": "end", "screen": "profiles"}]});
    serde_json::to_vec(&page).ok()
}

/// Home for each shape of window: the golden case of `witty-screens` that is made for it.
const HOMES: [(&str, &str); 3] = [("tv", "home-tv-hd"), ("phone", "home-phone"), ("desktop", "home-desktop")];

/// Home as `witty-screens` renders it for a window of this shape, arranged the way `own` says (`None` for a profile that
/// hasn't arranged it). The rules of arranging are the crate's, not copied here.
fn home(form: &str, own: Option<&Personal>) -> Option<Value> {
    let (_, id) = HOMES.iter().find(|(shape, _)| *shape == form).unwrap_or(&HOMES[2]);
    let mut case: witty_screens::canned::Case = serde_json::from_str(witty_screens_assets::case(id)?).ok()?;
    if let Some(own) = own {
        case.input.request.personal = Some(own.clone());
        case.input.request.can_personalise = true;
    }
    serde_json::to_value(case.input.run().ok()?.document?).ok()
}

/// A page the made-up server answers, as the server would send it to a window of this shape: `tv`, `phone` or
/// `desktop`. `screen` is `home`, `detail` (about a title: `about` is its number) or `library` (`about` is its number).
/// `None` for a page that isn't made up here.
pub fn page(screen: &str, form: &str, about: &str) -> Option<Vec<u8>> {
    serde_json::to_vec(&page_for(screen, form, about, None)?).ok()
}

/// [`page`], as a profile that arranged Home sees it.
fn page_for(screen: &str, form: &str, about: &str, own: Option<&Personal>) -> Option<Value> {
    let home = home(form, own)?;
    match screen {
        "home" => Some(home),
        "detail" => detail(&home, about),
        "library" => library(&home, about),
        _ => None,
    }
}

/// The numbers that stand in for titles: 101 is Movie 1. Those that can be searched for have names of their own.
fn title(item: &str) -> Option<String> {
    if let Some(name) = search::named(item) {
        return Some(name);
    }
    let number = item.parse::<u32>().ok()?;
    Some(format!("Movie {}", number % 100))
}

/// A row of Home, to borrow its looks.
fn row(home: &Value, id: &str) -> Option<Value> {
    home["root"]["children"].as_array()?.iter().find(|row| row["id"] == id).cloned()
}

fn picture(item: &str, kind: &str, width: u32) -> Value {
    let (wide, high) = if kind == "poster" { (width, width * 3 / 2) } else { (width, width * 9 / 16) };
    json!({"url": format!("/api/items/{item}/{kind}?w={width}"), "width": wide, "height": high,
        "aspect": if kind == "poster" { "2/3" } else { "16/9" }, "kind": kind})
}

/// A title with a long synopsis, whose page says it is changing: it is asked for again every second.
pub const CHANGING: &str = "190";

/// A title's page: a header with its synopsis and a Play button, and a row of more titles.
fn detail(home: &Value, item: &str) -> Option<Value> {
    let name = title(item)?;
    let mut more = row(home, "foryou")?;
    more["id"] = json!("more");
    more["props"]["title"] = json!("More like this");
    more["props"].as_object_mut()?.remove("seeAll");
    more["props"].as_object_mut()?.remove("seeAllCard");
    for (at, card) in more["children"].as_array_mut()?.iter_mut().enumerate() {
        card["id"] = json!(format!("more:{at}"));
        card["focus"] = json!({"order": at + 2, "group": "more"});
    }
    let mut header = json!({"type": "DetailHeader", "id": "header", "focus": {"order": 1, "default": true}, "props": {
        "layout": "backdrop", "title": name, "itemId": item, "kind": "movie",
        "tagline": "Made up for tests.",
        "overview": format!("A small crew sets out to find {} and learns what was at home all along. ", name.to_lowercase())
            .repeat(if item == CHANGING { 16 } else { 1 }).trim_end(),
        "facts": [{"id": "year", "value": "1993"}, {"id": "runtime", "value": "1 hr 45 min"},
            {"id": "contentRating", "value": "PG"}, {"id": "genres", "value": "Adventure, Family"}],
        "images": {"backdrop": picture(item, "backdrop", 960), "poster": picture(item, "poster", 320)},
        "actions": [{"id": "play", "label": "Play", "icon": "play", "primary": true,
            "action": {"type": "play", "item": item, "params": {"resume": true}}},
            {"id": "download", "label": "Download", "icon": "download",
            "action": {"type": "native", "to": "download", "params": {"item": item}}}]}});
    if home["layout"]["formFactor"] == "tv" {
        // A television keeps nothing for later.
        header["props"]["actions"].as_array_mut()?.retain(|action| action["id"] != "download");
    }
    let fact = |id: &str, name: &str, value: &str| json!({"type": "TableRow", "id": format!("facts:{id}"), "props": {"title": name, "itemId": id, "cells": [name, value]}});
    let facts = json!({"type": "Table", "id": "facts", "props": {"title": "Details", "look": "facts", "total": 4,
        "columns": [{"key": "name", "label": "Fact"}, {"key": "value", "label": "What it is"}]}, "children": [
            fact("released", "Released", "March 11, 1993"), fact("studio", "Studio", "Example Pictures"),
            fact("picture", "Picture", "1080p"), fact("sound", "Sound", "English, surround")]});
    let mut meta = home["meta"].clone();
    if item == CHANGING {
        meta["ttlSeconds"] = json!(1);
    }
    Some(json!({"version": home["version"], "layout": home["layout"], "meta": meta,
        "page": {"id": "detail", "kind": "detail", "title": name, "icon": "info", "route": format!("/item/{item}"),
            "params": {"item": item}},
        "root": {"type": "Page", "id": "page", "props": {"title": name}, "children": [header, facts, more]}}))
}

/// How many titles a made-up library holds.
const LIBRARY: usize = 24;

/// A library's page: a grid of cards, each a title.
fn library(home: &Value, library: &str) -> Option<Value> {
    library.parse::<u32>().ok()?;
    let name = if library == "1" { "Movies".to_owned() } else { format!("Library {library}") };
    let shelf = row(home, "foryou")?;
    let template = shelf["children"][0].clone();
    let width = if home["layout"]["formFactor"] == "tv" { 320 } else { 480 };
    let cards: Vec<Value> = (0..LIBRARY)
        .map(|at| {
            let item = (101 + at).to_string();
            let mut card = template.clone();
            card["id"] = json!(format!("all:{item}"));
            card["props"]["title"] = json!(title(&item).unwrap_or_default());
            card["props"]["itemId"] = json!(item);
            card["props"]["playId"] = json!(item);
            card["props"]["image"] = picture(&item, "poster", width);
            card["action"] = json!({"type": "navigate", "to": format!("/item/{item}")});
            card["focus"] = json!({"order": at + 1, "group": "all"});
            if at == 0 {
                card["focus"]["default"] = json!(true);
            }
            card
        })
        .collect();
    let columns = home["layout"]["cards"]["poster"]["columns"].clone();
    let mut props = shelf["props"].clone();
    props["title"] = json!(name);
    props["columns"] = columns;
    props["total"] = json!(LIBRARY);
    props.as_object_mut()?.remove("seeAll");
    props.as_object_mut()?.remove("seeAllCard");
    let grid = json!({"type": "Grid", "id": "all", "props": props, "children": cards});
    Some(json!({"version": home["version"], "layout": home["layout"], "meta": home["meta"],
        "page": {"id": "library", "kind": "library", "title": name, "icon": "movie", "route": format!("/library/{library}"),
            "params": {"library": library}},
        "root": {"type": "Page", "id": "page", "props": {"title": name}, "children": [grid]}}))
}

/// A server that runs until it's dropped.
pub struct Mock {
    live: Arc<Mutex<Live>>,
    seen: Arc<Mutex<Vec<String>>>,
    state: Arc<State>,
}

/// What listens now: a restart that moves the port puts another listener in its place.
struct Live {
    server: Arc<Server>,
    address: SocketAddr,
}

/// tiny_http can leave a new connection waiting for a thread of its pool until another connection ends: two that come at
/// once are both given to the one thread that is free. An app keeps its connections, so that could take half a minute.
/// A connection that comes and goes makes room for whatever waits.
fn nudge(server: &Arc<Server>) {
    let Some(address) = server.server_addr().to_ip() else { return };
    let server = Arc::downgrade(server);
    std::thread::spawn(move || {
        while server.strong_count() > 0 {
            std::thread::sleep(Duration::from_millis(250));
            let _ = std::net::TcpStream::connect_timeout(&address, Duration::from_millis(250));
        }
    });
}

/// One thread takes the requests that come to a listener, and each is answered on a thread of its own: a request that
/// never finishes (a body that doesn't come, a stream) holds only its own thread, and can't leave the rest unanswered.
/// A restart to another port moves the taking to a new listener, and the old one stops.
fn serve(
    server: Arc<Server>,
    live: &Arc<Mutex<Live>>,
    seen: &Arc<Mutex<Vec<String>>>,
    film: &Arc<Option<Vec<u8>>>,
    state: &Arc<State>,
) {
    nudge(&server);
    let (live, seen, film, state) = (live.clone(), seen.clone(), film.clone(), state.clone());
    std::thread::spawn(move || {
        while let Ok(request) = server.recv() {
            seen.lock().unwrap().push(format!("{} {}", request.method(), request.url()));
            let (taken, live, seen, film, state) =
                (server.clone(), live.clone(), seen.clone(), film.clone(), state.clone());
            std::thread::spawn(move || {
                answer(request, film.as_deref(), &state);
                let moved = state.kept.restart_to.lock().unwrap().take();
                let Some(port) = moved else { return };
                let mut now = live.lock().unwrap();
                let at = SocketAddr::new(now.address.ip(), port);
                if let Ok(next) = Server::http(at) {
                    let next = Arc::new(next);
                    state.kept.listening(port);
                    *now = Live { server: next.clone(), address: at };
                    drop(now);
                    serve(next, &live, &seen, &film, &state);
                    taken.unblock();
                }
            });
        }
    });
}

impl Mock {
    /// `film` is an MP4 to play for every title. Without one, playing answers 404.
    pub fn start(address: &str, film: Option<Vec<u8>>) -> Result<Self, String> {
        let server = Arc::new(Server::http(address).map_err(|error| error.to_string())?);
        let address = server.server_addr().to_ip().ok_or("not an internet address")?;
        let seen = Arc::new(Mutex::new(Vec::new()));
        let film = Arc::new(film);
        let state = Arc::new(State::default());
        state.kept.listening(address.port());
        let live = Arc::new(Mutex::new(Live { server: server.clone(), address }));
        serve(server, &live, &seen, &film, &state);
        Ok(Self { live, seen, state })
    }

    /// Tells every open live stream that something changed: `kind` is `libraries`, `tasks` and so on.
    pub fn send(&self, kind: &str) {
        self.state.send(kind);
    }

    /// Chooses the look the menu and the pages are made for from now on: one of [`LOOKS`]. Say `send("me")` for apps
    /// to ask again.
    pub fn look(&self, look: &str) {
        assert!(LOOKS.contains(&look), "{look} isn't a look of the made-up server");
        *self.state.look.lock().unwrap() = look.to_owned();
    }

    /// Whether the account is new, and was never asked which look it likes.
    pub fn newcomer(&self, on: bool) {
        self.state.looks.newcomer.store(on, Ordering::Relaxed);
    }

    /// Gives every page a dock of two buttons, or takes it away again.
    pub fn dock(&self, on: bool) {
        self.state.dock.store(on, Ordering::Relaxed);
    }

    /// Has Home be a module's view (a `NativeView` of library 1), or not.
    pub fn view_in_page(&self, view: Option<&str>) {
        *self.state.view_in_page.lock().unwrap() = view.map(str::to_owned);
    }

    /// Has the look put the dock at the side, as a column at the end edge, or at the foot again. Say `send("me")` for apps
    /// to ask for the menu again.
    pub fn dock_at_side(&self, side: bool) {
        self.state.dock_side.store(side, Ordering::Relaxed);
    }

    /// Makes an account's other sign-in, a device of its own, have a queue: its titles, and which of them plays.
    pub fn other_device(&self, who: &str, device: &str, items: &[&str], current: usize) {
        let session = format!("other-{device}");
        self.state.queues.lock().unwrap().seed(&session, who, device, items, current);
    }

    /// The queue of an account's sign-in, as the server keeps it.
    pub fn queue(&self, who: &str) -> Value {
        let token = account(who).map_or(TOKEN, |(token, _)| token);
        self.state.queues.lock().unwrap().of(token, who)
    }

    /// Adds a title to an account's queue as another screen of the same sign-in would, and tells the live streams.
    pub fn add_from_elsewhere(&self, who: &str, item: &str, next: bool) {
        let token = account(who).map_or(TOKEN, |(token, _)| token);
        let version = {
            let mut queues = self.state.queues.lock().unwrap();
            queues.add_elsewhere(token, who, item, next);
            queues.of(token, who)["version"].as_i64().unwrap_or(0)
        };
        self.state.send_with("queue", &version.to_string());
    }

    /// Takes an entry out of an account's queue as another screen of the same sign-in would, and tells the streams.
    pub fn remove_from_elsewhere(&self, who: &str, entry: &str) {
        let token = account(who).map_or(TOKEN, |(token, _)| token);
        let version = {
            let mut queues = self.state.queues.lock().unwrap();
            queues.remove_elsewhere(token, who, entry);
            queues.of(token, who)["version"].as_i64().unwrap_or(0)
        };
        self.state.send_with("queue", &version.to_string());
    }

    /// Says a version of the queue changed, with nothing having changed.
    pub fn send_queue_event(&self, version: &str) {
        self.state.send_with("queue", version);
    }

    /// Goes to the queue's next entry as a second player of the same sign-in would when its title ends.
    pub fn advance_from_elsewhere(&self, who: &str) {
        let token = account(who).map_or(TOKEN, |(token, _)| token);
        let version = {
            let mut queues = self.state.queues.lock().unwrap();
            queues.advance_elsewhere(token, who);
            queues.of(token, who)["version"].as_i64().unwrap_or(0)
        };
        self.state.send_with("queue", &version.to_string());
    }

    /// Makes keeping an arrangement fail, or stop failing.
    pub fn arranging_fails(&self, fails: bool) {
        self.state.arranging_fails.store(fails, Ordering::Relaxed);
    }

    /// How an account arranged a page, or `None` for everyone's with an empty name, when it has.
    pub fn arranged(&self, who: &str, page: &str) -> Option<Personal> {
        self.state.arranged.lock().unwrap().get(&(who.to_owned(), page.to_owned())).cloned()
    }

    /// The body of each page asked for: its name, and what was sent.
    pub fn bodies(&self) -> Vec<(String, Value)> {
        self.state.bodies.lock().unwrap().clone()
    }

    /// Every request body the server read, as `METHOD address body`.
    pub fn sent(&self) -> Vec<String> {
        self.state.sent.lock().unwrap().clone()
    }

    /// What the module's settings hold for an account, or for the server when the name is empty.
    pub fn setting(&self, who: &str, key: &str) -> Option<Value> {
        self.state.settings.lock().unwrap().get(&(who.to_owned(), key.to_owned())).cloned()
    }

    /// Closes every open live stream, as a network that drops would.
    pub fn cut(&self) {
        for stream in self.state.streams.lock().unwrap().drain(..) {
            let _ = stream.send(None);
        }
    }

    /// Whether the sign-in screen lists the profiles ("Who's watching?"). It does until this says it doesn't.
    pub fn profiles(&self, listed: bool) {
        self.state.profiles_hidden.store(!listed, Ordering::Relaxed);
    }

    /// Makes leaving the kids profile take the parents' PIN.
    pub fn kids_pin(&self, wanted: bool) {
        self.state.kids_pin.store(wanted, Ordering::Relaxed);
    }

    /// Makes what the limits say about the kids profile out of date, so that only signing out finds out.
    pub fn limits_stale(&self, wanted: bool) {
        self.state.limits_stale.store(wanted, Ordering::Relaxed);
    }

    /// Puts the Downloads screen in the menu, or takes it out again. Say `send("me")` for apps to ask again.
    pub fn libraries_on_tv(&self, level: &str) {
        level.clone_into(&mut self.state.tv_level.lock().unwrap());
    }

    /// Puts Downloads in the menu, or takes it out.
    pub fn downloads_in_menu(&self, on: bool) {
        self.state.menu_downloads.store(on, Ordering::Relaxed);
    }

    /// Makes a copy asked for to be "making" (1), "queued" (2) or ready at once (0). Say `send("offline")` for apps to
    /// ask again, as the server does when it has made one.
    pub fn making(&self, how: u8) {
        self.state.making.store(how, Ordering::Relaxed);
    }

    /// Makes every film come with scenes, parts to skip (an intro to press, a recap that skips itself, credits to
    /// press), stretches to filter (a mute and a skip), 3D, and a place for what plays next to be offered from. All of
    /// it made up, in a film of twenty seconds.
    /// Every title was left this far in: playing it goes on from there, unless a place is asked for.
    pub fn left_at(&self, milliseconds: u64) {
        self.state.left_at.store(milliseconds, Ordering::Relaxed);
    }

    /// The server names this sound track, by its index, as the one to hear.
    pub fn picks_sound(&self, index: u64) {
        self.state.picked_sound.store(index + 1, Ordering::Relaxed);
    }

    pub fn marked(&self, on: bool) {
        self.state.marked.store(on, Ordering::Relaxed);
    }

    /// Turns games off for every profile, or on again.
    pub fn games_off(&self, off: bool) {
        self.state.games_off.store(off, Ordering::Relaxed);
    }

    /// Turns share links off on the server, or on again.
    pub fn sharing_off(&self, off: bool) {
        self.state.sharing_off.store(off, Ordering::Relaxed);
    }

    /// Turns downloads off for every profile, or on again.
    pub fn downloads_off(&self, off: bool) {
        self.state.downloads_off.store(off, Ordering::Relaxed);
    }

    /// Makes the film come slowly: this many milliseconds between pieces of 16 KiB. 0 is as fast as it can.
    pub fn throttle(&self, milliseconds: u64) {
        self.state.throttle_ms.store(milliseconds, Ordering::Relaxed);
    }

    /// What `Range` said at each request of the film, `None` for a request with no range.
    pub fn ranges(&self) -> Vec<String> {
        self.state.ranges.lock().unwrap().clone()
    }

    /// Gives every kept copy an end this many seconds after it is asked about, or none with 0.
    pub fn licence(&self, seconds: u64) {
        self.state.licence_secs.store(seconds, Ordering::Relaxed);
    }

    /// Takes a title back: the next time a device asks about its copy, it is told to let go of it.
    pub fn take_back(&self, item: &str) {
        self.state.taken_back.lock().unwrap().push(item.to_owned());
    }

    /// The `trusted.json` of a device that already trusts this server as it is now, so a journey that isn't about
    /// trust goes straight on.
    pub fn trusted_file(&self) -> String {
        let mut file = String::new();
        self.state.link.change(|link| file = link.trusted_file());
        file
    }

    /// Makes the server show this fingerprint, hold the key made from this seed, and answer a challenge as
    /// `challenge` says. A different seed is a server with another key.
    pub fn identity(&self, fingerprint: &str, seed: u8, challenge: Challenge) {
        self.state.link.change(|link| link.set_identity(fingerprint, seed, challenge));
    }

    /// Makes the server say it speaks this version of the API, and whether it has still to be set up.
    pub fn api_says(&self, api: &str, setup_required: bool) {
        self.state.link.change(|link| link.set_api(api, setup_required));
    }

    /// Makes the server's details answer with this status and problem code, until given `None`.
    pub fn busy(&self, busy: Option<(u16, &str)>) {
        self.state.link.change(|link| link.set_busy(busy));
    }

    /// Gives the server a logo: a picture, and the tag that says which version it is. `None` takes it away.
    pub fn logo(&self, logo: Option<(Vec<u8>, &str)>) {
        self.state.link.change(|link| link.set_logo(logo));
    }

    /// Makes the redeem call fail with this status and problem code, until given `None`.
    pub fn redeem_fails(&self, failure: Option<(u16, &str)>) {
        self.state.link.change(|link| link.set_redeem_failure(failure));
    }

    /// Makes approving a device ask for the password again first.
    pub fn approving_needs_password(&self, needed: bool) {
        self.state.link.change(|link| link.set_confirm(needed));
    }

    /// The codes the server was given to sign a device in.
    pub fn pairing_waits(&self, waits: bool) {
        self.state.link.set_waits(waits);
    }

    /// Makes the server say it made every code, with a proof that is wrong.
    pub fn lies_of_codes(&self, lies: bool) {
        self.state.link.change(|link| link.set_lies_of_code(lies));
    }

    /// How often it was asked whether a code is its own.
    pub fn asked_of_codes(&self) -> usize {
        self.state.link.asked()
    }

    /// The code made to type on another device was used by this one.
    pub fn made_code_used_by(&self, device: Option<&str>) {
        self.state.link.change(|link| link.set_made_used(device));
    }

    /// Whether the code made to type on another device was taken back.
    pub fn made_code_taken_back(&self) -> bool {
        self.state.link.taken_back()
    }

    /// The codes that were redeemed, in order.
    pub fn redeemed(&self) -> Vec<String> {
        self.state.link.redeemed()
    }

    /// What the server was told of the device that waited: its code, and whether it was approved.
    pub fn answered(&self) -> Vec<(String, bool)> {
        self.state.link.answers()
    }

    /// How many times the logo was asked for.
    pub fn logo_calls(&self) -> usize {
        self.state.link.logo_calls()
    }

    /// How many times the server's details were asked for.
    pub fn server_calls(&self) -> usize {
        self.state.link.calls()
    }

    /// Ends the sign-in: every call after this is refused as signed out, and live streams close.
    pub fn revoke(&self) {
        self.state.revoked.store(true, Ordering::Relaxed);
        self.cut();
    }

    /// What `Last-Event-ID` said each time the live stream was asked for, `None` when it said nothing.
    pub fn resumed(&self) -> Vec<Option<String>> {
        self.state.resumed.lock().unwrap().clone()
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.live.lock().unwrap().address)
    }

    /// Every request so far, such as `GET /api/v2/server`.
    pub fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.cut();
        let server = self.live.lock().unwrap().server.clone();
        for _ in 0..4 {
            server.unblock();
        }
    }
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name, value).expect("a plain header")
}

fn reply(request: Request, status: u16, kind: &str, body: Vec<u8>) {
    let response = Response::from_data(body).with_status_code(status).with_header(header("Content-Type", kind));
    // The app may have gone; that's its business.
    let _ = request.respond(response);
}

fn say(request: Request, status: u16, body: &Value) {
    reply(request, status, "application/json", body.to_string().into_bytes());
}

fn refuse(request: Request, status: u16, words: &str) {
    let body = json!({"title": "It can't be done", "status": status, "code": "made-up", "detail": words});
    reply(request, status, "application/problem+json", body.to_string().into_bytes());
}

/// What a made-up account is: its token, and whether it runs the server.
fn account(name: &str) -> Option<(&'static str, bool)> {
    match name {
        NAME | TWO_FACTOR => Some((TOKEN, true)),
        ADULT => Some((TOKEN_ADULT, false)),
        KIDS => Some((TOKEN_KIDS, false)),
        GUEST => Some((TOKEN_GUEST, false)),
        _ => None,
    }
}

fn account_json(name: &str) -> Value {
    let admin = account(name).is_some_and(|(_, admin)| admin);
    let role = match name {
        _ if admin => "admin",
        KIDS => "kids",
        GUEST => "guest",
        _ => "adult",
    };
    json!({"id": format!("made-up-{name}"), "name": name, "role": role,
        "hasPassword": !matches!(name, KIDS | GUEST), "twoFactor": name == TWO_FACTOR, "showUsername": true,
        "createdAt": "2026-01-01T00:00:00Z"})
}

/// What the account asking may do: a grown-up everything, a child or a guest less.
fn my_limits(state: &State, me: &str) -> Value {
    let limited = matches!(me, KIDS | GUEST);
    let downloads = !limited && !state.downloads_off.load(Ordering::Relaxed);
    let sharing = !limited && !state.sharing_off.load(Ordering::Relaxed);
    let kept = me == KIDS && state.kids_pin.load(Ordering::Relaxed) && !state.limits_stale.load(Ordering::Relaxed);
    let features = json!({"games": !state.games_off.load(Ordering::Relaxed), "recordings": !limited,
        "downloads": downloads, "sharing": sharing, "comments": true, "writeComments": !limited,
        "watchParties": !limited, "remoteControl": !limited, "away": !limited, "editProfile": !limited,
        "editLayout": !limited, "liveTv": true, "libraryChannels": true, "tunerChannels": !limited});
    json!({"limited": limited, "role": account_json(me)["role"], "features": features,
        "screenTime": {"allowed": true, "usedSeconds": 0, "extraSeconds": 0},
        "parentsPinSet": state.kids_pin.load(Ordering::Relaxed), "pinToLeave": kept})
}

fn signed_in_as(name: &str) -> Value {
    json!({"token": account(name).map_or(TOKEN, |(token, _)| token), "account": account_json(name)})
}

/// Who a token is for.
fn who(token: &str) -> &'static str {
    match token {
        TOKEN_ADULT => ADULT,
        TOKEN_KIDS => KIDS,
        TOKEN_GUEST => GUEST,
        _ => NAME,
    }
}

/// Keeps a connection open and writes events to it, until it's cut or the app goes.
fn stream(request: Request, state: &State) {
    let last = request.headers().iter().find(|h| h.field.equiv("Last-Event-ID")).map(|h| h.value.to_string());
    state.resumed.lock().unwrap().push(last);
    let (send, events) = channel();
    state.streams.lock().unwrap().push(send);
    std::thread::spawn(move || {
        let mut out = request.into_writer();
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\n\
                    Transfer-Encoding: chunked\r\n\r\n";
        if out.write_all(head.as_bytes()).and_then(|()| out.flush()).is_err() {
            return;
        }
        loop {
            let chunk = match events.recv_timeout(KEEP_ALIVE) {
                Ok(Some(event)) => event,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => ": still here\n\n".to_owned(),
                // The last chunk ends the answer, as a server that closes the stream does.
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
}

/// Reads a request's body as JSON, and keeps what it was.
fn body(request: &mut Request, state: &State) -> Value {
    let mut text = String::new();
    let _ = request.as_reader().read_to_string(&mut text);
    state.sent.lock().unwrap().push(format!("{} {} {text}", request.method(), request.url()));
    serde_json::from_str(&text).unwrap_or_default()
}

/// The settings page of a made-up module: a colour, a folder, a number, and a colour that only this device keeps.
fn settings_page() -> Value {
    json!({"id": "main", "title": "Guide", "groups": [
        {"title": "Look", "rows": [
            {"kind": "colour", "label": "Tint", "key": "tint", "scope": "profile", "default": "#336699"},
            {"kind": "colour", "label": "This screen's tint", "key": "screenTint", "scope": "device", "default": "#112233"},
            {"kind": "int", "label": "Rows on this screen", "key": "rows", "scope": "device", "default": 6, "min": 2, "max": 12},
            {"kind": "bool", "label": "Show the clock", "key": "clock", "scope": "profile", "default": true}
        ]},
        {"title": "Recordings", "rows": [
            {"kind": "folder", "label": "Keep recordings in", "key": "recordings", "scope": "server", "default": ""},
            {"kind": "secret", "label": "Guide key", "key": "apiKey", "scope": "server"},
            {"kind": "info", "label": "Recordings are kept until they are deleted."}
        ]}
    ]})
}

/// One scope's half of the guide's settings, as the server answers it: a schema of its settings and the pages they are
/// on, their values without the secrets, and which are set.
fn settings_half(state: &State, me: &str, server: bool) -> Value {
    let page: witty_screens::SettingsPage = serde_json::from_value(settings_page()).unwrap_or_default();
    let who = if server { "" } else { me };
    let kept = state.settings.lock().unwrap();
    let (mut properties, mut values, mut set) = (serde_json::Map::new(), serde_json::Map::new(), Vec::new());
    let mut notes = Vec::new();
    for group in &page.groups {
        for row in &group.rows {
            if row.kind == "info" {
                if server {
                    notes.push(json!({"label": row.label, "text": ""}));
                }
                continue;
            }
            if (row.scope == "server") != server {
                continue;
            }
            let (kind, format) = match row.kind.as_str() {
                "bool" => ("boolean", ""),
                "int" => ("integer", ""),
                "colour" => ("string", "color"),
                "folder" => ("string", "folder"),
                _ => ("string", ""),
            };
            let mut property = json!({"type": kind, "title": row.label, "x-witty-group": group.title});
            if !format.is_empty() {
                property["format"] = json!(format);
            }
            if row.kind == "secret" {
                property["x-witty-secret"] = json!(true);
            }
            if row.scope == "device" {
                property["x-witty-scope"] = json!("device");
            }
            if let Some(default) = &row.default {
                property["default"] = default.clone();
            }
            if let (Some(min), Some(max)) = (row.min, row.max) {
                (property["minimum"], property["maximum"]) = (json!(min), json!(max));
            }
            let stored = kept.get(&(who.to_owned(), row.key.clone()));
            if stored.is_some() {
                set.push(row.key.clone());
            }
            if let Some(value) = stored.or(row.default.as_ref()).filter(|_| row.kind != "secret") {
                values.insert(row.key.clone(), value.clone());
            }
            properties.insert(row.key.clone(), property);
        }
    }
    let pages = json!([{"id": page.id, "title": page.title, "notes": notes}]);
    let schema = json!({"type": "object", "properties": properties});
    json!({"page": {"schema": schema, "pages": pages}, "values": values, "set": set})
}

/// A made-up folder tree for the folder browser, as the server answers `GET /api/v2/fs`: with no path only the places
/// to start from; with an absolute path its folders first, then files, each by name, the folder it is in (left out at a
/// root), the separator, and `more` when it has more than the list holds. A relative path or a file is 400, a folder
/// that isn't there 404 and one that can't be opened 403, each with words to show.
fn folder(path: &str) -> Result<Value, (u16, &'static str)> {
    let dir = |name: &str, at: &str| json!({"name": name, "path": at, "dir": true});
    let file = |name: &str, at: &str| json!({"name": name, "path": at, "dir": false});
    let listing = |parent: Option<&str>, entries: Vec<Value>, more: bool| {
        let mut out = json!({"path": path, "sep": "/", "entries": entries, "places": []});
        if let Some(parent) = parent {
            out["parent"] = json!(parent);
        }
        if more {
            out["more"] = json!(true);
        }
        Ok(out)
    };
    match path {
        "" => Ok(json!({"path": "", "sep": "/", "entries": [], "places": [
            {"name": "Media", "path": "/srv/media"},
            {"name": "Home", "path": "/home/made-up"},
            {"name": "Disk", "path": "/mnt/disk"}]})),
        "/" => listing(None, vec![dir("home", "/home"), dir("srv", "/srv")], false),
        "/srv" => listing(Some("/"), vec![dir("media", "/srv/media")], false),
        "/srv/media" => listing(
            Some("/srv"),
            vec![
                dir("Home movies", "/srv/media/home"),
                dir("Gone", "/srv/media/gone"),
                dir("Huge", "/srv/media/huge"),
                dir("Locked", "/srv/media/locked"),
                dir("Recordings", "/srv/media/recordings"),
                file("notes.txt", "/srv/media/notes.txt"),
            ],
            false,
        ),
        "/srv/media/recordings" | "/srv/media/home" => listing(Some("/srv/media"), Vec::new(), false),
        "/srv/media/huge" => listing(Some("/srv/media"), vec![dir("part 1", "/srv/media/huge/1")], true),
        "/srv/media/notes.txt" => Err((400, "That is a file, not a folder.")),
        "/srv/media/locked" => Err((403, "The server isn't allowed to open this folder.")),
        _ if !path.starts_with('/') => Err((400, "Give a whole path, such as /srv/media.")),
        _ => Err((404, "That folder can't be found.")),
    }
}

/// How to play a title, as the server answers: a made-up item whose id starts with "song" is music with no picture in
/// it, and what plays after it is the queue's next entry, or the next episode.
fn playback(state: &State, (session, account): (&str, &str), item: &str, asked: &Value) -> Value {
    let made = queue::title(item);
    let (kind, has_video, runtime) =
        made.as_ref().map_or(("film", true, 20_000), |made| (made.playing(), made.has_video, made.runtime_ms));
    let mut answer = json!({"id": "made-up-playback", "method": "direct", "reasons": [], "mimeType": "video/mp4",
        "kind": kind, "hasVideo": has_video,
        "url": format!("/api/media/film.mp4?st={STREAM}"), "positionMs": 0, "runtimeMs": runtime,
        "audioTracks": [
            {"index": 0, "codec": "made-up", "language": "en", "channels": 6, "default": true, "forced": false, "sdh": false, "commentary": false},
            {"index": 1, "codec": "made-up", "language": "fr", "channels": 2, "default": false, "forced": false, "sdh": false, "commentary": false}],
        "subtitleTracks": [
            {"index": 0, "codec": "made-up", "language": "en", "default": false, "forced": false, "sdh": false, "commentary": false},
            {"index": 1, "codec": "made-up", "language": "de", "default": false, "forced": false, "sdh": false, "commentary": false}],
        "segments": [], "chapters": []});
    if let Some(next) = state.queues.lock().unwrap().next_for(session, account, item) {
        answer["next"] = next;
    }
    let left_at = state.left_at.load(Ordering::Relaxed);
    if left_at > 0 {
        answer["positionMs"] = json!(asked.get("positionMs").and_then(Value::as_u64).unwrap_or(left_at));
    }
    if let Some(index) = state.picked_sound.load(Ordering::Relaxed).checked_sub(1) {
        answer["audioTrack"] = json!(index);
    }
    if state.marked.load(Ordering::Relaxed) && has_video {
        marked(&mut answer, asked);
    }
    if let Some(route) = state.disc.route() {
        (answer["route"], answer["url"], answer["mimeType"]) = (json!(route), json!(""), json!(""));
    }
    answer
}

/// What a made-up title marks, in its twenty seconds, and how it answers what was asked of it.
fn marked(answer: &mut Value, asked: &Value) {
    answer["chapters"] = json!([
        {"startMs": 0, "endMs": 6_000, "title": "Opening"},
        {"startMs": 6_000, "endMs": 13_000, "title": "The long road"},
        {"startMs": 13_000, "endMs": 20_000, "title": "Ending"}]);
    answer["segments"] = json!([
        {"kind": "intro", "action": "button", "source": "made-up", "startMs": 1_000, "endMs": 4_000},
        {"kind": "recap", "action": "auto", "source": "made-up", "startMs": 9_000, "endMs": 12_000},
        {"kind": "credits", "action": "button", "source": "made-up", "startMs": 15_000, "endMs": 20_000}]);
    answer["filters"] = json!([
        {"category": "language", "severity": 3, "startMs": 10_000, "endMs": 11_000, "action": "mute", "label": "Rude word"},
        {"category": "fright", "severity": 2, "startMs": 16_000, "endMs": 17_000, "action": "skip", "label": "Jump scare"}]);
    answer["stereo3d"] = json!("sbs");
    answer["aspectRatio"] = json!("2.39:1");
    answer["method"] = json!("transcode");
    answer["reasons"] = json!([{"code": "container", "detail": "This device can't play the file's wrapper"}]);
    answer["route"] = json!("made-up route");
    // What plays next may be offered from where the credits begin.
    if answer.get("next").is_some() {
        answer["next"]["showAtMs"] = json!(15_000);
    }
    // Asking for a size, or for one eye of the 3D picture, is answered in the way it was asked.
    if let Some(quality) = asked.get("quality").and_then(Value::as_str) {
        answer["route"] = json!(format!("made-up route at {quality}"));
    }
    if asked.get("flatten3d").and_then(Value::as_bool) == Some(true) {
        answer["stereo3d"] = Value::Null;
    }
    if let Some(at) = asked.get("positionMs").and_then(Value::as_i64) {
        answer["positionMs"] = json!(at);
    }
}

fn answer(mut request: Request, film: Option<&[u8]>, state: &State) {
    let url = request.url().to_owned();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    let query_has = |pair: &str| query.split('&').any(|part| part == pair);
    let get = *request.method() == Method::Get;
    let bearer = |token: &str| {
        request
            .headers()
            .iter()
            .any(|h| h.field.equiv("Authorization") && h.value.as_str() == format!("Bearer {token}"))
    };
    let token = [TOKEN_ADULT, TOKEN_KIDS, TOKEN_GUEST, TOKEN].into_iter().find(|token| bearer(token));
    let signed_in = !state.revoked.load(Ordering::Relaxed) && token.is_some();
    let me = who(token.unwrap_or(TOKEN));

    match path {
        "/api/v2/server" => {
            let changed = state.kept.name.lock().unwrap().clone();
            let (name, parts, mark) = changed
                .unwrap_or_else(|| ("Test server".to_owned(), name_parts(), json!({"kind": "letter", "shown": "T"})));
            let (status, details) = state.link.server(&name, parts, mark);
            let kind = if status == 200 { "application/json" } else { "application/problem+json" };
            reply(request, status, kind, details.to_string().into_bytes());
        }
        _ if connect::opens(path) => connect::answer(request, path, state),
        "/api/v2/sessions" => {
            let asked: Value = body(&mut request, state);
            let name = asked["name"].as_str().unwrap_or_default().to_owned();
            // A kids profile signs in with a tap, or with a password it hasn't got.
            let taps = matches!(name.as_str(), KIDS | GUEST) && asked["password"].is_null();
            if account(&name).is_none() || (asked["password"] != state.kept.password().as_str() && !taps) {
                return refuse(request, 401, "That name or password isn't right.");
            }
            if name != TWO_FACTOR {
                return say(request, 201, &signed_in_as(&name));
            }
            let problem = |status: u16, code: &str, title: &str| {
                json!({"title": title, "status": status, "code": code, "detail": "A code is needed."})
                    .to_string()
                    .into_bytes()
            };
            match asked["code"].as_str() {
                None => reply(
                    request,
                    401,
                    "application/problem+json",
                    problem(401, "code_needed", "The code of your two-step sign-in is needed"),
                ),
                Some(CODE) => say(request, 201, &signed_in_as(&name)),
                // A recovery code works once.
                Some(RECOVERY) if !state.recovery_used.swap(true, Ordering::Relaxed) => {
                    say(request, 201, &signed_in_as(&name));
                }
                Some(_) => {
                    reply(request, 403, "application/problem+json", problem(403, "code_wrong", "That code isn't right"))
                }
            }
        }
        "/api/v2/profiles" => {
            let profile = |name: &str, role: &str, colour: &str| {
                json!({"id": format!("made-up-{name}"), "name": name, "role": role, "needsPassword": !matches!(name, KIDS | GUEST),
                    "picture": {"shape": "star", "colour": colour}})
            };
            let listed = vec![
                profile(NAME, "admin", "blue"),
                profile(ADULT, "adult", "green"),
                profile(KIDS, "kids", "orange"),
                profile(GUEST, "guest", "purple"),
            ];
            let shown = !state.profiles_hidden.load(Ordering::Relaxed);
            say(request, 200, &json!({"shown": shown, "profiles": if shown { listed } else { Vec::new() }}));
        }
        "/api/v2/pairings" => say(
            request,
            200,
            &json!({"id": "made-up-pairing", "code": "K7MP2Q", "secret": "made-up-secret", "pin": "135246",
                "expiresAt": "2030-01-01T00:00:00Z"}),
        ),
        // Nobody approves it here: asking is enough, unless the test wants it to wait and show its next PIN.
        "/api/v2/pairings/made-up-pairing/claim" if state.link.waits() => {
            say(request, 200, &json!({"approved": false, "pin": "975310"}));
        }
        "/api/v2/pairings/made-up-pairing/claim" => {
            say(request, 200, &json!({"approved": true, "signedIn": signed_in_as(NAME)}));
        }
        // The film carries a token of its own, as a player can't send headers.
        "/api/media/film.mp4" if query_has(&format!("st={STREAM}")) => match film {
            Some(film) => {
                let range = request.headers().iter().find(|h| h.field.equiv("Range")).map(|h| h.value.to_string());
                state.ranges.lock().unwrap().push(range.unwrap_or_default());
                // A smaller size is half of it.
                let film = if query_has("q=low") { &film[..film.len() / 2] } else { film };
                send_film(request, film, state.throttle_ms.load(Ordering::Relaxed));
            }
            None => refuse(request, 404, "There's no film on this test server."),
        },
        _ if !signed_in => refuse(request, 401, "Sign in again."),
        _ if disc::handles(path) => disc::answer(request, path, query, state),
        _ if party::handles(path) => party::answer(request, path, query, state, me),
        _ if roaming::handles(path) => roaming::answer(request, path, query, state),
        _ if remote::handles(path) => remote::answer(request, path, state),
        _ if looks::handles(path) => looks::answer(request, path, query, state),
        _ if account::handles(path) => account::answer(request, path, state, me == NAME),
        _ if sharing::handles(path) => sharing::answer(request, path, state, me),
        _ if views::handles(path) => views::answer(request, path, state),
        _ if search::handles(path) => search::answer(request, path, query, state, me),
        _ if connect::handles(path) => connect::answer(request, path, state),
        "/api/v2/me" => {
            let mut json = account_json(me);
            if me == NAME && state.kept.two_factor.load(Ordering::Relaxed) {
                json["twoFactor"] = json!(true);
            }
            say(request, 200, &json);
        }
        "/api/v2/sessions/switch" => {
            let asked: Value = body(&mut request, state);
            let name = asked["name"].as_str().unwrap_or_default().to_owned();
            let own = matches!(name.as_str(), KIDS | GUEST) || asked["password"] == PASSWORD;
            if account(&name).is_none() || !own {
                return refuse(request, 403, "That password isn't right.");
            }
            // Leaving a kids profile takes the parents' PIN, unless the profile it goes to proves itself with its own
            // password.
            let pin = asked["parentsPin"].as_str();
            if me == KIDS && state.kids_pin.load(Ordering::Relaxed) && pin != Some(PIN) && asked["password"] != PASSWORD
            {
                let problem = json!({"title": "A parent's PIN is needed", "status": 403, "code": "parents_pin",
                    "detail": "Leaving this profile takes the parents' PIN."});
                return reply(request, 403, "application/problem+json", problem.to_string().into_bytes());
            }
            say(request, 201, &signed_in_as(&name));
        }
        "/api/v2/module-routes" if get => module_routes(request),
        "/api/v2/menu" => {
            let asked: Value = body(&mut request, state);
            state.bodies.lock().unwrap().push(("menu".to_owned(), asked.clone()));
            let look = state.look.lock().unwrap().clone();
            match menu(asked["formFactor"].as_str().unwrap_or("desktop"), &look) {
                Some(menu)
                    if state.dock_side.load(Ordering::Relaxed) || state.menu_downloads.load(Ordering::Relaxed) =>
                {
                    let mut menu: Value = serde_json::from_slice(&menu).unwrap_or_default();
                    if state.dock_side.load(Ordering::Relaxed) {
                        dock_to_side(&mut menu["shell"]);
                    }
                    if state.menu_downloads.load(Ordering::Relaxed) {
                        let entry = json!({"id": "downloads", "label": "Downloads", "icon": "download", "kind": "native",
                            "route": "/downloads", "placement": "end", "screen": "downloads"});
                        menu["items"].as_array_mut().into_iter().for_each(|items| items.push(entry.clone()));
                    }
                    reply(request, 200, "application/json", menu.to_string().into_bytes());
                }
                Some(menu) => reply(request, 200, "application/json", menu),
                None => refuse(request, 404, "No such look."),
            }
        }
        "/api/v2/events" => stream(request, state),
        // An account kept on its device can't be signed out of without the parents' PIN.
        "/api/v2/sessions/current" if *request.method() == Method::Delete => {
            if me == KIDS && state.kids_pin.load(Ordering::Relaxed) {
                let problem = json!({"title": "A parent's PIN is needed", "status": 403, "code": "parents_pin",
                    "detail": "Leaving this profile takes the parents' PIN."});
                return reply(request, 403, "application/problem+json", problem.to_string().into_bytes());
            }
            reply(request, 204, "", Vec::new());
        }
        "/api/v2/me/limits" if matches!(request.method(), Method::Get) => say(request, 200, &my_limits(state, me)),
        // What an account is limited to: whether it is kept on its device, which the kids profile is once a parents'
        // PIN is set (a test can make that answer out of date), and whether downloads are off for it.
        _ if path.starts_with("/api/v2/accounts/") && path.ends_with("/limits") => {
            let kept =
                me == KIDS && state.kids_pin.load(Ordering::Relaxed) && !state.limits_stale.load(Ordering::Relaxed);
            let mut off: Vec<&str> = Vec::new();
            if state.downloads_off.load(Ordering::Relaxed) {
                off.push("downloads");
            }
            if state.games_off.load(Ordering::Relaxed) {
                off.push("games");
            }
            say(request, 200, &json!({"keptOnDevice": kept, "off": off}));
        }
        "/api/v2/screens/home" | "/api/v2/screens/detail" | "/api/v2/screens/library" => {
            let asked: Value = body(&mut request, state);
            let screen = path.rsplit('/').next().unwrap_or_default();
            state.bodies.lock().unwrap().push((screen.to_owned(), asked.clone()));
            let about =
                asked["params"][if screen == "detail" { "item" } else { "library" }].as_str().unwrap_or_default();
            let form = asked["formFactor"].as_str().unwrap_or_default();
            // A page is drawn in the frame when it says which look it was made for.
            let framed = |mut page: Value| {
                let look = state.look.lock().unwrap().clone();
                page["layout"]["shell"] = shell(&look, form).unwrap_or_default();
                if state.dock_side.load(Ordering::Relaxed) {
                    dock_to_side(&mut page["layout"]["shell"]);
                }
                if screen == "home"
                    && let Some(view) = state.view_in_page.lock().unwrap().clone()
                    && page["root"]["children"].is_array()
                {
                    page["root"]["children"] = json!([{"type": "NativeView", "id": "own-view",
                        "props": {"view": view, "library": "1"}}]);
                }
                if state.dock.load(Ordering::Relaxed) {
                    let button = |id: &str, label: &str, order: u32| {
                        json!({"type": "Button", "id": id, "props": {"label": label, "icon": "settings"},
                            "action": {"type": "native", "to": id}, "focus": {"order": order, "group": "dock"}})
                    };
                    // A television's Home has a Dock of its own, which holds the key legend: the buttons go in it.
                    let buttons = [button("settings", "Settings", 900), button("look", "Look", 901)];
                    page["root"]["children"].as_array_mut().into_iter().for_each(|children| {
                        match children.iter_mut().find(|node| node["type"] == "Dock") {
                            Some(dock) => {
                                let held = dock["children"].as_array_mut().map(|held| held.extend(buttons.clone()));
                                if held.is_none() {
                                    dock["children"] = json!(buttons);
                                }
                            }
                            None => children.push(json!({"type": "Dock", "id": "dock",
                                "props": {"title": "Options", "placement": "bottom"},
                                "children": buttons})),
                        }
                    });
                }
                page
            };
            // What a person arranged replaces what everyone starts from.
            let own = (screen == "home")
                .then(|| {
                    let kept = state.arranged.lock().unwrap();
                    let key = |who: &str| (who.to_owned(), screen.to_owned());
                    kept.get(&key(me)).or_else(|| kept.get(&key(""))).cloned()
                })
                .flatten();
            match page_for(screen, form, about, own.as_ref()) {
                Some(mut page) => {
                    if screen == "library" {
                        page["page"]["tv"] = json!(*state.tv_level.lock().unwrap());
                    }
                    reply(request, 200, "application/json", framed(page).to_string().into_bytes());
                }
                None => refuse(request, 404, "That isn't here. Go back and try something else."),
            }
        }
        _ if path.starts_with("/api/v2/screens/") && path.ends_with("/personal") => {
            let screen = path.trim_start_matches("/api/v2/screens/").trim_end_matches("/personal").to_owned();
            let for_everyone = match query {
                "for=me" => false,
                "for=everyone" => true,
                _ => return refuse(request, 422, "Say for=me or for=everyone."),
            };
            if state.arranging_fails.load(Ordering::Relaxed) {
                return refuse(request, 503, "The server is busy. Try again in a moment.");
            }
            if for_everyone && !account(me).is_some_and(|(_, admin)| admin) {
                return refuse(request, 403, "Only an administrator can arrange a page for everyone.");
            }
            let key = (if for_everyone { String::new() } else { me.to_owned() }, screen);
            match request.method() {
                Method::Get => {
                    let kept = state.arranged.lock().unwrap().get(&key).cloned().unwrap_or_default();
                    say(request, 200, &serde_json::to_value(kept).unwrap_or_default());
                }
                Method::Put => {
                    let asked: Value = body(&mut request, state);
                    let Ok(personal) = serde_json::from_value::<Personal>(asked["personal"].clone()) else {
                        return refuse(request, 422, "That isn't an arrangement.");
                    };
                    if let Some(issue) = witty_screens::validate_personal(&personal).first() {
                        return refuse(request, 422, &issue.message);
                    }
                    state.arranged.lock().unwrap().insert(key, personal);
                    state.send(if for_everyone { "server" } else { "me" });
                    reply(request, 204, "", Vec::new());
                }
                Method::Delete => {
                    state.arranged.lock().unwrap().remove(&key);
                    state.send(if for_everyone { "server" } else { "me" });
                    reply(request, 204, "", Vec::new());
                }
                _ => refuse(request, 405, "Not that."),
            }
        }
        "/api/v2/modules/guide/settings" => {
            let server = query_has("scope=server");
            if server && !account(me).is_some_and(|(_, admin)| admin) {
                return refuse(request, 403, "Only an administrator sees those.");
            }
            match request.method() {
                Method::Get => say(request, 200, &settings_half(state, me, server)),
                Method::Put => {
                    let asked = body(&mut request, state);
                    let Some(values) = asked["values"].as_object() else {
                        return refuse(request, 422, "Say the values.");
                    };
                    let page: witty_screens::SettingsPage = serde_json::from_value(settings_page()).unwrap_or_default();
                    let rows: Vec<_> = page.groups.iter().flat_map(|group| group.rows.iter()).collect();
                    let scope = if server { "server" } else { "profile" };
                    for (key, value) in values {
                        let Some(row) = rows.iter().find(|row| &row.key == key && row.scope == scope) else {
                            return refuse(request, 422, "That isn't a setting.");
                        };
                        if !value.is_null() {
                            if let Err(problem) = witty_screens::check_setting(row, value) {
                                return refuse(request, 422, &problem);
                            }
                        }
                    }
                    let who = if server { String::new() } else { me.to_owned() };
                    for (key, value) in values {
                        let mut kept = state.settings.lock().unwrap();
                        match value.is_null() {
                            true => kept.remove(&(who.clone(), key.clone())),
                            false => kept.insert((who.clone(), key.clone()), value.clone()),
                        };
                    }
                    say(request, 200, &settings_half(state, me, server));
                }
                _ => refuse(request, 405, "Not that."),
            }
        }
        // A button's command: the server knows its ops, a module's as `<module>:<op>`. These are made up.
        _ if path.starts_with("/api/v2/commands/") => {
            if !matches!(request.method(), Method::Post) {
                return refuse(request, 405, "Not that.");
            }
            let asked = body(&mut request, state);
            if asked["screen"].as_str().is_none_or(str::is_empty) {
                return refuse(request, 422, "Say which page the button was on.");
            }
            // A module's colon comes as the client wrote it, percent-encoded.
            match path["/api/v2/commands/".len()..].replace("%3A", ":").as_str() {
                "quiet" => reply(request, 204, "", Vec::new()),
                "refresh" => say(request, 200, &json!({"refresh": true, "message": "Done.", "tone": "success"})),
                "fields" => say(request, 200, &json!({"errors": {"name": "Give it a name."}})),
                "refuse" => {
                    let problem = json!({"title": "It can't be done", "status": 422, "code": "made-up",
                        "detail": "Give it a name.", "field": "/params/name"});
                    reply(request, 422, "application/problem+json", problem.to_string().into_bytes());
                }
                "ask" if asked["params"]["confirm"] != json!(true) => refuse(request, 422, "Ask first."),
                "ask" => say(request, 200, &json!({"message": "Asked and done.", "tone": "info"})),
                // The queue's own commands: a title goes next, or last, and the queue's stream says so.
                op @ ("queue.next" | "queue.add") => {
                    let item = asked["item"].as_str().unwrap_or_default();
                    let added =
                        state.queues.lock().unwrap().add_title(token.unwrap_or(TOKEN), me, item, op == "queue.next");
                    match added {
                        Some(version) => {
                            state.send_with("queue", &version.to_string());
                            let words = if op == "queue.next" { "Plays next" } else { "Added to the queue" };
                            say(request, 200, &json!({"message": words, "tone": "success"}));
                        }
                        None => refuse(request, 404, "There is no such title."),
                    }
                }
                "guide:greet" => say(request, 200, &json!({"message": "Hello from the guide module.", "tone": "info"})),
                "later" => {
                    let problem = json!({"title": "Not yet", "status": 501, "code": "planned"});
                    reply(request, 501, "application/problem+json", problem.to_string().into_bytes());
                }
                "admin" if !account(me).is_some_and(|(_, admin)| admin) => {
                    refuse(request, 403, "Only an administrator can do that.");
                }
                "admin" => reply(request, 204, "", Vec::new()),
                _ => refuse(request, 404, "This server doesn't know that command."),
            }
        }
        "/api/v2/fs" => {
            if !account(me).is_some_and(|(_, admin)| admin) {
                return refuse(request, 403, "Only an administrator can look at the server's folders.");
            }
            let asked = query.strip_prefix("path=").unwrap_or_default().replace("%2F", "/").replace("%20", " ");
            match folder(&asked) {
                Ok(listing) => say(request, 200, &listing),
                Err((status, words)) => refuse(request, status, words),
            }
        }
        _ if get && path.contains("/pages/home/sections/") => match section(path) {
            Some(items) => say(request, 200, &items),
            None => refuse(request, 404, "Not found."),
        },
        // The visualizer module's files: a made-up pack of two small effects, in the module's own data format.
        _ if get && path.starts_with("/api/v2/modules/wittyvisualizer/files/") => {
            match visualizer_file(&path["/api/v2/modules/wittyvisualizer/files/".len()..]) {
                Some(text) => reply(request, 200, "text/plain; charset=utf-8", text.as_bytes().to_vec()),
                None => refuse(request, 404, "Not a file of that module."),
            }
        }
        _ if path.starts_with("/api/v2/offline/") => {
            offline(request, path, film, state);
        }
        _ if path == "/api/v2/queue" || path == "/api/v2/queues" || path.starts_with("/api/v2/queue/") => {
            let method = request.method().as_str().to_owned();
            let asked = if matches!(method.as_str(), "PUT" | "POST" | "PATCH") {
                body(&mut request, state)
            } else {
                Value::Null
            };
            let session = token.unwrap_or(TOKEN);
            let answered =
                state.queues.lock().unwrap().answer((session, me), &method, &path["/api/v2".len()..], query, &asked);
            let Some(mut answer) = answered else { return refuse(request, 404, "Not found.") };
            if let Some(version) = answer.changed {
                state.send_with("queue", &version.to_string());
            }
            // Going to another entry answers with the way to play it, as playing any title does.
            if let Some(item) = answer.body.as_object_mut().and_then(|body| body.remove("play")) {
                answer.body["playback"] =
                    playback(state, (session, me), item.as_str().unwrap_or_default(), &Value::Null);
            }
            say(request, answer.status, &answer.body)
        }
        _ if get && path.starts_with("/api/v2/items/") && !path["/api/v2/items/".len()..].contains('/') => {
            let id = &path["/api/v2/items/".len()..];
            let made = queue::title(id).map(|made| (made.name, made.kind));
            // A made-up song of the downloads' tests has no entry in the queue's titles.
            match made.or_else(|| id.starts_with("song").then(|| ("Song 1".to_owned(), "track"))) {
                Some((name, kind)) => say(
                    request,
                    200,
                    &json!({"id": id, "libraryId": "1", "kind": kind, "title": name, "runtimeMs": 20_000,
                        "addedAt": "2026-01-01T00:00:00Z", "progress": {"positionMs": 5_000, "watched": false}}),
                ),
                None => refuse(request, 404, "Not found."),
            }
        }
        _ if get && path.starts_with("/api/v2/pictures/") => {
            reply(request, 200, "image/png", pattern(path, 160, 160));
        }
        _ if path.starts_with("/api/v2/items/") && path.ends_with("/playback") => {
            let item = &path["/api/v2/items/".len()..path.len() - "/playback".len()];
            let asked = body(&mut request, state);
            say(request, 200, &playback(state, (token.unwrap_or(TOKEN), me), item, &asked))
        }
        _ if path.starts_with("/api/v2/items/") && path.ends_with("/progress") => {
            // What a device says it got to, kept for tests to look at.
            let _ = body(&mut request, state);
            reply(request, 204, "", Vec::new());
        }
        _ if path.starts_with("/api/v2/playbacks/") => reply(request, 204, "", Vec::new()),
        _ if get && (path.starts_with("/api/items/") || path.starts_with("/api/channels/")) => {
            let picture = pattern(path, 480, if path.ends_with("poster") { 720 } else { 270 });
            reply(request, 200, "image/png", picture);
        }
        // Errors the app sends to the server's log (reportClientErrors), for any signed-in account.
        "/api/v2/logs/client" if *request.method() == Method::Post => {
            let _ = body(&mut request, state);
            if signed_in { reply(request, 204, "", Vec::new()) } else { refuse(request, 401, "Sign in first.") }
        }
        _ => refuse(request, 404, "Not found."),
    }
}

/// The items of a row that came without them: the ones of another row, under names of their own.
/// A file of the made-up visualizer pack.
pub fn visualizer_file(name: &str) -> Option<&'static str> {
    macro_rules! pack {
        ($($name:literal),*) => {
            match name {
                $($name => Some(include_str!(concat!("../../witty-visualizer/tests/pack/", $name))),)*
                _ => None,
            }
        };
    }
    pack!(
        "effects.json",
        "lib.wgsl",
        "entry.wgsl",
        "transitions.json",
        "palettes.json",
        "effects/pulse.wgsl",
        "effects/trail.wgsl"
    )
}

fn section(path: &str) -> Option<Value> {
    let name = path.strip_suffix("/items")?.rsplit('/').next()?;
    let page = home("tv", None)?;
    let row = page["root"]["children"].as_array()?.iter().find(|row| row["id"] == "foryou")?;
    let mut items = row["children"].clone();
    for (at, item) in items.as_array_mut()?.iter_mut().enumerate() {
        item["id"] = json!(format!("{name}:{at}"));
        item.as_object_mut()?.remove("focus");
    }
    let mut props = row["props"].clone();
    props["title"] = json!(format!("More of {name}"));
    Some(json!({"version": page["version"], "section": name, "items": items, "props": props}))
}

/// Reads in pieces of 16 KiB, with a wait before each when asked.
struct Slow {
    data: Cursor<Vec<u8>>,
    wait: Duration,
}

impl Read for Slow {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let room = out.len().min(16 * 1024);
        if !self.wait.is_zero() {
            std::thread::sleep(self.wait);
        }
        self.data.read(&mut out[..room])
    }
}

fn send_film(request: Request, film: &[u8], throttle_ms: u64) {
    let asked = request.headers().iter().find(|h| h.field.equiv("Range")).and_then(|h| {
        let (start, end) = h.value.as_str().strip_prefix("bytes=")?.split_once('-')?;
        let end = end.parse().unwrap_or(film.len() - 1).min(film.len() - 1);
        Some((start.parse::<usize>().ok()?, end))
    });
    let mut headers = vec![header("Content-Type", "video/mp4"), header("Accept-Ranges", "bytes")];
    let (status, part) = match asked {
        Some((start, end)) if start <= end => {
            headers.push(header("Content-Range", &format!("bytes {start}-{end}/{}", film.len())));
            (206, &film[start..=end])
        }
        Some((start, _)) if start == film.len() => {
            headers.push(header("Content-Range", &format!("bytes */{}", film.len())));
            (416, &film[..0])
        }
        Some(_) => (416, &film[..0]),
        None => (200, film),
    };
    let body = Slow { data: Cursor::new(part.to_vec()), wait: Duration::from_millis(throttle_ms) };
    let response = Response::new(StatusCode(status), headers, body, Some(part.len()), None)
        // Never in chunks: players want to know the length.
        .with_chunked_threshold(usize::MAX);
    let _ = request.respond(response);
}

/// The calls for keeping titles on a device, and what a profile may do: `getOfflineSizes`, `keepOffline`,
/// `getOfflineFile` and `renewOffline`.
fn offline(mut request: Request, path: &str, film: Option<&[u8]>, state: &State) {
    if state.downloads_off.load(Ordering::Relaxed) {
        let problem = json!({"title": "Downloads are off", "status": 403, "code": "feature-off",
            "detail": "Downloads are turned off for this profile."});
        return reply(request, 403, "application/problem+json", problem.to_string().into_bytes());
    }
    let length = film.map_or(0, <[u8]>::len) as u64;
    let secs = state.licence_secs.load(Ordering::Relaxed);
    let ends = (secs > 0).then(|| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
        rfc3339(now + secs)
    });
    if path == "/api/v2/offline/renew" {
        let asked = body(&mut request, state);
        let taken = state.taken_back.lock().unwrap().clone();
        let items: Vec<Value> = asked["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|id| {
                let revoked = taken.iter().any(|taken| taken == id);
                json!({"itemId": id, "licenceEndsAt": if revoked { None } else { ends.clone() }, "revoked": revoked})
            })
            .collect();
        return say(request, 200, &json!({"items": items}));
    }
    let Some(rest) = path.strip_prefix("/api/v2/offline/items/") else {
        return refuse(request, 404, "Not found.");
    };
    // A copy's own file: `{item}/copies/{quality}`.
    if let Some((_, quality)) = rest.split_once("/copies/") {
        let Some(film) = film else { return refuse(request, 404, "There's no film on this test server.") };
        let film = if quality == "low" { &film[..film.len() / 2] } else { film };
        let range = request.headers().iter().find(|h| h.field.equiv("Range")).map(|h| h.value.to_string());
        state.ranges.lock().unwrap().push(range.unwrap_or_default());
        return send_film(request, film, state.throttle_ms.load(Ordering::Relaxed));
    }
    let id = rest;
    match *request.method() {
        Method::Get => {
            let size = |label: &str, quality: &str, bytes: u64| json!({"quality": quality, "label": label, "bytes": bytes, "ready": true});
            say(
                request,
                200,
                &json!({"sizes": [size("Original", "original", length), size("Smaller", "low", length / 2)]}),
            );
        }
        Method::Post => {
            let asked = body(&mut request, state);
            let quality = asked["quality"].as_str().unwrap_or("original").to_owned();
            match state.making.load(Ordering::Relaxed) {
                1 => say(request, 200, &json!({"state": "making", "progress": 0.4})),
                2 => say(request, 200, &json!({"state": "queued", "position": 2})),
                _ => {
                    let bytes = if quality == "low" { length / 2 } else { length };
                    say(
                        request,
                        200,
                        &json!({"state": "ready", "url": format!("/api/v2/offline/items/{id}/copies/{quality}"),
                            "bytes": bytes, "licenceEndsAt": ends}),
                    );
                }
            }
        }
        _ => refuse(request, 405, "Not that."),
    }
}

/// `2030-01-01T00:00:00Z` for seconds since 1970.
fn rfc3339(secs: u64) -> String {
    let (days, rest) = ((secs / 86_400) as i64, secs % 86_400);
    // The civil date from the day number.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let of_era = z - era * 146_097;
    let year_of_era = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_part = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month_part + 2) / 5 + 1;
    let month = if month_part < 10 { month_part + 3 } else { month_part - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// A picture unlike the next one: two colours made from the address, in stripes.
fn pattern(path: &str, width: u32, height: u32) -> Vec<u8> {
    let seed = path.bytes().fold(7_u32, |seed, byte| seed.wrapping_mul(31).wrapping_add(byte.into()));
    let part = |shift: u32, low: u8| low + ((seed >> shift) as u8) / 2;
    let colors = [[part(0, 40), part(8, 40), part(16, 60)], [part(16, 100), part(4, 80), part(12, 90)]];
    let mut pixels = Vec::with_capacity((width * height * 3) as usize);
    for y in 0..height {
        for x in 0..width {
            pixels.extend_from_slice(&colors[((x + y) / 60 % 2) as usize]);
        }
    }
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().expect("writing to memory");
    writer.write_image_data(&pixels).expect("writing to memory");
    writer.finish().expect("writing to memory");
    out
}

/// Made-up routes of made-up pages, with a tag so that a second asking is answered 304.
fn module_routes(request: Request) {
    const TAG: &str = "\"routes-1\"";
    if request.headers().iter().any(|header| header.field.equiv("If-None-Match") && header.value.as_str() == TAG) {
        return reply(request, 304, "", Vec::new());
    }
    let body = json!({"modules": [{"id": "wittytv", "routes": [
        {"pattern": "/sample/live", "page": "wittytv", "params": {"item": "?find"}},
        {"pattern": "/sample/live/tune/{key}", "page": "sample-tune", "params": {"key": "{key}", "from": "?from", "to": "?to"}},
    ]}]});
    let header = |name: &str, value: &str| Header::from_bytes(name.as_bytes(), value.as_bytes()).unwrap();
    let response = Response::from_string(body.to_string())
        .with_header(header("Content-Type", "application/json"))
        .with_header(header("ETag", TAG));
    let _ = request.respond(response);
}
