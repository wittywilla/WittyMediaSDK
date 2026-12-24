// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A title page's row of buttons: the main one, two or three beside it, and the rest behind "More".
//!
//! WittyScreens draws the first `menuAfter` buttons of a `DetailHeader` and a "More" button, whose menu (see
//! `controls`) holds the others. So this only says how many that is, for the width the page is laid out for.

use serde_json::Value;
use witty_screens::{Document, Node, PropsExt};

use crate::Space;

/// What the server or its layout asked for, kept so that it can be worked out again when the window changes.
const ASKED: &str = "menuAsked";
const AFTER: &str = "menuAfter";

/// How many buttons stand on their own: the main one and two more, or three where the window is at least sixty times
/// the text's size wide. Fewer where the server asks for fewer.
fn shown(width: f32, text_scale: f32, asked: i64) -> i64 {
    let ours = if width >= 60.0 * 16.0 * text_scale { 4 } else { 3 };
    if asked > 0 { asked.min(ours) } else { ours }
}

/// Sets how many buttons of each title's header stand on their own.
pub(crate) fn apply(document: &mut Document, space: &Space) {
    fn walk(node: &mut Node, width: f32, text_scale: f32) {
        if node.component == "DetailHeader" && node.props.contains_key("actions") {
            let asked = match node.props.contains_key(ASKED) {
                true => node.props.int(ASKED, 0),
                false => node.props.int(AFTER, 0),
            };
            node.props.insert(ASKED.into(), Value::from(asked));
            node.props.insert(AFTER.into(), Value::from(shown(width, text_scale, asked)));
        }
        for child in &mut node.children {
            walk(child, width, text_scale);
        }
    }
    walk(&mut document.root, space.size.0, space.text_scale);
}

#[cfg(test)]
mod tests {
    use super::shown;

    /// Which of `count` buttons are on the page, and which behind "More": the split WittyScreens and the menu make.
    fn split(count: usize, width: f32, text_scale: f32, asked: i64) -> (Vec<usize>, Vec<usize>) {
        let after = shown(width, text_scale, asked) as usize;
        (0..count).partition(|&button| button < after)
    }

    #[test]
    fn a_phone_shows_the_main_button_and_two() {
        assert_eq!(split(7, 390.0, 1.0, 0), (vec![0, 1, 2], vec![3, 4, 5, 6]));
    }

    #[test]
    fn a_wide_window_shows_one_more() {
        assert_eq!(split(7, 960.0, 1.0, 0), (vec![0, 1, 2, 3], vec![4, 5, 6]));
    }

    #[test]
    fn larger_text_counts_as_less_room() {
        assert_eq!(split(5, 1280.0, 1.5, 0), (vec![0, 1, 2], vec![3, 4]));
    }

    #[test]
    fn fewer_asked_for_stays_fewer_and_more_is_cut() {
        assert_eq!(shown(1920.0, 1.0, 2), 2);
        assert_eq!(shown(1920.0, 1.0, 9), 4);
    }

    #[test]
    fn a_few_buttons_leave_nothing_behind_more() {
        assert_eq!(split(3, 390.0, 1.0, 0), (vec![0, 1, 2], vec![]));
    }
}
