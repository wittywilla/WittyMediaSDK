// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use crate::host::Settings;
use serde_json::Value;

impl Settings {
    /// The value of a setting for whoever the call acts for: the person's own when the call has a
    /// person and the setting is one each person sets (`"x-witty-scope": "person"`, with the
    /// default when they haven't), else the server's. A job or an event, which acts for nobody,
    /// reads the server's value, or the default of a setting each person sets.
    ///
    /// ```
    /// # use witty_api::host::Settings;
    /// # use serde_json::json;
    /// let s = Settings {
    ///     values: [("greeting".to_owned(), json!("Hello")), ("volume".to_owned(), json!(5))].into(),
    ///     person: [("volume".to_owned(), json!(8))].into(),
    ///     ..Default::default()
    /// };
    /// assert_eq!(s.get("volume"), Some(&json!(8)));
    /// assert_eq!(s.get("greeting"), Some(&json!("Hello")));
    /// assert_eq!(s.get("nothing"), None);
    /// ```
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.person.get(key).or_else(|| self.values.get(key))
    }

    /// Whether a setting was really set, by an administrator or by the person the call acts for,
    /// and so isn't only the default.
    ///
    /// ```
    /// # use witty_api::host::Settings;
    /// let s = Settings { set: vec!["greeting".into()], person_set: vec!["volume".into()], ..Default::default() };
    /// assert!(s.is_set("greeting") && s.is_set("volume") && !s.is_set("colour"));
    /// ```
    pub fn is_set(&self, key: &str) -> bool {
        self.set.iter().chain(&self.person_set).any(|k| k == key)
    }
}
