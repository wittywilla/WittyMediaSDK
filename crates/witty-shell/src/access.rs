//! The scene as a screen reader's tree, and each system's adapter for it.

use std::collections::HashMap;

use accesskit::{Action as Asked, Live, Node, NodeId as Id, Rect, Role as Says, Toggled, TreeId, TreeInfo, TreeUpdate};
use witty_scene::{Access, Checked, NodeId, Role, Scene};

/// The node a screen reader is told things through, such as that another page has come. Not part of any scene.
const ANNOUNCER: Id = Id(u64::MAX);

/// What can be focused or used but has no words for a screen reader. A scene that has any is a bug in whatever made it.
pub fn unnamed(scene: &Scene) -> Vec<NodeId> {
    let named = |node: &witty_scene::Node| node.access.as_ref().is_some_and(|access| !access.label.trim().is_empty());
    let used = |node: &witty_scene::Node| node.focus.is_some() || node.action.is_some();
    let hidden = |node: &witty_scene::Node| node.access.as_ref().is_some_and(|access| access.hidden);
    scene.nodes.iter().filter(|node| used(node) && !named(node) && !hidden(node)).map(|node| node.id).collect()
}

/// What the announcer should hold to say `words` after it held `before`. A screen reader only speaks what changed, so
/// the same words twice in a row are told apart by an invisible mark.
pub fn said(before: &str, words: &str) -> String {
    if before == words { format!("{words}\u{a0}") } else { words.to_owned() }
}

/// Adds the announcer to a tree. It's always there, so that changing what it holds is heard as a change; it's polite,
/// so what it says waits for what the screen reader is saying.
pub fn announcer(update: &mut TreeUpdate, voice: &str) {
    let mut said = Node::new(Says::Status);
    said.set_live(Live::Polite);
    said.set_live_atomic();
    said.set_label(voice);
    said.set_bounds(Rect { x0: 0.0, y0: 0.0, x1: 0.0, y1: 0.0 });
    if let Some((_, window)) = update.nodes.iter_mut().find(|(id, _)| *id == Id(NodeId::ROOT.0)) {
        window.push_child(ANNOUNCER);
    }
    update.nodes.push((ANNOUNCER, said));
}

/// What is said on arriving at a screen: its heading and the first words under it.
pub fn arrival(scene: &Scene) -> String {
    let shown = scene.nodes.iter().filter_map(|node| node.access.as_ref()).filter(|access| !access.hidden);
    let heading = shown.clone().find(|access| access.role == Role::Heading);
    let lead = shown.filter(|access| access.role == Role::Text && !access.label.is_empty()).take(2);
    let words: Vec<&str> =
        heading.into_iter().chain(lead).map(|access| access.label.trim_end_matches(['.', ' '])).collect();
    words.join(". ")
}

/// What each of ours is to a screen reader. Nothing is left a group that is more than one.
pub fn says(role: Role) -> Says {
    match role {
        Role::Group => Says::Group,
        Role::Heading => Says::Heading,
        Role::Text => Says::Label,
        Role::Button => Says::Button,
        Role::Link => Says::Link,
        Role::Image => Says::Image,
        Role::TextField => Says::TextInput,
        Role::SearchField => Says::SearchInput,
        Role::Slider => Says::Slider,
        Role::Alert => Says::Alert,
        Role::Status => Says::Status,
        Role::Main => Says::Main,
        Role::List => Says::List,
        Role::ListItem => Says::ListItem,
        Role::Tab => Says::Tab,
        Role::TabList => Says::TabList,
        Role::Toolbar => Says::Toolbar,
        Role::Progress => Says::ProgressIndicator,
        Role::Navigation => Says::Navigation,
        Role::Timer => Says::Timer,
        Role::Checkbox => Says::CheckBox,
        Role::Switch => Says::Switch,
        Role::Radio => Says::RadioButton,
        Role::RadioGroup => Says::RadioGroup,
        Role::ComboBox => Says::ComboBox,
        Role::Region => Says::Region,
        Role::Form => Says::Form,
        Role::Row => Says::Row,
        Role::Cell => Says::GridCell,
    }
}

