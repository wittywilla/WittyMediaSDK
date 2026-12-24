// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The player's and the music player's settings, as every app keeps them. The layout draws none of
//! it, but every app reads the same settings under the same keys, so a profile's choices follow it
//! from one app to another. The names and values are the web app's own.
//!
//! Every field has a default, so a missing key is the default and an app writes only what it has.
//! Strings hold the choices, as the rest of the wire does: [`PlayerLook::validate`] refuses a value
//! that is not one of them, and [`PlayerLook::clamp`] puts it back to the default.

use crate::{Issue, Severity, suggest};
use serde::{Deserialize, Serialize};

/// How long the controls stay before they hide, in seconds. 0: they stay.
pub const HIDE_AFTER: &[f64] = &[0.0, 2.0, 3.5, 6.0];
/// The smallest and the largest scale of a disc's subtitles.
pub const SUBTITLE_SIZE: (f64, f64) = (0.75, 1.5);

/// The choices of each text field of [`PlayerLook`], by the field's name on the wire. The first is
/// the default.
pub const PLAYER_CHOICES: &[(&str, &[&str])] = &[
    ("picture", &["fit", "fill"]),
    ("remoteStyle", &["floating", "bar", "barBelow"]),
    ("stereo", &["off", "sbs", "ou"]),
    ("stereoOut", &["2d", "anaglyph"]),
    ("controls", &["auto", "detailed", "simple"]),
    ("scenesPause", &["touch", "always"]),
    ("streaming", &["auto", "standard", "robust"]),
    ("subtitleStyle", &["shaded", "box", "outline", "yellow"]),
];

/// The choices of each text field of [`MusicLook`]. The first is the default.
pub const MUSIC_CHOICES: &[(&str, &[&str])] = &[("mode", &["art", "canvas", "viz"]), ("words", &["follow", "read"])];

fn choices(table: &'static [(&str, &[&str])], field: &str) -> &'static [&'static str] {
    table.iter().find(|(f, _)| *f == field).map_or(&[], |(_, c)| c)
}

fn refuse(out: &mut Vec<Issue>, path: &str, fix: String, message: String) {
    out.push(Issue { path: path.into(), severity: Severity::Error, message, fix });
}

/// Checks one text field against its choices.
fn check(out: &mut Vec<Issue>, table: &'static [(&str, &[&str])], field: &str, value: &str) {
    let all = choices(table, field);
    if !all.contains(&value) {
        let names: Vec<String> = all.iter().map(|c| (*c).to_owned()).collect();
        refuse(
            out,
            &format!("/{field}"),
            suggest(value, &names),
            format!("{value:?} is not a choice for {field}; the choices are {}", all.join(", ")),
        );
    }
}

/// Puts a text field back to its default when it is not one of its choices.
fn mend(table: &'static [(&str, &[&str])], field: &str, value: &mut String) {
    let all = choices(table, field);
    if !all.contains(&value.as_str()) {
        *value = all.first().map_or_else(String::new, |d| (*d).to_owned());
    }
}

/// Whether `s` is a quality choice: empty (automatic), `original`, or limits such as `h720-b4000`:
/// h a height 144 to 4320, b a data rate 200 to 400000 kbps, a an audio rate 64 to 640, c 2 or 6
/// channels, vh264 the codec.
pub fn valid_quality(s: &str) -> bool {
    let s = s.trim().to_ascii_lowercase();
    if matches!(s.as_str(), "" | "auto" | "original") {
        return true;
    }
    s.split(['-', ',', ';', ' ']).all(|f| match f.split_at_checked(1) {
        Some(("v", rest)) => rest == "h264",
        Some((k, rest)) => rest.parse::<u32>().is_ok_and(|n| match k {
            "h" => (144..=4320).contains(&n),
            "b" => (200..=400_000).contains(&n),
            "a" => (64..=640).contains(&n),
            "c" => n == 2 || n == 6,
            _ => false,
        }),
        None => false,
    })
}

/// The most picture and data a device streams, for at home and for away.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct QualityCap {
    /// At home. Empty: automatic, the profile's own. `original`: no limits of its own. Or limits
    /// such as `h720-b4000`: at most 720 lines and 4000 kbps.
    pub home: String,
    /// Away from home, the same way.
    pub away: String,
}

