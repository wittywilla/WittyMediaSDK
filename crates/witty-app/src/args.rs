// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The command line of a packed app: a few arguments every app has, and the module's own from its
//! `app.json`.

use crate::{extras::Extras, paths};
use clap::{Arg, ArgAction, Command, value_parser};
use std::{ffi::OsString, path::PathBuf};

/// What the arguments say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Said {
    /// The module's folder.
    pub module: PathBuf,
    /// Where the app keeps its things, when it isn't the system's usual place.
    pub data: Option<PathBuf>,
    /// In the browser, not a window.
    pub browser: bool,
    /// Into the person's menu, or out of it, and nothing else.
    pub menu: Option<bool>,
    /// What to open.
    pub open: Vec<String>,
}

/// Why the arguments say nothing to do.
#[derive(Debug)]
pub enum Not {
    /// They are wrong, or ask for the help or the version: clap says it.
    Clap(clap::Error),
    /// There is no module, or its `app.json` is wrong.
    Module(String),
}

fn module() -> Arg {
    Arg::new("module")
        .long("module")
        .value_name("FOLDER")
        .value_parser(value_parser!(PathBuf))
        .help("The module's folder, in place of the one packed with the app")
}

/// Reads the arguments. The module is the one packed with the program at `exe`, unless they name one,
/// as its `app.json` says which more there are.
pub fn read(args: &[OsString], exe: &std::path::Path) -> Result<Said, Not> {
    // Only to find the module: the rest is read once it is known what there is.
    let first = Command::new("app").disable_help_flag(true).disable_version_flag(true).ignore_errors(true).arg(module());
    let named = first.try_get_matches_from(args).ok().and_then(|m| m.get_one::<PathBuf>("module").cloned());
    let dir = named.or_else(|| paths::packed_module(exe)).ok_or_else(|| {
        Not::Module("The app has lost its module: there is no `module` folder beside its program. Unpack the app again, whole.".into())
    })?;
    let extras = Extras::read(&dir).map_err(Not::Module)?;
    let text = std::fs::read(dir.join(witty_manifest::FILE)).map_err(|e| Not::Module(format!("{}: {e}", dir.display())))?;
    let m: serde_json::Value = serde_json::from_slice(&text).map_err(|e| Not::Module(format!("{}: {e}", witty_manifest::FILE)))?;
    let of = |k: &str| m[k].as_str().unwrap_or_default().to_owned();
    let name = if extras.name.is_empty() { of("name") } else { extras.name.clone() };
    let mut c = Command::new(name)
        .version(of("version"))
        .about(of("summary"))
        .arg(module())
        .arg(Arg::new("data").long("data").value_name("FOLDER").value_parser(value_parser!(PathBuf)).help("Where the app keeps its things"))
        .arg(Arg::new("browser").long("browser").action(ArgAction::SetTrue).help("Opens in your browser, not in a window"))
        .arg(
            Arg::new("install")
                .long("install")
                .action(ArgAction::SetTrue)
                .conflicts_with("uninstall")
                .help("Puts the app in your menu, and among the programs for its files"),
        )
        .arg(Arg::new("uninstall").long("uninstall").action(ArgAction::SetTrue).help("Takes it out of them"))
        .arg(Arg::new("open").value_name("FILE").num_args(0..).help("A file to open, or a place in the app such as /settings"));
    for a in &extras.arguments {
        let arg = Arg::new(format!("own:{}", a.name)).long(a.name.clone()).help(a.help.clone());
        c = c.arg(if a.takes_value() { arg.value_name("VALUE") } else { arg.action(ArgAction::SetTrue) });
    }
    let got = c.try_get_matches_from(args).map_err(Not::Clap)?;
    let mut open = Vec::new();
    for a in &extras.arguments {
        let id = format!("own:{}", a.name);
        if a.takes_value() {
            open.extend(got.get_one::<String>(&id).map(|v| a.place(v)));
        } else if got.get_flag(&id) {
            open.push(a.to.clone());
        }
    }
    open.extend(got.get_many::<String>("open").into_iter().flatten().cloned());
    let menu = if got.get_flag("install") { Some(true) } else { got.get_flag("uninstall").then_some(false) };
    Ok(Said { module: dir, data: got.get_one::<PathBuf>("data").cloned(), browser: got.get_flag("browser"), menu, open })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_module_s_own_arguments_open_places_in_it() {
        let d = tempfile::tempdir().unwrap();
        let module = d.path().join("module");
        std::fs::create_dir(&module).unwrap();
        std::fs::write(module.join(witty_manifest::FILE), r#"{"name": "Sample", "version": "1.0.0"}"#).unwrap();
        let own = r#"{"arguments": [{"name": "room", "help": "Joins a room", "to": "/page/sample-room?room={value}"}, {"name": "list", "help": "Opens the list", "to": "/view/list"}]}"#;
        std::fs::write(module.join(crate::extras::FILE), own).unwrap();
        let args = |a: &[&str]| read(&std::iter::once(&"app").chain(a).map(OsString::from).collect::<Vec<_>>(), &d.path().join("app"));
        let s = args(&["--room", "a b", "--list", "file.txt", "--browser"]).unwrap();
        assert_eq!(s.open, ["/page/sample-room?room=a%20b", "/view/list", "file.txt"]);
        assert!(s.browser && s.data.is_none() && s.module == module);
        assert!(matches!(args(&["--rooms"]), Err(Not::Clap(_))));
        assert!(matches!(read(&["app".into()], &d.path().join("elsewhere/app")), Err(Not::Module(_))));
    }
}
