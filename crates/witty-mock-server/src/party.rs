//! The made-up server's watch parties. A room keeps itself the way the real one does (commands move it, it is told to
//! everyone in it, a seat is lost and won), with a clock that is this machine's. A test fills the other seats.

use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use tiny_http::{Method, Request};

use crate::remote::{Stream, event, stream};
use crate::{Mock, State, body, reply, say};

const BASE: &str = "/api/v2/syncplay";
/// The code of the first room, and the secret of every link.
pub const CODE: &str = "ABC234";
pub const SECRET: &str = "made-up-party-secret";

struct Member {
    id: String,
    user: String,
    name: String,
    state: &'static str,
    heard: Vec<Stream>,
}

struct Room {
    id: String,
    code: String,
    name: String,
    everyone: bool,
    wait: bool,
    host: String,
    members: Vec<Member>,
    /// The accounts that are invited.
    invited: Vec<String>,
    linked: bool,
    queue: Vec<String>,
    index: usize,
    position: f64,
    at: i64,
    paused: bool,
    rate: f64,
    rev: i64,
    seq: i64,
}

#[derive(Default)]
pub struct Kept {
    rooms: Mutex<Vec<Room>>,
    /// Watch parties are off, on the server or for this profile.
    off: Mutex<(bool, bool)>,
    asked: Mutex<Vec<Value>>,
    made: Mutex<usize>,
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(0))
}

impl Room {
    fn place(&self) -> f64 {
        if self.paused {
            self.position
        } else {
            self.position + ((now() - self.at) as f64 / 1000.0).max(0.0) * self.rate
        }
    }

    fn seen_by(&self, seat: &str) -> Value {
        let members: Vec<Value> = self
            .members
            .iter()
            .map(|one| {
                json!({"id": one.id, "userId": one.user, "name": one.name, "host": one.id == self.host,
                    "you": one.id == seat, "state": one.state, "rttMs": 4})
            })
            .collect();
        json!({"id": self.id, "code": self.code, "name": self.name,
            "policy": if self.everyone { "everyone" } else { "host" }, "waitForAll": self.wait, "hostId": self.host,
            "you": seat, "canControl": self.everyone || self.host == seat, "blocked": false, "timeUp": false,
            "members": members, "queue": self.queue, "serverTimeMs": now(), "leadMs": 0,
            "state": {"rev": self.rev, "seq": self.seq, "itemId": self.queue.get(self.index), "index": self.index,
                "positionSec": self.position, "atMs": self.at, "paused": self.paused, "waiting": false,
                "rate": self.rate}})
    }

    /// Something changed: everyone in it is told.
    fn tell(&mut self) {
        self.rev += 1;
        let said: Vec<String> =
            self.members.iter().map(|one| event("room", &self.seen_by(&one.id))).collect();
        for (member, said) in self.members.iter_mut().zip(said) {
            member.heard.retain(|stream| stream.send(Some(said.clone())).is_ok());
        }
    }

    fn close(member: &Member, reason: &str) {
        for stream in &member.heard {
            let _ = stream.send(Some(event("closed", &json!({"reason": reason}))));
            let _ = stream.send(None);
        }
    }

    /// Takes a seat away. The next one there is the host when the host left.
    fn remove(&mut self, seat: &str, reason: Option<&str>) {
        let Some(at) = self.members.iter().position(|one| one.id == seat) else { return };
        let gone = self.members.remove(at);
        if let Some(reason) = reason {
            Self::close(&gone, reason);
        }
        if self.host == seat
            && let Some(next) = self.members.first()
        {
            self.host.clone_from(&next.id);
        }
        self.tell();
    }

