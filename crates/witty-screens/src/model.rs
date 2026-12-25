// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What is written (pages, sections, conditions, menus), what data sources give (items), and
//! what an app is sent (documents, nodes, actions).

use crate::{Layout, Props, PropsExt};
use jiff::Timestamp;
use serde_json::Value;
use std::collections::BTreeMap;

wire! {
    /// One choice of a property, a filter or a control.
    EnumOption {
        /// What is kept.
        value: String,
        /// What is shown.
        label: String,
        ;
        /// A line under it, saying more.
        hint: String,
        /// It can't be chosen now.
        disabled: bool,
    }
}

wire! {
    /// A page as it is written: sections from top to bottom.
    Page {
        /// Its name: lower-case letters, digits, - and _. One with a built-in page's ID replaces it.
        id: String,
        /// What it is for, which decides when the app opens it and which $variables it has.
        kind: String,
        /// Its heading. It may hold placeholders ({library}, {title}, {name}, {query}, {user}).
        title: String,
        /// The page, top to bottom.
        #[serde(default)]
        sections: Vec<Section>,
        ;
        /// The buttons in its title's row: Button sections, with nothing but their properties and a
        /// condition. A page that opens with a Hero or a DetailHeader has its buttons in that.
        actions: Vec<Section>,
        /// The icon of a menu entry made from it.
        icon: String,
        /// A note for whoever edits it. No app sees it.
        description: String,
        /// The library or kind of title it is for. The most specific match wins.
        #[serde(rename = "match")]
        matches: Option<Match>,
        /// The theme scope whose colours it takes: a module's ID, or a name of the theme's.
        scope: String,
        /// Who and what the page is for. When it doesn't hold there is no such page, however it is opened:
        /// a module's games page asks for `{"can": "games"}`.
        when: Option<Condition>,
        /// Other lists of sections: the first whose condition holds replaces `sections`.
        variants: Vec<Variant>,
        /// What a profile may change about it. Left out: everything.
        personal: Option<PersonalPolicy>,
        /// How long an app may show it before it asks again. 0: the usual for its kind.
        ttl_seconds: i64,
        /// The place in Settings a module's page goes into: you.games or people.profile.
        slot: String,
        /// What it puts into the app's frame while it shows.
        regions: Option<PageRegions>,
        /// How much of it a television offers: full, view or desktopOnly.
        tv: String,
        /// app (the usual) or fullscreen: drawn without the app's bars, which are the menu, the
        /// status bar and the dock.
        frame: String,
        /// In a module's file: the world of the module's it is in, which gives it its menu, its look
        /// and its way back to the server. With `frame` fullscreen it has the look alone.
        world: String,
        /// What keys of a remote, a controller and a keyboard do on the page: {"key", "label"} and
        /// where it goes or what it runs, as a guide's `keys`.
        keys: Vec<Value>,
        /// In a module's file: the switch of its `declares.parental` that guards this. A host leaves
        /// it out while the switch is off for the person.
        parental: String,
    }
}

wire! {
    /// What a page puts into the app's frame.
    PageRegions {
        ;
        /// What the status bar shows besides the clock and the batteries.
        status_bar: Vec<StatusItem>,
        /// The round dock of the screen's destinations.
        system_dock: Vec<DockEntry>,
    }
}

wire! {
    /// One thing in the status bar.
    StatusItem {
        /// Its name.
        id: String,
        /// profile, server or text.
        kind: String,
        ;
        /// What it says.
        text: String,
    }
}

wire! {
    /// One destination of the system dock.
    DockEntry {
        /// Its name.
        id: String,
        /// What it is called.
        label: String,
        /// Its icon.
        icon: String,
        /// The place it opens.
        route: String,
        ;
        /// "layer" shows the place over the screen.
        #[serde(rename = "as")]
        present: String,
        /// Marks the entry a page belongs under when none opens it.
        current: bool,
    }
}

wire! {
    /// Narrows a page. A field left out matches anything.
    Match {
        ;
        /// One library's ID.
        library: i64,
        /// A kind of library: movies, shows, music.
        library_kind: String,
        /// A kind of title: movie, album, game.
        media_kind: String,
    }
}

wire! {
    /// Another list of sections for the same page.
    Variant {
        /// Its name.
        id: String,
        /// Who or what it is for.
        when: Option<Condition>,
        /// What replaces the page's sections.
        #[serde(default)]
        sections: Vec<Section>,
        ;
        /// What an editor calls it.
        label: String,
    }
}

