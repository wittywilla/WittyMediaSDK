//! What items have in common (genre, year, a module's own fields …): counting it, filtering by it,
//! and the order items are listed in.

use serde_json::Value;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use witty_api::{
    Problem,
    host::{Item, ItemDetail, ItemDetailSource, ItemDisc, ItemDiscFormat, ItemFacet, ItemFacetValue},
};

/// The most facets one call may name.
const MOST: usize = 16;
/// The most values one facet is counted for.
const VALUES: usize = 500;

/// Looks at one facet of an item.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Facet<'a> {
    Genre,
    Studio,
    Network,
    Certificate,
    Year,
    Decade,
    Kind,
    Module,
    ModuleKind,
    Library,
    Tag,
    Disc,
    /// A module's own field, as `<module>.<name>`.
    Field(&'a str),
}

impl<'a> Facet<'a> {
    fn named(name: &'a str) -> Result<Self, Problem> {
        Ok(match name {
            "genre" => Self::Genre,
            "studio" => Self::Studio,
            "network" => Self::Network,
            "certificate" => Self::Certificate,
            "year" => Self::Year,
            "decade" => Self::Decade,
            "kind" => Self::Kind,
            "module" => Self::Module,
            "moduleKind" => Self::ModuleKind,
            "library" => Self::Library,
            "tag" => Self::Tag,
            "disc" => Self::Disc,
            _ if name.split_once('.').is_some_and(|(m, f)| !m.is_empty() && !f.is_empty()) => Self::Field(name),
            _ => {
                return Err(Problem::new(400, "WM4052", "No such facet", format!("{name:?} isn't a facet"))
                    .fix("Use one listFacets names (genre, year, tag …), or a module's own field as <module>.<name>."));
            }
        })
    }

    /// What the item has of it.
    fn of(self, item: &Item, detail: &ItemDetail) -> Vec<String> {
        let year = || item.year.or(detail.year);
        match self {
            Self::Genre => detail.genres.clone(),
            Self::Studio => detail.studio.iter().cloned().collect(),
            Self::Network => detail.network.iter().cloned().collect(),
            Self::Certificate => detail.certificate.iter().cloned().collect(),
            Self::Year => year().iter().map(i64::to_string).collect(),
            Self::Decade => year().iter().map(|y| (y - y.rem_euclid(10)).to_string()).collect(),
            Self::Kind => vec![item.kind.clone()],
            Self::Module => item.module.iter().cloned().collect(),
            Self::ModuleKind => item.module_kind.iter().cloned().collect(),
            Self::Library => vec![item.library.clone()],
            Self::Tag => item.tags.clone(),
            Self::Disc => {
                let folder = detail.source == Some(ItemDetailSource::DiscFolder);
                let word = |d: &ItemDisc| match (d.format, folder) {
                    (ItemDiscFormat::Dvd, true) => "dvd-folder",
                    (ItemDiscFormat::Dvd, false) => "dvd-iso",
                    (ItemDiscFormat::Bluray, true) => "bluray-folder",
                    (ItemDiscFormat::Bluray, false) => "bluray-iso",
                    (ItemDiscFormat::Cd, _) => "cd-image",
                };
                detail.disc.iter().map(|d| word(d).to_owned()).collect()
            }
            Self::Field(name) => match item.fields.get(name) {
                Some(Value::Array(all)) => all.iter().filter_map(text).collect(),
                Some(v) => text(v).into_iter().collect(),
                None => Vec::new(),
            },
        }
    }
}

/// A field's value as a facet's: text, a number, or yes and no.
fn text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(_) | Value::Bool(_) => Some(v.to_string()),
        _ => None,
    }
}

fn few<T>(all: Vec<T>, what: &str) -> Result<Vec<T>, Problem> {
    if all.len() > MOST { Err(Problem::mismatch(format!("{what} names more than {MOST} facets"))) } else { Ok(all) }
}

/// The facets named, separated by commas.
pub fn named(by: &str) -> Result<Vec<(&str, Facet<'_>)>, Problem> {
    let all = by.split(',').filter(|n| !n.is_empty()).map(|n| Ok((n, Facet::named(n)?))).collect::<Result<Vec<_>, Problem>>()?;
    if all.is_empty() {
        return Err(Problem::mismatch("by names no facet"));
    }
    few(all, "by")
}

