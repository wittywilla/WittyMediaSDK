//! The frame around a page: the main menu and the regions beside it. WittyScreens' `Frame` decides where each goes; this
//! keeps what it shows, puts it into the page's scene, and says where focus goes between the frame and the page.

use std::sync::Arc;

use self_cell::self_cell;
use witty_scene::{Action, Axis, Direction, EVERYTHING, NodeId, Paint, Rect, Rgba, Scene, Scroller};
use witty_screens::{Document, Frame, FrameCorner, FrameState, Menu, ServerName, Shell, ThemeScope, scene as screens};

use crate::{How, Measure, Space, action, append, dress, part_id, rect, window};

/// The world of a module's a page is in: its frame and its look.
type World = (Shell, ThemeScope);

/// The world a document's page is in, when it is drawn with the world's frame.
fn world_of(document: &Document) -> Option<World> {
    let shell = document.layout.as_ref()?.shell.as_ref().filter(|shell| shell.world.is_some())?;
    Some((shell.clone(), document.theme.clone().unwrap_or_default()))
}

/// What the frame's IDs start with, so none is mistaken for a page's.
const PREFIX: &str = "frame/";
/// Room kept around a menu entry when it's scrolled to, as a part of the menu.
const PEEK: f32 = 0.12;

struct Parts {
    menu: Menu,
    server: ServerName,
}

self_cell!(
    struct Built {
        owner: Arc<Parts>,
        #[covariant]
        dependent: Frame,
    }
);

/// A route without what it asks about.
fn plain(route: &str) -> &str {
    route.split('?').next().unwrap_or_default()
}

fn towards(direction: Direction) -> Option<screens::Towards> {
    Some(match direction {
        Direction::Up => screens::Towards::Up,
        Direction::Down => screens::Towards::Down,
        Direction::Left => screens::Towards::Left,
        Direction::Right => screens::Towards::Right,
        Direction::Next | Direction::Previous => return None,
    })
}

/// Reads the menu the server sends.
pub fn parse_menu(json: &[u8]) -> Result<Menu, String> {
    let menu: Menu = serde_json::from_slice(json).map_err(|error| error.to_string())?;
    match menu.version == witty_screens::VERSION {
        true => Ok(menu),
        false => Err(format!("the menu is version {}, not {}", menu.version, witty_screens::VERSION)),
    }
}

/// Measures roughly. Only the frame's words are measured with it, never where a stop is, so it serves to ask what
/// happens where, and a real measure is for drawing.
struct Rough;

impl screens::TextMeasure for Rough {
    fn measure(&mut self, text: &str, style: &screens::TextStyle, _: f32, _: u32) -> screens::TextSize {
        screens::TextSize { width: text.chars().count() as f32 * style.size * 0.5, lines: 1 }
    }
}

fn build(
    parts: &Arc<Parts>,
    space: &Space,
    theme: &screens::Theme,
    world: Option<&World>,
    text: &mut dyn witty_scene::TextMeasure,
) -> Built {
    Built::new(parts.clone(), |parts| {
        let tv = parts.menu.form_factor == "tv";
        let (shell, theme) = match world {
            // A module's world has its own look, corners and all.
            Some((shell, scope)) => (shell.clone(), theme.scoped(scope)),
            None => (parts.menu.shell.clone().unwrap_or_default(), dress::theme(theme, tv)),
        };
        Frame::new(&parts.menu, &shell, &window(space), &theme, &parts.server, &mut Measure(text))
    })
}

/// The frame in use: the world's while the page is in one.
fn laid<'b>(server: &'b Built, world: &'b Option<(World, Built)>) -> &'b Built {
    world.as_ref().map_or(server, |(_, built)| built)
}

/// Whether a page is drawn in the frame: a page that isn't has the whole screen.
pub fn framed(document: &Document) -> bool {
    document.layout.as_ref().is_some_and(|layout| layout.shell.is_some())
}

/// How a view that kept playing in the corner ended there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CornerEnd {
    /// Close was pressed: the view is to be stopped.
    Closed,
    /// Open was pressed: the view goes back to its page, which the frame opens.
    Opened,
    /// Its page came on screen another way: the view plays there again.
    Returned,
}