wire! {
    /// What a profile may change about a page: any of the catalogue's personalKinds.
    PersonalPolicy {
        /// What it may change. Empty: nothing.
        #[serde(default)]
        allow: Vec<String>,
        ;
    }
}

wire! {
    /// One component on a page.
    Section {
        /// Its name, used once on the page: a profile's own order refers to it.
        id: String,
        /// A component of the catalogue, or a module's.
        component: String,
        ;
        /// The component's properties.
        props: Props,
        /// Where its items come from: {"type": "recentlyAdded", "limit": 20}.
        source: Props,
        /// When it is shown.
        when: Option<Condition>,
        /// Makes one copy for each of something.
        repeat: Option<Repeat>,
        /// A theme scope for it alone.
        scope: String,
        /// Keeps profiles from hiding or moving it.
        locked: bool,
        /// It is asked for again while it is seen, so what it shows stays as it is now.
        live: Option<LiveUpdate>,
        /// It is on the page only while this holds of the page's own controls: a switch kept on the
        /// page (`keep`) that shows or hides it.
        show_if: Option<ControlCondition>,
        /// The sections inside it.
        children: Vec<Section>,
    }
}

impl Section {
    /// The name of its data source, "" when it has none.
    pub fn source_type(&self) -> &str {
        self.source.text("type")
    }
}

wire! {
    /// How a section is kept as it is now. The app asks for it again while it is on the screen, and
    /// not while it is scrolled away, its window is hidden or the person paused it.
    LiveUpdate {
        ;
        /// Asks again this many seconds after the last answer: 1 to 300. 0: only when its topic says.
        every_sec: i64,
        /// Asks again when the server says this changed: one of the catalogue's liveTopics, or a
        /// module's own `<module>.<name>`.
        topic: String,
        /// The person may stop it for a while: it has a Pause button, and Resume once it is stopped.
        pausable: bool,
        /// Where a rendered section is asked for again. The server writes it.
        url: String,
    }
}

wire! {
    /// Makes a section once per thing.
    Repeat {
        /// What it goes over: libraries, pinnedViews, collections and the catalogue's others, or
        /// `items`, the items its own `source` gives.
        over: String,
        ;
        /// For `items`: where they come from. An item's ID stands for $each and its title for {each}.
        source: Props,
        /// Keeps only libraries, or groups of search results, of these kinds.
        kinds: Vec<String>,
        /// The most copies. 0: the device's limit.
        limit: i64,
    }
}

wire! {
    /// When something is shown. Every field that is set must hold.
    Condition {
        ;
        /// Every one of these holds.
        all: Vec<Condition>,
        /// At least one of these holds.
        any: Vec<Condition>,
        /// This doesn't hold.
        not: Option<Box<Condition>>,
        /// The device is one of these.
        form_factor: Vec<String>,
        /// The app is one of these.
        platform: Vec<String>,
        /// The profile is one of these: adult, kids, guest.
        profile_kind: Vec<String>,
        /// The profile is, or isn't, an administrator.
        admin: Option<bool>,
        /// The server has this feature.
        feature: String,
        /// This module is installed and on.
        module: String,
        /// The server can start this program: ffmpeg, djvulibre.
        tool: String,
        /// The profile may use this.
        can: String,
        /// The profile can open a library of this kind.
        has_library: String,
        /// The page's own library is of this kind.
        library_kind: String,
        /// The app said it has this.
        capability: String,
        /// Something the server knows is so: setupIncomplete, scanning, librariesEmpty.
        flag: String,
        /// The window is at least this wide, in points.
        min_width: i64,
        /// The window is at most this wide, in points.
        max_width: i64,
        /// From this time of day, "HH:MM".
        time_from: String,
        /// Until this time of day. A range may pass midnight.
        time_to: String,
        /// Today is one of these.
        weekday: Vec<String>,
        /// The app's language is this, or a kind of it: en holds for en-GB.
        locale: String,
    }
}

wire! {
    /// The app's main menu as it is written.
    Navigation {
        /// Its entries, in order.
        #[serde(default)]
        items: Vec<NavItem>,
        ;
    }
}