/// Which items a call wants, by their facets and score.
#[derive(Default)]
pub struct Wanted {
    facets: BTreeMap<String, Vec<String>>,
    score: Option<f64>,
}

impl Wanted {
    pub fn read(facets: Option<&str>, score: Option<f64>) -> Result<Self, Problem> {
        if score.is_some_and(|s| !(0.0..=10.0).contains(&s)) {
            return Err(Problem::mismatch("minScore is 0 to 10"));
        }
        let wrong = || Problem::mismatch("where is a JSON object of facet names, each with a text or a list of texts");
        let all: BTreeMap<String, Value> = facets.map_or(Ok(BTreeMap::new()), serde_json::from_str).map_err(|_| wrong())?;
        let mut wanted = Vec::new();
        for (name, v) in all {
            Facet::named(&name)?;
            let values = match v {
                Value::Array(all) => all.iter().map(|v| text(v).ok_or_else(wrong)).collect::<Result<_, _>>()?,
                v => vec![text(&v).ok_or_else(wrong)?],
            };
            wanted.push((name, values));
        }
        Ok(Self { facets: few(wanted, "where")?.into_iter().collect(), score })
    }

    /// Whether every item fits, so none needs looking at.
    pub fn all(&self) -> bool {
        self.facets.is_empty() && self.score.is_none()
    }

    pub fn fits(&self, item: &Item, detail: &ItemDetail) -> bool {
        self.score.is_none_or(|s| detail.score.is_some_and(|d| d >= s))
            && self
                .facets
                .iter()
                .all(|(name, values)| Facet::named(name).is_ok_and(|f| f.of(item, detail).iter().any(|has| values.contains(has))))
    }
}

/// Counts facets over items.
pub fn count(by: &[(&str, Facet<'_>)], items: &[(&Item, ItemDetail)]) -> Vec<ItemFacet> {
    by.iter()
        .map(|(name, facet)| {
            let mut counts: HashMap<String, i64> = HashMap::new();
            for (item, detail) in items {
                let mut has = facet.of(item, detail);
                has.sort_unstable();
                has.dedup();
                for value in has {
                    *counts.entry(value).or_default() += 1;
                }
            }
            let mut values: Vec<_> = counts.into_iter().map(|(value, count)| ItemFacetValue { value, count }).collect();
            values.sort_unstable_by(|a, b| b.count.cmp(&a.count).then_with(|| a.value.cmp(&b.value)));
            values.truncate(VALUES);
            ItemFacet { name: (*name).to_owned(), values }
        })
        .collect()
}

/// What a list of items is put in order by.
#[derive(Debug, Clone, Copy)]
pub enum Sort {
    Title,
    Added,
    Year,
    Score,
}

impl Sort {
    pub fn named(name: &str) -> Result<Self, Problem> {
        Ok(match name {
            "title" => Self::Title,
            "added" => Self::Added,
            "year" => Self::Year,
            "score" => Self::Score,
            _ => return Err(Problem::mismatch("sort is title, added, year or score")),
        })
    }
}

/// Puts items in order. One without the value comes last, whichever way round.
pub fn sort(items: &mut [(&Item, ItemDetail)], by: Sort, desc: bool) {
    fn known<T>(a: Option<T>, b: Option<T>, desc: bool, order: impl Fn(&T, &T) -> Ordering) -> Ordering {
        match (a, b) {
            (Some(a), Some(b)) if desc => order(&b, &a),
            (Some(a), Some(b)) => order(&a, &b),
            (a, b) => b.is_some().cmp(&a.is_some()),
        }
    }
    fn title((item, detail): &(&Item, ItemDetail)) -> String {
        detail.sort_title.as_deref().unwrap_or(&item.title).to_lowercase()
    }
    items.sort_by(|a, b| {
        let first = match by {
            Sort::Title => known(Some(title(a)), Some(title(b)), desc, Ord::cmp),
            Sort::Added => known(a.0.added, b.0.added, desc, Ord::cmp),
            Sort::Year => known(a.0.year.or(a.1.year), b.0.year.or(b.1.year), desc, Ord::cmp),
            Sort::Score => known(a.1.score, b.1.score, desc, f64::total_cmp),
        };
        first.then_with(|| title(a).cmp(&title(b))).then_with(|| a.0.id.cmp(&b.0.id))
    });
}
