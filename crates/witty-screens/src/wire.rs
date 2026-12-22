// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How the model is written as JSON: camelCase names, unknown fields refused, and a field that
//! says nothing left out.

use serde::{Serialize, Serializer};

/// Declares a type of the wire: required fields before the `;`, the ones left out when they hold
/// nothing after it.
macro_rules! wire {
    ($(#[$meta:meta])* $name:ident { $($(#[$rm:meta])* $r:ident: $rt:ty),* $(,)? ; $($(#[$om:meta])* $o:ident: $ot:ty),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
        #[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        pub struct $name {
            $($(#[$rm])* pub $r: $rt,)*
            $($(#[$om])* #[serde(default, skip_serializing_if = "crate::wire::is_default")] pub $o: $ot,)*
        }
    };
}

/// How a schema describes a moment, written as RFC 3339: schemars has no jiff 1 of its own.
#[cfg(feature = "schema")]
pub(crate) struct DateTime;

#[cfg(feature = "schema")]
impl schemars::JsonSchema for DateTime {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        "DateTime".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({"type": "string", "format": "date-time"})
    }
}

pub(crate) fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

/// Writes a whole number without a fraction: 3, not 3.0.
pub(crate) fn whole<S: Serializer>(v: &f64, s: S) -> Result<S::Ok, S::Error> {
    number(*v).serialize(s)
}

/// An optional number, whole when it is.
pub(crate) fn whole_or_none<S: Serializer>(v: &Option<f64>, s: S) -> Result<S::Ok, S::Error> {
    v.map(number).serialize(s)
}

/// A number as JSON, whole when it is.
pub(crate) fn number(v: f64) -> serde_json::Value {
    if v.fract() == 0.0 && v.abs() < 9e15 { (v as i64).into() } else { v.into() }
}

/// JSON a person can read and a diff can follow: what fits on a line stays on one, the rest is
/// broken up. Every file the tools write is written this way.
pub fn to_readable(v: &serde_json::Value) -> String {
    use serde_json::Value;
    fn write(out: &mut String, v: &Value, indent: usize, used: usize) {
        let line = v.to_string();
        let parts = match v {
            Value::Object(m) if !m.is_empty() && (line.len() + used > 140 || indent == 0) => {
                ('{', '}', m.iter().map(|(k, v)| (Some(k), v)).collect::<Vec<_>>())
            }
            Value::Array(l) if !l.is_empty() && (line.len() + used > 140 || indent == 0) => {
                ('[', ']', l.iter().map(|v| (None, v)).collect())
            }
            _ => return spaced(out, v),
        };
        out.push(parts.0);
        for (i, (key, v)) in parts.2.iter().enumerate() {
            out.push_str(if i == 0 { "\n" } else { ",\n" });
            out.push_str(&"  ".repeat(indent + 1));
            let key = key.map(|k| format!("{}: ", Value::from(k.as_str()))).unwrap_or_default();
            out.push_str(&key);
            write(out, v, indent + 1, 2 * indent + 2 + key.len());
        }
        out.push('\n');
        out.push_str(&"  ".repeat(indent));
        out.push(parts.1);
    }
    /// One line, with a space after each colon and comma.
    fn spaced(out: &mut String, v: &Value) {
        match v {
            Value::Object(m) => {
                out.push('{');
                for (i, (k, v)) in m.iter().enumerate() {
                    out.push_str(if i == 0 { "" } else { ", " });
                    out.push_str(&Value::from(k.as_str()).to_string());
                    out.push_str(": ");
                    spaced(out, v);
                }
                out.push('}');
            }
            Value::Array(l) => {
                out.push('[');
                for (i, v) in l.iter().enumerate() {
                    out.push_str(if i == 0 { "" } else { ", " });
                    spaced(out, v);
                }
                out.push(']');
            }
            v => out.push_str(&v.to_string()),
        }
    }
    let mut out = String::new();
    write(&mut out, v, 0, 0);
    out.push('\n');
    out
}