pub fn tree(scene: &Scene, scale: f32, focused: Option<NodeId>) -> TreeUpdate {
    let bounds = |rect: witty_scene::Rect| {
        let pixel = |points: f32| f64::from(points * scale);
        Rect { x0: pixel(rect.x), y0: pixel(rect.y), x1: pixel(rect.right()), y1: pixel(rect.bottom()) }
    };
    let mut nodes: Vec<(Id, Node)> = Vec::new();
    let mut children = Vec::new();
    let mut places: HashMap<NodeId, usize> = HashMap::new();
    for node in &scene.nodes {
        // Something to use that has no words is still there to reach, and says what it can do.
        let unwritten;
        let access = match &node.access {
            Some(access) => access,
            None if node.focus.is_some() || node.action.is_some() => {
                unwritten = Access::new(Role::Button, "");
                &unwritten
            }
            None => continue,
        };
        if access.hidden {
            continue;
        }
        // A tree with one name twice ends the app, so only the first is told.
        if places.contains_key(&node.id) {
            log::warn!("Two parts of the screen share a name; only the first is told: {}", access.label);
            continue;
        }
        let mut spoken = Node::new(says(access.role));
        if access.selected {
            spoken.set_selected(true);
        }
        if let Some(open) = access.expanded {
            spoken.set_expanded(open);
        }
        if let Some(checked) = access.checked {
            spoken.set_toggled(match checked {
                Checked::No => Toggled::False,
                Checked::Yes => Toggled::True,
                Checked::Mixed => Toggled::Mixed,
            });
        }
        if access.disabled {
            spoken.set_disabled();
        }
        if let Some(range) = access.range {
            spoken.set_min_numeric_value(range.min);
            spoken.set_max_numeric_value(range.max);
            spoken.set_numeric_value(range.now);
            if let Some(step) = range.step {
                spoken.set_numeric_value_step(step);
            }
        }
        // Errors and states are said when they appear or change, but wait their turn.
        if matches!(access.role, Role::Alert | Role::Status) {
            spoken.set_live(Live::Polite);
        }
        // A heading that doesn't say how deep it is, is the page's own.
        let level = if access.role == Role::Heading { access.level.max(1) } else { access.level };
        if level > 0 {
            spoken.set_level(level.into());
        }
        if let Some((at, all)) = access.place {
            spoken.set_position_in_set(at);
            spoken.set_size_of_set(all);
        }
        // Plain text is its own content; everything else has a name.
        match access.role {
            Role::Text => spoken.set_value(access.label.as_str()),
            _ => spoken.set_label(access.label.as_str()),
        }
        if let Some(value) = &access.value {
            match access.role {
                Role::Button | Role::Link | Role::Text | Role::ListItem => spoken.set_description(value.as_str()),
                _ => spoken.set_value(value.as_str()),
            }
        }
        spoken.set_bounds(bounds(scene.on_screen(node).0));
        // A slider is moved a step at a time, or to a place, as its keys do.
        if access.role == Role::Slider && access.range.is_some() && !access.disabled && node.action.is_some() {
            spoken.add_action(Asked::Increment);
            spoken.add_action(Asked::Decrement);
            spoken.add_action(Asked::SetValue);
        }
        // Something that can't be used now has no actions, so that a screen reader doesn't offer any.
        if node.action.is_some() && !access.disabled {
            spoken.add_action(Asked::Click);
        }
        if node.focus.is_some() {
            spoken.add_action(Asked::Focus);
        }
        if node.scroller.is_some() {
            spoken.add_action(Asked::ScrollIntoView);
        }
        let id = Id(node.id.0);
        let inside = access.parent.and_then(|parent| places.get(&parent)).copied();
        match inside {
            Some(parent) => nodes[parent].1.push_child(id),
            None => children.push(id),
        }
        places.insert(node.id, nodes.len());
        nodes.push((id, spoken));
    }
    let focus = focused.filter(|id| places.contains_key(id)).unwrap_or(NodeId::ROOT);
    let focus = Id(focus.0);

    let mut window = Node::new(Says::Window);
    window.set_label(scene.title.as_str());
    window.set_bounds(bounds(witty_scene::Rect::new(0.0, 0.0, scene.size.0, scene.size.1)));
    window.set_children(children);
    nodes.push((Id(NodeId::ROOT.0), window));
    TreeUpdate { nodes, tree: Some(TreeInfo::new(Id(NodeId::ROOT.0))), tree_id: TreeId::ROOT, focus }
}

