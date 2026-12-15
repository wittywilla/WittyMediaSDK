// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading component properties, which are JSON objects the catalogue describes.

use serde_json::{Map, Value};

/// A component's properties, or a data source and its parameters.
pub type Props = Map<String, Value>;

/// Reads properties with a default for one that is missing or of another type.
pub trait PropsExt {
    /// A text, "" when there is none.
    fn text(&self, key: &str) -> &str;
    /// A text, or `default` when it is missing or empty.
    fn text_or<'a>(&'a self, key: &str, default: &'a str) -> &'a str;
    /// True or false.
    fn flag(&self, key: &str, default: bool) -> bool;
    /// A whole number.
    fn int(&self, key: &str, default: i64) -> i64;
    /// A number.
    fn num(&self, key: &str) -> Option<f64>;
    /// An object.
    fn object(&self, key: &str) -> Option<&Props>;
    /// A list, empty when there is none.
    fn array(&self, key: &str) -> &[Value];
    /// The texts of a list; `None` when the property isn't one.
    fn texts(&self, key: &str) -> Option<Vec<String>>;
    /// A text or a number as text, as IDs are written either way: 3 and "3" are the same one.
    fn id(&self, key: &str) -> String;
    /// A number written either way, 0 when it is neither.
    fn loose_int(&self, key: &str) -> i64;
}

impl PropsExt for Props {
    fn text(&self, key: &str) -> &str {
        self.get(key).and_then(Value::as_str).unwrap_or("")
    }

    fn text_or<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        Some(self.text(key)).filter(|s| !s.is_empty()).unwrap_or(default)
    }

    fn flag(&self, key: &str, default: bool) -> bool {
        self.get(key).and_then(Value::as_bool).unwrap_or(default)
    }

    fn int(&self, key: &str, default: i64) -> i64 {
        self.num(key).map_or(default, |n| n as i64)
    }

    fn num(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(Value::as_f64)
    }

    fn object(&self, key: &str) -> Option<&Props> {
        self.get(key).and_then(Value::as_object)
    }

    fn array(&self, key: &str) -> &[Value] {
        self.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
    }

    fn texts(&self, key: &str) -> Option<Vec<String>> {
        Some(self.get(key)?.as_array()?.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
    }

    fn id(&self, key: &str) -> String {
        match self.get(key) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => match n.as_f64() {
                Some(f) => crate::wire::number(f).to_string(),
                None => n.to_string(),
            },
            _ => String::new(),
        }
    }

    fn loose_int(&self, key: &str) -> i64 {
        self.id(key).parse::<f64>().map_or(0, |n| n as i64)
    }
}
