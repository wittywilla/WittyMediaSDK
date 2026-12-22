// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which look live TV has: the guide, and whatever else shows channels (what is on now and next, the
//! small guide over a picture, a channel's banner). Every app and the server ask here.

/// The looks of live TV, as the catalogue's `tvThemes` names them.
pub const TV_LOOKS: [&str; 8] = ["modern", "classic", "satellite", "teletext", "listings", "bigpicture", "outline", "compact"];
/// The look a person or a page makes of their own colours. Only they choose it: no theme suggests it.
const CUSTOM: &str = "custom";

/// The look live TV has. `chosen` is what somebody chose, the first of them that is a look: the
/// person's, then the page's. Without one it is the chosen theme's `tvTheme`, then that of the app's look
/// (the experience), then modern. A name that isn't a look counts as not given; "" is none.
pub fn tv_look(chosen: &[&str], theme: &str, experience: &str) -> &'static str {
    let known = |name: &str| TV_LOOKS.into_iter().find(|l| *l == name);
    let own = |name: &&str| known(name).or_else(|| (*name == CUSTOM).then_some(CUSTOM));
    chosen.iter().find_map(own).or_else(|| known(theme)).or_else(|| known(experience)).unwrap_or(TV_LOOKS[0])
}
