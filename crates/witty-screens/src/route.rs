// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Places in the app and the pages they open: the catalogue's and the modules'. Every app and the
//! server find a page for a path with [`ModuleSet::route`](crate::ModuleSet::route), so none matches
//! paths its own way.

use std::collections::BTreeMap;

wire! {
    /// A place in the app and the page it opens.
    RouteSpec {
        /// The path, with `{name}` for a part that varies: `/tv/watch/{key}`.
        pattern: String,
        ;
        /// The ID of the page it opens.
        page: String,
        /// Or the app's own screen it opens: settings, the player.
        native: String,
        /// What the page is given, by name: `{name}` takes that part of the path, `?name` that part of
        /// the query (left out when the query has none), anything else is given as it is.
        params: BTreeMap<String, String>,
    }
}

/// A page found for a path, and what it is given. A server renders the page with `params` as
/// [`RenderContext::vars`](crate::RenderContext::vars), so `$key` in its sections and a NativeView's
/// props (which reach a module's view as its `params`) stand for them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The page's ID, or "" for one of the app's own screens.
    pub page: String,
    /// The app's own screen, or "".
    pub native: String,
    /// What it is given.
    pub params: BTreeMap<String, String>,
}

fn segments(path: &str) -> Vec<&str> {
    path.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect()
}

fn hole(segment: &str) -> Option<&str> {
    segment.strip_prefix('{').and_then(|s| s.strip_suffix('}'))
}

/// Undoes `%XX` and, in a query, `+`.
fn decode(s: &str, query: bool) -> String {
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                    out.push(h * 16 + l);
                    i += 3;
                    continue;
                }
                out.push(b'%');
            }
            b'+' if query => out.push(b' '),
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl RouteSpec {
    /// What the page is given for `path` (with its query, if any), or `None` when the path isn't
    /// this route's.
    pub fn matches(&self, path: &str) -> Option<BTreeMap<String, String>> {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let (want, have) = (segments(&self.pattern), segments(path));
        if want.len() != have.len() {
            return None;
        }
        let mut parts = BTreeMap::new();
        for (w, h) in want.iter().zip(&have) {
            match hole(w) {
                Some(name) => {
                    parts.insert(name, decode(h, false));
                }
                None if w == h => {}
                None => return None,
            }
        }
        let asked: BTreeMap<String, String> = query
            .split('&')
            .filter(|kv| !kv.is_empty())
            .map(|kv| kv.split_once('=').unwrap_or((kv, "")))
            .map(|(k, v)| (decode(k, true), decode(v, true)))
            .collect();
        let mut out = BTreeMap::new();
        for (name, from) in &self.params {
            let value = match (hole(from), from.strip_prefix('?')) {
                (Some(part), _) => parts.get(part).cloned(),
                (None, Some(q)) => asked.get(q).cloned(),
                (None, None) => Some(from.clone()),
            };
            if let Some(v) = value {
                out.insert(name.clone(), v);
            }
        }
        Some(out)
    }

    /// The page a path of this route's opens: the one it names, or for `{id}` the one in that part of the path.
    fn page_at(&self, path: &str) -> String {
        let Some(name) = hole(&self.page) else { return self.page.clone() };
        let path = path.split_once('?').map_or(path, |(path, _)| path);
        let at = segments(&self.pattern).iter().position(|part| hole(part) == Some(name));
        at.and_then(|at| segments(path).get(at).map(|part| decode(part, false))).unwrap_or_default()
    }

    /// Whether some path would be taken by both routes.
    pub fn clashes(&self, other: &RouteSpec) -> bool {
        let (a, b) = (segments(&self.pattern), segments(&other.pattern));
        a.len() == b.len() && a.iter().zip(&b).all(|(x, y)| x == y || hole(x).is_some() || hole(y).is_some())
    }

    /// The names of the parts of the path that vary.
    pub fn holes(&self) -> impl Iterator<Item = &str> {
        segments(&self.pattern).into_iter().filter_map(hole)
    }
}

/// The first route that takes `path`, in order.
pub fn find<'r>(routes: impl IntoIterator<Item = &'r RouteSpec>, path: &str) -> Option<Found> {
    routes.into_iter().find_map(|r| r.matches(path).map(|params| Found { page: r.page_at(path), native: r.native.clone(), params }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_with_an_address_of_its_own_is_found_by_its_id() {
        let routes = &crate::catalogue::catalogue().routes;
        let page = |path: &str| find(routes, path).map(|found| found.page);
        assert_eq!(page("/page/sample").as_deref(), Some("sample"));
        assert_eq!(page("/page/my%20page?item=12&tab=a").as_deref(), Some("my page"));
        assert_eq!(page("/activity").as_deref(), Some("activity"));
        assert_eq!(page("/page"), None);
        let native = |path: &str| find(routes, path).map(|found| found.native);
        assert_eq!(native("/play/disc/discs/7?mode=title&chapter=2").as_deref(), Some("player"), "a module's own player");
        assert_eq!(find(routes, "/page/sample?item=12").unwrap().params["item"], "12");
    }
}
