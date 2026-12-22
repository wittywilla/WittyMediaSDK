// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A place that is open in the app: a page of the module's, drawn by the server on a server and here by
//! the app, or one of its views. Everything a page can do is answered here: links, commands, forms,
//! uploads, filters, the rest of its lists and a control that is kept as it is changed.

use crate::{
    act,
    core::{App, Core, clock, locked},
    draw::{Drawing, Drawn, Guided, Look, Moved, Picked, Seen},
    event::Note,
    play::Play,
    visit::{Held, Refresh, Shows, Visit, What},
};
use serde::Serialize;
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};
use tokio::runtime::Handle;
use witty_api::Problem;
use witty_screens::{
    Action, Answer, Document, GuideMove, Menu, PropsExt,
    scene::{TextMeasure, Towards},
};

/// A file to save.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Download {
    /// Where it is: an address of the web, or one for [`App::get`].
    pub url: String,
    /// What to call it.
    pub name: String,
}

/// What is left for the app to do after something was selected or typed. All of it may be nothing. Draw
/// the place again unless it closed: what is on it may be different now.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Done {
    /// A form wasn't sent: what is wrong is by its controls, on the page.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub wrong: bool,
    /// Close this place, when it is a layer.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub close: bool,
    /// Go back to the place before.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub back: bool,
    /// Open the place `to` says: as a layer over this one, in its place (`replace`), or as the next.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub go: Option<Action>,
    /// Say this.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<Note>,
    /// Play this in the app's own player, in place of what plays there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub play: Option<Box<Play>>,
    /// Put this on the clipboard.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copy: Option<String>,
    /// Save this file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download: Option<Download>,
    /// Open this address of the web in the person's browser. It is one: `https:`, `http:` or `mailto:`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub web: Option<String>,
    /// Ask for a letter, and bring the list named to it with [`Place::jump`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub letters: Option<String>,
    /// Ask for one of these choices, and set it with [`Place::param`]. Each is `{"choice": {...}}` as
    /// [`Drawn::does`] gives it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<Value>>,
}

impl Done {
    pub(crate) fn go(a: Action) -> Self {
        Self { go: Some(a), ..Self::default() }
    }

    fn note(n: Note) -> Self {
        Self { note: Some(n), ..Self::default() }
    }

    /// A problem is something to say, never a failed call, as the page goes on.
    pub(crate) fn told(p: &Problem) -> Self {
        Self::note(Note::of(p))
    }
}

/// What came of [`Place::tick`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ticked {
    /// The page, or a part of it, was asked for again.
    pub reread: bool,
    /// What the countdowns that ran out ask for, each with its node: do each with [`Place::act`], as if it
    /// was selected.
    pub asks: Vec<(String, Action)>,
}

impl From<Result<(), Problem>> for Done {
    fn from(r: Result<(), Problem>) -> Self {
        r.map_or_else(|p| Self::told(&p), |()| Self::default())
    }
}

/// An address as one of the web, which may be opened in the person's browser.
pub(crate) fn web(url: &str) -> Result<String, Problem> {
    let known = ["https://", "http://", "mailto:"].iter().any(|p| url.starts_with(p));
    if !known || url.len() > 2048 || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(Problem::mismatch("only an address of the web, or one to write to, can be opened"));
    }
    Ok(url.to_owned())
}

/// Does what waits for the host away from the runtime's own threads.
pub(crate) async fn aside<T: Send + 'static>(f: impl FnOnce(&Handle) -> Result<T, Problem> + Send + 'static) -> Result<T, Problem> {
    let rt = Handle::current();
    tokio::task::spawn_blocking(move || f(&rt)).await.map_err(|e| Problem::new(500, "WM3004", "The app made a mistake", e.to_string()))?
}

/// A place that is open in the app. Clones are the same one. Keep it to come back to: what was typed,
/// chosen and fetched is still there.
#[derive(Clone)]
pub struct Place {
    pub(crate) core: Arc<Core>,
    pub(crate) held: Held,
    /// The place a layer lies over: what a picker answers is for that one.
    pub(crate) under: Option<Held>,
    /// It lies over another place, with no frame of its own.
    pub(crate) layer: bool,
}

impl std::fmt::Debug for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Place").field("route", &self.route()).field("layer", &self.layer).finish_non_exhaustive()
    }
}

