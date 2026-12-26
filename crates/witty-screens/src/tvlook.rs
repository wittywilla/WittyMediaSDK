// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which look live TV has: the guide, and whatever else shows channels (what is on now and next, the
//! small guide over a picture, a channel's banner). Every app and the server ask here.

/// The looks of live TV, as the catalogue's `tvThemes` names them.
pub const TV_LOOKS: [&str; 10] =
    ["modern", "classic", "satellite", "teletext", "newspaper", "bigpicture", "outline", "compact", "daytime", "latenight"];
/// The look a person or an owner makes of their own colours. Only they choose it: no theme suggests it.
const CUSTOM: &str = "custom";

/// The look live TV has: the person's own (`mine`), else what the chosen theme goes with (its `tvTheme`), else
/// what the owner chose for everyone (`owner`: the source's `ownerLook`, or the page's `look`), else that of the
/// app's look (the experience), else modern. A name that isn't a look counts as not given; "" is none.
pub fn tv_look(mine: &str, theme: &str, owner: &str, experience: &str) -> &'static str {
    let known = |name: &str| TV_LOOKS.into_iter().find(|l| *l == name);
    let own = |name: &str| known(name).or_else(|| (name == CUSTOM).then_some(CUSTOM));
    own(mine).or_else(|| known(theme)).or_else(|| own(owner)).or_else(|| known(experience)).unwrap_or(TV_LOOKS[0])
}

/// What a page and a person call a look's settings, and what the rendered look calls them.
pub(crate) const LOOK_PROPS: [(&str, &str); 25] = [
    ("shape", "shape"),
    ("typeface", "typeface"),
    ("density", "density"),
    ("clock", "clock"),
    ("clockSide", "clockSide"),
    ("clockStyle", "clockStyle"),
    ("panelOpacity", "panelOpacity"),
    ("focusStyle", "focus"),
    ("focusWidth", "focusWidth"),
    ("motionMs", "motionMs"),
    ("progressStyle", "progressStyle"),
    ("badge", "badge"),
    ("pageNumber", "pageNumber"),
    ("keyColours", "keyColours"),
    ("banner", "banner"),
    ("nowLine", "nowLine"),
    ("showProgress", "progress"),
    ("episodeNames", "episodes"),
    ("descriptions", "descriptions"),
    ("previewDetails", "previewDetails"),
    ("logos", "logos"),
    ("art", "art"),
    ("previewSide", "side"),
    ("logoLook", "logoLook"),
    ("showNames", "names"),
];
