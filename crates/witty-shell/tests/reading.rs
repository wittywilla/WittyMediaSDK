//! What a screen reader is given for real pages: Home and a title's page, as a phone, a desktop and a TV get them.

use accesskit::{Live, Node, NodeId as Id, Role as Says, TreeUpdate};
use witty_page::{Page, Space, parse};
use witty_paint::Text;
use witty_scene::{NodeId, Scene};
use witty_screens::scene::Theme;
use witty_shell::{announcer, said, tree, unnamed};

const FORMS: [(&str, (f32, f32)); 3] =
    [("phone", (393.0, 852.0)), ("desktop", (1440.0, 900.0)), ("tv", (1920.0, 1080.0))];

fn scene(screen: &str, form: &str, about: &str, size: (f32, f32)) -> Scene {
    let json = witty_mock_server::page(screen, form, about).unwrap();
    let space = Space { size, ..Space::default() };
    let mut text = Text::default();
    Page::new(parse(&json).unwrap(), space.clone(), &Theme::sample(), &mut text).scene(&space, None, &mut text)
}

fn node(update: &TreeUpdate, id: Id) -> &Node {
    &update.nodes.iter().find(|(at, _)| *at == id).unwrap_or_else(|| panic!("{id:?} isn't in the tree")).1
}

/// Every page the app can show, with a screen reader on.
fn pages() -> Vec<(String, Scene)> {
    let mut all = Vec::new();
    for (form, size) in FORMS {
        for (screen, about) in [("home", ""), ("detail", "104"), ("library", "1")] {
            all.push((format!("{screen} on a {form}"), scene(screen, form, about, size)));
        }
    }
    all
}

#[test]
fn everything_that_can_be_used_is_named() {
    for (name, scene) in pages() {
        let nameless: Vec<_> =
            unnamed(&scene).into_iter().map(|id| scene.node(id).map(|node| (node.rect, node.action.clone()))).collect();
        assert!(nameless.is_empty(), "{name} has things with no words for a screen reader: {nameless:?}");
    }
}

#[test]
fn every_focus_stop_is_in_the_tree_with_a_role_and_a_name() {
    for (name, scene) in pages() {
        let stops: Vec<NodeId> = scene.nodes.iter().filter(|node| node.focus.is_some()).map(|node| node.id).collect();
        assert!(!stops.is_empty(), "{name}");
        for stop in stops {
            let update = tree(&scene, 1.0, Some(stop));
            // Focus lands on the stop itself, so moving to it is announced.
            assert_eq!(update.focus, Id(stop.0), "{name}");
            let spoken = node(&update, Id(stop.0));
            assert_ne!(spoken.role(), Says::Window, "{name}");
            let words = spoken.label().or_else(|| spoken.value()).unwrap_or_default();
            assert!(!words.trim().is_empty(), "{name}: a stop with a {:?} has no name", spoken.role());
            assert!(spoken.supports_action(accesskit::Action::Focus), "{name}");
        }
    }
}

#[test]
fn rows_are_lists_whose_cards_know_their_place() {
    for (name, scene) in pages() {
        let update = tree(&scene, 1.0, None);
        assert_eq!(update.nodes.last().map(|(id, node)| (*id, node.role())), Some((Id(1), Says::Window)), "{name}");
        assert_eq!(update.nodes.last().and_then(|(_, window)| window.label()), Some(scene.title.as_str()), "{name}");
        let lists: Vec<_> = update.nodes.iter().filter(|(_, node)| node.role() == Says::List).collect();
        assert!(!lists.is_empty(), "{name} has no lists");
        for (_, list) in lists {
            assert!(list.label().is_some_and(|label| !label.is_empty()), "{name}: a list has no name");
            let cards = list.children();
            let mut at = 0;
            for card in cards {
                let card = node(&update, *card);
                // The "See all" button is the row's, not one of its items.
                if card.size_of_set().is_none() {
                    continue;
                }
                // A row that hasn't had all its cards yet still says how long it will be.
                at += 1;
                let (place, all) = (card.position_in_set().unwrap_or(0), card.size_of_set().unwrap());
                assert!(place == at && place <= all, "{name}: card {at} is {place} of {all}");
            }
        }
    }
}

#[test]
fn a_heading_has_a_level_and_the_page_is_its_main_part() {
    let library = scene("library", "phone", "1", (393.0, 852.0));
    let update = tree(&library, 1.0, None);
    let heading = update.nodes.iter().find(|(_, node)| node.role() == Says::Heading).expect("a library has a title");
    assert_eq!((heading.1.label(), heading.1.level()), (Some("Movies"), Some(1)));
    assert!(update.nodes.iter().any(|(_, node)| node.role() == Says::Main));
}

#[test]
fn a_title_page_names_its_play_button() {
    let scene = scene("detail", "tv", "104", (1920.0, 1080.0));
    let update = tree(&scene, 1.0, None);
    let play = update.nodes.iter().find(|(_, node)| node.role() == Says::Button && node.label() == Some("Play"));
    assert!(play.is_some_and(|(_, node)| node.supports_action(accesskit::Action::Click)));
    assert!(update.nodes.iter().any(|(_, node)| node.role() == Says::Region && node.label() == Some("Movie 4")));
}

#[test]
fn things_said_by_themselves_are_polite() {
    let mut scene = scene("home", "phone", "", (393.0, 852.0));
    scene.title = "Another page".into();
    let mut update = tree(&scene, 1.0, None);
    announcer(&mut update, &said("", &scene.title));
    let (id, announcement) = update.nodes.last().unwrap();
    assert_eq!(
        (announcement.role(), announcement.live(), announcement.label()),
        (Says::Status, Some(Live::Polite), Some("Another page"))
    );
    // The window holds it, so a screen reader finds it among the page's own.
    assert!(node(&update, Id(1)).children().contains(id));
    // The same words again are still a change.
    assert_ne!(said("Another page", "Another page"), "Another page");
    assert_eq!(said("Another page", "Saved"), "Saved");
}