/// Does something with an open place, away from the runtime's own threads.
async fn with<T: Send + 'static>(
    held: &Held,
    core: &Arc<Core>,
    f: impl FnOnce(&mut Visit, &Arc<Core>, &Handle) -> Result<T, Problem> + Send + 'static,
) -> Result<T, Problem> {
    let (held, core) = (held.clone(), core.clone());
    aside(move |rt| f(&mut locked(&held), &core, rt)).await
}

impl App {
    /// Opens a place: `/` is the first one, and every route of a page, a view or a file is another.
    pub async fn visit(&self, route: &str, look: &Look) -> Result<Place, Problem> {
        self.opened(route, look, None).await
    }

    /// Opens a place as a layer over another one. What is picked in it goes into the one under it.
    pub async fn visit_over(&self, under: &Place, route: &str, look: &Look) -> Result<Place, Problem> {
        self.opened(route, look, Some(under.held.clone())).await
    }

    async fn opened(&self, route: &str, look: &Look, under: Option<Held>) -> Result<Place, Problem> {
        let (core, route, look) = (self.0.clone(), route.to_owned(), look.clone());
        let v = aside(move |rt| core.visit(rt, &route, &look, BTreeMap::new())).await?;
        Ok(Place { core: self.0.clone(), held: Arc::new(std::sync::Mutex::new(v)), layer: under.is_some(), under })
    }
}