/// The frame, and what it shows now.
pub struct Chrome {
    built: Built,
    /// The world of a module's the page on screen is in, and the frame laid out for it.
    world: Option<(World, Built)>,
    parts: Arc<Parts>,
    /// The window it was laid out for, before it took room from it.
    base: Space,
    theme: screens::Theme,
    state: FrameState,
    /// How far the frame's own parts are scrolled, and which stop focus was last on in each of its groups.
    view: screens::View,
    /// What the page on screen puts in the frame. `None`: the page has no frame.
    shown: Option<Document>,
    /// Where each stop of the frame is, in the scene last made.
    ids: Vec<NodeId>,
    /// Focus is in the frame, and the pointer is.
    inside: bool,
    pointer: bool,
    /// The corner view that ended since it was last asked for, and how.
    ended: Option<(FrameCorner, CornerEnd)>,
    /// The frame isn't there for now, on any page.
    away: bool,
    /// The server's own picture for the badge beside its name.
    logo: Option<String>,
}

impl Chrome {
    /// `None` when the menu says nothing of how to draw the frame.
    pub fn new(
        menu: Menu,
        server: ServerName,
        space: &Space,
        theme: &screens::Theme,
        text: &mut dyn witty_scene::TextMeasure,
    ) -> Option<Self> {
        menu.shell.as_ref()?;
        let parts = Arc::new(Parts { menu, server });
        let built = build(&parts, space, theme, None, text);
        Some(Self {
            built,
            world: None,
            parts,
            base: space.clone(),
            theme: theme.clone(),
            state: FrameState::default(),
            view: screens::View::default(),
            shown: None,
            ids: Vec::new(),
            inside: false,
            pointer: false,
            ended: None,
            away: false,
            logo: None,
        })
    }

    /// The same frame for another menu or server name, with what it was showing.
    #[must_use]
    pub fn renewed(self, menu: Menu, server: ServerName, text: &mut dyn witty_scene::TextMeasure) -> Option<Self> {
        let mut next = Self::new(menu, server, &self.base, &self.theme, text)?;
        (next.state, next.shown, next.ended) = (self.state, self.shown, self.ended);
        next.enter_world(self.world.map(|(world, _)| world), text);
        Some(next)
    }

    /// Lays the frame out again when the window or the theme changed.
    pub fn set_look(&mut self, space: &Space, theme: &screens::Theme, text: &mut dyn witty_scene::TextMeasure) {
        if self.base != *space || self.theme != *theme {
            (self.base, self.theme) = (space.clone(), theme.clone());
            self.built = build(&self.parts, space, theme, None, text);
            let world = self.world.take().map(|(world, _)| world);
            self.enter_world(world, text);
        }
    }

    /// Lays the frame out for the world the page is in, or for none. Call it with a page before anything else about
    /// it is asked ([`Chrome::page_space`], [`Chrome::show`]). `true` when the frame is another one now.
    pub fn set_world(&mut self, document: &Document, text: &mut dyn witty_scene::TextMeasure) -> bool {
        let world = world_of(document);
        if self.world.as_ref().map(|(world, _)| world) == world.as_ref() {
            return false;
        }
        self.enter_world(world, text);
        self.view = screens::View::default();
        true
    }

    fn enter_world(&mut self, world: Option<World>, text: &mut dyn witty_scene::TextMeasure) {
        self.world = world.map(|world| {
            let built = build(&self.parts, &self.base, &self.theme, Some(&world), text);
            (world, built)
        });
    }

    /// Whether the page on screen is in a module's world.
    pub fn in_world(&self) -> bool {
        self.world.is_some()
    }

