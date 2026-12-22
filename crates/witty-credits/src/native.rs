//! `native.toml`: what the app bundles that cargo doesn't list, and which crates of the build link a native library.

use std::collections::BTreeSet;
use std::path::Path;

use serde::Deserialize;

use crate::{Credit, Kind, Source, TARGETS};

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    #[serde(default)]
    pub native: Vec<Native>,
    #[serde(default)]
    pub linked: Vec<Linked>,
}

/// A native library or an asset the app carries.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Native {
    pub name: String,
    pub version: String,
    /// An SPDX expression.
    pub licence: String,
    /// The licence's full texts, as files beside `native.toml`.
    pub texts: Vec<String>,
    pub source: String,
    #[serde(default)]
    pub note: String,
    /// `library` (the default) or `asset`.
    #[serde(default = "library")]
    pub kind: Kind,
    /// The targets it is in; none means all.
    #[serde(default)]
    pub targets: Vec<String>,
}

fn library() -> Kind {
    Kind::Library
}

/// A crate that links a native library (cargo's `links`), and who answers for that library's licence.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Linked {
    #[serde(rename = "crate")]
    pub name: String,
    /// The library is the crate's own code, under the crate's licence, which the crate's credit already gives.
    #[serde(default)]
    pub own: bool,
    /// The `[[native]]` entry that gives the library's licence.
    #[serde(default)]
    pub native: Option<String>,
    /// The library is the operating system's own, which the app uses and doesn't ship.
    #[serde(default)]
    pub system: bool,
}

impl File {
    pub fn parse(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|why| why.to_string())
    }

    /// Reads `native.toml` and its texts, and adds the credits they give to `source`.
    pub fn add_to(&self, source: &mut Source, folder: &Path) -> Result<(), String> {
        for native in &self.native {
            let mut texts = Vec::new();
            for file in &native.texts {
                let text = std::fs::read_to_string(folder.join(file))
                    .map_err(|why| format!("{}: {file}: {why}", native.name))?;
                texts.push(source.add_text(&native.licence, &text));
            }
            source.credits.push(Credit {
                name: native.name.clone(),
                version: native.version.clone(),
                licence: native.licence.clone(),
                texts,
                source: native.source.clone(),
                note: native.note.clone(),
                kind: native.kind,
                targets: native.targets.clone(),
            });
        }
        Ok(())
    }

    /// What is wrong with the file itself.
    pub fn problems(&self) -> Vec<String> {
        let mut found = Vec::new();
        for native in &self.native {
            let who = &native.name;
            for (what, value) in
                [("version", &native.version), ("licence", &native.licence), ("source", &native.source)]
            {
                if value.trim().is_empty() {
                    found.push(format!("{who}: no {what}"));
                }
            }
            if native.texts.is_empty() {
                found.push(format!("{who}: no licence text file"));
            }
            if native.kind == Kind::Crate {
                found.push(format!("{who}: kind must be library or asset"));
            }
            for target in native.targets.iter().filter(|target| !TARGETS.contains(&target.as_str())) {
                found.push(format!("{who}: unknown target {target}"));
            }
        }
        for linked in &self.linked {
            let says = usize::from(linked.own) + usize::from(linked.system) + usize::from(linked.native.is_some());
            match (&linked.native, says) {
                (_, 0) => {
                    found.push(format!("{}: say `own = true`, `system = true` or name its `native` entry", linked.name))
                }
                (_, 2..) => found.push(format!("{}: only one of own, system and native", linked.name)),
                (Some(name), _) if !self.native.iter().any(|native| native.name == *name) => {
                    found.push(format!("{}: there is no native entry {name}", linked.name));
                }
                _ => {}
            }
        }
        found
    }

    /// What is wrong between the file and the crates of a build that link a native library (`links` in their
    /// manifest): one that isn't answered for, and an answer for a crate that is not there.
    pub fn against(&self, linking: &BTreeSet<String>) -> Vec<String> {
        let mut found = Vec::new();
        for name in linking {
            if !self.linked.iter().any(|linked| linked.name == *name) {
                found.push(format!("{name} links a native library: add it to [[linked]] in native.toml"));
            }
        }
        for linked in &self.linked {
            if !linking.contains(&linked.name) {
                found.push(format!(
                    "{} is in [[linked]] but no crate of the build by that name links anything",
                    linked.name
                ));
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"
[[native]]
name = "demo"
version = "1.2"
licence = "LGPL-2.1-or-later"
texts = ["licenses/LGPL-2.1.txt"]
source = "https://example.org/demo"

[[linked]]
crate = "demo-sys"
native = "demo"

[[linked]]
crate = "ring"
own = true
"#;

    #[test]
    fn a_file_with_everything_has_no_problems() {
        let file = File::parse(FILE).unwrap();
        assert!(file.problems().is_empty(), "{:?}", file.problems());
        assert_eq!(file.native[0].kind, Kind::Library);
        let linking = ["demo-sys", "ring"].map(String::from).into();
        assert!(file.against(&linking).is_empty());
    }

    #[test]
    fn a_crate_that_links_something_unanswered_for_is_a_problem() {
        let file = File::parse(FILE).unwrap();
        let linking: BTreeSet<String> = ["ring", "zlib-sys"].map(String::from).into();
        let found = file.against(&linking).join("\n");
        assert!(found.contains("zlib-sys links a native library"), "{found}");
        assert!(found.contains("demo-sys is in [[linked]]"), "{found}");
    }

    #[test]
    fn answers_must_name_something_that_exists() {
        let file = File::parse(
            "[[linked]]\ncrate = \"a\"\n[[linked]]\ncrate = \"b\"\nnative = \"nothing\"\n[[native]]\nname = \"x\"\nversion = \"\"\nlicence = \"MIT\"\ntexts = []\nsource = \"https://x\"\n",
        )
        .unwrap();
        let found = file.problems().join("\n");
        assert!(found.contains("a: say"), "{found}");
        assert!(found.contains("no native entry nothing"), "{found}");
        assert!(found.contains("x: no version"), "{found}");
        assert!(found.contains("x: no licence text file"), "{found}");
        assert!(File::parse("[[native]]\nnonsense = 1").is_err());
    }
}