wire! {
    /// One entry of the main menu.
    NavItem {
        /// Its name.
        id: String,
        /// page, libraries, library, native or route.
        #[serde(rename = "type")]
        kind: String,
        ;
        /// What it says. A page's title, or a library's name, when left out.
        label: String,
        /// Its icon.
        icon: String,
        /// The page it opens.
        page: String,
        /// The library it opens.
        library: i64,
        /// The screen of the app's own it opens.
        screen: String,
        /// The place it opens.
        route: String,
        /// When it is shown.
        when: Option<Condition>,
        /// Where it sits on each form factor: primary, more, end or hidden.
        placement: BTreeMap<String, String>,
        /// Kinds of library (such as games) that get no entries of their own while this entry is
        /// shown: they are reached through it.
        folds: Vec<String>,
        /// In a module's file: the switch of its `declares.parental` that guards this. A host leaves
        /// it out while the switch is off for the person.
        parental: String,
    }
}

wire! {
    /// What one profile changed about one page for itself.
    Personal {
        ;
        /// The order of the page's sections.
        order: Vec<String>,
        /// The sections it hid.
        hidden: Vec<String>,
        /// The sections it put first, in order.
        pinned: Vec<String>,
        /// compact, comfortable or spacious.
        density: String,
        /// s, m or l, by section.
        card_size: BTreeMap<String, String>,
        /// The tab a Tabs section opens on, by section.
        default_tab: BTreeMap<String, String>,
        /// How a section is shown, by section: grid or list for a Grid, cards or list for a
        /// SeasonList. A Grid of games can also be cases, carts or spines.
        view: BTreeMap<String, String>,
        /// The menu, on a television: the IDs of libraries to add to the top menu, in order.
        top: Vec<String>,
        /// The menu: entries under group headings.
        grouped: bool,
        /// The menu: what happens to entries past what fits. more puts them under More, scroll keeps
        /// them in a scrolling list. Empty: the look's.
        overflow: String,
    }
}

wire! {
    /// A page rendered for one profile on one device.
    Document {
        /// The version of SDUI: [`crate::VERSION`]. An app refuses another.
        version: u32,
        /// Which page it is.
        page: PageInfo,
        /// The tree. Its type is Page.
        root: Node,
        ;
        /// The device profile it was fitted to.
        layout: Option<Layout>,
        /// Its theme scope and the colours that scope changes.
        theme: Option<ThemeScope>,
        /// What the profile may change about it, and has.
        personal: Option<PersonalInfo>,
        /// What it puts into the app's frame.
        regions: Option<PageRegions>,
        /// Says the profile's time for playing is over.
        screen_time: Option<ScreenTime>,
        /// What isn't part of the page.
        meta: Meta,
    }
}

wire! {
    /// A profile's time for playing is over.
    ScreenTime {
        /// Says so, in words to show.
        message: String,
        ;
        /// The rule that ended it.
        reason: String,
        /// When there is time again, in Unix seconds. 0: not known.
        next_at: i64,
    }
}

wire! {
    /// Which page a document is.
    PageInfo {
        /// The page's ID.
        id: String,
        /// Its kind.
        kind: String,
        /// Its heading.
        title: String,
        ;
        /// Its icon.
        icon: String,
        /// Its place in the app.
        route: String,
        /// The variant used.
        variant: String,
        /// What it was opened with.
        params: BTreeMap<String, String>,
        /// How much of it a television offers.
        tv: String,
        /// app, fullscreen or world. A fullscreen page is drawn without the app's bars; one in a
        /// world has the world's (`layout.shell.world`).
        frame: String,
        /// The world it is in.
        world: String,
    }
}

wire! {
    /// A theme scope and the colours it changes.
    ThemeScope {
        /// Its name.
        scope: String,
        ;
        /// Token to colour. In a world, every colour of its theme.
        tokens: BTreeMap<String, String>,
        /// The look of the world the page is in, besides its colours.
        world: Option<crate::WorldLook>,
    }
}

wire! {
    /// A profile's own arrangement of a page.
    PersonalInfo {
        /// Whether it may arrange it at all.
        editable: bool,
        ;
        /// What it may change.
        allow: Vec<String>,
        /// The page's sections in its order, hidden ones included.
        sections: Vec<PersonalSection>,
        /// The density it chose.
        density: String,
        /// Where the arrangement is read and written.
        url: String,
    }
}

wire! {
    /// One row of a "Customise" list.
    PersonalSection {
        /// The section's ID.
        id: String,
        /// What it is called.
        title: String,
        ;
        /// The profile hid it.
        hidden: bool,
        /// The profile put it first.
        pinned: bool,
        /// It can't be hidden or moved.
        locked: bool,
        /// There is nothing in it now, so it isn't on the page.
        empty: bool,
    }
}

