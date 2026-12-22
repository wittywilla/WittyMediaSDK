//! What a screen reader is told about a page: every role of WittyScreens' is something of its own, and what can be on
//! or chosen says whether it is.

use witty_page::{Page, Space, parse, role_of};
use witty_scene::{Checked, Role, Scene};
use witty_screens::scene::Theme;
use witty_text::Text;

/// A page of the nodes given, in place of what Home has.
fn document(children: serde_json::Value) -> Vec<u8> {
    let mut page: serde_json::Value =
        serde_json::from_slice(&witty_mock_server::page("home", "desktop", "").unwrap()).unwrap();
    page["root"]["children"] = children;
    serde_json::to_vec(&page).unwrap()
}

fn scene_of(json: &[u8], text: &mut Text) -> (Page, Scene) {
    let space = Space { size: (1440.0, 2400.0), ..Space::default() };
    let mut page = Page::new(parse(json).unwrap(), space.clone(), &Theme::sample(), text);
    let scene = page.scene(&space, None, text);
    (page, scene)
}

fn access<'a>(scene: &'a Scene, role: Role, label: &str) -> &'a witty_scene::Access {
    scene
        .nodes
        .iter()
        .filter_map(|node| node.access.as_ref())
        .find(|access| access.role == role && access.label.contains(label))
        .unwrap_or_else(|| panic!("no {role:?} named {label}"))
}

fn tracks(first_ticked: bool) -> serde_json::Value {
    let toggle = |n: u32| serde_json::json!({"type": "command", "op": "track.toggle", "item": format!("t{n}")});
    let track = |n: u32, ticked: bool| {
        serde_json::json!({"type": "Track", "id": format!("t{n}"),
            "props": {"number": n, "title": format!("Song {n}"), "checked": ticked, "toggle": toggle(n), "durationSec": 180},
            "action": {"type": "play", "item": format!("t{n}")}})
    };
    serde_json::json!([{"type": "TrackList", "id": "tracks", "props": {"title": "Tracks"},
        "children": [track(1, first_ticked), track(2, false)]}])
}

#[test]
fn a_ticked_track_is_a_checkbox_that_is_checked() {
    let mut text = Text::default();
    let (mut page, scene) = scene_of(&document(tracks(true)), &mut text);
    assert_eq!(access(&scene, Role::Checkbox, "Song 1").checked, Some(Checked::Yes));
    assert_eq!(access(&scene, Role::Checkbox, "Song 2").checked, Some(Checked::No));
    // A press on its tick is the toggle, which the server answers with the page as it is then.
    let tick = scene
        .nodes
        .iter()
        .find(|node| node.access.as_ref().is_some_and(|a| a.role == Role::Checkbox && a.label.contains("Song 1")))
        .unwrap();
    assert!(tick.action.is_some() && tick.focus.is_some(), "the tick can be pressed and reached");
    let at = scene.on_screen(tick).0;
    let hit = scene.hit(at.x + at.w / 2.0, at.y + at.h / 2.0).unwrap();
    assert_eq!(hit.action, tick.action);
    page.replace(parse(&document(tracks(false))).unwrap(), &mut text);
    let space = Space { size: (1440.0, 2400.0), ..Space::default() };
    let scene = page.scene(&space, Some(&scene), &mut text);
    assert_eq!(access(&scene, Role::Checkbox, "Song 1").checked, Some(Checked::No));
    // The row itself is not the tick.
    assert_eq!(access(&scene, Role::ListItem, "Song 1").checked, None);
}