    fn command(&mut self, command: &Value) -> Result<(), (u16, &'static str, &'static str)> {
        let index = command["index"].as_u64().and_then(|at| usize::try_from(at).ok());
        if command["ifSeq"].as_i64().is_some_and(|seq| seq != self.seq) {
            return Err((409, "stale", "Someone else changed the watch party first."));
        }
        let place = self.place();
        let (mut to, mut position) = (self.index, place);
        match command["type"].as_str().unwrap_or_default() {
            "play" => self.paused = false,
            "pause" => self.paused = true,
            "seek" => position = command["positionSec"].as_f64().unwrap_or(0.0),
            "rate" => self.rate = command["rate"].as_f64().unwrap_or(1.0),
            "next" if self.index + 1 < self.queue.len() => (to, position) = (self.index + 1, 0.0),
            "previous" => (to, position) = (self.index.saturating_sub(1), 0.0),
            "select" if index.is_some_and(|at| at < self.queue.len()) => {
                (to, position) = (index.unwrap_or_default(), 0.0);
            }
            "next" | "select" => return Err((409, "end_of_queue", "There's nothing more in the queue.")),
            "queue" => {
                let before = self.queue.get(self.index).cloned();
                self.queue = words(&command["queue"]);
                to = index.unwrap_or(0).min(self.queue.len().saturating_sub(1));
                if self.queue.get(to) != before.as_ref() {
                    position = 0.0;
                }
            }
            _ => return Err((400, "bad_request", "There is no such command.")),
        }
        (self.index, self.position, self.at) = (to, position, now());
        self.seq += 1;
        Ok(())
    }
}

fn words(list: &Value) -> Vec<String> {
    list.as_array().into_iter().flatten().filter_map(|one| one.as_str().map(str::to_owned)).collect()
}

pub fn handles(path: &str) -> bool {
    path.starts_with(BASE)
}

fn refuse(request: Request, (status, code, words): (u16, &str, &str)) {
    let problem = json!({"title": words, "status": status, "code": code, "detail": words});
    reply(request, status, "application/problem+json", problem.to_string().into_bytes());
}

const NO_ROOM: (u16, &str, &str) = (404, "no_room", "There's no such watch party.");
const NOT_HOST: (u16, &str, &str) = (403, "not_host", "Only the host can do that.");

