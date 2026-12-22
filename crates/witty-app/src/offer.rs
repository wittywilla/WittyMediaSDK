// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Puts a packed app in the person's menu and among the programs offered for its files, for this person
//! alone, and takes it out again. macOS does this by itself from what the app says in `Info.plist`.

use crate::{core::Setup, extras::Files, paths};
use std::{
    io,
    path::{Path, PathBuf},
};

/// A packed app, as the system's menu knows it.
#[derive(Debug, Clone)]
pub struct Offer {
    id: String,
    name: String,
    about: String,
    program: PathBuf,
    icon: Option<PathBuf>,
    files: Vec<Files>,
}

/// The program a person starts. On Linux it is one folder above the one with the window.
fn started(exe: &Path) -> PathBuf {
    let up = exe.parent().filter(|p| p.ends_with("window")).and_then(Path::parent);
    match (up, exe.file_name()) {
        (Some(up), Some(name)) if up.join(name).is_file() => up.join(name),
        _ => exe.to_owned(),
    }
}

impl Offer {
    /// The app of a module packed with this program. `None` for one that isn't, and where the system
    /// needs no telling.
    pub fn of(setup: &Setup) -> Option<Self> {
        if cfg!(target_os = "macos") {
            return None;
        }
        let exe = std::env::current_exe().ok().and_then(|e| crate::config::whole(&e).ok())?;
        let module = paths::packed_module(&exe).and_then(|m| crate::config::whole(&m).ok())?;
        (module == setup.dir).then(|| Self {
            id: setup.extras.id(&setup.manifest.id),
            name: setup.name().to_owned(),
            about: setup.manifest.summary.clone(),
            program: started(&exe),
            icon: setup.extras.picture(&setup.dir, &setup.manifest.icon),
            files: setup.extras.files.clone(),
        })
    }

    /// Whether it is in the menu.
    pub fn there(&self) -> bool {
        system::entry(self).is_some_and(|f| f.is_file())
    }

    /// Puts it there, or right again after its folder was moved.
    pub fn add(&self) -> io::Result<()> {
        system::add(self)
    }

    /// Takes it out.
    pub fn remove(&self) -> io::Result<()> {
        system::remove(self)
    }
}

#[cfg(any(test, not(windows)))]
fn gone(file: &Path) -> io::Result<()> {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(any(test, not(windows)))]
mod texts {
    use super::Offer;
    use std::path::Path;

    /// A value of a desktop entry: on one line, with its backslashes doubled.
    fn value(s: &str) -> String {
        s.replace('\\', "\\\\").split(char::is_control).collect::<Vec<_>>().join(" ")
    }

    /// The program as `Exec` has it: in quotes, where four characters need a backslash, and with a `%`
    /// that is no field code doubled.
    fn exec(program: &Path) -> String {
        let mut quoted = String::from('"');
        for c in program.to_string_lossy().chars() {
            match c {
                '"' | '`' | '$' | '\\' => quoted.extend(['\\', c]),
                '%' => quoted.push_str("%%"),
                c => quoted.push(c),
            }
        }
        quoted.push('"');
        value(&quoted)
    }

    /// The desktop entry.
    pub fn desktop(o: &Offer) -> String {
        let mut out = format!("[Desktop Entry]\nType=Application\nVersion=1.5\nName={}\n", value(&o.name));
        if !o.about.is_empty() {
            out += &format!("Comment={}\n", value(&o.about));
        }
        out += &format!("Exec={} %F\nTerminal=false\nStartupWMClass={}\n", exec(&o.program), value(&o.id));
        if let Some(i) = &o.icon {
            out += &format!("Icon={}\n", value(&i.to_string_lossy()));
        }
        let types: Vec<String> = o.files.iter().flat_map(|f| f.types.iter().map(|t| format!("{t};"))).collect();
        if !types.is_empty() {
            out += &format!("MimeType={}\n", types.concat());
        }
        out
    }

    /// What files with its endings are, for a system that doesn't know them.
    pub fn types(o: &Offer) -> Option<String> {
        let safe = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
        let mut out = String::new();
        for f in &o.files {
            // The endings belong to a type: with several types it isn't said which is whose.
            let [t] = f.types.as_slice() else { continue };
            out += &format!("  <mime-type type=\"{}\">\n    <comment>{}</comment>\n", safe(t), safe(&f.name));
            for e in &f.extensions {
                out += &format!("    <glob pattern=\"*.{}\"/>\n", safe(e));
            }
            out += "  </mime-type>\n";
        }
        (!out.is_empty()).then(|| {
            format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<mime-info xmlns=\"http://www.freedesktop.org/standards/shared-mime-info\">\n{out}</mime-info>\n")
        })
    }
}

#[cfg(not(windows))]
mod system {
    use super::{Offer, gone, texts};
    use std::{
        io,
        path::PathBuf,
        process::{Command, Stdio},
    };

    fn data() -> Option<PathBuf> {
        let set = |k: &str| std::env::var_os(k).map(PathBuf::from).filter(|p| p.is_absolute());
        set("XDG_DATA_HOME").or_else(|| set("HOME").map(|h| h.join(".local/share")))
    }