#[test]
fn a_switch_row_is_a_switch_and_a_choice_row_a_combo_box() {
    let mut text = Text::default();
    let row = |id: &str, control: serde_json::Value| {
        serde_json::json!({"type": "ListItem", "id": id,
            "props": {"title": format!("Setting {id}"), "control": control},
            "action": {"type": "command", "op": "setting.set", "item": id}})
    };
    let json =
        document(serde_json::json!([{"type": "List", "id": "form", "props": {"title": "Settings"}, "children": [
            row("a", serde_json::json!({"type": "switch", "value": true})),
            row("b", serde_json::json!({"type": "switch", "value": false, "disabled": true})),
            row("c", serde_json::json!({"type": "select", "value": "two", "options": [
                {"value": "one", "label": "First"}, {"value": "two", "label": "Second"}]})),
        ]}]));
    let (_, scene) = scene_of(&json, &mut text);
    let on = access(&scene, Role::Switch, "Setting a");
    assert_eq!((on.checked, on.disabled), (Some(Checked::Yes), false));
    let off = access(&scene, Role::Switch, "Setting b");
    assert_eq!((off.checked, off.disabled), (Some(Checked::No), true));
    let choice = access(&scene, Role::ComboBox, "Setting c");
    assert_eq!((choice.value.as_deref(), choice.expanded), (Some("Second"), Some(false)));
}

#[test]
fn tabs_are_in_a_tab_list_and_the_shown_one_is_selected() {
    let mut text = Text::default();
    let tab = |id: &str, shown: bool| {
        serde_json::json!({"type": "Tab", "id": id, "props": {"label": id, "selected": shown},
            "action": {"type": "navigate", "to": format!("/{id}")}})
    };
    let json = document(serde_json::json!([{"type": "Tabs", "id": "strip", "children": [
        tab("Albums", true), tab("Artists", false)]}]));
    let (_, scene) = scene_of(&json, &mut text);
    assert!(scene.nodes.iter().any(|node| node.access.as_ref().is_some_and(|a| a.role == Role::TabList)));
    let shown = access(&scene, Role::Tab, "Albums");
    assert!(shown.selected && shown.label == "Albums", "{shown:?}");
    assert!(!access(&scene, Role::Tab, "Artists").selected);
    assert_eq!(shown.place, Some((1, 2)));
}

/// Every role WittyScreens says (its normaliser, its stage and its frame), and what a screen reader is to be told.
const ROLES: &[(&str, Option<Role>)] = &[
    ("main", Some(Role::Main)),
    ("heading", Some(Role::Heading)),
    ("button", Some(Role::Button)),
    ("link", Some(Role::Link)),
    ("img", Some(Role::Image)),
    ("list", Some(Role::List)),
    ("grid", Some(Role::List)),
    ("listitem", Some(Role::ListItem)),
    ("tab", Some(Role::Tab)),
    ("tablist", Some(Role::TabList)),
    ("toolbar", Some(Role::Toolbar)),
    ("searchbox", Some(Role::SearchField)),
    ("alert", Some(Role::Alert)),
    ("status", Some(Role::Status)),
    ("text", Some(Role::Text)),
    ("navigation", Some(Role::Navigation)),
    ("timer", Some(Role::Timer)),
    ("checkbox", Some(Role::Checkbox)),
    ("region", Some(Role::Region)),
    ("form", Some(Role::Form)),
    ("row", Some(Role::Row)),
    ("gridcell", Some(Role::Cell)),
    // What the page means to be one: a slide, a banner that does nothing, the view of a module.
    ("group", Some(Role::Group)),
    ("none", None),
    ("separator", None),
    // What it doesn't say yet, but a screen reader knows.
    ("switch", Some(Role::Switch)),
    ("radio", Some(Role::Radio)),
    ("radiogroup", Some(Role::RadioGroup)),
    ("combobox", Some(Role::ComboBox)),
    ("slider", Some(Role::Slider)),
    ("progressbar", Some(Role::Progress)),
    ("meter", Some(Role::Progress)),
    ("textbox", Some(Role::TextField)),
];

#[test]
fn every_role_is_what_it_says_and_only_a_group_is_a_group() {
    for (name, role) in ROLES {
        assert_eq!(role_of(name), *role, "{name}");
        if *name != "group" {
            assert_ne!(role_of(name), Some(Role::Group), "{name} is no group");
        }
    }
}

#[test]
fn a_home_page_is_told_with_headings_and_lists() {
    let mut text = Text::default();
    let (_, scene) = scene_of(&witty_mock_server::page("home", "desktop", "").unwrap(), &mut text);
    let roles: Vec<Role> = scene.nodes.iter().filter_map(|node| Some(node.access.as_ref()?.role)).collect();
    assert!(roles.contains(&Role::Heading) && roles.contains(&Role::List));
}