pub fn answer(mut request: Request, path: &str, query: &str, state: &State, me: &str) {
    let kept = &state.party;
    let rest: Vec<&str> = path.strip_prefix(BASE).unwrap_or_default().split('/').skip(1).collect();
    let method = request.method().clone();
    let given = if matches!(method, Method::Post | Method::Patch) { body(&mut request, state) } else { Value::Null };
    let (server_off, profile_off) = *kept.off.lock().unwrap();
    let mut rooms = kept.rooms.lock().unwrap();
    let user = format!("account-{me}");
    if rest.is_empty() {
        let listed: Vec<Value> = rooms
            .iter()
            .filter_map(|room| {
                let seat = room.members.iter().find(|one| one.user == user).map(|one| one.id.clone());
                let invited = room.invited.contains(&user);
                let host = room.members.iter().find(|one| one.id == room.host).map_or("", |one| &one.name);
                (seat.is_some() || invited).then(|| {
                    json!({"id": room.id, "name": room.name, "hostName": host, "members": room.members.len(),
                        "memberId": seat, "invited": invited})
                })
            })
            .collect();
        let may = !server_off && !profile_off;
        let limits = json!({"rooms": 32, "roomsPerAccount": 2, "members": 16, "queue": 200, "invites": 32,
            "inviteSec": 900, "codeLength": CODE.len(), "commandEveryMs": 250, "commandBurst": 12, "pingEverySec": 5,
            "awaySec": 15, "seatGraceSec": 120, "waitTimeoutSec": 15, "emptyCloseSec": 120, "minLeadMs": 0,
            "maxLeadMs": 3000, "driftStillSec": 0.12, "driftSettledSec": 0.04, "driftSeekSec": 3.0,
            "driftRate": 0.03});
        let info = json!({"enabled": !server_off, "canStart": may, "canJoin": may, "limits": limits, "rooms": listed,
            "serverTimeMs": now()});
        return say(request, 200, &info);
    }
    if server_off || profile_off {
        return refuse(request, (403, "disabled", "Watch parties are turned off on this server."));
    }
    if method != Method::Get && !matches!(rest.as_slice(), ["rooms", _, "ping" | "report"]) {
        kept.asked.lock().unwrap().push(json!({"path": rest.join("/"), "body": given}));
    }
    let seat = || {
        let mut made = kept.made.lock().unwrap();
        *made += 1;
        format!("seat-{made}")
    };
    let member =
        |id: String| Member { id, user: user.clone(), name: me.to_owned(), state: "ready", heard: Vec::new() };
    match rest.as_slice() {
        ["rooms"] if method == Method::Post => {
            let you = seat();
            let name = given["name"].as_str().map_or_else(|| format!("{me}'s watch party"), str::to_owned);
            let id = format!("room-{}", rooms.len() + 1);
            let code = if rooms.is_empty() { CODE.to_owned() } else { format!("XYZ{:03}", rooms.len() + 1) };
            let room = Room {
                code,
                name,
                everyone: given["policy"] != "host",
                wait: given["waitForAll"] != false,
                host: you.clone(),
                members: vec![member(you.clone())],
                invited: Vec::new(),
                linked: false,
                queue: words(&given["items"]),
                index: given["index"].as_u64().and_then(|at| usize::try_from(at).ok()).unwrap_or(0),
                position: given["positionSec"].as_f64().unwrap_or(0.0),
                at: now(),
                paused: false,
                rate: 1.0,
                rev: 1,
                seq: 1,
                id,
            };
            let seen = room.seen_by(&you);
            rooms.push(room);
            say(request, 200, &seen);
        }
        ["join"] => {
            let code = given["code"].as_str().map(str::to_uppercase);
            let found = rooms.iter_mut().find(|room| {
                code.as_ref() == Some(&room.code)
                    || room.linked && given["invite"] == SECRET
                    || given["roomId"] == room.id.as_str()
                        && (room.invited.contains(&user) || room.members.iter().any(|one| one.user == user))
            });
            let Some(room) = found else { return refuse(request, NO_ROOM) };
            let there = room.members.iter().find(|one| one.user == user).map(|one| one.id.clone());
            let you = there.unwrap_or_else(|| {
                let you = seat();
                room.members.push(member(you.clone()));
                you
            });
            room.invited.retain(|one| *one != user);
            room.tell();
            say(request, 200, &room.seen_by(&you));
        }
        ["rooms", id, rest @ ..] => {
            let Some(at) = rooms.iter().position(|room| room.id == *id) else { return refuse(request, NO_ROOM) };
            let room = &mut rooms[at];
            let asked = query.split('&').find_map(|part| part.strip_prefix("member=")).map(str::to_owned);
            let you = given["member"].as_str().map(str::to_owned).or(asked).unwrap_or_default();
            if !room.members.iter().any(|one| one.id == you && one.user == user) {
                return refuse(request, NO_ROOM);
            }
            let hosts = room.host == you;
            let done = |request: Request| reply(request, 204, "application/json", Vec::new());
            match rest {
                [] if method == Method::Patch && hosts => {
                    if let Some(name) = given["name"].as_str() {
                        name.clone_into(&mut room.name);
                    }
                    if let Some(policy) = given["policy"].as_str() {
                        room.everyone = policy == "everyone";
                    }
                    if let Some(wait) = given["waitForAll"].as_bool() {
                        room.wait = wait;
                    }
                    room.tell();
                    say(request, 200, &room.seen_by(&you));
                }
                [] if method == Method::Delete && hosts => {
                    for member in &room.members {
                        Room::close(member, "ended");
                    }
                    rooms.remove(at);
                    done(request);
                }
                [] if method == Method::Get => say(request, 200, &room.seen_by(&you)),
                ["events"] => {
                    let first = event("room", &room.seen_by(&you));
                    let heard = stream(request, first);
                    if let Some(member) = room.members.iter_mut().find(|one| one.id == you) {
                        member.heard.push(heard);
                    }
                }
                ["commands"] if room.everyone || hosts => match room.command(&given) {
                    Ok(()) => {
                        room.tell();
                        say(request, 200, &room.seen_by(&you));
                    }
                    Err(why) => refuse(request, why),
                },
                ["commands"] => refuse(request, (403, "host_only", "Only the host controls this watch party.")),
                ["report"] => {
                    if let Some(member) = room.members.iter_mut().find(|one| one.id == you) {
                        member.state = if given["state"] == "ready" { "ready" } else { "buffering" };
                    }
                    done(request);
                }
                ["ping"] => {
                    let now = now();
                    say(request, 200, &json!({"t0": given["t0"], "t1": now, "t2": now}));
                }
                ["leave"] => {
                    room.remove(&you, None);
                    if room.members.is_empty() {
                        rooms.remove(at);
                    }
                    done(request);
                }
                ["invites"] if hosts => {
                    room.linked = true;
                    room.invited.extend(words(&given["accounts"]));
                    say(request, 200, &json!({"secret": SECRET, "expiresAtMs": now() + 900_000}));
                }
                ["host"] if hosts => {
                    room.host = given["to"].as_str().unwrap_or_default().to_owned();
                    room.tell();
                    done(request);
                }
                ["kick"] if hosts => {
                    room.remove(given["whom"].as_str().unwrap_or_default(), Some("removed"));
                    done(request);
                }
                _ => refuse(request, NOT_HOST),
            }
        }
        _ => refuse(request, NO_ROOM),
    }
}