pub use system::Adapter;

/// What screen readers ask for, kept until the window's thread gets to it.
#[derive(Clone)]
pub struct Requests {
    pub queue: std::sync::Arc<std::sync::Mutex<Vec<Request>>>,
    pub waker: crate::Waker,
}

pub enum Request {
    /// A screen reader has started, and needs the whole tree.
    Tree,
    Do(Asked, NodeId),
    /// A screen reader set a slider to a number of its range.
    Set(NodeId, f64),
}

impl Requests {
    fn push(&self, request: Request) {
        self.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(request);
        self.waker.wake();
    }
}

impl accesskit::ActivationHandler for Requests {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.push(Request::Tree);
        None
    }
}

impl accesskit::ActionHandler for Requests {
    fn do_action(&mut self, request: accesskit::ActionRequest) {
        let target = NodeId(request.target_node.0);
        match (request.action, request.data) {
            (Asked::SetValue, Some(accesskit::ActionData::NumericValue(to))) => self.push(Request::Set(target, to)),
            (action, _) => self.push(Request::Do(action, target)),
        }
    }
}

impl accesskit::DeactivationHandler for Requests {
    fn deactivate_accessibility(&mut self) {}
}

#[cfg(target_os = "macos")]
mod system {
    use raw_window_handle::RawWindowHandle;

    pub struct Adapter(accesskit_macos::SubclassingAdapter);

    impl Adapter {
        pub fn new(
            _: &dyn winit::event_loop::ActiveEventLoop,
            window: RawWindowHandle,
            requests: super::Requests,
        ) -> Option<Self> {
            let RawWindowHandle::AppKit(handle) = window else { return None };
            // SAFETY: the view is the window's own, which outlives this adapter, and this is the main thread.
            let adapter = unsafe {
                accesskit_macos::SubclassingAdapter::new(handle.ns_view.as_ptr(), requests.clone(), requests)
            };
            Some(Self(adapter))
        }

        pub fn update(&mut self, tree: impl FnOnce() -> accesskit::TreeUpdate) {
            if let Some(events) = self.0.update_if_active(tree) {
                events.raise();
            }
        }

        pub fn window_focus(&mut self, focused: bool) {
            if let Some(events) = self.0.update_view_focus_state(focused) {
                events.raise();
            }
        }
    }
}

// An Apple TV has the same UIKit accessibility as an iPhone, so the same adapter serves it: VoiceOver there reads
// these elements and moves between them.
#[cfg(any(target_os = "ios", target_os = "tvos", target_os = "visionos"))]
mod system {
    use raw_window_handle::RawWindowHandle;

    pub struct Adapter(accesskit_ios::SubclassingAdapter);

    impl Adapter {
        pub fn new(
            _: &dyn winit::event_loop::ActiveEventLoop,
            window: RawWindowHandle,
            requests: super::Requests,
        ) -> Option<Self> {
            let RawWindowHandle::UiKit(handle) = window else { return None };
            // SAFETY: the view is the window's own, which outlives this adapter, and this is the main thread.
            let adapter = unsafe {
                accesskit_ios::SubclassingAdapter::new(
                    handle.ui_view.as_ptr(),
                    requests.clone(),
                    requests.clone(),
                    requests,
                )
            };
            Some(Self(adapter))
        }

        pub fn update(&mut self, tree: impl FnOnce() -> accesskit::TreeUpdate) {
            if let Some(events) = self.0.update_if_active(tree) {
                events.raise();
            }
        }

        pub fn window_focus(&mut self, _: bool) {}
    }
}

#[cfg(windows)]
mod system {
    use raw_window_handle::RawWindowHandle;

    pub struct Adapter(accesskit_windows::SubclassingAdapter);

    impl Adapter {
        pub fn new(
            _: &dyn winit::event_loop::ActiveEventLoop,
            window: RawWindowHandle,
            requests: super::Requests,
        ) -> Option<Self> {
            let RawWindowHandle::Win32(handle) = window else { return None };
            let window = accesskit_windows::HWND(handle.hwnd.get() as *mut _);
            Some(Self(accesskit_windows::SubclassingAdapter::new(window, requests.clone(), requests)))
        }