wire! {
    /// One component of a rendered page.
    Node {
        /// The component.
        #[serde(rename = "type")]
        component: String,
        /// Unique in the document, and the same each time the page is rendered.
        id: String,
        ;
        /// Its properties, worked out.
        props: Props,
        /// What is in it, in display order.
        children: Vec<Node>,
        /// What activating it does. Boxed: a node keeps its size small whether it has one or not.
        action: Option<Box<Action>>,
        /// Its place in the focus order.
        focus: Option<Focus>,
        /// "" when ready; "deferred" (ask props.more.url for its items as it nears the screen),
        /// "empty" or "error". One that failed has why in props.emptyText when there is something to
        /// tell the person.
        state: String,
        /// How it is kept as it is now: ask for its section again while it is seen.
        live: Option<Box<LiveUpdate>>,
        /// It is on the page only while this holds of the page's controls.
        show_if: Option<Box<ControlCondition>>,
        /// Its showIf doesn't hold now: nothing of it is drawn, read out or a stop. The server works
        /// it out, and an app again whenever a control changes.
        hidden: bool,
        /// The theme scope of it and everything in it.
        scope: String,
        /// The colours that scope changes.
        tokens: BTreeMap<String, String>,
    }
}

wire! {
    /// What an app does when a node is activated.
    Action {
        /// navigate, play, native, external, back, command, upload, download, copy, overview,
        /// pause or launch.
        #[serde(rename = "type")]
        kind: String,
        ;
        /// The route (navigate), the app's own screen (native) or the node it is about (overview,
        /// pause).
        to: String,
        /// The title to play, or to act on.
        item: String,
        /// The web address (external), or the stream's address on this server (play).
        url: String,
        /// The command.
        op: String,
        /// More values, by kind: {"resume": true} for play, or the rest of its [`crate::Stream`]; {"text"} for copy; {"filename"} for
        /// download; {"android": {"package", "activity", "extras"}} for launch (see [`crate::launch`]),
        /// with the store's page as url; {"name", "accept", "maxMb"} for upload, whose `name` is its name on its screen
        /// (the app sends the file to the server's uploads route with `action=<screen>/<name>`).
        params: Props,
        /// "layer" shows the place over the screen.
        #[serde(rename = "as")]
        present: String,
        /// A question asked before it is carried out.
        confirm: String,
        /// password or passwordAndCode: the person's password, and their sign-in code, are asked
        /// for first and sent as `params.confirm` {password, code}.
        reauth: String,
        /// What someone must type before it can be carried out, such as the server's name.
        phrase: String,
    }
}

wire! {
    /// A condition between controls: the control named, in the same List or Form, has the value
    /// `equals`, or without it any value that isn't empty, false or 0. `not` turns it round.
    ControlCondition {
        /// The control's name.
        name: String,
        ;
        /// The value it must have.
        equals: Option<Value>,
        /// It must not.
        not: bool,
    }
}

wire! {
    /// What a command answers. An app does what it says, in this order: shows `errors` by their
    /// controls and stops there; sets controls (`set`); swaps nodes (`replace`); asks for the page
    /// or sections again (`refresh`); runs `go`; closes the layer (`close`); shows `message`.
    Answer {
        ;
        /// What is wrong, by the name of the control it is about.
        errors: BTreeMap<String, String>,
        /// Values for the controls of the page under it, by name: a picker's choice.
        set: BTreeMap<String, Value>,
        /// Nodes that take the place of the page's nodes with the same IDs.
        replace: Vec<Node>,
        /// true: the whole page again; a list of section IDs: those again.
        refresh: Option<Value>,
        /// Asks for the same again every so many seconds, for what takes a while to be done: at least
        /// 1. It is over what the sections ask for themselves.
        refresh_sec: i64,
        /// For how many seconds it does so: 120 when it isn't said, 600 at most.
        refresh_for_sec: i64,
        /// What to do next: a follow-up form, as a layer.
        go: Option<Action>,
        /// Closes the layer it was asked from.
        close: bool,
        /// A short note shown for a moment: "Saved".
        message: String,
        /// The note's tone: info, success, warning or error.
        tone: String,
    }
}

impl Document {
    /// The page's dock: the Dock at its top level with something in it. A rendered page has one at
    /// most, since [`crate::render`] joins a page's Docks into the first.
    pub fn dock(&self) -> Option<&Node> {
        // A key legend with no keys to show is nothing to make a bar for.
        let shows = |c: &Node| {
            !c.hidden && !(c.component == "KeyLegend" && c.props.get("entries").and_then(|e| e.as_array()).is_some_and(Vec::is_empty))
        };
        self.root.children.iter().find(|n| n.component == "Dock" && !n.hidden && n.children.iter().any(shows))
    }