    pub fn entry(o: &Offer) -> Option<PathBuf> {
        Some(data()?.join("applications").join(format!("{}.desktop", o.id)))
    }

    fn kinds(o: &Offer) -> Option<PathBuf> {
        Some(data()?.join("mime/packages").join(format!("{}.xml", o.id)))
    }

    /// The desktop reads the folders again. One without these programs does so by itself.
    fn read_again() {
        let Some(d) = data() else { return };
        for (program, folder) in [("update-mime-database", "mime"), ("update-desktop-database", "applications")] {
            let folder = d.join(folder);
            if folder.is_dir() {
                let _ = Command::new(program).arg(folder).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
            }
        }
    }

    pub fn add(o: &Offer) -> io::Result<()> {
        let nowhere = || io::Error::new(io::ErrorKind::NotFound, "this computer doesn't say where your files are kept");
        let mut files = vec![(entry(o).ok_or_else(nowhere)?, texts::desktop(o))];
        if let Some(t) = texts::types(o) {
            files.push((kinds(o).ok_or_else(nowhere)?, t));
        }
        for (file, text) in files {
            if let Some(up) = file.parent() {
                std::fs::create_dir_all(up)?;
            }
            crate::paths::write(&file, text.as_bytes())?;
        }
        read_again();
        Ok(())
    }

    pub fn remove(o: &Offer) -> io::Result<()> {
        for file in [entry(o), kinds(o)].into_iter().flatten() {
            gone(&file)?;
        }
        read_again();
        Ok(())
    }
}

#[cfg(windows)]
mod system {
    use super::Offer;
    use std::{io, path::PathBuf};
    use winreg::{HKCU, RegKey};

    pub fn entry(o: &Offer) -> Option<PathBuf> {
        let start = std::env::var_os("APPDATA").map(PathBuf::from).filter(|p| p.is_absolute())?;
        Some(start.join(r"Microsoft\Windows\Start Menu\Programs").join(format!("{}.lnk", crate::paths::file_name(&o.name))))
    }

    fn classes() -> io::Result<RegKey> {
        Ok(HKCU.create_subkey(r"Software\Classes")?.0)
    }

    pub fn add(o: &Offer) -> io::Result<()> {
        let file = entry(o).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "this computer doesn't say where your menu is kept"))?;
        if let Some(up) = file.parent() {
            std::fs::create_dir_all(up)?;
        }
        let bad = |e: mslnk::MSLinkError| io::Error::other(format!("{e:?}"));
        mslnk::ShellLink::new(&o.program).map_err(bad)?.create_lnk(&file).map_err(bad)?;
        if o.files.is_empty() {
            return Ok(());
        }
        let all = classes()?;
        let (own, _) = all.create_subkey(&o.id)?;
        let program = o.program.to_string_lossy();
        own.set_value("", &o.name)?;
        own.create_subkey("DefaultIcon")?.0.set_value("", &format!("\"{program}\",0"))?;
        own.create_subkey(r"shell\open\command")?.0.set_value("", &format!("\"{program}\" \"%1\""))?;
        for e in o.files.iter().flat_map(|f| &f.extensions) {
            // Among those offered. Which one opens them stays the person's choice.
            all.create_subkey(format!(r".{e}\OpenWithProgids"))?.0.set_value(&o.id, &"")?;
        }
        Ok(())
    }

    pub fn remove(o: &Offer) -> io::Result<()> {
        let there = |r: io::Result<()>| match r {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
        let all = classes()?;
        for e in o.files.iter().flat_map(|f| &f.extensions) {
            if let Ok(k) = all.open_subkey_with_flags(format!(r".{e}\OpenWithProgids"), winreg::enums::KEY_WRITE) {
                there(k.delete_value(&o.id))?;
            }
        }
        there(all.delete_subkey_all(&o.id))?;
        entry(o).map_or(Ok(()), |f| there(std::fs::remove_file(f)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_desktop_entry_can_t_be_broken_out_of() {
        let o = Offer {
            id: "org.example.photos".into(),
            name: "Photos\nExec=other".into(),
            about: String::new(),
            program: "/home/pat/my $apps/100%/photos".into(),
            icon: None,
            files: vec![Files { name: "A <b>".into(), extensions: vec!["pho".into()], types: vec!["application/x-pho".into()] }],
        };
        let d = texts::desktop(&o);
        assert_eq!(d.lines().filter(|l| l.starts_with("Exec=")).collect::<Vec<_>>(), [r#"Exec="/home/pat/my \\$apps/100%%/photos" %F"#]);
        assert!(d.contains("MimeType=application/x-pho;\n"));
        let t = texts::types(&o).unwrap();
        assert!(t.contains("A &lt;b&gt;") && t.contains("*.pho"));
    }

    #[test]
    fn a_file_that_is_gone_is_fine() {
        assert!(gone(&tempfile::tempdir().unwrap().path().join("none")).is_ok());
    }
}