impl Mock {
    /// Turns watch parties off or on: on the server, and for the profile that is signed in.
    pub fn party_allows(&self, server: bool, profile: bool) {
        *self.state.party.off.lock().unwrap() = (!server, !profile);
        self.send("server");
    }

    /// Makes up a room of someone else's with these titles, and says its id. `invited` is a profile that is asked to it,
    /// who is told.
    pub fn party_room(&self, host: &str, name: &str, titles: &[&str], invited: Option<&str>) -> String {
        let mut rooms = self.state.party.rooms.lock().unwrap();
        let id = format!("room-{}", rooms.len() + 1);
        let user = format!("account-{host}");
        let member = Member { id: "host".into(), user, name: host.into(), state: "ready", heard: Vec::new() };
        rooms.push(Room {
            id: id.clone(),
            code: CODE.into(),
            name: name.into(),
            everyone: true,
            wait: true,
            host: member.id.clone(),
            members: vec![member],
            invited: invited.map(|who| format!("account-{who}")).into_iter().collect(),
            linked: true,
            queue: titles.iter().map(|title| (*title).to_owned()).collect(),
            index: 0,
            position: 0.0,
            at: now(),
            paused: true,
            rate: 1.0,
            rev: 1,
            seq: 1,
        });
        drop(rooms);
        self.send("syncplay");
        id
    }

    /// Someone else comes into the room.
    pub fn party_joins(&self, room: &str, who: &str) {
        let mut rooms = self.state.party.rooms.lock().unwrap();
        if let Some(room) = rooms.iter_mut().find(|one| one.id == room) {
            let user = format!("account-{who}");
            room.members.push(Member { id: who.into(), user, name: who.into(), state: "ready", heard: Vec::new() });
            room.tell();
        }
    }

    /// Someone else leaves the room, by their seat (`host` for who [`Mock::party_room`] put there).
    pub fn party_leaves(&self, room: &str, seat: &str) {
        let mut rooms = self.state.party.rooms.lock().unwrap();
        if let Some(room) = rooms.iter_mut().find(|one| one.id == room) {
            room.remove(seat, None);
        }
    }

    /// Someone else in the room asks this of it, as a member of it would.
    pub fn party_command(&self, room: &str, command: &Value) {
        let mut rooms = self.state.party.rooms.lock().unwrap();
        if let Some(room) = rooms.iter_mut().find(|one| one.id == room)
            && room.command(command).is_ok()
        {
            room.tell();
        }
    }

    /// The room as its host sees it.
    pub fn party_seen(&self, room: &str) -> Value {
        let rooms = self.state.party.rooms.lock().unwrap();
        rooms.iter().find(|one| one.id == room).map_or(Value::Null, |room| room.seen_by(&room.host))
    }

    /// The seats of the app are taken away, for this reason.
    pub fn party_removes(&self, who: &str, reason: &str) {
        let user = format!("account-{who}");
        for room in self.state.party.rooms.lock().unwrap().iter_mut() {
            let seats: Vec<String> =
                room.members.iter().filter(|one| one.user == user).map(|one| one.id.clone()).collect();
            for seat in seats {
                room.remove(&seat, Some(reason));
            }
        }
    }

    /// What was asked of the parties, but for pings and reports: each with its `path` and its `body`.
    pub fn party_asked(&self) -> Vec<Value> {
        self.state.party.asked.lock().unwrap().clone()
    }
}