/// What the profile has asked to be skipped without pressing anything, by kind of part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct AutoSkip {
    /// Skip the intro.
    pub intro: bool,
    /// Skip the recap.
    pub recap: bool,
    /// Skip the credits.
    pub credits: bool,
    /// Skip adverts.
    pub adverts: bool,
    /// Skip a preview of what comes next.
    pub preview: bool,
    /// Skip a part someone named.
    pub custom: bool,
    /// Also skip what a video's own file says to skip by itself. On unless turned off.
    pub file_auto: bool,
}

impl Default for AutoSkip {
    fn default() -> Self {
        Self { intro: false, recap: false, credits: false, adverts: false, preview: false, custom: false, file_auto: true }
    }
}

/// How the video player looks and behaves for a profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct PlayerLook {
    /// The timeline is shown.
    pub seek_bar: bool,
    /// Chapter ticks are shown on the timeline.
    pub chapter_marks: bool,
    /// Seconds before the controls hide: 0 (never), 2, 3.5 or 6.
    #[serde(serialize_with = "crate::wire::whole")]
    pub hide_after: f64,
    /// The subtitles' scale, 0.75 to 1.5: a disc's, a film's and live television's.
    #[serde(serialize_with = "crate::wire::whole")]
    pub subtitle_size: f64,
    /// How subtitles stand out from the picture: shaded (white on a see-through black), box (white on
    /// solid black), outline (white with a black edge) or yellow (yellow on solid black). A disc's own
    /// drawn subtitles keep their look.
    pub subtitle_style: String,
    /// fit (black bars) or fill (zoom to fill the screen).
    pub picture: String,
    /// A disc's remote is shown.
    pub remote: bool,
    /// The remote: floating (a movable one), bar (its buttons in a strip above the timeline) or
    /// barBelow (below it).
    pub remote_style: String,
    /// The video is 3D: off, sbs (two views side by side) or ou (one over the other). Kept for one
    /// item at a time, never for all.
    pub stereo: String,
    /// How 3D is shown: 2d (one eye's view, flat) or anaglyph (red and cyan glasses).
    pub stereo_out: String,
    /// A disc's forced captions (signs, foreign-language lines) are shown while subtitles are off.
    pub forced_subs: bool,
    /// A disc's bans on seeking and skipping are obeyed, as a disc player does.
    pub disc_locks: bool,
    /// The control bar: auto (simple on a phone or tablet, detailed on a wide screen), detailed
    /// (every button) or simple (the picture, and the rest in one Options sheet).
    pub controls: String,
    /// The scenes panel pauses the film while it is open: touch (on a phone, tablet or television,
    /// where it covers the picture) or always.
    pub scenes_pause: String,
    /// How a stream is made: auto (the server's setting), standard or robust (a slow connection).
    pub streaming: String,
    /// The most picture and data, at home and away.
    pub quality: QualityCap,
    /// What is skipped without pressing anything.
    pub auto_skip: AutoSkip,
}

impl Default for PlayerLook {
    fn default() -> Self {
        let first = |f: &str| choices(PLAYER_CHOICES, f)[0].to_owned();
        Self {
            seek_bar: true,
            chapter_marks: true,
            hide_after: 3.5,
            subtitle_size: 1.0,
            subtitle_style: first("subtitleStyle"),
            picture: first("picture"),
            remote: false,
            remote_style: first("remoteStyle"),
            stereo: first("stereo"),
            stereo_out: first("stereoOut"),
            forced_subs: true,
            disc_locks: true,
            controls: first("controls"),
            scenes_pause: first("scenesPause"),
            streaming: first("streaming"),
            quality: QualityCap::default(),
            auto_skip: AutoSkip::default(),
        }
    }
}