impl Place {
    async fn with<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Visit, &Arc<Core>, &Handle) -> Result<T, Problem> + Send + 'static,
    ) -> Result<T, Problem> {
        with(&self.held, &self.core, f).await
    }

    /// Its address in the app.
    pub fn route(&self) -> String {
        locked(&self.held).route.clone()
    }

    /// What it is called.
    pub fn title(&self) -> String {
        locked(&self.held).title.clone()
    }

    /// The app's menu, as it is with this place open.
    pub fn menu(&self) -> Menu {
        locked(&self.held).menu.clone()
    }

    /// The page as a document, as a server sends it to every app. None for a view.
    pub fn document(&self) -> Option<Document> {
        locked(&self.held).doc().cloned()
    }

    /// The view it is, with what the view is given. None for a page. [`Door::view`](crate::Door::view)
    /// gives the address to show it at.
    pub fn view(&self) -> Option<Shows> {
        match &locked(&self.held).what {
            What::View(s) => Some(s.clone()),
            What::Page { .. } => None,
        }
    }

    fn drawing<T>(&self, look: &Look, seen: &Seen, f: impl FnOnce(&Drawing<'_>) -> T) -> T {
        let mut v = locked(&self.held);
        v.catch_up(&self.core);
        let v = &*v;
        let mut seen = seen.clone();
        seen.frame.current.clone_from(&v.current);
        seen.frame.route.clone_from(&v.route);
        f(&Drawing { menu: &v.menu, doc: v.doc(), layer: self.layer, look, seen: &seen, elapsed: v.elapsed(), rereads: &v.rereads })
    }

    /// Lays it out for a window with the app's own fonts, and gives the scenes to `paint`. It asks the
    /// module nothing, so it is for every frame that needs one. In a window of another kind (narrower than
    /// a phone, another language) call [`fit`](Self::fit) first.
    pub fn draw<T>(&self, look: &Look, seen: &Seen, measure: &mut dyn TextMeasure, paint: impl FnOnce(&Drawn<'_>) -> T) -> T {
        let mut near = Vec::new();
        let out = self.drawing(look, seen, |d| {
            d.draw(&self.core, measure, |d| {
                near = d.page.as_ref().map(|p| p.refresh.iter().map(|id| (*id).to_owned()).collect()).unwrap_or_default();
                paint(d)
            })
        });
        locked(&self.held).near = near;
        out
    }

    /// Where focus goes from a stop with an arrow key or a controller: along the page, and between the
    /// page, its dock and the frame. `from` is the area (page, frame or dock), the node and its part.
    pub fn step(
        &self,
        look: &Look,
        seen: &Seen,
        from: (&str, &str, &str),
        towards: Towards,
        measure: &mut dyn TextMeasure,
    ) -> Option<Moved> {
        self.drawing(look, seen, |d| d.step(&self.core, from, towards, measure))
    }

    /// Where a move through the guide around `node`, which has the focus, leads: another row, or the guide at
    /// another time. [`GuideMove::of_key`] says which key is which move. None: there is no guide there, or it
    /// doesn't go that way, and the key does what it usually does.
    pub fn guide(&self, look: &Look, seen: &Seen, node: &str, to: GuideMove, measure: &mut dyn TextMeasure) -> Option<Guided> {
        self.drawing(look, seen, |d| d.guide(&self.core, node, to, measure))
    }

    /// What selecting a stop of the frame does.
    pub fn pick(&self, look: &Look, seen: &Seen, node: &str, part: &str, measure: &mut dyn TextMeasure) -> Picked {
        self.drawing(look, seen, |d| d.pick(&self.core, node, part, measure))
    }

    /// Asks for the page again when the window has become one of another kind, which has another page.
    pub async fn fit(&self, look: &Look) -> Result<(), Problem> {
        let kind = |l: &Look| (l.form(), witty_screens::breakpoint(l.width as i64), l.locale.clone(), l.touch);
        if kind(&locked(&self.held).look) == kind(look) {
            return Ok(());
        }
        self.again(look).await
    }

    /// Asks for the page again, as something in the app changed. What someone is typing stays, and so do
    /// the parts of its lists that were there.
    pub async fn again(&self, look: &Look) -> Result<(), Problem> {
        let look = look.clone();
        self.with(move |v, core, rt| v.again(core, rt, &look, true)).await
    }

    /// Asks again for the live sections that are due and in the window as it was last drawn, and gives what
    /// the countdowns that ran out ask for. Call it when [`Drawn::next`] says, on
    /// [`Event::Live`](crate::Event::Live), and as the window is shown again after it was hidden; not while
    /// it is hidden. Then draw again. A section that can't be had now stays as it is until it is due again.
    pub async fn tick(&self, look: &Look) -> Ticked {
        let (asks, due) = locked(&self.held).due(&self.core);
        let mut reread = due.page && self.again(look).await.is_ok();
        for (node, _) in due.sections {
            reread |= self.with(move |v, core, rt| v.reread(core, rt, &node)).await.is_ok();
        }
        Ticked { reread, asks }
    }

    /// What a key of a remote or a keyboard does here besides moving and selecting, while focus is on
    /// `focused` (a node, or nothing): one of [`PAGE_KEYS`](witty_screens::PAGE_KEYS). None: the page says
    /// nothing of it, and the app does what the key usually does.
    pub fn key(&self, focused: &str, key: &str) -> Option<Action> {
        locked(&self.held).doc()?.key_action(focused, key)
    }

    /// What opening this place plays at once, in the app's own player: do it with [`act`](Self::act) as the
    /// place opens. It is there for a file or an item the module has no view for but says how to play.
    pub fn plays(&self) -> Option<Action> {
        locked(&self.held).plays.clone()
    }

    /// Does what an answer says of the places that are open, and gives the rest.
    async fn answered(&self, look: &Look, a: Answer) -> Done {
        let (own, answer, closes, over) = (look.clone(), a.clone(), a.close || a.go.is_some(), self.under.is_some());
        let ask = self.with(move |v, core, rt| {
            let ask = v.answered(core, &answer);
            if !answer.close {
                v.refresh(core, rt, &own, &ask, false)?;
            }
            if !over {
                v.fill(&answer.set);
            }
            Ok(ask)
        });
        let mut problem = None;
        let ask = ask.await.unwrap_or_else(|p| {
            // A page whose thing was just removed isn't there to be asked for again.
            problem = Some(p).filter(|p| p.status != 404 || !closes);
            Refresh::None
        });
        if let Some(u) = &self.under {
            let (look, set, answer) = (look.clone(), a.set.clone(), a.clone());
            let done = with(u, &self.core, move |v, core, rt| {
                let look = Look { width: v.look.width, height: v.look.height, ..look };
                v.refresh(core, rt, &look, &ask, true)?;
                v.rereads.answered(&answer, clock());
                v.fill(&set);
                Ok(())
            });
            problem = done.await.err().or(problem);
        }
        let said = (!a.message.is_empty()).then(|| Note::new(a.message, &a.tone));
        Done { close: a.close, go: a.go, note: said.or_else(|| problem.as_ref().map(Note::of)), ..Done::default() }
    }

    /// Runs a command, and does what it answers.
    async fn run(&self, look: &Look, a: &Action, node: &str) -> Done {
        let screen = locked(&self.held).screen();
        match act::command(&self.core, a, &screen, node).await {
            Ok(answer) => self.answered(look, answer).await,
            Err(p) => Done::told(&p),
        }
    }

    /// Does what someone selected: the action of a stop, and the node it is on. Ask what the action says
    /// to ask first (`confirm`). It never fails: what went wrong is a note to show.
    pub async fn act(&self, look: &Look, action: &Action, node: &str) -> Done {
        match action.kind.as_str() {
            "navigate" => match action.to.strip_prefix("/run/") {
                Some(entry) => self.run(look, &Action::command("wittyapp:run", "").with("entry", entry), node).await,
                None => Done::go(action.clone()),
            },
            "play" => self.core.play_action(action).await.unwrap_or_else(|p| Done::told(&p)),
            "native" if matches!(action.to.as_str(), "settings" | "moduleSettings") => Done::go(Action::navigate("/settings")),
            "external" => web(&action.url).map_or_else(|p| Done::told(&p), |url| Done { web: Some(url), ..Done::default() }),
            "back" => Done { back: true, ..Done::default() },
            "copy" => Done { copy: Some(action.params.text("text").into()), ..Done::default() },
            "download" => {
                let d = Download { url: action.url.clone(), name: action.params.text("filename").into() };
                Done { download: Some(d), ..Done::default() }
            }
            "overview" => {
                locked(&self.held).overview(&action.to);
                Done::default()
            }
            "pause" => {
                locked(&self.held).pause(&action.to);
                Done::default()
            }
            "command" | "upload" => match action.op.as_str() {
                "selectTab" => self.param(look, BTreeMap::from([("tab".to_owned(), action.params.id("tab"))])).await.into(),
                "section.retry" => self.more(&action.params.id("node"), &action.params.id("url")).await.into(),
                "control.open" => {
                    let (what, target) = (action.params.id("control"), action.params.id("target"));
                    match what.as_str() {
                        "jump" => Done { letters: Some(target), ..Done::default() },
                        "sort" | "filter" => Done { choices: Some(locked(&self.held).choices(what == "sort", &target)), ..Done::default() },
                        _ => Done::default(),
                    }
                }
                _ => self.run(look, action, node).await,
            },
            _ => Done::default(),
        }
    }

    /// Sends a form: checks what was typed first, and shows what is wrong on the page.
    pub async fn submit(&self, look: &Look, form: &str) -> Done {
        let sent = locked(&self.held).send(form);
        match sent {
            Ok(a) => self.act(look, &a, form).await,
            Err(wrong) => Done { wrong, ..Done::default() },
        }
    }

    /// Changes a control. One that is kept at once runs its command, and goes back to what it was when
    /// that fails.
    pub async fn set(&self, look: &Look, node: &str, value: &Value) -> Done {
        let (save, was, screen) = {
            let mut v = locked(&self.held);
            let Some((save, was)) = v.set(node, value) else { return Done::default() };
            (save, was, v.screen())
        };
        let done = act::command(&self.core, &save, &screen, node).await;
        if done.as_ref().map_or(true, |a| !a.errors.is_empty()) {
            locked(&self.held).put_back(node, &was);
        }
        match done {
            Ok(a) => self.answered(look, a).await,
            Err(p) => Done::told(&p),
        }
    }

    /// Does what an action of the kind `upload` says with a file someone chose. The file goes to the module
    /// in the app, and nowhere else.
    pub async fn upload(&self, look: &Look, action: &Action, node: &str, name: &str, kind: &str, bytes: Vec<u8>) -> Done {
        let id = self.core.host.upload(bytes, name, if kind.is_empty() { "application/octet-stream" } else { kind });
        self.act(look, &action.clone().with("upload", id), node).await
    }

    /// Sets the page's filters, its order (`sort` and `desc`), its search (`q`) or its tab, by name.
    pub async fn param(&self, look: &Look, set: BTreeMap<String, String>) -> Result<(), Problem> {
        let look = look.clone();
        self.with(move |v, core, rt| v.param(core, rt, &look, &set)).await
    }

    /// Gets the rest of a list, or one that waited until it was near the window: a node whose `more` has
    /// this address.
    pub async fn more(&self, node: &str, url: &str) -> Result<(), Problem> {
        let (node, url) = (node.to_owned(), url.to_owned());
        self.with(move |v, core, rt| v.more(core, rt, &node, &url)).await
    }

    /// Orders the page by title and brings a list to the first one that starts with a letter (`#`: with
    /// none). Gives its node.
    pub async fn jump(&self, look: &Look, list: &str, letter: &str) -> Result<Option<String>, Problem> {
        let (look, list, letter) = (look.clone(), list.to_owned(), letter.to_owned());
        self.with(move |v, core, rt| {
            // Letters are in order only when the list is by title.
            let by = BTreeMap::from([("sort".to_owned(), "title".to_owned()), ("desc".to_owned(), "0".to_owned())]);
            v.param(core, rt, &look, &by)?;
            v.jump(core, rt, &list, &letter)
        })
        .await
    }
}