        pub fn update(&mut self, tree: impl FnOnce() -> accesskit::TreeUpdate) {
            if let Some(events) = self.0.update_if_active(tree) {
                events.raise();
            }
        }

        pub fn window_focus(&mut self, _: bool) {}
    }
}

/// Vega's screen reader knows nothing of an app that draws itself, so what has focus is read out through the system's
/// voice, while the person has the reader on.
#[cfg(vega)]
mod system {
    use accesskit::{Role, Toggled, TreeUpdate};

    /// What was read last: what the app said, and what has focus.
    #[derive(Default)]
    pub struct Adapter {
        said: String,
        focus: String,
        news: Vec<String>,
    }

    impl Adapter {
        pub fn update(&mut self, tree: impl FnOnce() -> TreeUpdate) {
            let Some(host) = crate::host::current().filter(|host| host.reads()) else { return *self = Self::default() };
            let tree = tree();
            let said = words(&tree, super::ANNOUNCER);
            let focus = words(&tree, tree.focus);
            // An alert or a state is read when it appears or changes, as the other systems' readers do.
            let news: Vec<String> = tree
                .nodes
                .iter()
                .filter(|(id, node)| *id != super::ANNOUNCER && matches!(node.role(), Role::Alert | Role::Status))
                .filter_map(|(_, node)| node.label().filter(|label| !label.is_empty()).map(str::to_owned))
                .collect();
            let new =
                [(&said, &self.said), (&focus, &self.focus)].map(|(now, before)| if now == before { "" } else { now });
            let fresh = news.iter().filter(|one| !self.news.contains(one)).map(String::as_str);
            let new = new.into_iter().filter(|part| !part.is_empty()).chain(fresh).collect::<Vec<_>>();
            let new = new.join(". ");
            let new = new.trim_matches([' ', '.', '\u{a0}']);
            if !new.is_empty() {
                host.read(new);
            }
            *self = Self { said, focus, news };
        }

        pub fn window_focus(&mut self, _: bool) {}
    }

    /// Something's name, what it is, how it is and where it is among others, as a screen reader says it.
    fn words(tree: &TreeUpdate, id: accesskit::NodeId) -> String {
        let Some((_, node)) = tree.nodes.iter().find(|(node, _)| *node == id) else { return String::new() };
        let kind = match node.role() {
            Role::Button => "button",
            Role::Link => "link",
            Role::TextInput | Role::SearchInput => "text field",
            Role::Slider => "slider",
            Role::Tab => "tab",
            Role::CheckBox => "tick box",
            Role::Switch => "switch",
            Role::RadioButton => "choice",
            Role::ComboBox => "list to choose from",
            _ => "",
        };
        let on = match node.toggled() {
            Some(Toggled::True) => "on",
            Some(Toggled::False) => "off",
            Some(Toggled::Mixed) => "partly on",
            None if node.is_selected() == Some(true) => "chosen",
            None => "",
        };
        let place = node.position_in_set().zip(node.size_of_set());
        let place = place.map(|(at, all)| format!("{at} of {all}")).unwrap_or_default();
        [
            node.label().unwrap_or_default(),
            node.value().unwrap_or_default(),
            kind,
            on,
            if node.is_disabled() { "can't be used now" } else { "" },
            node.description().unwrap_or_default(),
            &place,
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
    }
}

#[cfg(any(all(target_os = "linux", not(vega)), target_os = "freebsd"))]
mod system {
    use raw_window_handle::RawWindowHandle;

    pub struct Adapter(accesskit_unix::Adapter);

    impl Adapter {
        pub fn new(
            _: &dyn winit::event_loop::ActiveEventLoop,
            _: RawWindowHandle,
            requests: super::Requests,
        ) -> Option<Self> {
            Some(Self(accesskit_unix::Adapter::new(requests.clone(), requests.clone(), requests)))
        }

        pub fn update(&mut self, tree: impl FnOnce() -> accesskit::TreeUpdate) {
            self.0.update_if_active(tree);
        }

