// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the controls say. Words are English with `{names}` in them, so that an app with
//! translations looks up [`Words::key`] and fills in [`Words::args`] itself, and one without
//! shows [`Words::text`].

use serde::ser::{SerializeStruct, Serializer};
use std::borrow::Cow;
use std::collections::BTreeMap;

/// A line of text, with what goes into it kept apart.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Words {
    /// The English, with `{name}` where something goes in.
    pub key: Cow<'static, str>,
    /// What goes in, by name.
    pub args: BTreeMap<&'static str, String>,
}

impl Words {
    /// Words with nothing to fill in.
    pub fn new(key: impl Into<Cow<'static, str>>) -> Self {
        Self { key: key.into(), args: BTreeMap::new() }
    }

    /// Fills in one name.
    pub fn with(mut self, name: &'static str, value: impl ToString) -> Self {
        self.args.insert(name, value.to_string());
        self
    }

    /// The English, filled in.
    pub fn text(&self) -> String {
        let mut out = String::with_capacity(self.key.len());
        let mut rest = &*self.key;
        while let Some(at) = rest.find('{') {
            out.push_str(&rest[..at]);
            rest = &rest[at..];
            let Some(end) = rest.find('}') else { break };
            match self.args.get(&rest[1..end]) {
                Some(v) => out.push_str(v),
                None => out.push_str(&rest[..=end]),
            }
            rest = &rest[end + 1..];
        }
        out.push_str(rest);
        out
    }

    /// Whether there is nothing to say.
    pub fn is_empty(&self) -> bool {
        self.key.is_empty()
    }
}

impl From<&'static str> for Words {
    fn from(key: &'static str) -> Self {
        Self::new(key)
    }
}

impl serde::Serialize for Words {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut o = s.serialize_struct("Words", 3)?;
        o.serialize_field("key", &self.key)?;
        o.serialize_field("args", &self.args)?;
        o.serialize_field("text", &self.text())?;
        o.end()
    }
}