impl PlayerLook {
    /// Refuses what is not a choice: a text that is none of its field's, a time the controls don't
    /// wait, a subtitle size out of range, a quality that is not limits.
    pub fn validate(&self) -> Vec<Issue> {
        let mut out = Vec::new();
        let texts = [
            ("subtitleStyle", &self.subtitle_style),
            ("picture", &self.picture),
            ("remoteStyle", &self.remote_style),
            ("stereo", &self.stereo),
            ("stereoOut", &self.stereo_out),
            ("controls", &self.controls),
            ("scenesPause", &self.scenes_pause),
            ("streaming", &self.streaming),
        ];
        for (field, value) in texts {
            check(&mut out, PLAYER_CHOICES, field, value);
        }
        if !HIDE_AFTER.contains(&self.hide_after) {
            refuse(
                &mut out,
                "/hideAfter",
                "Choose 0, 2, 3.5 or 6.".into(),
                format!("{} seconds is not a choice for hideAfter", self.hide_after),
            );
        }
        if !(SUBTITLE_SIZE.0..=SUBTITLE_SIZE.1).contains(&self.subtitle_size) {
            let (low, high) = SUBTITLE_SIZE;
            refuse(&mut out, "/subtitleSize", format!("Choose {low} to {high}."), format!("{} is not a subtitle size", self.subtitle_size));
        }
        for (field, q) in [("home", &self.quality.home), ("away", &self.quality.away)] {
            if !valid_quality(q) {
                refuse(
                    &mut out,
                    &format!("/quality/{field}"),
                    "Use original, or limits such as h720-b4000.".into(),
                    format!("{q:?} is not a quality"),
                );
            }
        }
        out
    }

    /// Puts what [`validate`](Self::validate) would refuse back in range: a time to the nearest the
    /// controls wait, a size into its range, anything else to the default.
    pub fn clamp(&mut self) {
        let nearest = |v: f64| HIDE_AFTER.iter().copied().min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs())).unwrap_or(3.5);
        self.hide_after = if self.hide_after.is_finite() { nearest(self.hide_after) } else { 3.5 };
        self.subtitle_size = if self.subtitle_size.is_finite() { self.subtitle_size.clamp(SUBTITLE_SIZE.0, SUBTITLE_SIZE.1) } else { 1.0 };
        for (field, value) in [
            ("subtitleStyle", &mut self.subtitle_style),
            ("picture", &mut self.picture),
            ("remoteStyle", &mut self.remote_style),
            ("stereo", &mut self.stereo),
            ("stereoOut", &mut self.stereo_out),
            ("controls", &mut self.controls),
            ("scenesPause", &mut self.scenes_pause),
            ("streaming", &mut self.streaming),
        ] {
            mend(PLAYER_CHOICES, field, value);
        }
        for q in [&mut self.quality.home, &mut self.quality.away] {
            if !valid_quality(q) {
                q.clear();
            }
        }
    }
}

/// How the now-playing screen of the music player looks for a profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct MusicLook {
    /// What fills the back: art (the cover), canvas (a song's short video) or viz (the visualizer).
    pub mode: String,
    /// The words: follow (follow along, the line sung now) or read (all of them).
    pub words: String,
    /// The mini player is folded to a small cover.
    pub collapsed: bool,
    /// The visualizer is on.
    pub viz: bool,
    /// Karaoke is on.
    pub karaoke: bool,
}

impl Default for MusicLook {
    fn default() -> Self {
        let first = |f: &str| choices(MUSIC_CHOICES, f)[0].to_owned();
        Self { mode: first("mode"), words: first("words"), collapsed: false, viz: false, karaoke: false }
    }
}

impl MusicLook {
    /// Refuses a text that is not one of its field's choices.
    pub fn validate(&self) -> Vec<Issue> {
        let mut out = Vec::new();
        check(&mut out, MUSIC_CHOICES, "mode", &self.mode);
        check(&mut out, MUSIC_CHOICES, "words", &self.words);
        out
    }

    /// Puts what [`validate`](Self::validate) would refuse back to the default.
    pub fn clamp(&mut self) {
        mend(MUSIC_CHOICES, "mode", &mut self.mode);
        mend(MUSIC_CHOICES, "words", &mut self.words);
    }
}

/// A profile's player and music settings, as every app reads them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Settings {
    /// The video player.
    pub player: PlayerLook,
    /// The music player.
    pub music: MusicLook,
}

impl Settings {
    /// Refuses what is not a choice, with where it is.
    pub fn validate(&self) -> Vec<Issue> {
        let mut out = self.player.validate();
        out.iter_mut().for_each(|i| i.path.insert_str(0, "/player"));
        let mut music = self.music.validate();
        music.iter_mut().for_each(|i| i.path.insert_str(0, "/music"));
        out.extend(music);
        out
    }

    /// Puts everything back in range.
    pub fn clamp(&mut self) {
        self.player.clamp();
        self.music.clamp();
    }
}