    fn frame(&self) -> &Frame<'_> {
        laid(&self.built, &self.world).borrow_dependent()
    }

    /// The window a page is laid out in: the screen, less what the frame takes. A page that has no frame has all of it.
    pub fn page_space(&self, document: &Document) -> Space {
        if self.away || !framed(document) {
            return self.base.clone();
        }
        let screens::Window { width, height, insets: [top, right, bottom, left], .. } =
            self.frame().page(Some(document));
        Space { size: (width, height), insets: witty_scene::Insets { top, right, bottom, left }, ..self.base.clone() }
    }

    /// Notes which page is on screen: which entry it belongs under, what it puts in the frame, and whether it's scrolled
    /// under the frame. `true` when the frame looks different for it.
    pub fn show(&mut self, document: &Document, scrolled: bool) -> bool {
        let before = (self.state.clone(), self.shown.as_ref().map(|shown| shown.regions.clone()));
        // What of the page the frame needs: its regions, and its dock, which it leaves room for.
        self.shown = (!self.away && framed(document)).then(|| {
            let mut shown = Document { regions: document.regions.clone(), ..Document::default() };
            shown.root.children =
                document.root.children.iter().filter(|node| node.component == "Dock").cloned().collect();
            shown
        });
        let page = &document.page;
        let items = &self.parts.menu.items;
        let entry = items
            .iter()
            .find(|entry| !page.route.is_empty() && entry.route == page.route)
            .or_else(|| items.iter().find(|entry| !page.route.is_empty() && plain(&entry.route) == plain(&page.route)));
        self.state.current = entry.map_or_else(String::new, |entry| entry.id.clone());
        // A corner view whose page is opened plays there again, and leaves the corner.
        let arrived = !self.state.route.is_empty() && self.state.route != page.route;
        self.state.route.clone_from(&page.route);
        if arrived
            && self
                .state
                .corner
                .as_ref()
                .is_some_and(|corner| !page.route.is_empty() && plain(&corner.to) == plain(&page.route))
        {
            self.ended = self.state.corner.take().map(|corner| (corner, CornerEnd::Returned));
        }
        // A library's drawer stays while its own pages are open.
        if let Some(entry) = entry {
            let library = entry.params.get("library").and_then(|library| library.parse::<i64>().ok());
            if entry.drawer.is_none() || library != self.state.drawer {
                self.state.drawer = None;
            }
        }
        self.state.scrolled = scrolled && self.overlays();
        let regions = self.shown.as_ref().map(|shown| shown.regions.clone());
        before != (self.state.clone(), regions)
    }

    /// The view that keeps playing in the corner, if one does.
    pub fn corner(&self) -> Option<&FrameCorner> {
        self.state.corner.as_ref()
    }

    /// Puts a view in the corner, or clears it. `true` when the frame looks different for it.
    pub fn set_corner(&mut self, corner: Option<FrameCorner>) -> bool {
        corner != std::mem::replace(&mut self.state.corner, corner.clone())
    }

    /// Moves the view in the corner by what a pointer dragged it, in points. `true` when the frame looks different for it.
    pub fn drag_corner(&mut self, dx: f32, dy: f32) -> bool {
        laid(&self.built, &self.world).borrow_dependent().move_corner(self.shown.as_ref(), &mut self.state, [dx, dy])
    }

    /// Moves it a step with an arrow key, while its Move button is on. `true` when it took the key; focus moves with it
    /// otherwise.
    pub fn nudge_corner(&mut self, direction: Direction) -> bool {
        let Some(towards) = towards(direction) else { return false };
        laid(&self.built, &self.world).borrow_dependent().nudge_corner(self.shown.as_ref(), &mut self.state, towards)
    }

    /// Ends moving it with the arrows, as Back does. `false` when it wasn't being moved.
    pub fn settle_corner(&mut self) -> bool {
        self.state.corner.as_mut().is_some_and(|corner| std::mem::take(&mut corner.moving))
    }

    /// Tells the frame how high the page's dock is when it stands at the foot (0: none), so the corner stands above
    /// it. `true` when the frame looks different for it.
    pub fn set_dock(&mut self, height: f32) -> bool {
        height.to_bits() != std::mem::replace(&mut self.state.dock, height).to_bits()
    }

    /// Where the corner's view is on the screen, for what draws it: after the frame, over it. `None`: no corner is
    /// shown.
    pub fn corner_view(&self) -> Option<Rect> {
        let shown = self.shown.as_ref()?;
        self.frame().corner_at(Some(shown), &self.state).map(|at| rect(at.view))
    }

    /// Where the page's dock goes when it is a column at the end edge, as big as the page says ([`crate::Page::side_dock`]).
    /// `None`: the look hides the dock.
    pub fn dock_at(&self, document: &Document, width: f32, height: f32) -> Option<Rect> {
        self.frame().dock_at(Some(document), width, height).map(rect)
    }

    /// The corner view that ended since this was last asked, and how: Close, Open, or its page coming back.
    pub fn take_corner_end(&mut self) -> Option<(FrameCorner, CornerEnd)> {
        self.ended.take()
    }

    /// Takes the frame away while something else needs its room, or puts it back. `true` when that changed.
    pub fn make_way(&mut self, away: bool) -> bool {
        std::mem::replace(&mut self.away, away) != away
    }

    /// Whether the page is under the frame as it scrolls, which then has a surface of its own.
    pub fn overlays(&self) -> bool {
        self.frame().overlays()
    }

    /// Whether the page on screen shows the frame.
    pub fn is_shown(&self) -> bool {
        self.shown.is_some()
    }

    /// Whether the page is scrolled under the frame, as the frame last drew it.
    pub fn scrolled(&self) -> bool {
        self.state.scrolled
    }

    /// Tells the frame the page's scroll, and says whether it looks different for it.
    pub fn scroll(&mut self, scrolled: bool) -> bool {
        let scrolled = scrolled && self.shown.is_some() && self.overlays();
        std::mem::replace(&mut self.state.scrolled, scrolled) != scrolled
    }

    /// Whether the frame has a clock to show: where the look puts one, and in a page's status bar.
    pub fn wants_clock(&self) -> bool {
        let placed = self.parts.menu.shell.as_ref().and_then(|shell| shell.placements.get("clock"));
        let status =
            self.shown.as_ref().and_then(|shown| shown.regions.as_ref()).is_some_and(|r| !r.status_bar.is_empty());
        let screen = matches!(self.parts.menu.form_factor.as_str(), "tv" | "headset");
        // A games world has the time on a phone and a tablet too.
        let games = matches!(self.parts.menu.form_factor.as_str(), "phone" | "tablet")
            && self.world.as_ref().is_some_and(|((shell, _), _)| shell.world.as_ref().is_some_and(|w| w.id == "games"));
        self.shown.is_some()
            && (status
                || games
                || (screen && self.world.is_some())
                || (screen && placed.is_some_and(|place| place.visible == Some(true))))
    }

    /// Sets the time the clock shows. `true` when it changed.
    pub fn set_clock(&mut self, time: &str) -> bool {
        let time = if self.wants_clock() { time } else { "" };
        time != std::mem::replace(&mut self.state.clock, time.to_owned())
    }

    /// Where the server's own picture is, for the badge beside its name. It is shown when the server's mark is a picture.
    pub fn set_logo(&mut self, url: Option<String>) {
        self.logo = url.filter(|_| self.parts.server.mark.is_empty());
    }

    /// Adds the frame to a scene of the page: over it, the same screen. `before` is the scene on the screen, which knows
    /// how far the frame's own parts are scrolled.
    pub fn paint(&mut self, scene: &mut Scene, before: Option<&Scene>, text: &mut dyn witty_scene::TextMeasure) {
        self.ids.clear();
        let Some(shown) = &self.shown else { return };
        let from =
            laid(&self.built, &self.world).borrow_dependent().scene(&self.state, Some(shown), &mut Measure(text));
        let first = scene.scrollers.len();
        for row in &from.scrollers {
            let id = NodeId::of(&format!("{PREFIX}{}", row.node));
            let asked = before.and_then(|before| before.scrollers.iter().find(|scroller| scroller.id == id));
            let offset = asked.map_or_else(|| self.view.rows.get(row.node).copied().unwrap_or(0.0), |s| s.offset);
            self.view.rows.insert(row.node.to_owned(), offset);
            let viewport = rect(row.rect);
            let (axis, size) = if row.down { (Axis::Vertical, viewport.h) } else { (Axis::Horizontal, viewport.w) };
            scene.scrollers.push(Scroller {
                id,
                parent: None,
                viewport,
                axis,
                content: row.content,
                offset,
                margin: size * PEEK,
                reversed: row.from_right,
                covers: EVERYTHING,
            });
        }
        self.ids = from.stops.iter().map(|stop| part_id(PREFIX, stop.node, stop.part)).collect();
        let how = How {
            rtl: self.base.right_to_left,
            document: None,
            prefix: PREFIX,
            none: None,
            base: first,
            frame: true,
            top: 0.0,
            left: 0.0,
            sections: None,
        };
        let own = scene.nodes.len();
        append(scene, &from, &how);
        // The badge is laid out as a square with the name's first letter: the picture takes the letter's place.
        let letter = self.parts.server.name.chars().next().map(|first| first.to_uppercase().collect::<String>());
        if let (Some(url), Some(letter)) = (&self.logo, letter)
            && let Some(node) = scene.nodes[own..].iter_mut().find(|node| {
                (node.rect.w - node.rect.h).abs() < 0.5
                    && matches!(&node.paint, Paint::Text { text, .. } if *text == letter)
            })
        {
            let radius = node.rect.w / 4.0;
            node.paint = Paint::Image { url: url.clone(), fill: false, radius, placeholder: Rgba([0; 4]) };
        }
    }

    /// The place of a node among the frame's stops, when it is one.
    pub fn stop_of(&self, id: NodeId) -> Option<usize> {
        self.ids.iter().position(|stop| *stop == id)
    }

    /// The way from the page into the menu.
    pub fn edge(&self) -> Option<Direction> {
        self.shown.as_ref()?;
        Some(match self.frame().edge()? {
            screens::Towards::Up => Direction::Up,
            screens::Towards::Down => Direction::Down,
            screens::Towards::Left => Direction::Left,
            screens::Towards::Right => Direction::Right,
        })
    }

    /// Whether focus that can go no further this way on the page goes into the frame ([`Chrome::enter_towards`]): towards
    /// the menu, and in a module's world also up, to the way back to the server.
    pub fn leads(&self, direction: Direction) -> bool {
        self.shown.is_some() && towards(direction).is_some_and(|towards| self.frame().leads(towards))
    }

    /// Whether Back on the page goes to the menu before it goes back: on a television.
    pub fn back_to_menu(&self) -> bool {
        self.shown.is_some() && self.frame().back_to_menu()
    }

    /// Runs `ask` on the frame's scene as it is now.
    fn asking<T>(&self, ask: impl FnOnce(&Frame<'_>, &screens::Scene<'_>) -> T) -> Option<T> {
        let shown = self.shown.as_ref()?;
        let frame = self.frame();
        Some(ask(frame, &frame.scene(&self.state, Some(shown), &mut Rough)))
    }

    /// Where focus goes into the frame from a place on the screen: the current entry, else the nearest.
    pub fn enter(&self, from: Rect) -> Option<NodeId> {
        let from = screens::Rect { x: from.x, y: from.y, w: from.w, h: from.h };
        let stop = self.asking(|frame, scene| frame.enter(scene, &self.state, from, &self.view))??;
        self.ids.get(stop).copied()
    }

    /// Whether focus goes this way from one of the frame's stops onto the page, though the frame has a stop further on:
    /// in a module's world the page lies between the way back and the menu. Ask it before [`Chrome::next`], and go on
    /// with that when the page has nothing to focus.
    pub fn leaves(&self, stop: usize, direction: Direction) -> bool {
        let Some(towards) = towards(direction) else { return false };
        self.asking(|frame, scene| frame.leaves(scene, stop, towards)).unwrap_or_default()
    }

    /// [`Chrome::enter`] for focus that comes this way, where [`Chrome::leads`] says it may.
    pub fn enter_towards(&self, from: Rect, direction: Direction) -> Option<NodeId> {
        let from = screens::Rect { x: from.x, y: from.y, w: from.w, h: from.h };
        let way = towards(direction)?;
        let stop = self.asking(|frame, scene| frame.enter_towards(scene, &self.state, from, way, &self.view))??;
        self.ids.get(stop).copied()
    }

    /// The tab beside the one for `route`, as the menu lists them: its stop and what choosing it does. `None` at either
    /// end, where it doesn't go round, and on a page that no tab is for.
    pub fn beside(&self, route: &str, after: bool) -> Option<(NodeId, Action)> {
        let tabs = self.asking(|frame, scene| {
            let tab = |at: usize| {
                let stop = scene.stops.get(at).filter(|stop| stop.part.is_empty())?;
                let picked = frame.pick(scene, at, &mut self.state.clone())?;
                // The profiles and the settings are the app's own screens, not tabs.
                let Some(Action::Navigate(to)) = action(&picked, "") else { return None };
                if !to.starts_with('/') {
                    return None;
                }
                Some((at, stop.focus.map(|focus| focus.group.clone()).unwrap_or_default(), to))
            };
            (0..scene.stops.len()).filter_map(tab).collect::<Vec<_>>()
        })?;
        let (_, group, _) = tabs.iter().find(|(_, _, to)| plain(to) == plain(route))?;
        let tabs: Vec<_> = tabs.iter().filter(|(_, other, _)| other == group).collect();
        let here = tabs.iter().position(|(_, _, to)| plain(to) == plain(route))?;
        let (stop, _, to) = tabs.get(if after { here + 1 } else { here.checked_sub(1)? })?;
        Some((*self.ids.get(*stop)?, Action::Navigate(to.clone())))
    }

    /// The routes of the menu's entries that are places to go to, in the server's order: signing out isn't one.
    pub fn tabs(&self) -> impl Iterator<Item = &str> {
        let routes = self.parts.menu.items.iter().map(|entry| entry.route.as_str());
        routes.filter(|route| route.starts_with('/') && *route != "/sign-out")
    }

    /// The tab whose own first screen a route is. `None` for a page that was opened from one.
    pub fn tab_of(&self, route: &str) -> Option<&str> {
        let tidy = |route: &str| {
            let path = plain(route);
            if path.len() > 1 { path.trim_end_matches('/').to_owned() } else { path.to_owned() }
        };
        self.tabs().find(|tab| *tab == route).or_else(|| self.tabs().find(|tab| tidy(tab) == tidy(route)))
    }

    /// The stop of the entry that goes to a route, when the menu shows it now.
    pub fn stop_for(&self, route: &str) -> Option<NodeId> {
        let entry = self.parts.menu.items.iter().find(|entry| entry.route == route)?;
        let stop =
            self.asking(|_, scene| scene.stops.iter().position(|stop| stop.part.is_empty() && stop.node == entry.id))??;
        self.ids.get(stop).copied()
    }

    /// The entries of the menu, for a screen that lists them all.
    pub fn menu(&self) -> &Menu {
        &self.parts.menu
    }

    /// Whether a list of the menu's is open: More, a group, or a library's drawer.
    pub fn list_open(&self) -> bool {
        self.state.more || !self.state.group.is_empty() || self.state.drawer.is_some()
    }

    /// Closes the list of the menu's that is open. `false` when none was.
    pub fn close_list(&mut self) -> bool {
        let open = self.list_open();
        (self.state.more, self.state.drawer) = (false, None);
        self.state.group.clear();
        open
    }

    /// Closes a folding menu that was opened. `false` when there is none.
    pub fn close_rail(&mut self) -> bool {
        std::mem::take(&mut self.state.open)
    }

    /// Opens a menu that folds, or closes it. `false` when it doesn't fold.
    pub fn toggle_rail(&mut self) -> bool {
        let shell = self.parts.menu.shell.as_ref();
        let folds = shell.is_some_and(|shell| matches!(shell.nav.as_str(), "rail" | "railDrawer" | "tvSideMenu"));
        if folds {
            self.state.open = !self.state.open;
        }
        folds
    }

    /// Where focus goes from one of the frame's stops, inside the frame.
    pub fn next(&self, stop: usize, direction: Direction) -> Option<NodeId> {
        let towards = match direction {
            Direction::Up => screens::Towards::Up,
            Direction::Down => screens::Towards::Down,
            Direction::Left => screens::Towards::Left,
            Direction::Right => screens::Towards::Right,
            Direction::Next | Direction::Previous => return None,
        };
        let next = self.asking(|_, scene| scene.next(stop, towards, &self.view))??;
        self.ids.get(next).copied()
    }

    /// A menu that opens is open while focus or the pointer is in it. `true` when that changes how the frame looks.
    fn opened(&mut self) -> bool {
        let open = self.inside || self.pointer;
        std::mem::replace(&mut self.state.open, open) != open
    }

    /// The pointer is on one of the frame's stops, or has left them. `true` when the frame looks different for it.
    pub fn hover(&mut self, over: bool) -> bool {
        self.pointer = over;
        self.opened()
    }

    /// Focus is on one of the frame's stops, or has left it. `true` when the frame looks different for it.
    pub fn focus_in(&mut self, stop: Option<usize>) -> bool {
        self.inside = stop.is_some();
        let mut changed = self.opened();
        match stop {
            Some(stop) => {
                let at = self.asking(|_, scene| {
                    scene.stops.get(stop).and_then(|s| Some((s.node.to_owned(), s.focus?.group.clone())))
                });
                if let Some((node, group)) = at.flatten().filter(|(_, group)| !group.is_empty()) {
                    self.view.remembered.insert(group, node);
                }
            }
            None => {
                // What was opened to choose from closes when focus goes back to the page.
                changed |= self.state.more || !self.state.group.is_empty();
                self.state.more = false;
                self.state.group.clear();
            }
        }
        changed
    }

    /// What using a stop of the frame does: an action for the app, or nothing when it only opened or closed something.
    pub fn pick(&mut self, stop: usize) -> Option<Action> {
        let shown = self.shown.as_ref()?;
        let frame = laid(&self.built, &self.world).borrow_dependent();
        let scene = frame.scene(&self.state, Some(shown), &mut Rough);
        let had = self.state.corner.clone();
        let picked = frame.pick(&scene, stop, &mut self.state);
        let picked = picked.and_then(|picked| action(&picked, ""));
        // A corner that is gone was closed, or opened when what was picked goes to its page.
        if let (Some(corner), None) = (had, &self.state.corner) {
            self.ended = Some((corner, if picked.is_some() { CornerEnd::Opened } else { CornerEnd::Closed }));
        }
        picked
    }
}