    /// Whether the page's dock has buttons, and not only a key legend: a dock with only a legend
    /// gets no column at the side, and is a bar with the legend at its end.
    pub fn dock_has_buttons(&self) -> bool {
        self.dock().is_some_and(|d| d.children.iter().any(|c| c.component != "KeyLegend" && !c.hidden))
    }
}

impl Item {
    /// Whether it can be played.
    pub fn playable(&self) -> bool {
        !self.play_id.is_empty() || !self.play_route.is_empty()
    }

    /// What playing it does: going to its `play_route`, or the app's player, from where it was left
    /// when `resume`.
    pub fn play_action(&self, resume: bool) -> Option<Action> {
        if !self.play_route.is_empty() {
            Some(Action::navigate(&self.play_route))
        } else if self.play_id.is_empty() {
            None
        } else if resume {
            Some(Action::play(&self.play_id).with("resume", true))
        } else {
            Some(Action::play(&self.play_id))
        }
    }
}

/// Building an answer: `Answer::refresh().with_message("Saved", "success")`.
impl Answer {
    /// Ask for the page again, and nothing more.
    pub fn refresh() -> Self {
        Self { refresh: Some(Value::Bool(true)), ..Self::default() }
    }

    /// Ask for these sections again, through the section route.
    pub fn refresh_sections<S: Into<String>>(ids: impl IntoIterator<Item = S>) -> Self {
        Self::default().with_sections(ids)
    }

    /// A short note, shown for a moment: tone is "", "success", "warning" or "danger".
    pub fn message(text: impl Into<String>, tone: impl Into<String>) -> Self {
        Self::default().with_message(text, tone)
    }

    /// What someone typed that can't be kept, by control name. The form stays open.
    pub fn errors<N: Into<String>, M: Into<String>>(errors: impl IntoIterator<Item = (N, M)>) -> Self {
        Self::default().with_errors(errors)
    }

    /// An action to run next, such as a follow-up form as a layer.
    pub fn go(action: Action) -> Self {
        Self::default().with_go(action)
    }

    /// Close the layer the command came from.
    pub fn close() -> Self {
        Self { close: true, ..Self::default() }
    }

    /// And ask for the page again.
    pub fn with_refresh(mut self) -> Self {
        self.refresh = Some(Value::Bool(true));
        self
    }

    /// And ask for these sections again.
    pub fn with_sections<S: Into<String>>(mut self, ids: impl IntoIterator<Item = S>) -> Self {
        let ids: Vec<Value> = ids.into_iter().map(|s| Value::String(s.into())).collect();
        self.refresh = Some(Value::Array(ids));
        self
    }

    /// And ask for the same again every `every` seconds, for `during` seconds.
    pub fn with_refresh_every(mut self, every: i64, during: i64) -> Self {
        (self.refresh_sec, self.refresh_for_sec) = (every, during);
        self
    }

    /// And show a short note.
    pub fn with_message(mut self, text: impl Into<String>, tone: impl Into<String>) -> Self {
        (self.message, self.tone) = (text.into(), tone.into());
        self
    }

    /// And these errors.
    pub fn with_errors<N: Into<String>, M: Into<String>>(mut self, errors: impl IntoIterator<Item = (N, M)>) -> Self {
        self.errors.extend(errors.into_iter().map(|(n, m)| (n.into(), m.into())));
        self
    }

    /// And set this control of the page under it.
    pub fn with_set(mut self, name: impl Into<String>, value: impl Into<Value>) -> Self {
        self.set.insert(name.into(), value.into());
        self
    }

    /// And swap these nodes in for the page's nodes with the same IDs.
    pub fn with_replace(mut self, nodes: impl IntoIterator<Item = Node>) -> Self {
        self.replace.extend(nodes);
        self
    }

    /// And then run this.
    pub fn with_go(mut self, action: Action) -> Self {
        self.go = Some(action);
        self
    }

    /// And close the layer.
    pub fn with_close(mut self) -> Self {
        self.close = true;
        self
    }
}

impl Action {
    /// Opens a place in the app.
    pub fn navigate(to: impl Into<String>) -> Self {
        Self { kind: "navigate".into(), to: to.into(), ..Self::default() }
    }