        pub fn window_focus(&mut self, focused: bool) {
            self.0.update_window_focus_state(focused);
        }
    }
}

#[cfg(target_os = "android")]
mod system {
    use accesskit_android::InjectingAdapter;
    use raw_window_handle::RawWindowHandle;
    use winit::platform::android::ActiveEventLoopExtAndroid;

    pub struct Adapter(InjectingAdapter);

    impl Adapter {
        pub fn new(
            event_loop: &dyn winit::event_loop::ActiveEventLoop,
            _: RawWindowHandle,
            requests: super::Requests,
        ) -> Option<Self> {
            let app = event_loop.android_app();
            let adapter = crate::activity::with_java(app, |env, activity| {
                let view = crate::activity::view(env, activity)?;
                Ok(InjectingAdapter::new(env, &view, requests.clone(), requests))
            });
            adapter.map(Self).map_err(|error| log::error!("No screen reader support: {error}")).ok()
        }

        pub fn update(&mut self, tree: impl FnOnce() -> accesskit::TreeUpdate) {
            self.0.update_if_active(tree);
        }

        pub fn window_focus(&mut self, _: bool) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use witty_scene::{Access, Action, Focus, Paint, Theme};

    #[test]
    fn what_is_drawn_is_what_is_spoken() {
        let mut scene = Scene::new("Home", (100.0, 50.0), &Theme::default());
        scene.push("decoration", witty_scene::Rect::default(), None, Paint::None);
        let play = scene.push("play", witty_scene::Rect::new(10.0, 10.0, 20.0, 10.0), None, Paint::None);
        play.access = Some(Access::new(Role::Button, "Play"));
        play.action = Some(Action::Back);
        play.focus = Some(Focus { order: 1, group: None });
        let id = play.id;

        let update = tree(&scene, 2.0, Some(id));
        assert_eq!(update.focus, Id(id.0));
        assert_eq!(update.nodes.len(), 2);
        let (_, spoken) = &update.nodes[0];
        assert_eq!((spoken.role(), spoken.label()), (Says::Button, Some("Play")));
        assert_eq!(spoken.bounds(), Some(Rect { x0: 20.0, y0: 20.0, x1: 60.0, y1: 40.0 }));
        assert!(spoken.supports_action(Asked::Click));
        assert_eq!(tree(&scene, 2.0, Some(NodeId::of("gone"))).focus, Id(NodeId::ROOT.0));
    }

    #[test]
    fn a_name_used_twice_is_told_once() {
        let mut scene = Scene::new("Home", (100.0, 50.0), &Theme::default());
        for label in ["First", "Second"] {
            let node = scene.push("twice", witty_scene::Rect::default(), None, Paint::None);
            node.access = Some(Access::new(Role::Button, label));
        }
        let update = tree(&scene, 1.0, None);
        assert_eq!(update.nodes.len(), 2);
        assert_eq!(update.nodes[0].1.label(), Some("First"));
    }

    /// What the node of a scene that says `access` is, to a screen reader.
    fn spoken(access: Access) -> Node {
        let mut scene = Scene::new("Page", (100.0, 50.0), &Theme::default());
        scene.push("it", witty_scene::Rect::new(0.0, 0.0, 10.0, 10.0), None, Paint::None).access = Some(access);
        tree(&scene, 1.0, None).nodes.remove(0).1
    }

    #[test]
    fn a_tick_is_a_check_box_that_is_on_off_or_halfway() {
        use witty_scene::Checked;
        for (checked, toggled) in
            [(Checked::Yes, Toggled::True), (Checked::No, Toggled::False), (Checked::Mixed, Toggled::Mixed)]
        {
            let node = spoken(Access::new(Role::Checkbox, "Select track 1").checked(checked));
            assert_eq!((node.role(), node.toggled()), (Says::CheckBox, Some(toggled)));
        }
        let switch = spoken(Access::new(Role::Switch, "Shuffle").checked(true));
        assert_eq!((switch.role(), switch.toggled()), (Says::Switch, Some(Toggled::True)));
        let radio = spoken(Access::new(Role::Radio, "Large").checked(false));
        assert_eq!((radio.role(), radio.toggled()), (Says::RadioButton, Some(Toggled::False)));
        assert_eq!(spoken(Access::new(Role::Button, "Play")).toggled(), None, "a button has no state");
    }