    /// Plays a title.
    pub fn play(item: impl Into<String>) -> Self {
        Self { kind: "play".into(), item: item.into(), ..Self::default() }
    }

    /// Opens one of the app's own screens.
    pub fn native(screen: impl Into<String>) -> Self {
        Self { kind: "native".into(), to: screen.into(), ..Self::default() }
    }

    /// Opens a module's own settings, wherever the app has them.
    pub fn module_settings(module: impl Into<String>) -> Self {
        Self::native("moduleSettings").with("item", module.into())
    }

    /// Runs a command.
    pub fn command(op: impl Into<String>, item: impl Into<String>) -> Self {
        Self { kind: "command".into(), op: op.into(), item: item.into(), ..Self::default() }
    }

    /// Adds a value.
    #[must_use]
    pub fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.params.insert(key.into(), value.into());
        self
    }
}

wire! {
    /// A node's place in the focus order.
    Focus {
        /// From 1, in reading order, without gaps.
        order: u32,
        ;
        /// The row, grid or bar it is in, which remembers where focus was.
        group: String,
        /// The one node focus starts on.
        default: bool,
    }
}

wire! {
    /// What isn't part of a page.
    Meta {
        ;
        /// When it was rendered.
        #[cfg_attr(feature = "schema", schemars(with = "Option<crate::wire::DateTime>"))]
        generated_at: Option<Timestamp>,
        /// Changes when the page does.
        etag: String,
        /// builtin, config or draft.
        source: String,
        /// The revision of the configuration.
        config_revision: i64,
        /// How long to show it before asking again.
        ttl_seconds: i64,
        /// The language its words are in, when it is not English: the catalogue's `words` locale the
        /// app's own language was read as. What draws the page says its own words in it.
        language: String,
    }
}

wire! {
    /// One thing a data source found, in the one shape every card style reads.
    Item {
        /// Unique among the source's items, and stable.
        id: String,
        /// One of the catalogue's itemKinds.
        kind: String,
        /// Its name.
        title: String,
        ;
        /// What else it is, more exactly than its kind: `dvd-iso`, `bluray-folder`. Lower-case words
        /// joined by dashes. A module's buttons on a title's page can be for some of these only.
        kinds: Vec<String>,
        /// The line under its name.
        subtitle: String,
        /// What it is about.
        overview: String,
        /// Its tagline.
        tagline: String,
        /// Its year.
        year: i64,
        /// The community's score out of 10.
        #[serde(serialize_with = "crate::wire::whole")]
        #[cfg_attr(feature = "schema", schemars(with = "f64"))]
        rating: f64,
        /// Its certificate.
        content_rating: String,
        /// Its length in seconds.
        #[serde(serialize_with = "crate::wire::whole")]
        #[cfg_attr(feature = "schema", schemars(with = "f64"))]
        runtime_sec: f64,
        /// Its genres.
        genres: Vec<String>,
        /// Its studio.
        studio: String,
        /// How far through it the profile is, 0 to 1.
        #[serde(serialize_with = "crate::wire::whole")]
        #[cfg_attr(feature = "schema", schemars(with = "f64"))]
        progress: f64,
        /// The profile finished it.
        watched: bool,
        /// How many episodes are left.
        unwatched: i64,
        /// It is on the profile's Watch later list.
        in_watch_later: bool,
        /// Where Play picks up, in seconds.
        #[serde(serialize_with = "crate::wire::whole")]
        #[cfg_attr(feature = "schema", schemars(with = "f64"))]
        resume_sec: f64,
        /// An episode's season.
        season: i64,
        /// An episode's number.
        episode: i64,
        /// The last episode of a file that holds more than one.
        episode_end: i64,
        /// An episode's show.
        show_title: String,
        /// An episode's show's ID.
        show_id: String,
        /// A song's or album's artist.
        artist: String,
        /// A song's place on its disc.
        track: i64,
        /// How many things it holds.
        count: i64,
        /// A song's disc.
        disc: i64,
        /// Opens an album's artist.
        artist_route: String,
        /// A recording's channel.
        channel: String,
        /// A recording's programme.
        programme: String,
        /// A channel's number.
        number: String,
        /// What is on a channel.
        now: Option<Programme>,
        /// What is on it next.
        next: Option<Programme>,
        /// Its pictures on this server by kind: poster, backdrop, square, logo, and screen: what was on the screen when
        /// the person left it, for a Hero that goes on.
        images: BTreeMap<String, String>,
        /// The server painted the title into the poster, so a card that shows the poster doesn't write it again.
        poster_titled: bool,
        /// Its place in the app.
        route: String,
        /// What to play, when it can be played from a card.
        play_id: String,
        /// Where playing it goes instead, when the app's own player doesn't play it: a module's
        /// player, such as `/play/disc/wittydvd/7?t=1200`. The server writes the whole address, so
        /// no app knows what kind of thing it is.
        play_route: String,
        /// Short labels: 4K, HDR, NEW.
        badges: Vec<String>,
        /// Its icon, for one without pictures.
        icon: String,
        /// Its theme scope.
        scope: String,
        /// What its page may offer: play, download, share.
        can: Vec<String>,
        /// What Play starts for a show.
        next_id: String,
        /// A game's console.
        console: String,
        /// What a game came on, for the form its cover is drawn in with the card style `case`, in a cover flow and in a
        /// Hero that goes on: `cartridge`, `cartridge-wide`, `cartridge-notched`, `card`, `disc`, `box`, `tape`,
        /// `marquee` or `floppy`. Any other, or none, is drawn as a plain picture.
        form: String,
        /// The colour of that form, `#rrggbb`: its console's. A game with no form and no picture has it in its cover.
        form_colour: String,
        /// A game's other names.
        titles: Option<Titles>,
        /// What it is grouped under: the part of a title's credits a person is in, and in a Grid with
        /// `groups` the heading it stands under. Items of one group come one after another.
        group: String,
        /// When and where a person was born.
        born: String,
        /// When a person died.
        died: String,
        /// What a person is known for.
        known_for: String,
        /// What activating its row does, in place of opening it.
        action: Option<Action>,
        /// The text at its row's end.
        trailing: String,
        /// A control drawn in its row.
        control: Option<Control>,
        /// The buttons of its detail panel, and what modules add to its page: they follow the
        /// header's own buttons.
        actions: Vec<ItemAction>,
        /// What its QR code stands for.
        link: String,
        /// A channel's timeline, for a time grid: what is on when, in order.
        schedule: Vec<Programme>,
        /// It is shown but can't be had now: a channel the person may not watch.
        dim: bool,
        /// A channel's live stream, as a route in the app (`/m/madeuptv/watch/7`): a time grid's
        /// preview plays it, muted, once the highlight has settled on the channel.
        live: String,
        /// A colour of its own, `#rrggbb`: a channel's mark at the edge of its row in a time grid.
        accent: String,
        /// Its cells in a Table, by the column's key, each written for the person.
        cells: BTreeMap<String, String>,
        /// When it was, in Unix seconds: a log's line.
        at: i64,
        /// How it stands: info, success, warning or danger. A Table's row, a log's line or a
        /// Progress is marked in that colour.
        tone: String,
        /// The look of a guide its row shows as a small drawn picture: `name`, and what is changed in it.
        guide_look: Option<Props>,
        /// What runs once the highlight rests on its row, before it is chosen: showing what it would do.
        on_highlight: Option<Action>,
        /// What runs when the highlight leaves its row without it having been chosen: taking that back.
        on_leave: Option<Action>,
    }
}

wire! {
    /// A game's names, each when it is known.
    Titles {
        ;
        /// In its own script.
        native: String,
        /// Its English release's.
        english: String,
        /// In Latin letters.
        romanized: String,
    }
}

wire! {
    /// One button of an item's detail panel, or one a module adds to a title's page.
    ItemAction {
        /// Its name.
        id: String,
        /// What it says.
        label: String,
        /// What it does.
        action: Option<Action>,
        ;
        /// The key it is drawn with: a, b, x or y.
        glyph: String,
        /// One of the catalogue's icons.
        icon: String,
        /// On a title's page: only for titles of one of these kinds, by their `kind` or `kinds`.
        /// Empty: any.
        kinds: Vec<String>,
    }
}

wire! {
    /// What a key of a remote or a keyboard does on a page, besides moving and selecting.
    KeyAction {
        /// red, green, yellow, blue (a remote's colour keys, A to D), play, info or menu; and a
        /// controller's x (left of its four buttons), y (the top one), l1, r1, start and select.
        key: String,
        ;
        /// What it says in the key legend. Without one it isn't in the legend.
        label: String,
        /// What it does. Without an item, a grid's key is about the highlighted slot or row.
        action: Option<Action>,
    }
}