    #[test]
    fn states_and_ranges_are_told() {
        use witty_scene::Range;
        let seek = spoken(Access::new(Role::Slider, "Seek").range(Range::new(0.0, 200.0, 50.0)));
        assert_eq!(
            (seek.role(), seek.min_numeric_value(), seek.max_numeric_value(), seek.numeric_value()),
            (Says::Slider, Some(0.0), Some(200.0), Some(50.0))
        );
        let bar = spoken(Access::new(Role::Progress, "Download").range(Range::percent(40.0)));
        assert_eq!((bar.role(), bar.numeric_value()), (Says::ProgressIndicator, Some(40.0)));
        let tab = spoken(Access::new(Role::Tab, "Audio").selected(true).at(1, 3));
        assert_eq!((tab.is_selected(), tab.position_in_set(), tab.size_of_set()), (Some(true), Some(1), Some(3)));
        let menu = spoken(Access::new(Role::ComboBox, "Sort").value("Newest"));
        assert_eq!((menu.role(), menu.value()), (Says::ComboBox, Some("Newest")));
        let off = spoken(Access::new(Role::Button, "Soon").disabled(true));
        assert!(off.is_disabled());
        assert!(!spoken(Access::new(Role::Button, "Now")).is_disabled());
        for (ours, theirs) in [
            (Role::TabList, Says::TabList),
            (Role::RadioGroup, Says::RadioGroup),
            (Role::Region, Says::Region),
            (Role::Form, Says::Form),
            (Role::Status, Says::Status),
            (Role::SearchField, Says::SearchInput),
            (Role::Row, Says::Row),
            (Role::Cell, Says::GridCell),
        ] {
            assert_eq!(spoken(Access::new(ours, "x")).role(), theirs);
        }
    }

    #[test]
    fn a_slider_can_be_stepped_and_set_by_a_screen_reader() {
        use witty_scene::Range;
        let mut scene = Scene::new("Page", (100.0, 50.0), &Theme::default());
        let node = scene.push("seek", witty_scene::Rect::new(0.0, 0.0, 10.0, 10.0), None, Paint::None);
        node.access = Some(Access::new(Role::Slider, "Seek").range(Range::new(0.0, 20.0, 5.0)));
        node.action = Some(Action::Back);
        let slider = &tree(&scene, 1.0, None).nodes[0].1;
        for action in [Asked::Increment, Asked::Decrement, Asked::SetValue] {
            assert!(slider.supports_action(action), "{action:?}");
        }
        // What isn't a slider has none of them.
        assert!(!spoken_with_action(Access::new(Role::Button, "Play")).supports_action(Asked::Increment));
    }

    fn spoken_with_action(access: Access) -> Node {
        let mut scene = Scene::new("Page", (100.0, 50.0), &Theme::default());
        let node = scene.push("it", witty_scene::Rect::new(0.0, 0.0, 10.0, 10.0), None, Paint::None);
        node.access = Some(access);
        node.action = Some(Action::Back);
        tree(&scene, 1.0, None).nodes.remove(0).1
    }

    #[test]
    fn something_that_cannot_be_used_is_not_offered_to_press() {
        let mut scene = Scene::new("Page", (100.0, 50.0), &Theme::default());
        let node = scene.push("it", witty_scene::Rect::new(0.0, 0.0, 10.0, 10.0), None, Paint::None);
        node.access = Some(Access::new(Role::Radio, "Soon").checked(false).disabled(true));
        node.action = Some(Action::Back);
        assert!(!tree(&scene, 1.0, None).nodes[0].1.supports_action(Asked::Click));
    }

    #[test]
    fn arriving_says_the_heading_and_the_first_words() {
        let mut scene = Scene::new("Pair", (100.0, 100.0), &Theme::default());
        let rect = witty_scene::Rect::new(0.0, 0.0, 10.0, 10.0);
        let paint = || Paint::Video;
        for (key, role, words) in [("a", Role::Text, "Scan the code."), ("b", Role::Heading, "Sign in")] {
            scene.push(key, rect, None, paint()).access = Some(Access::new(role, words));
        }
        assert_eq!(super::arrival(&scene), "Sign in. Scan the code");
    }
}