wire! {
    /// A control drawn in a list row.
    Control {
        /// switch, select, field, secret, slider, check, radio, path or colour. A secret is a
        /// password or a pin: a kind of its own, so an app that doesn't know it draws nothing
        /// rather than plain text.
        #[serde(rename = "type")]
        kind: String,
        ;
        /// Its name in a Form. Checks and radios that share a name are one choice.
        name: String,
        /// True or false, a text or a number; for a path that takes more than one, a list.
        value: Option<Value>,
        /// A select's choices.
        options: Vec<EnumOption>,
        /// What a check or a radio stands for: the value its name has when it is chosen.
        option: String,
        /// A slider's least, or a number field's.
        #[serde(serialize_with = "crate::wire::whole_or_none")]
        #[cfg_attr(feature = "schema", schemars(with = "Option<f64>"))]
        min: Option<f64>,
        /// A slider's most, or a number field's.
        #[serde(serialize_with = "crate::wire::whole_or_none")]
        #[cfg_attr(feature = "schema", schemars(with = "Option<f64>"))]
        max: Option<f64>,
        /// A slider's step.
        #[serde(serialize_with = "crate::wire::whole")]
        #[cfg_attr(feature = "schema", schemars(with = "f64"))]
        step: f64,
        /// What follows a slider's number.
        unit: String,
        /// What an empty field says.
        placeholder: String,
        /// The most characters of a field: 2,000 when it isn't said, and up to 262,144 for one with
        /// more than one line.
        max_length: i64,
        /// Whether a field has more than one line.
        multiline: bool,
        /// What a field takes: text, number, url, search, email, time (HH:MM) or date
        /// (YYYY-MM-DD); what a secret is: password (the default) or pin.
        input: String,
        /// The platform's hint for filling it in: current-password, new-password, one-time-code.
        autocomplete: String,
        /// A secret is stored: it shows as set and sends nothing unless a new one is typed. A
        /// secret's value is never sent to an app.
        has_value: bool,
        /// A secret may be shown while it is typed: the app offers Show and Hide.
        reveal: bool,
        /// It must have a value.
        required: bool,
        /// A regular expression the whole of a field's text must match.
        pattern: String,
        /// The pattern in words, shown when it isn't matched.
        pattern_hint: String,
        /// The fewest characters of a field.
        min_length: i64,
        /// Another control whose value this one must have: "type it again".
        matches: String,
        /// What is wrong with it now. The server sets it; an app sets it when a check fails.
        error: String,
        /// A path's: folder or file.
        pick: String,
        /// Where a path's picker starts.
        root: String,
        /// A path's: the server's picker screen, shown as a layer. Choosing answers `set`.
        browse: Option<Action>,
        /// A path's: more than one may be chosen.
        multiple: bool,
        /// A colour's: it may be left empty, for none.
        allow_empty: bool,
        /// Its row shows only while this holds.
        show_if: Option<ControlCondition>,
        /// It can be changed only while this holds.
        enabled_if: Option<ControlCondition>,
        /// A command run as soon as it changes, with `params.name` and `params.value`. On failure it
        /// goes back to what it was.
        save: Option<Action>,
        /// It is the page's own: its value is kept in the app while the page is open, through every
        /// refresh, and nothing is saved. A section's `showIf` can follow it.
        keep: bool,
        /// Drawn dimmed and left out of focus.
        disabled: bool,
        /// Why it is.
        why: String,
    }
}

wire! {
    /// Something on a channel.
    Programme {
        /// Its name.
        title: String,
        ;
        /// When it starts, in Unix seconds.
        start: i64,
        /// When it ends.
        end: i64,
        /// Its ID in its module, for a time grid's slot.
        id: String,
        /// An episode's name, or the next line the source gives.
        subtitle: String,
        /// What kind of thing it is, in a few words: "2019, Drama". Some looks say it in place of
        /// the subtitle.
        details: String,
        /// What it is about. A guide says it over the grid while the programme is highlighted.
        description: String,
        /// Its certificate, as its country writes it.
        rating: String,
        /// programme (the default) or gap: time with nothing known.
        kind: String,
        /// Marks after its title: new, live, recording, reminder, encrypted, favourite.
        flags: Vec<String>,
        /// What selecting it does in a time grid: watch, or ask.
        action: Option<Action>,
        /// What holding Select on it offers.
        actions: Vec<ItemAction>,
    }
}

wire! {
    /// One thing a filter bar filters by.
    Facet {
        /// Its name.
        id: String,
        /// What it is called.
        label: String,
        /// Its choices.
        #[serde(default)]
        options: Vec<EnumOption>,
        ;
    }
}
