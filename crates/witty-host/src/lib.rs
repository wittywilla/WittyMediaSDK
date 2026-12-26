// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A small host that runs one module, for making it and testing it. It answers the whole Host API
//! from a few made-up people and items, starts and limits the module's processes as
//! WittyMediaServer does, and keeps a record of every call, event and log line.

mod beside;
mod browse;
mod disk;
mod facets;
mod files;
mod folders;
mod gathered;
mod hashes;
mod held;
mod hooks;
mod host;
mod made;
mod native;
mod parental;
mod picture;
mod play;
mod reader;
mod record;
mod stats;
mod transcode;

pub use disk::{FolderScan, RESCAN_AFTER, serve_file};
pub use transcode::Limits as SessionLimits;

pub use hooks::BackedUp;
pub use host::{Activity, Play, Recorded, ScanArtwork, Task, TaskState, Wake};
pub use play::Opened;
pub use reader::{Asset, BOOKS, Book, FILE_LASTS, Readers, Report, Stopped};
pub use record::{Entry, Kind, Record};
pub use stats::Viewers;
pub use transcode::{FeatureRead, IDLE as SESSION_IDLE, Squeezed, relative, sibling_files};
pub use witty_hostkit::socket::{Limits as SocketLimits, Wanted as SocketWanted};

use axum::{
    body::Body,
    http::{Request, Response, request::Parts},
};
use jiff::Timestamp;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::task::JoinHandle;
use witty_api::{
    Operation, Problem, host as api,
    module::{self, Person, RequestContext, RequestContextKind},
    rt::Failure,
    socket,
};
use witty_diag::Code;
use witty_hostkit::{
    egress::{Allowed, Egress},
    outbox::{Outbox, Sent},
    process::{Asked, Config, Helper, Policy, Process, State},
    routes::{self, Routes},
    socket::{self as sockets, Sockets, Wanted},
    token::{self, Claims, Signer},
};
use witty_manifest::{Manifest, parental::Part};

/// The most files of one folder in a scanIdentifyBatch call.
const MOST_BATCH: usize = 512;

/// Whether each of the module's screens files is as small as a server asks.
fn screens_fit(o: &Options) -> Result<(), Problem> {
    let most = witty_screens::limits::MODULE_BYTES;
    for file in o.manifest.ui.documents.iter().flat_map(|p| witty_manifest::files(&o.dir, p)) {
        let size = std::fs::metadata(o.dir.join(&file)).map_or(0, |m| m.len());
        if size > most as u64 {
            let why = format!("{file} is {} KB, and the most is {} KB", size.div_ceil(1024), most >> 10);
            return Err(Problem::new(500, "WM5015", "The screens file is too large", why));
        }
    }
    Ok(())
}

/// What WittyHost can report.
pub const CODES: &[Code] = &[
    Code {
        code: "WM5010",
        title: "WittyHost couldn't start",
        explain: "The host that runs the module on this computer couldn't open its folder or its sockets.",
        fix: "Read the message for what it couldn't open. witty doctor checks this computer.",
    },
    Code {
        code: "WM5015",
        title: "The screens file is too large",
        explain: "A module's screens file (ui.documents in witty.json) is at most 1 MB. WittyHost doesn't start a module with a larger one, as a server doesn't install it.",
        fix: "Take out what is written twice: use a component of the module's own for a section many pages have, and keep pictures and long texts in files of their own.",
    },
    Code {
        code: "WM2012",
        title: "Turned off for this profile",
        explain: "A parental switch of the module's (declares.parental) is off for the person, and the route or socket is one the switch guards (x-witty-parental). The module isn't asked.",
        fix: "Turn the switch on in the profile's limits, or don't offer the person what calls this: everything guarded is already left out of the lists.",
    },
    Code {
        code: "WM4004",
        title: "Only for administrators",
        explain: "listPlaces and listFolder show the server's own folders, and getStatsHistory and getStatsDrives show the whole machine, so they are only answered for a call made on behalf of an administrator. A person who isn't one, or a job or event that acts for nobody, is refused with 403.",
        fix: "Make the call from a route marked x-witty-auth admin, so it carries an administrator's token.",
    },
    Code {
        code: "WM4005",
        title: "A network path",
        explain: "listFolder lists folders of the computer the server runs on. A path that starts with two slashes or backslashes, or with \\\\?\\UNC\\, is on the network, and the server doesn't reach out to those.",
        fix: "Mount the share on the server's computer and give the path it has there.",
    },
    Code {
        code: "WM4006",
        title: "Not a folder",
        explain: "listFolder lists a folder, and the path names something else, such as a file.",
        fix: "List the folder that holds it: the path without its last name.",
    },
    Code {
        code: "WM4007",
        title: "Statistics aren't for this call",
        explain: "The statistics calls (stats.read) answer for a person, and only one the server's owner lets see statistics (the setting statsViewers: administrators, adults or everyone; administrators always may). A call that acts for nobody, such as a job or an event, or for a person who may not, is refused with 403.",
        fix: "Call it from a route a person called, and ask the owner to let that person see statistics.",
    },
    Code {
        code: "WM4008",
        title: "The item has no motion clip",
        explain: "A view asked the bridge's image for kind motion, the short video of a live photo, and the item has none. The host answers with this instead of an address that would fail when the view used it.",
        fix: "Ask only for items that have a clip (a live photo's item says so), and show the still picture when the answer is this error.",
    },
    Code {
        code: "WM4009",
        title: "The module doesn't hold it",
        explain: "A module changes, fills, empties and removes only the libraries it made with createLibrary, and the items in them. A library or item of the server's own, or of another module, is refused with 403. A module may also set and remove the pictures of the items its scan hook identified.",
        fix: "Make the library with createLibrary and change that one.",
    },
    Code {
        code: "WM4010",
        title: "A path leaves its folder",
        explain: "A path that is meant to be inside a folder, such as an item's file, a slate in the data folder or a file to write there, has a leading slash, a drive, a backslash or .. in it.",
        fix: "Use a relative path with / between names, such as BDMV/PLAYLIST/00001.mpls.",
    },
    Code {
        code: "WM4011",
        title: "The host won't take in that stream",
        explain: "transcode takes a network stream only from an http or https address the module may reach: a host its network permission lists, or any host if it asks for that. localhost and addresses on this network need network.listen.lan or network for any host. An address with a name and password in it is refused.",
        fix: "List the stream's host in the network permission, or ask for network.listen.lan.",
    },
    Code {
        code: "WM4012",
        title: "Screen time is used up",
        explain: "startSession is refused because the person has no screen time left today.",
        fix: "Tell the person, and let them ask an administrator for more time.",
    },
    Code {
        code: "WM4013",
        title: "That kind of play is off",
        explain: "startSession is refused because the person's profile has this kind (game, video, music or read) turned off.",
        fix: "Don't offer that kind to this person.",
    },
    Code {
        code: "WM4014",
        title: "The person is signed out",
        explain: "startSession is refused because the person is signed out, so nobody is playing for them.",
        fix: "Start the session when the person is signed in again.",
    },
    Code {
        code: "WM4015",
        title: "Not a reader view",
        explain: "A view called one of the bridge's reader.* calls, and it isn't a reader view for a book: its manifest doesn't name it in extends.readers, or the host opened it without an item. The reader calls are only for a view the host opened for a book, and only about that book.",
        fix: "Name the view in extends.readers with the formats it reads, and open it through the app's own Open for a book.",
    },
    Code {
        code: "WM4016",
        title: "Not for this kind of book",
        explain: "A reader view asked for something its book's format doesn't have: a page picture of an EPUB, a chapter of a comic, or the file of a book the host serves as pages.",
        fix: "Ask reader.info what the book has, or look at the format in the view's hello params.",
    },
    Code {
        code: "WM4019",
        title: "Not a book this reader reads",
        explain: "A reader view was opened for an item that isn't a book, or whose format the reader's entry in extends.readers doesn't list, so the host has nothing for it to read.",
        fix: "List the format in extends.readers[].formats, or open the item with a reader that claims it.",
    },
    Code {
        code: "WM4030",
        title: "Not in the module's native list",
        explain: "The module asked to make a file runnable (verifyNative), and its signed native.json has no entry with that name for this computer's os and arch. Only what the signed package lists can ever be run.",
        fix: "Add the file to native.json before the package is signed, for each os and arch it is for.",
    },
    Code {
        code: "WM4031",
        title: "The file isn't what native.json says",
        explain: "The file's size or SHA-256 differs from its entry in native.json, so it isn't the file the publisher signed for. Nothing was deleted, and the file stays in the data folder, unrunnable.",
        fix: "Download the file again from where the publisher put it, and check that native.json has its current hash.",
    },
    Code {
        code: "WM4032",
        title: "Not a file of the data folder",
        explain: "verifyNative takes the path of a file inside the module's data folder, with forward slashes. This one is empty, absolute, leaves the folder (..), is a link, or isn't a file that exists.",
        fix: "Download into the data folder (WITTY_DATA), and pass the path from there.",
    },
    Code {
        code: "WM2010",
        title: "Not a name the module may write",
        explain: "writeBeside and deleteBeside take a file name that matches one of the patterns in the beside list of the module's files.writeBeside permission: an exact name, or *. and an extension, matched without regard to ASCII case. This name matches none, so the module may not write it or delete it.",
        fix: "Write a name the list allows, or list the name in the permission's beside in witty.json (the administrator sees the list at install).",
    },
    Code {
        code: "WM4034",
        title: "Not a plain file name",
        explain: "A file beside an item is named by a plain file name: not empty, not . or .., at most 255 bytes, with no /, \\ or : and no control character. The name in the request is another thing, such as a path.",
        fix: "Give the file's name alone. A module writes beside an item, never in another folder.",
    },
    Code {
        code: "WM4035",
        title: "Not a file the module wrote",
        explain: "A module may overwrite or delete only a file it wrote itself with writeBeside, which the host records. A file of that name is already there and the module didn't write it (a person's own file, or one another program made), or is no longer a plain file, so it stays as it is.",
        fix: "Pick another name, or let the person move their file away.",
    },
    Code {
        code: "WM4021",
        title: "The module's storage is full",
        explain: "witty.storage keeps at most 1 MiB for each person and module, shared by all the module's views and synchronised between the person's devices, counting every key and value written out as JSON, and at most 64 KiB a value. A set that would go over is refused and changes nothing. A key is 1 to 128 characters.",
        fix: "Remove what the module's views no longer need with storage.remove, or keep less.",
    },
    Code {
        code: "WM4022",
        title: "Too many wakes",
        explain: "A module may have at most 64 wakes (putWake) at once. A call that would make a 65th is refused with 409 and changes nothing. Putting a key that is already there moves that wake and is fine.",
        fix: "Remove a wake with deleteWake, or give an existing key a new time.",
    },
    Code {
        code: "WM4023",
        title: "Too many activities",
        explain: "A module may show at most 16 activities (putActivity) on the host's Tasks page at once. A call that would make a 17th is refused with 409 and changes nothing. Putting a key that is already there changes that activity and is fine.",
        fix: "Remove an activity that is over with deleteActivity, or show one line for several things.",
    },
    Code {
        code: "WM4024",
        title: "Library not installed",
        explain: "findLibrary: the module lists the library in its libraries permission, but the host found no installed copy in the system's library locations.",
        fix: "Install the library on the server's computer, or let the module do without it.",
    },
    Code {
        code: "WM4060",
        title: "A diagnose went quiet",
        explain: "The host made a task for a diagnose (extends.diagnose), and the module said nothing of it with patchTask for 60 seconds, or didn't end it within 10 seconds of task.cancelled. The host failed the task, and a later patch of it is refused with 409.",
        fix: "Report progress with patchTask (Cx::task_progress) at least every minute, and stop and patch {state: cancelled} within 10 seconds of task.cancelled. The witty runtime does the second by itself.",
    },
    Code {
        code: "WM4050",
        title: "A reaction needs a person",
        explain: "putItemReaction sets the reaction of the person the call acts for, and the reaction filter of listItems reads it, so a call that acts for nobody (a job or an event) can't use them. It is refused with 400 and changes nothing.",
        fix: "Call it from a route a person called, with their token. A job that must react for someone can't: keep that in the module's own store.",
    },
    Code {
        code: "WM4051",
        title: "A reaction is -1, 0 or 1",
        explain: "A reaction is 1 (likes the item), -1 (dislikes it) or 0 (none, which takes it away). The reaction filter of listItems is 1 or -1. Another value is refused with 400 and changes nothing.",
        fix: "Send -1, 0 or 1, and ask for 1 or -1 when filtering.",
    },
    Code {
        code: "WM4052",
        title: "No such facet",
        explain: "listFacets counts items by a facet, and the where of listItems filters by one: genre, studio, network, certificate, year, decade, kind, library, tag, or a module's own field as <module>.<name>. Another name is refused with 400.",
        fix: "Use one of those names. A field of an item needs its module's id in front, such as wittyplay.console.",
    },
    Code {
        code: "WM4033",
        title: "Too many tasks",
        explain: "A module may have at most 16 tasks open (running) on the host's Tasks page at once (createTask). A call that would make a 17th is refused with 429 and changes nothing. A task that has ended with done or failed no longer counts.",
        fix: "End a task with patchTask (state done or failed) first, or show one task for several things.",
    },
    Code {
        code: "WM4025",
        title: "An administrator's picture stays",
        explain: "An administrator set this picture of the item by hand, and a picture set by hand wins over a module's. putItemPicture and deleteItemPicture for it are refused with 409, and nothing changes.",
        fix: "Leave the picture alone, or ask the administrator to remove theirs.",
    },
    Code {
        code: "WM4020",
        title: "That folder can't be written to",
        explain: "A setting with format folder and x-witty-access write is a folder the module writes to, and the server refuses to save one that is a system folder (such as /, /etc, /usr, C:\\Windows or C:\\Program Files), the server's own folder (where it keeps the module's data, or the module's package), a library's folder, or one with any of those inside it. An empty value means the module's data folder, and is fine. Saving the settings (putSettings, or an administrator) is refused with 400 and nothing changes.",
        fix: "Pick a folder of its own, away from the system, the server and the libraries.",
    },
    Code {
        code: "WM4043",
        title: "The file is there already",
        explain: "putLibraryFile never replaces a file: the path names a file or folder that is there, or has a file where a folder would go. Nothing was written.",
        fix: "Write the file under another name, or take the old one away first with deleteLibraryFile, which only takes away files this module wrote.",
    },
    Code {
        code: "WM4044",
        title: "The library takes no files",
        explain: "putLibraryFile writes into the folder of a library, and this one is read-only or has no folder: a held library has one only when it was made with folder: true. Nothing was written.",
        fix: "Make the library with createLibrary and folder: true, or ask the administrator for a library that isn't read-only.",
    },
    Code {
        code: "WM4045",
        title: "No room for the file",
        explain: "The disk the library's folder is on has no room for the file. It is answered with 507, and what was written is taken away.",
        fix: "Free some space, or write to a library on another disk.",
    },
    Code {
        code: "WM4046",
        title: "The file is over the module's limit",
        explain: "The Content-Length of a putLibraryFile is more than libraryFiles.maxBytes of the manifest, which is 4 GiB when it says nothing and at most 64 GiB. It is refused before a byte of the body is read.",
        fix: "Raise libraryFiles.maxBytes in witty.json, up to 64 GiB, or write a smaller file.",
    },
    Code {
        code: "WM4047",
        title: "A file with no length",
        explain: "putLibraryFile needs Content-Length, so the host can say no to a file that is too big or won't fit before it takes any of it. A body sent in chunks, with no length, is refused with 411.",
        fix: "Send the file's size in Content-Length. The SDK's client does.",
    },
    Code {
        code: "WM4048",
        title: "The module may not write there",
        explain: "putLibraryFile writes only into a library the module holds (one it made with createLibrary) or one an administrator picked for it in a setting of format library with x-witty-access write. This library is neither.",
        fix: "Write to a library of the module's own, or ask the administrator to pick this one in the module's settings.",
    },
    Code {
        code: "WM4053",
        title: "It is busy",
        explain: "The module can't do it now because it is doing something else. retryAfter, and the header Retry-After, say after how many seconds it is worth trying again. Nothing is wrong: a host tells the person to wait, runs a job again after that time, and keeps an event for it.",
        fix: "Try again after the time it says.",
    },
    Code {
        code: "WM4054",
        title: "It is turned off",
        explain: "The part of the module that was asked is turned off, in its settings or for this person.",
        fix: "Turn it on in the module's settings, or leave it out of the page.",
    },
    Code {
        code: "WM4055",
        title: "It isn't set up",
        explain: "The module needs something from an administrator first, such as an address, a key or a folder.",
        fix: "Finish the module's setup in its settings.",
    },
    Code {
        code: "WM4056",
        title: "Something it needs isn't there",
        explain: "The module needs something this computer or this server doesn't have, such as a program, a container engine or a device; the detail names it. The host never installs it by itself.",
        fix: "Install or connect what the detail names, and try again.",
    },
    Code {
        code: "WM4057",
        title: "Pictures can't come from there",
        explain: "A setting that says where a view loads pictures from (views.<name>.imageSettings) takes only an https address of a host on the internet, by its name: no other scheme, no user name, no address in numbers, and no name that is or leads to the home network or the server itself.",
        fix: "Give the https address of a host on the internet.",
    },
    Code {
        code: "WM4058",
        title: "There is nothing the player can play",
        explain: "The module answered playOpen with something the app's own player can't be given: a stream or picture that isn't a GET route of the module's with x-witty-auth ticket, a title that is missing or too long, or a next or previous that names neither or both of item and key.",
        fix: "Answer with a route of the routes document, and with exactly one of item and key in next and previous.",
    },
    Code {
        code: "WM4059",
        title: "The module wrote no such file",
        explain: "An entry given to putLibraryItems names a file that this module didn't write into that library with putLibraryFile, or that it has taken away since.",
        fix: "Write the file with putLibraryFile first, and name it by the same path.",
    },
    Code {
        code: "WM4063",
        title: "The route's bytes can't be read in ranges",
        explain: "The media of a transcode comes from a route of the module (media with route), which the host reads with Range. The route has to answer 206 with the exact Content-Range asked for, and every time with the same length and the same strong ETag. It answered something else, a redirect included, or changed while the session ran, which ended it with the reason source.",
        fix: "Answer each Range request with 206, Content-Range and an ETag that changes only with the bytes.",
    },
    Code {
        code: "WM4064",
        title: "The module didn't declare that kind",
        explain: "updateItem gave an item a kind that extends.scan.itemKinds of the manifest doesn't list.",
        fix: "List the kinds the module gives items in extends.scan.itemKinds.",
    },
    Code {
        code: "WM4065",
        title: "An administrator chose the kind",
        explain: "updateItem gave another kind to an item whose kind an administrator set by hand. That one stays.",
        fix: "Leave the item as it is.",
    },
    Code {
        code: "WM4069",
        title: "An administrator chose the rating",
        explain: "updateItem gave a rating to an item whose rating an administrator set by hand. That one stays.",
        fix: "Leave the item as it is.",
    },
    Code {
        code: "WM4062",
        title: "It needs your password",
        explain: "The route says x-witty-confirm, or the page command says reauth, so it runs only when the person has just given their password, and the request came without one. The module wasn't called. A host that has no passwords, such as an app on its own, always answers this.",
        fix: "In an app: ask the person for their password, and send the request again with it. A view does nothing: the app asks.",
    },
    Code {
        code: "WM4061",
        title: "This host doesn't offer that",
        explain: "The host can't do this part of a transcode: mixing in a second sound (secondAudio), showing a second picture (secondVideo) or mapping high dynamic range (hdr). It says so, and never leaves the part out in silence.",
        fix: "Ask again without that part, and tell the person what is missing.",
    },
];

/// What to run.
#[derive(Debug, Clone)]
pub struct Options {
    /// The module's folder, with its `witty.json`.
    pub dir: PathBuf,
    /// The module's manifest.
    pub manifest: Manifest,
    /// Its routes, when it has any.
    pub routes: Option<witty_doc::Doc>,
    /// The program of each process, and its arguments.
    pub commands: BTreeMap<String, Vec<String>>,
    /// Where the host keeps the module's data, store and settings between runs. Without one they
    /// go when the host does.
    pub keep: Option<PathBuf>,
    /// Optional capabilities that are refused, to see the module do without.
    pub refuse: Vec<String>,
    /// The folder a helper process (`helper: true`) gets as `WITTY_BUNDLED`, and is started from
    /// when [`commands`](Self::commands) has nothing for it. Without one, the module's own
    /// `bundled/<platform>/`. Set by [`bundled_dir`](Self::bundled_dir).
    pub bundled_dir: Option<PathBuf>,
    /// The programs of its own that the module starts and that are no process of it, by their name
    /// in `programs`, when they were built apart from the package.
    pub programs: BTreeMap<String, PathBuf>,
    /// The library an administrator supplied, which a helper with `native.userLibrary` gets as
    /// `WITTY_USER_LIBRARY`. Set by [`user_library`](Self::user_library).
    pub user_library: Option<PathBuf>,
    /// The device of the app behind every call made for a person, as a route handler sees it in
    /// `cx.device()`; set by [`device`](Self::device). Calls for nobody never have one.
    pub device: Option<module::Device>,
    /// How processes are treated, in place of what the manifest and the defaults say.
    pub adjust: fn(&mut Policy),
    /// What its sockets are held to. The defaults are a real host's; tests shorten them.
    pub sockets: SocketLimits,
    /// What reader views keep: where people stopped and what they reported. Hosts
    /// started with clones of the same one share them, as two reader modules on one server do.
    pub readers: Readers,
    /// Items whose files have real bytes, made by [`item_files`](Self::item_files).
    pub item_files: Vec<ItemFiles>,
    /// Items the module's scan hook identified, made by [`identified`](Self::identified).
    pub identified: Vec<String>,
    /// The module's own word for items it identified, made by [`identified_as`](Self::identified_as).
    pub module_kinds: Vec<(String, String)>,
    /// Items the module's scan hook described, made by [`described`](Self::described).
    pub described: Vec<String>,
    /// Pictures (item, kind) an administrator set by hand, made by [`admin_picture`](Self::admin_picture).
    pub admin_pictures: Vec<(String, String)>,
    /// Items whose kind an administrator chose, made by [`admin_kind`](Self::admin_kind).
    pub admin_kinds: Vec<String>,
    /// Items whose rating an administrator chose, made by [`admin_rating`](Self::admin_rating).
    pub admin_ratings: Vec<String>,
    /// The most transcode sessions and recordings at once, set by [`most_sessions`](Self::most_sessions). 8.
    pub most_sessions: usize,
    /// Play routes another module set, made by [`play_route_by`](Self::play_route_by).
    pub routes_by: Vec<(String, String, String)>,
    /// Disc detail given to items, made by [`disc`](Self::disc).
    pub discs: Vec<(String, witty_api::host::ItemDisc)>,
    /// Shared features other modules provide, made by [`provide`](Self::provide).
    pub provided: Vec<Provided>,
    /// Byte routes of those features, made by [`provide_route`](Self::provide_route).
    pub provided_routes: Vec<ProvidedRoute>,
    /// How many play sessions are active on the server at the start, made by [`playing`](Self::playing).
    pub playing: u32,
    /// Whether the server's owner agreed to download logos, which `getServer` says, made by
    /// [`logo_consent`](Self::logo_consent). No, by default, as on a new server.
    pub logo_consent: bool,
    /// The encoders `getEncoders` lists, made by [`encoders`](Self::encoders).
    pub encoders: Vec<witty_api::host::Encoder>,
    /// How long [`WittyHost::doctor`] waits for the module: 5 seconds, which tests shorten with
    /// [`doctor_within`](Self::doctor_within).
    pub doctor_within: Duration,
    /// How long the host keeps what it hands over for a while. The defaults are a real host's;
    /// tests shorten them.
    pub durations: Durations,
    /// The people the host has, made by [`people`](Self::people). None means the made-up
    /// [`people()`]: Alex, Sam and Robin.
    pub people: Vec<Person>,
    /// Libraries of folders of this computer, made by [`folder_library`](Self::folder_library). A
    /// host with any has none of the made-up libraries and items.
    pub folders: Vec<FolderLibrary>,
    /// Collections of items and shows, made by [`collection`](Self::collection).
    pub collections: Vec<Collection>,
    /// The extras of titles: the title's id, the extra's own and what it is. Film one has two; [`Options::extra`] adds.
    pub extras: Vec<(String, String, witty_api::host::ItemExtraKind)>,
    /// The host refuses what not every host can do with a picture, made by [`plain_pictures`](Self::plain_pictures).
    pub plain_pictures: bool,
    /// What `getContainerEngine` answers, made by [`container_engine`](Self::container_engine).
    /// Without it the host looks for a real one on this computer.
    pub container_engine: Option<api::ContainerEngine>,
    /// The host of an app, made by [`as_app`](Self::as_app): nothing in it is made up.
    pub app: bool,
    /// What the host can do that not every host can, for `hello.can`, made by [`can`](Self::can).
    pub can: Vec<String>,
    /// A folder of programs an app brings, such as `ffmpeg`: a `tool:` of the module is looked for
    /// there before the computer's own programs. Made by [`tools`](Self::tools).
    pub tools: Option<PathBuf>,
    /// Variables added to the environment of the module's own processes; its helpers get none. One that
    /// is the host's to set keeps it from starting ([`may_add`](witty_hostkit::process::may_add)).
    pub env: BTreeMap<String, String>,
    /// How long a folder library's folder must be quiet after a change before it is scanned again:
    /// [`RESCAN_AFTER`] unless [`rescan_after`](Self::rescan_after) says otherwise.
    pub rescan_after: Duration,
}

/// A collection a test makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    /// Its id.
    pub id: String,
    /// What it is called.
    pub name: String,
    /// The id of the person whose private collection it is; nothing for one that is everyone's.
    pub person: Option<String>,
    /// The ids of the items and shows that are in it themselves.
    pub members: Vec<String>,
}

/// A library of a folder of this computer, which the module's scan hooks fill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderLibrary {
    /// What it is called.
    pub name: String,
    /// Its library kind: one of the module's `extends.scan.libraryKinds`. Its items have the kinds
    /// the module's identify hook says, which may differ (a `games` library holds `game` items).
    pub kind: String,
    /// The folder.
    pub path: PathBuf,
}

/// How long the host keeps what it hands over for a while, and waits for a module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Durations {
    /// How long an upload may be read after the command it was given to answered: 10 minutes.
    pub upload_after_answer: Duration,
    /// The longest an upload is kept after it came, whatever happens: 1 hour.
    pub upload_most: Duration,
    /// How long a running diagnose task may go without a patch before the host fails it with
    /// WM4060: 60 seconds.
    pub diagnose_stall: Duration,
    /// How long a module has to end a diagnose task it was told to cancel: 10 seconds.
    pub diagnose_cancel: Duration,
    /// How long changes of items are gathered before `library.items.changed` says them: 5 seconds.
    pub gather: Duration,
}

impl Default for Durations {
    fn default() -> Self {
        Self {
            upload_after_answer: Duration::from_secs(600),
            upload_most: Duration::from_secs(3600),
            diagnose_stall: Duration::from_secs(60),
            diagnose_cancel: Duration::from_secs(10),
            gather: Duration::from_secs(5),
        }
    }
}

/// How long the host waits for the module's doctor: 5 seconds. A module that is slower shows as one failed check.
pub const DOCTOR_WITHIN: Duration = Duration::from_secs(5);

/// The most checks a doctor may answer.
pub const DOCTOR_MOST: usize = 32;

/// The id of the made-up module that provides the features [`Options::provide`] makes.
pub const FAKE_PROVIDER: &str = "fake-provider";

/// Answers the calls of a provided feature: the call's name and its request, and the answer or
/// the problem.
pub type FeatureHandler = Arc<dyn Fn(&str, serde_json::Value) -> Result<serde_json::Value, Problem> + Send + Sync>;

/// A shared feature another module provides, which a test fakes.
#[derive(Clone)]
pub struct Provided {
    /// The feature's name.
    pub feature: String,
    /// Its contract, in the form of feature.json.
    pub contract: serde_json::Value,
    /// What answers its calls.
    pub handler: FeatureHandler,
}

impl std::fmt::Debug for Provided {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Provided").field("feature", &self.feature).finish_non_exhaustive()
    }
}

/// A route of a shared feature's provider that gives bytes, which a test fakes.
#[derive(Debug, Clone)]
pub struct ProvidedRoute {
    /// The feature's name.
    pub feature: String,
    /// The route's path.
    pub path: String,
    /// What it gives: a transcode that reads it as a `feature` source gets these.
    pub bytes: Vec<u8>,
}

/// An item whose files have the bytes a test gives them.
#[derive(Debug, Clone)]
pub struct ItemFiles {
    /// The item's id.
    pub id: String,
    /// Its library, made when the host has none by that id.
    pub library: String,
    /// Its kind.
    pub kind: String,
    /// Its title.
    pub title: String,
    /// Each file's path inside the item, and what is in it, in index order.
    pub files: Vec<(String, Vec<u8>)>,
}

impl Options {
    /// Runs the module in a folder as its manifest says, and forgets everything afterwards.
    pub fn new(dir: &Path, manifest: Manifest, routes: Option<witty_doc::Doc>, commands: BTreeMap<String, Vec<String>>) -> Self {
        Self {
            dir: dir.into(),
            manifest,
            routes,
            commands,
            keep: None,
            refuse: vec![],
            adjust: |_| {},
            sockets: SocketLimits::default(),
            readers: Readers::default(),
            device: None,
            bundled_dir: None,
            programs: BTreeMap::new(),
            user_library: None,
            item_files: vec![],
            identified: vec![],
            module_kinds: vec![],
            described: vec![],
            admin_kinds: vec![],
            admin_ratings: vec![],
            most_sessions: 8,
            can: vec![],
            admin_pictures: vec![],
            routes_by: vec![],
            discs: vec![],
            provided: vec![],
            provided_routes: vec![],
            playing: 0,
            logo_consent: false,
            encoders: vec![witty_api::host::Encoder {
                name: "libx264".into(),
                codec: "h264".into(),
                api: witty_api::host::EncoderApi::Software,
                hardware: false,
            }],
            doctor_within: DOCTOR_WITHIN,
            durations: Durations::default(),
            people: vec![],
            folders: vec![],
            collections: vec![],
            extras: made::extras(),
            container_engine: None,
            plain_pictures: false,
            app: false,
            tools: None,
            env: BTreeMap::new(),
            rescan_after: RESCAN_AFTER,
        }
    }

    /// Adds a collection of items and shows (by id), private to `person` when there is one: an item's
    /// `detail.collections` then lists it, to whom it is.
    #[must_use]
    pub fn collection(mut self, id: &str, name: &str, person: Option<&str>, members: &[&str]) -> Self {
        let members = members.iter().map(|m| (*m).to_owned()).collect();
        self.collections.push(Collection { id: id.into(), name: name.into(), person: person.map(str::to_owned), members });
        self
    }

    /// Makes the item `extra` a trailer or another extra of the item `title`: the title's `detail.extras` then lists it,
    /// to whom may see both.
    #[must_use]
    pub fn extra(mut self, title: &str, extra: &str, kind: witty_api::host::ItemExtraKind) -> Self {
        self.extras.push((title.into(), extra.into(), kind));
        self
    }

    /// Has the host refuse what not every host can do with a picture: `secondAudio`, `secondVideo` and
    /// `hdr` normal (WM4061), for a module to see that it copes.
    #[must_use]
    pub fn plain_pictures(mut self) -> Self {
        self.plain_pictures = true;
        self
    }

    /// Says what container engine this computer has, in place of looking for one: the default value is
    /// none. A module that lists other engines in its permission hears there is none.
    #[must_use]
    pub fn container_engine(mut self, engine: api::ContainerEngine) -> Self {
        self.container_engine = Some(engine);
        self
    }

    /// Gives helper processes this folder of bundled native files in place of the module's own
    /// `bundled/<platform>/`: their `WITTY_BUNDLED`, all of `LD_LIBRARY_PATH` on Linux, and
    /// where a helper's program is when [`commands`](Self::commands) has none for it.
    #[must_use]
    pub fn bundled_dir(mut self, path: impl Into<PathBuf>) -> Self {
        self.bundled_dir = Some(path.into());
        self
    }

    /// Makes `path` the library an administrator supplied (the setting that says
    /// `x-witty-user-library`). A helper process granted `native.userLibrary` gets it as
    /// `WITTY_USER_LIBRARY` when it is an absolute path to a file that is there; otherwise it
    /// gets nothing, and the log says why.
    #[must_use]
    pub fn user_library(mut self, path: impl Into<PathBuf>) -> Self {
        self.user_library = Some(path.into());
        self
    }

    /// Adds a library of a folder of this computer, as an administrator does on a server: `kind` is
    /// one of the library kinds the module scans (`extends.scan.libraryKinds`), and the module's
    /// identify and describe hooks make its items, whose kinds they say. The host scans it as it
    /// starts and again when its files change, and serves its items' files from the disk. A host
    /// with a folder library has none of the made-up libraries and items. See
    /// [`WittyHost::add_folder_library`] to add one while the host runs.
    #[must_use]
    pub fn folder_library(mut self, name: &str, kind: &str, path: &Path) -> Self {
        self.folders.push(FolderLibrary { name: name.into(), kind: kind.into(), path: path.into() });
        self
    }

    /// One person, an administrator with no limits, called `name`: the owner of a computer that runs
    /// the module as an app.
    #[must_use]
    pub fn owner_only(self, name: &str) -> Self {
        let [first, ..] = people();
        let owner = Person { name: name.into(), admin: true, limited: false, limits: vec![], ..first };
        self.people(vec![owner])
    }

    /// The host of an app on a person's own computer, where nothing is made up: no libraries or items
    /// until a folder is added, no picture for an item that has none, and books read from their files.
    /// What only a server does (`transcode` and `stats.read`) answers 501 with WM3001 and says so.
    #[must_use]
    pub fn as_app(mut self) -> Self {
        self.app = true;
        self.encoders.clear();
        self
    }

    /// Says what the host and its app can do that not every host can (`hello.can`): `cast` and `share`.
    /// `people` is said by itself, when the host has more than one person.
    #[must_use]
    pub fn can<S: Into<String>>(mut self, what: impl IntoIterator<Item = S>) -> Self {
        self.can.extend(what.into_iter().map(Into::into));
        self
    }

    /// Looks for the module's tools (`tool:ffmpeg`) in this folder first, which an app brings.
    #[must_use]
    pub fn tools(mut self, folder: impl Into<PathBuf>) -> Self {
        self.tools = Some(folder.into());
        self
    }

    /// How long a folder library's folder must be quiet after a change before it is scanned again,
    /// which tests shorten.
    #[must_use]
    pub fn rescan_after(mut self, quiet: Duration) -> Self {
        self.rescan_after = quiet;
        self
    }

    /// Makes every call for a person say it comes from an app on this device.
    #[must_use]
    pub fn device(mut self, kind: module::DeviceKind, platform: module::DevicePlatform) -> Self {
        self.device = Some(module::Device { kind, platform });
        self
    }

    /// Counts these items as ones the module's scan hook identified, as a server does after the
    /// module answered `identify` for them. A module may then set their play route
    /// (setPlayRoute), as for items of the libraries it holds.
    #[must_use]
    pub fn identified(mut self, ids: &[&str]) -> Self {
        self.identified.extend(ids.iter().map(|i| (*i).to_owned()));
        self
    }

    /// Counts an item as one the module's scan hook identified, with the module's own word for what it
    /// is, such as `game`: the item then has it as `moduleKind`, beside `module`.
    #[must_use]
    pub fn identified_as(mut self, item: &str, word: &str) -> Self {
        self.module_kinds.push((item.to_owned(), word.to_owned()));
        self.identified(&[item])
    }

    /// Marks the picture of this kind (`poster`, `backdrop`, `logo` or `thumbnail`) of an item as one
    /// an administrator set by hand. It stays: a module's `putItemPicture` or `deleteItemPicture`
    /// for it is refused with 409 and WM4025, as a server does.
    #[must_use]
    pub fn admin_picture(mut self, item: &str, kind: &str) -> Self {
        self.admin_pictures.push((item.to_owned(), kind.to_owned()));
        self
    }

    /// Marks an item as one whose kind an administrator chose: updateItem with another is refused with 409
    /// WM4065, as a server does.
    #[must_use]
    pub fn admin_kind(mut self, item: &str) -> Self {
        self.admin_kinds.push(item.to_owned());
        self
    }

    /// Marks an item as one whose rating an administrator chose: updateItem with another is refused with 409
    /// WM4069, as a server does.
    #[must_use]
    pub fn admin_rating(mut self, item: &str) -> Self {
        self.admin_ratings.push(item.to_owned());
        self
    }

    /// Lets this many transcode sessions and recordings run at once. One more is refused as busy (503
    /// WM4053), unless it can end a warm session that nobody asked for yet.
    #[must_use]
    pub fn most_sessions(mut self, most: usize) -> Self {
        self.most_sessions = most;
        self
    }

    /// Counts these items as ones the module's scan hook described (scanDescribe answered for
    /// them). A module may set their play route only while no other module's route is there.
    #[must_use]
    pub fn described(mut self, ids: &[&str]) -> Self {
        self.described.extend(ids.iter().map(|i| (*i).to_owned()));
        self
    }

    /// Gives an item a play route that another module set, as a server shows it.
    #[must_use]
    pub fn play_route_by(mut self, item: &str, module: &str, route: &str) -> Self {
        self.routes_by.push((item.into(), module.into(), route.into()));
        self
    }

    /// Gives an item (a made-up one, or one added with [`item_files`](Self::item_files)) the
    /// detail of a disc: whether it is copy-protected, and its titles as (id, duration in
    /// seconds): the id is the module's stable title id, never a position, so the ids needn't be
    /// 0 to n in order. The first title that is longest is the main one. A transcode or a playout
    /// entry with a `title` of the item then checks it against these ids.
    #[must_use]
    pub fn disc(mut self, id: &str, titles: &[(u32, f64)], encrypted: bool) -> Self {
        use witty_api::host::{DiscTitle, ItemDisc, ItemDiscFormat};
        let main = titles.iter().fold(None, |m: Option<(u32, f64)>, t| if m.is_none_or(|m| t.1 > m.1) { Some(*t) } else { m });
        let disc = ItemDisc {
            format: ItemDiscFormat::Bluray,
            main_title: main.map(|m| i64::from(m.0)),
            chapters: None,
            encrypted,
            titles: titles.iter().map(|(id, duration)| DiscTitle { id: i64::from(*id), duration: *duration }).collect(),
        };
        self.discs.retain(|(i, _)| i != id);
        self.discs.push((id.into(), disc));
        self
    }

    /// Fakes a shared feature that another module provides, which the module under test calls
    /// with the Host API's feature call. A request is checked against the contract's request
    /// schema before `handler` gets it, and its answer against the response schema. `handler`
    /// gets the call's name and the request. A feature of the module's own that has the same
    /// name is answered by this instead. Send the feature's events with [`WittyHost::emit`].
    #[must_use]
    pub fn provide(mut self, feature: &str, contract: serde_json::Value, handler: FeatureHandler) -> Self {
        self.provided.retain(|p| p.feature != feature);
        self.provided.push(Provided { feature: feature.into(), contract, handler });
        self
    }

    /// Gives a feature that [`provide`](Self::provide) fakes a route at `route` that answers GET with
    /// `bytes`. A transcode whose source is `feature: {name, route}` reads them when the route is
    /// exactly this one, and [`WittyHost::session_feature_read`] shows it. A feature that nothing
    /// provides has no provider to read from, and the transcode is 404. The route may be one marked
    /// `x-witty-auth` `host`.
    #[must_use]
    pub fn provide_route(mut self, feature: &str, route: &str, bytes: Vec<u8>) -> Self {
        self.provided_routes.retain(|r| !(r.feature == feature && r.path == route));
        self.provided_routes.push(ProvidedRoute { feature: feature.into(), path: route.into(), bytes });
        self
    }

    /// Says which encoders the host's FFmpeg can open, as `getEncoders` lists them. By default there
    /// is one, the software H.264 encoder.
    #[must_use]
    pub fn encoders(mut self, list: Vec<witty_api::host::Encoder>) -> Self {
        self.encoders = list;
        self
    }

    /// Makes [`WittyHost::doctor`] wait this long for the module in place of 5 seconds.
    #[must_use]
    pub fn doctor_within(mut self, within: Duration) -> Self {
        self.doctor_within = within;
        self
    }

    /// Starts with this many play sessions active on the server, which `getActivity` then answers
    /// (see [`WittyHost::set_playing`]).
    #[must_use]
    pub fn playing(mut self, n: u32) -> Self {
        self.playing = n;
        self
    }

    /// Says the server's owner agreed (or not) to download logos, as `getServer` answers.
    #[must_use]
    pub fn logo_consent(mut self, agreed: bool) -> Self {
        self.logo_consent = agreed;
        self
    }

    /// Gives the host these people in place of the made-up [`people()`], each with settings and
    /// reader data of their own. `limited` and the module's parental features are filled in as for
    /// the made-up ones.
    #[must_use]
    pub fn people(mut self, people: Vec<Person>) -> Self {
        self.people = people;
        self
    }

    /// Adds an item whose files hold these bytes, or gives the files of the item that has the id
    /// (a made-up one, say) these. `readItemFile` then serves them, with ranges, by index or by path.
    #[must_use]
    pub fn item_files(mut self, id: &str, library: &str, kind: &str, title: &str, files: Vec<(String, Vec<u8>)>) -> Self {
        self.item_files.retain(|f| f.id != id);
        self.item_files.push(ItemFiles { id: id.into(), library: library.into(), kind: kind.into(), title: title.into(), files });
        self
    }
}

fn unreadable(why: &str) -> Problem {
    Problem::new(502, "WM4063", "The route's bytes can't be read in ranges", why.to_owned())
        .fix("Answer each Range request with 206, Content-Range and an ETag that changes only with the bytes.")
}

pub use witty_hostkit::routes::{CONFIRM_CODE, CONFIRM_PASSWORD};

/// The password everyone on a WittyHost has, for a route that says `x-witty-confirm`.
pub const PASSWORD: &str = "witty";

/// The people every WittyHost has, unless [`Options::people`] says others: Alex the administrator,
/// Sam under 13 and Robin under 16, with no games. Their ids are `"1"`, `"2"` and `"3"`.
pub fn people() -> [Person; 3] {
    let one = |id: &str, name: &str, admin| {
        let mut p = Person {
            id: id.into(),
            name: name.into(),
            admin,
            max_age: made::ceiling(id),
            kinds_off: made::kinds_off(id),
            // Only the administrator, until a test says otherwise with `change_limits`.
            sees_places: Some(admin),
            ..Default::default()
        };
        p.limited = made::limited(&p);
        p
    };
    [one("1", "Alex (admin)", true), one("2", "Sam", false), one("3", "Robin", false)]
}

/// A running host. Clones are the same one. [`stop`](Self::stop) it when done.
#[derive(Clone)]
pub struct WittyHost(Arc<Inner>);

struct Inner {
    o: Options,
    processes: BTreeMap<String, Process>,
    routes: Option<Routes>,
    guards: witty_manifest::parental::Guards,
    /// Counts the changes to people, for what is open to look at its switches again.
    changed: tokio::sync::watch::Sender<u64>,
    signer: Arc<Signer>,
    record: Record,
    /// Every event the host sends, for whoever shows it: see [`WittyHost::heard`].
    heard: tokio::sync::broadcast::Sender<module::Event>,
    state: Mutex<host::State>,
    sockets: Sockets,
    native: Option<native::Native>,
    /// The programs it runs in rooms.
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    rooms: witty_hostkit::rooms::Rooms,
    data: PathBuf,
    /// What waits for each process that subscribes to an event.
    events: BTreeMap<String, Outbox>,
    /// Where the host's socket is.
    at: String,
    /// The way out to the network, when the module has one.
    _egress: Option<Egress>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
    /// Rung when a wake is put, so the timer looks again at what is next.
    bell: Arc<tokio::sync::Notify>,
    /// The changes of items that wait to be sent as one event.
    gathered: Mutex<gathered::Gathered>,
    /// Rung when the clock is moved on, so the jobs' timer looks again.
    tick: Arc<tokio::sync::Notify>,
    /// The watcher of each folder library, by the library's id.
    folders: Mutex<BTreeMap<String, disk::Watching>>,
    _run: tempfile::TempDir,
}

/// The id of the folder library of a folder, as a host over it has it: the same for the same folder
/// every time. A folder that isn't there now has the id of its path as it is written.
pub fn folder_library_id(folder: &Path) -> String {
    disk::library_id(&folder.canonicalize().unwrap_or_else(|_| folder.to_owned()))
}

impl std::fmt::Debug for WittyHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WittyHost").field("module", &self.0.o.manifest.id).finish_non_exhaustive()
    }
}

fn failed(what: &str, e: impl std::fmt::Display) -> Problem {
    Problem::new(500, "WM5010", "WittyHost couldn't start", format!("{what}: {e}"))
}

impl WittyHost {
    /// Starts the host, and the processes that are always on.
    pub fn start(o: Options) -> Result<Self, Problem> {
        screens_fit(&o)?;
        for (name, value) in &o.env {
            witty_hostkit::process::may_add(name, value)
                .map_err(|why| failed("the module's environment", why).fix("Take the variable out, or give it another name."))?;
        }
        // Socket addresses must be short, and the system's folder for temporary files may not be.
        let base = if cfg!(unix) { PathBuf::from("/tmp") } else { std::env::temp_dir() };
        let run = tempfile::Builder::new().prefix("witty-").tempdir_in(base).map_err(|e| failed("a folder for its sockets", e))?;
        let data = o.keep.clone().unwrap_or_else(|| run.path().join("keep")).join("data");
        std::fs::create_dir_all(&data).map_err(|e| failed("the data folder", e))?;
        let cache = data.with_file_name("cache");
        std::fs::create_dir_all(&cache).map_err(|e| failed("the cache folder", e))?;
        let mut state = host::State::load(&o)?;
        state.own = vec![o.keep.clone().unwrap_or_else(|| run.path().join("keep")), o.dir.clone()];
        state.set_files_root(o.keep.clone().unwrap_or_else(|| run.path().join("keep")).join("libraries"));
        // A job with an `after` first runs that long after the host starts, by the host's clock.
        let started = state.now();
        for j in o.manifest.extends.jobs.iter().filter(|j| !j.after.is_empty()) {
            if let Some(after) = witty_manifest::duration(&j.after) {
                state.job_next.insert(j.id.clone(), started + after);
            }
        }
        state.library_dir = Some(std::path::absolute(run.path().join("library")).map_err(|e| failed("the library folder", e))?);

        let signer = Arc::new(Signer::default());
        let record = Record::of(o.manifest.declares.log_topics.iter().map(|t| t.id.clone()).collect());
        let at = socket::address(run.path(), "host");
        let has_data = o.manifest.permission("data").is_some();
        record.turn(state.log_topics.clone());
        let mut processes = BTreeMap::new();
        let mut events = BTreeMap::new();
        // The host, for what a process's change of state does to it; set once the host is made.
        let this: Arc<std::sync::OnceLock<Weak>> = Arc::default();
        for s in &o.manifest.events.subscribe {
            let name = if s.process.is_empty() { o.manifest.main().unwrap_or("main") } else { &s.process };
            if !events.contains_key(name) {
                let file = o.keep.as_ref().map(|k| k.join("events").join(format!("{name}.jsonl")));
                if let Some(d) = file.as_ref().and_then(|f| f.parent()) {
                    std::fs::create_dir_all(d).map_err(|e| failed("the waiting events", e))?;
                }
                let b = Outbox::open(file.as_deref(), Default::default()).map_err(|e| failed("the waiting events", e))?;
                events.insert(name.to_owned(), b);
            }
        }
        let out = o.manifest.permission("network").filter(|_| !o.refuse.iter().any(|c| c == "network"));
        let internet = o.manifest.permission("network.internet").filter(|_| !o.refuse.iter().any(|c| c == "network.internet"));
        let allowed = match (out, internet) {
            (Some(p), _) if p.any => Some(Allowed::Any),
            (_, Some(_)) => Some(Allowed::Internet),
            (Some(p), None) => Some(Allowed::Hosts(p.hosts.clone())),
            (None, None) => None,
        };
        let egress = allowed.map(|allowed| {
            let record = record.clone();
            Egress::start(allowed, move |a| record.add(Kind::Network, "", json!({"host": a.host, "port": a.port, "refused": a.refused})))
        });
        let egress = egress.transpose().map_err(|e| failed("the way out to the network", e))?;
        let native = match o.manifest.permission("native.run").filter(|_| !o.manifest.native.is_empty()) {
            Some(_) => {
                let text = std::fs::read_to_string(o.dir.join(&o.manifest.native)).map_err(|e| failed(&o.manifest.native, e))?;
                let list = serde_json::from_str(&text).map_err(|e| failed(&o.manifest.native, e))?;
                Some(native::Native::new(run.path().join("native"), data.clone(), list))
            }
            None => None,
        };
        for (name, p) in &o.manifest.processes {
            let mut policy = Policy::of(&o.manifest, name);
            (o.adjust)(&mut policy);
            let mut env: Vec<(String, String)> = vec![];
            if !p.helper {
                env.extend(o.env.clone());
            }
            if has_data && o.manifest.capabilities(name).iter().any(|c| c == "data") {
                env.push((witty_api::wire::env::DATA.to_owned(), data.to_string_lossy().into_owned()));
                env.push((witty_api::wire::env::CACHE.to_owned(), cache.to_string_lossy().into_owned()));
            }
            let capabilities = granted(&o, name);
            let unless = Some(p.opt_in.clone()).filter(|c| !c.is_empty() && !capabilities.contains(c));
            if let Some(n) = native.as_ref().filter(|_| capabilities.iter().any(|c| c == "native.run")) {
                env.push((witty_api::wire::env::NATIVE.to_owned(), n.dir().to_string_lossy().into_owned()));
            }
            if let Some(e) = egress.as_ref().filter(|_| capabilities.iter().any(|c| c == "network" || c == "network.internet")) {
                env.extend(e.env());
            }
            let helper = p.helper.then(|| {
                let dir = o.bundled_dir.clone().unwrap_or_else(|| witty_hostkit::process::bundled_dir(&o.dir));
                let mine = capabilities.iter().any(|c| c == witty_manifest::USER_LIBRARY_CAPABILITY);
                Helper { dir, user_library: o.user_library.clone().filter(|_| mine) }
            });
            let command = match (o.commands.get(name), &helper) {
                (Some(c), _) => c.clone(),
                (None, Some(h)) => {
                    let file = if cfg!(windows) { format!("{}.exe", p.program(name)) } else { p.program(name).to_owned() };
                    let data = (has_data && o.manifest.capabilities(name).iter().any(|c| c == "data")).then_some(data.as_path());
                    let mut command = vec![h.dir.join(file).to_string_lossy().into_owned()];
                    command.extend(p.args.iter().map(|a| witty_hostkit::process::expand_arg(a, &h.dir, data)));
                    command
                }
                (None, None) => vec![],
            };
            let claims = Claims { module: o.manifest.id.clone(), process: name.clone(), person: None, capabilities };
            let events: Option<Outbox> = events.get(name).cloned();
            let (s, log, changed) = (signer.clone(), (record.clone(), name.clone()), (record.clone(), name.clone()));
            let this = this.clone();
            let c = Config {
                module: o.manifest.id.clone(),
                name: name.clone(),
                command,
                dir: o.dir.clone(),
                env,
                socket: socket::address(run.path(), name),
                host: at.clone(),
                always: p.run == "always",
                unless,
                policy,
                helper,
                sandbox: None,
                before: None,
                token: Arc::new(move || s.mint(claims.clone(), token::PROCESS)),
                log_topics: {
                    let record = record.clone();
                    Arc::new(move || record.topics_on())
                },
                log: Arc::new(move |line| log.0.log(&log.1, &line)),
                changed: Arc::new(move |(state, why)| {
                    changed.0.add(Kind::State, &changed.1, json!({"state": state, "why": why}));
                    // What waited for it to run can go now.
                    if let Some(e) = events.as_ref().filter(|_| state == State::Running) {
                        e.nudge();
                    }
                    // What a process showed on the Tasks page goes when it stops or crashes.
                    if matches!(state, State::Stopped | State::Waiting | State::Disabled)
                        && let Some(h) = this.get().and_then(Weak::get)
                    {
                        let mut s = h.state();
                        s.activities.retain(|_, a| a.process != changed.1);
                        s.fail_open_tasks(&changed.1);
                    }
                }),
            };
            processes.insert(name.clone(), Process::new(c));
        }
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        let rooms = {
            let this = this.clone();
            let ended = move |_: &str, e: witty_api::host::RoomEnded| {
                if let Some(h) = this.get().and_then(Weak::get) {
                    h.send(witty_api::host::events::ROOM_ENDED, json!(e));
                }
            };
            witty_hostkit::rooms::Rooms::new(run.path().join("r"), Arc::new(ended)).map_err(|e| failed("the folder of its rooms", e))?
        };
        let screens = witty_manifest::parental::screens(&o.dir, &o.manifest);
        let guards = witty_manifest::parental::Guards::new(&o.manifest, o.routes.as_ref(), &screens);
        let routes = o.routes.clone().map(Routes::new);
        let sockets_limits = o.sockets.clone();
        let h = Self(Arc::new(Inner {
            o,
            processes,
            routes,
            guards,
            changed: tokio::sync::watch::Sender::new(0),
            signer: signer.clone(),
            record,
            heard: tokio::sync::broadcast::channel(256).0,
            state: Mutex::new(state),
            sockets: Sockets::new(sockets_limits),
            native,
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            rooms,
            data,
            events,
            at: at.clone(),
            _egress: egress,
            tasks: Mutex::default(),
            bell: Arc::default(),
            gathered: Mutex::default(),
            tick: Arc::default(),
            folders: Mutex::default(),
            _run: run,
        }));
        drop(this.set(h.weak()));
        let l = socket::Listener::bind(&at).map_err(|e| failed(&at, e))?;
        let guard = {
            let (signer, record, app) = (signer, h.0.record.clone(), h.0.o.app);
            move |op: &'static Operation, p: &Parts| {
                let claims = signer.guard(op, p).and_then(|c| match op.capability {
                    "transcode" | "stats.read" if app => Err(only_a_server(op.capability)),
                    _ => Ok(c),
                });
                let who = claims.as_ref().ok().and_then(|c| c.person.as_ref()).map(|p| p.name.clone());
                let refused = claims.as_ref().err().map(|p| p.to_string());
                let process = claims.as_ref().map(|c| c.process.clone()).unwrap_or_default();
                record.add(Kind::HostCall, &process, json!({"operation": op.id, "path": p.uri.path(), "for": who, "refused": refused}));
                claims
            }
        };
        let serving = axum::serve(l, api::router(Arc::new(host::Api(h.weak())), guard)).into_future();
        let mut tasks = vec![tokio::spawn(async move { drop(serving.await) })];
        for (name, events) in &h.0.events {
            tasks.push(tokio::spawn(deliver(h.weak(), name.clone(), events.clone())));
        }
        tasks.push(tokio::spawn(wake_timer(h.weak(), h.0.bell.clone())));
        tasks.push(tokio::spawn(job_timer(h.weak(), h.0.tick.clone())));
        for j in h.0.o.manifest.extends.jobs.iter().filter(|j| j.at_start) {
            let (h, id) = (h.weak(), j.id.clone());
            tasks.push(tokio::spawn(async move {
                if let Some(h) = h.get() {
                    drop(h.run_job(&id, module::JobRunWhy::Start).await);
                }
            }));
        }
        *h.0.tasks.lock().expect("never held over a panic") = tasks;
        if let Err(p) = h.start_folders() {
            h.0.folders.lock().expect("never held over a panic").clear();
            h.0.tasks.lock().expect("never held over a panic").drain(..).for_each(|t| t.abort());
            return Err(p);
        }
        h.0.processes.values().for_each(Process::start);
        Ok(h)
    }

    fn weak(&self) -> Weak {
        Weak(Arc::downgrade(&self.0))
    }

    /// Stops the module and the host.
    pub async fn stop(&self) {
        self.0.folders.lock().expect("never held over a panic").clear();
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        self.0.rooms.end_all();
        for p in self.0.processes.values() {
            p.stop().await;
        }
        for t in self.0.tasks.lock().expect("never held over a panic").drain(..) {
            t.abort();
        }
    }

    /// The module's folder, with its `witty.json`.
    pub fn dir(&self) -> &Path {
        &self.0.o.dir
    }

    /// The module's manifest.
    pub fn manifest(&self) -> &Manifest {
        &self.0.o.manifest
    }

    /// Its routes.
    pub fn routes(&self) -> Option<&Routes> {
        self.0.routes.as_ref()
    }

    /// Its processes.
    pub fn processes(&self) -> &BTreeMap<String, Process> {
        &self.0.processes
    }

    /// What has happened.
    pub fn record(&self) -> &Record {
        &self.0.record
    }

    /// The folder of the module's verified native files (`WITTY_NATIVE`), when it has native.run.
    pub fn native_dir(&self) -> Option<&Path> {
        self.0.native.as_ref().map(native::Native::dir)
    }

    /// The module's data folder.
    pub fn data(&self) -> &Path {
        &self.0.data
    }

    /// What the host can do that not every host can, as `hello` says to the module and to a view.
    pub fn can(&self) -> Vec<String> {
        let mut can = self.0.o.can.clone();
        if self.people().len() > 1 && !can.iter().any(|c| c == "people") {
            can.push("people".into());
        }
        can
    }

    /// The origins a view may load pictures from: the manifest's `images`, and those of the addresses an
    /// administrator saved in its `imageSettings`. One that isn't fine to load from is left out. This is what
    /// the view's `img-src` gets, each time the page is served; the manifest alone isn't enough.
    pub fn view_images(&self, view: &str) -> Vec<String> {
        let Some(v) = self.manifest().views.get(view) else { return vec![] };
        let mut all = v.images.clone();
        let s = self.state();
        for k in &v.image_settings {
            let address = s.settings.get(k).and_then(Value::as_str);
            for o in address.and_then(|a| witty_manifest::picture_origins(a, s.is_template(k)).ok()).unwrap_or_default() {
                if !all.contains(&o) {
                    all.push(o);
                }
            }
        }
        all
    }

    /// The module's cache folder, which a backup leaves out.
    pub fn cache(&self) -> PathBuf {
        self.0.data.with_file_name("cache")
    }

    /// Where a program the module starts is, by its name in `programs`: a tool of this computer,
    /// or a program of the module (one of its processes, or another of its package).
    pub(crate) fn program(&self, name: &str) -> Option<PathBuf> {
        let exe = |n: &str| if cfg!(windows) { format!("{n}.exe") } else { n.to_owned() };
        if let Some(tool) = name.strip_prefix("tool:") {
            let path = std::env::var_os("PATH").unwrap_or_default();
            return self.0.o.tools.iter().cloned().chain(std::env::split_paths(&path)).map(|d| d.join(exe(tool))).find(|p| p.is_file());
        }
        let o = &self.0.o;
        let built = o.programs.get(name).cloned().or_else(|| o.commands.get(name)?.first().map(PathBuf::from));
        let file = exe(o.manifest.processes.get(name).map_or(name, |p| p.program(name)));
        let packed = ["bin", witty_manifest::BUNDLED].map(|f| o.dir.join(f).join(witty_hostkit::process::platform()).join(&file));
        built.into_iter().chain(packed).find(|p| p.is_file())
    }

    /// The process for something, by its name, or the module's main one for an empty name.
    pub fn process(&self, name: &str) -> Result<&Process, Problem> {
        let m = &self.0.o.manifest;
        let name = if name.is_empty() { m.main().unwrap_or("main") } else { name };
        self.0.processes.get(name).ok_or_else(|| Problem::not_answered(&format!("the process {name}")))
    }

    /// What a call for someone says to the module, with a token to act for them.
    pub fn asked(&self, person: Option<&Person>, process: &str, within: Duration) -> Asked {
        let person = person.map(|p| self.known(p));
        let person = person.as_ref();
        let context = RequestContext {
            request: witty_hostkit::secret()[..12].to_owned(),
            person: person.cloned(),
            deadline: Some(Timestamp::now() + within),
            locale: Some("en".into()),
            device: person.and(self.0.o.device.clone()),
            kind: person.map(|p| if p.limited { RequestContextKind::Kids } else { RequestContextKind::Adult }),
            confirmed: None,
            away: person.map(|_| self.state().away),
            reached: None,
            time_zone: person.map(|_| "Etc/UTC".into()),
            clock: None,
            sign_in: person.map(|p| format!("signin-{}", p.id)),
        };
        let token = person.map(|p| {
            let mut capabilities = granted(&self.0.o, process);
            // What both the module and the person may do.
            capabilities.retain(|c| p.admin || !["library.write", "users.read"].contains(&c.as_str()));
            let claims = Claims { module: self.0.o.manifest.id.clone(), process: process.into(), person: Some(p.clone()), capabilities };
            self.0.signer.mint(claims, token::DELEGATED).0
        });
        Asked { context, token }
    }

    /// A person as the module sees them: with whether the profile is limited, and the module's own
    /// parental features that are off, as this host knows them.
    fn known(&self, p: &Person) -> Person {
        let mut p = p.clone();
        if let Some(k) = self.state().people.iter().find(|k| k.id == p.id) {
            (p.limited, p.limits, p.max_age) = (k.limited, k.limits.clone(), k.max_age);
            (p.kinds_off, p.channels_off) = (k.kinds_off.clone(), k.channels_off.clone());
            p.sees_places = k.sees_places;
        }
        let own = format!("{}.", self.0.o.manifest.id);
        p.limits.retain(|l| l.starts_with(&own));
        p
    }

    /// The people this host has, as the module sees them.
    pub fn people(&self) -> Vec<Person> {
        self.state().people.clone()
    }

    /// A client of this host as the module's main process: with everything it was granted, and
    /// acting for a person when one is given (then only what both may do), as a module's handler
    /// has. For tests that call the Host API directly.
    pub fn client(&self, person: Option<&Person>) -> api::HostClient {
        let name = self.0.o.manifest.main().unwrap_or("main").to_owned();
        self.client_with(person, &granted(&self.0.o, &name))
    }

    /// Like [`client`](Self::client), with these capabilities and no others.
    pub fn client_with(&self, person: Option<&Person>, capabilities: &[String]) -> api::HostClient {
        self.client_of(&self.0.o.manifest.id, person, capabilities)
    }

    /// A client as another module's process would be, with these capabilities: for trying what the
    /// module may not touch of another's, such as its tasks.
    pub fn client_as_module(&self, module: &str, capabilities: &[String]) -> api::HostClient {
        self.client_of(module, None, capabilities)
    }

    fn client_of(&self, module: &str, person: Option<&Person>, capabilities: &[String]) -> api::HostClient {
        let (http, bearer) = self.http_with(module, person, capabilities);
        api::HostClient(witty_api::rt::Caller::new(http, bearer))
    }

    /// An HTTP client of this host's socket, and the headers that sign a call as the module's main
    /// process with everything it was granted: for tests that send what the SDK's client wouldn't,
    /// such as a body with no length.
    pub fn raw_http(&self) -> (witty_api::rt::Http, axum::http::HeaderMap) {
        let name = self.0.o.manifest.main().unwrap_or("main").to_owned();
        self.http_with(&self.0.o.manifest.id, None, &granted(&self.0.o, &name))
    }

    fn http_with(&self, module: &str, person: Option<&Person>, capabilities: &[String]) -> (witty_api::rt::Http, axum::http::HeaderMap) {
        let name = self.0.o.manifest.main().unwrap_or("main").to_owned();
        let mut capabilities = capabilities.to_vec();
        if let Some(p) = person {
            capabilities.retain(|c| p.admin || !["library.write", "users.read"].contains(&c.as_str()));
        }
        let claims = Claims { module: module.to_owned(), process: name, person: person.map(|p| self.known(p)), capabilities };
        let t = self.0.signer.mint(claims, token::PROCESS).0;
        let bearer = witty_api::rt::bearer(&t).expect("a token is a header");
        (witty_api::rt::Http::new(&self.0.at), bearer)
    }

    /// Calls one of the module's routes as a person, as an app would: `/hello`, not `/http/hello`.
    pub async fn request(&self, person: Option<&Person>, r: Request<Body>) -> Result<Response<Body>, Problem> {
        let start = Instant::now();
        let (method, path) = (r.method().to_string(), r.uri().path().to_owned());
        let answer = self.route(person, r).await;
        let status = answer.as_ref().map_or_else(|p| p.status, |a| a.status().as_u16());
        let d = json!({"method": method, "path": path, "for": person.map(|p| &p.name), "status": status,
            "ms": start.elapsed().as_millis() as u64, "problem": answer.as_ref().err().map(ToString::to_string)});
        self.0.record.add(Kind::RouteCall, "", d);
        answer
    }

    async fn route(&self, person: Option<&Person>, r: Request<Body>) -> Result<Response<Body>, Problem> {
        let routes = self.0.routes.as_ref().ok_or_else(|| Problem::not_answered("any route: the manifest has no routes"))?;
        let ticket = r.uri().query().into_iter().flat_map(|q| q.split('&')).find_map(|p| p.strip_prefix("ticket=")).map(str::to_owned);
        let given = ticket.as_deref().and_then(|t| self.check_ticket(t, r.uri().path()).ok());
        let op = routes.allow(r.method().as_str(), r.uri().path(), person, |_| given.is_some())?;
        let signed_in = person;
        // A ticket made for a person acts for them, when nobody signed in.
        let person = person.cloned().or_else(|| given.flatten());
        if self.hidden(person.as_ref(), Part::Route, &op.id) {
            return Err(parental::turned_off(&op.id));
        }
        // The password a route with x-witty-confirm takes. Only the answer reaches the module.
        let needs = routes::confirms(op);
        let given = r.headers().get(routes::CONFIRM_PASSWORD).filter(|_| needs);
        let given = given.map(|v| self.is_password(signed_in, v.to_str().ok())).transpose()?;
        let confirmed = routes::confirmed(needs, given)?;
        let r = routes::limit(op, r)?;
        // The process that answers it: the main one, or the one x-witty-process names, started on the call.
        let name = match routes::process(op) {
            "" => self.0.o.manifest.main().unwrap_or("main"),
            n => n,
        };
        let p = self.process(name)?;
        let lease = p.acquire().await?;
        let mut asked = self.asked(person.as_ref(), name, routes::timeout(op).unwrap_or(Duration::from_secs(30)));
        asked.context.confirmed = confirmed.then_some(true);
        asked.context.reached = self.state().reached.clone();
        let answer = routes::forward(lease, &asked, r).await?;
        Ok(match person.as_ref().and_then(|p| self.until_off(p, &[(Part::Route, &op.id)])) {
            Some(over) => answer.map(|body| routes::cut(body, over)),
            None => answer,
        })
    }

    /// Says where devices reach this host from now on, or that it isn't known: what a request and the opening
    /// of a socket say in `cx.reached()`. The app that serves the host gives an address it accepts itself,
    /// never what a header said.
    ///
    /// # Errors
    /// It isn't a name or an address, or the port is 0.
    pub fn set_reached(&self, at: Option<(&str, u16)>) -> Result<(), Problem> {
        let reached = at.map(|(host, port)| {
            let ip = host.parse::<std::net::IpAddr>().is_ok();
            let name = (1..=255).contains(&host.len()) && host.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b));
            if port == 0 || !(ip || name) {
                return Err(Problem::mismatch(format!("{host:?} with port {port} isn't where a host is reached")));
            }
            Ok(module::Reached { host: host.to_owned(), port: port.into() })
        });
        self.state().reached = reached.transpose()?;
        Ok(())
    }

    /// Saves what one of the module's GET routes answers to a file, as an app does for the view
    /// bridge's `save` with an operationId: the answer is written as it comes, in pieces, with no
    /// size cap and in constant memory. When `to` has bytes already, the rest is asked for with
    /// `Range: bytes=<length>-` and added at the end, so a save that stopped goes on where it was;
    /// a route that answers the whole (200) starts the file again, and one that says there is
    /// nothing more (416) leaves it. `path` fills the route's path parameters, and `query` is its
    /// query. Gives the file's length.
    pub async fn save(
        &self,
        person: Option<&Person>,
        operation: &str,
        path: &BTreeMap<String, String>,
        query: &BTreeMap<String, String>,
        to: &Path,
    ) -> Result<u64, Problem> {
        use axum::{body::HttpBody, http::header};
        use tokio::io::AsyncWriteExt;
        let routes = self.0.routes.as_ref().ok_or_else(|| Problem::not_answered("any route: the manifest has no routes"))?;
        let op = routes.named(operation).ok_or_else(|| Problem::new(404, "WM3007", "There is no such operation", operation.to_owned()))?;
        if op.method != "GET" {
            return Err(Problem::mismatch(format!("{operation} isn't a GET route, so there is nothing to save from it")));
        }
        let mut uri = op.path.clone();
        for (k, v) in path {
            uri = uri.replace(&format!("{{{k}}}"), &witty_api::rt::escape(v));
        }
        for (i, (k, v)) in query.iter().enumerate() {
            uri += &format!("{}{}={}", if i == 0 { '?' } else { '&' }, witty_api::rt::escape(k), witty_api::rt::escape(v));
        }
        let wrote = |e: std::io::Error| Problem::new(507, "WM3004", "Something went wrong", format!("{}: {e}", to.display()));
        let have = tokio::fs::metadata(to).await.map_or(0, |m| m.len());
        let mut r = Request::get(&uri);
        if have > 0 {
            r = r.header(header::RANGE, format!("bytes={have}-"));
        }
        let a = self.request(person, r.body(Body::empty()).map_err(|e| Problem::mismatch(e.to_string()))?).await?;
        let status = a.status().as_u16();
        let append = match status {
            416 if have > 0 => return Ok(have),
            206 => {
                let range = a.headers().get(header::CONTENT_RANGE).and_then(|v| v.to_str().ok()).unwrap_or_default();
                if !range.strip_prefix("bytes ").is_some_and(|r| r.starts_with(&format!("{have}-"))) {
                    return Err(Problem::mismatch(format!("{operation} answered the range {range:?}, not from byte {have}")));
                }
                true
            }
            200..=299 => false,
            _ => {
                let said = axum::body::to_bytes(a.into_body(), 64 << 10).await.unwrap_or_default();
                let p = serde_json::from_slice::<Problem>(&said).ok();
                return Err(
                    p.unwrap_or_else(|| Problem::new(status, "WM3000", "The other side failed without saying why", operation.to_owned()))
                );
            }
        };
        let mut file =
            tokio::fs::OpenOptions::new().create(true).write(true).append(append).truncate(!append).open(to).await.map_err(wrote)?;
        let mut body = a.into_body();
        let mut length = if append { have } else { 0 };
        while let Some(frame) = std::future::poll_fn(|cx| std::pin::Pin::new(&mut body).poll_frame(cx)).await {
            let frame = frame.map_err(|e| Problem::unreachable(format!("{operation} stopped answering: {e}")))?;
            if let Ok(piece) = frame.into_data() {
                file.write_all(&piece).await.map_err(wrote)?;
                length += piece.len() as u64;
            }
        }
        file.flush().await.map_err(wrote)?;
        Ok(length)
    }

    /// Makes a ticket for a prefix of the module's route paths. A route marked `ticket` is
    /// reached with `?ticket=` and it, when the path is under the prefix and it hasn't run out.
    /// `person` is who the route then acts for.
    pub fn mint_ticket(&self, prefix: &str, person: Option<Person>, lasts: Duration) -> String {
        let claims = Claims {
            module: self.0.o.manifest.id.clone(),
            process: String::new(),
            person,
            capabilities: vec![format!("{TICKET}{prefix}")],
        };
        self.0.signer.mint(claims, lasts).0
    }

    /// Makes a ticket for a prefix, good for five minutes, for no person.
    pub fn ticket(&self, prefix: &str) -> String {
        self.mint_ticket(prefix, None, token::DELEGATED)
    }

    /// Checks a ticket for a request to a path: made by this host for this module, for a prefix
    /// the path is under, and not run out. Gives the person it acts for, if it has one.
    pub fn check_ticket(&self, ticket: &str, path: &str) -> Result<Option<Person>, Problem> {
        let c = self.0.signer.verify(ticket)?;
        let wrong = |why: &str| Problem::new(403, "WM2003", "The ticket isn't for this", why.to_owned());
        let prefix = c.capabilities.first().and_then(|w| w.strip_prefix(TICKET)).ok_or_else(|| wrong("it isn't a ticket for a route"))?;
        if c.module != self.0.o.manifest.id {
            return Err(wrong("it was made for another module"));
        }
        let under = path == prefix || path.strip_prefix(prefix).is_some_and(|rest| prefix.ends_with('/') || rest.starts_with('/'));
        // A path with .. in it could lead out of the prefix once the module reads it.
        if !under || path.split('/').any(|p| p == "..") {
            return Err(wrong("the path isn't under the prefix it was made for"));
        }
        Ok(c.person)
    }

    /// The playlist of a transcode session, which counts as asking for it. A live one has no end.
    pub fn playlist(&self, session: &str) -> Result<String, Problem> {
        let mut s = self.state();
        s.end_idle(Instant::now());
        let st = s
            .streams
            .get_mut(session)
            .ok_or_else(|| Problem::new(404, "WM4001", "It isn't there", format!("there is no session {session:?}")))?;
        st.last = Instant::now();
        st.asked = true;
        Ok(transcode::playlist(session, st.live, st.length))
    }

    /// A segment of a transcode session, which counts as asking for it.
    pub fn segment(&self, session: &str, n: usize) -> Result<Vec<u8>, Problem> {
        self.playlist(session)?;
        let length = self.state().streams.get(session).and_then(|s| s.length);
        if n >= transcode::segments(length).len() {
            return Err(Problem::new(404, "WM4001", "It isn't there", format!("there is no segment {n}")));
        }
        Ok(transcode::segment())
    }

    /// Ends the sessions that nobody has asked for lately, as of a moment: those idle for 60 seconds.
    /// Gives how many ended. Every call that touches a session does this as of now.
    pub fn end_idle_sessions(&self, now: Instant) -> usize {
        self.state().end_idle(now)
    }

    /// The transcode sessions that are running.
    pub fn sessions(&self) -> Vec<String> {
        self.state().streams.keys().cloned().collect()
    }

    /// The play sessions that are running, with who plays each.
    pub fn plays(&self) -> Vec<(String, String)> {
        self.state().plays.iter().map(|(k, p)| (k.clone(), p.person.clone())).collect()
    }

    /// Counts screen time a person used. When it comes to their limit the server ends their play
    /// sessions, and tells the module with session.stopped.
    pub fn spend_screen_time(&self, person: &str, seconds: f64) {
        let mut s = self.state();
        let used = s.screen.entry(person.to_owned()).or_default();
        *used += seconds;
        let over = made::screen_time(person).is_some_and(|max| *used >= max);
        drop(s);
        if over {
            self.stop_plays(person, "screen-time");
        }
    }

    /// The recordings going on, by session.
    pub fn recordings(&self) -> Vec<String> {
        self.state().recordings.keys().cloned().collect()
    }

    /// Ends a recording as the server would (the stream ended: done; or encrypted, unreachable,
    /// disk, refused), and tells the module with transcode.ended. False if there is no such recording.
    pub fn end_recording(&self, session: &str, reason: &str) -> bool {
        let ended = self.state().recordings.remove(session).is_some();
        if ended {
            self.send(api::events::TRANSCODE_ENDED, json!({"session": session, "reason": reason}));
        }
        ended
    }

    /// Whether a session's first segment was made at once (`warm`). Nothing if there is no such session.
    pub fn session_warm(&self, session: &str) -> Option<bool> {
        self.state().streams.get(session).map(|s| s.warm)
    }

    /// Reads bytes of the media of a session that gets them from a route of the module, as the server does
    /// while it plays. When the route doesn't answer as it did at first, the session ends, and the module
    /// hears `transcode.ended` with the reason source.
    ///
    /// # Errors
    /// There is no such session, or the route's bytes can't be read (WM4063).
    pub async fn read_media(&self, session: &str, offset: u64, length: u64) -> Result<Vec<u8>, Problem> {
        let first = self.state().streams.get(session).and_then(|s| s.source.clone()).ok_or_else(|| host::missing("session", session))?;
        let read = match self.read_route(&first.route, offset, length).await {
            Ok((bytes, now)) if now == first => return Ok(bytes),
            Ok(_) => unreadable("its length or ETag changed"),
            Err(p) => p,
        };
        if self.state().streams.remove(session).is_some() {
            self.send(api::events::TRANSCODE_ENDED, json!({"session": session, "reason": "source"}));
        }
        Err(read)
    }

    /// Reads a range of one of the module's own GET routes over its socket, as the module itself, and what
    /// the route has to stay like. It follows nothing, and takes only an exact answer.
    pub(crate) async fn read_route(
        &self,
        r: &api::RouteSource,
        offset: u64,
        length: u64,
    ) -> Result<(Vec<u8>, transcode::RouteBytes), Problem> {
        use axum::http::header;
        let op = self.routes().and_then(|all| all.named(&r.operation_id)).ok_or_else(|| host::missing("route", &r.operation_id))?;
        let last =
            length.checked_sub(1).and_then(|n| offset.checked_add(n)).ok_or_else(|| Problem::mismatch("a range has 1 byte or more"))?;
        let ask = Request::get(transcode::route_address(op, r)?).header(header::RANGE, format!("bytes={offset}-{last}"));
        let ask = routes::limit(op, ask.body(Body::empty()).map_err(|e| Problem::mismatch(e.to_string()))?)?;
        let name = match routes::process(op) {
            "" => self.0.o.manifest.main().unwrap_or("main"),
            n => n,
        };
        let lease = self.process(name)?.acquire().await?;
        let asked = self.asked(None, name, routes::timeout(op).unwrap_or(Duration::from_secs(30)));
        let a = routes::forward(lease, &asked, ask).await?;
        if a.status() != axum::http::StatusCode::PARTIAL_CONTENT {
            return Err(unreadable(&format!("it answered {}, not 206", a.status().as_u16())));
        }
        let (parts, body) = a.into_parts();
        let headers = parts.headers;
        let text = |k: header::HeaderName| headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned();
        let etag = text(header::ETAG);
        if etag.len() < 3 || !etag.starts_with('"') || !etag.ends_with('"') {
            return Err(unreadable("it has no strong ETag"));
        }
        let range = text(header::CONTENT_RANGE);
        let total = range.strip_prefix(&format!("bytes {offset}-{last}/")).and_then(|t| t.parse::<u64>().ok()).filter(|t| *t > last);
        let total = total.ok_or_else(|| unreadable(&format!("Content-Range is {range:?} for bytes {offset}-{last}")))?;
        let most = usize::try_from(length).map_err(|_| Problem::mismatch("the range is too long"))?;
        let bytes = axum::body::to_bytes(body, most).await.map_err(|e| unreadable(&e.to_string()))?;
        if bytes.len() != most {
            return Err(unreadable(&format!("it sent {} bytes of {most}", bytes.len())));
        }
        Ok((bytes.to_vec(), transcode::RouteBytes { route: r.clone(), length: total, etag }))
    }

    /// The limits a running HLS session has: the request's maxHeight, then what changeTranscode
    /// set. Nothing if there is no such session.
    pub fn session_limits(&self, session: &str) -> Option<SessionLimits> {
        self.state().streams.get(session).map(|s| s.limits)
    }

    /// What a transcode session reads from a feature provider's route, when its source is a
    /// `feature`: the route and the bytes. Nothing when there is no such
    /// session, or it has ended, which ends the read.
    pub fn session_feature_read(&self, session: &str) -> Option<FeatureRead> {
        let s = self.state();
        s.streams.get(session).and_then(|s| s.feature.clone()).or_else(|| s.recordings.get(session).cloned().flatten())
    }

    /// The disc titles a transcode session plays, as asked (the request's, then each playout
    /// entry's that has one). Nothing if there is no such session.
    pub fn session_titles(&self, session: &str) -> Option<Vec<i64>> {
        self.state().streams.get(session).map(|s| s.titles.clone())
    }

    /// What a transcode session was asked to do with high dynamic range, if anything.
    pub fn session_hdr(&self, session: &str) -> Option<api::TranscodeRequestHdr> {
        self.state().streams.get(session).and_then(|s| s.hdr)
    }

    /// Whether a transcode session has a second sound, and a second picture. Nothing if there is no such
    /// session.
    pub fn session_seconds(&self, session: &str) -> Option<(bool, bool)> {
        self.state().streams.get(session).map(|s| s.seconds)
    }

    /// Turns the module's log topics on: these, and no other. Every process that runs hears it
    /// (setLogTopics), and one that starts later is told as it starts. A process that doesn't take the call
    /// is said in the log, and its lines are filtered all the same.
    ///
    /// # Errors
    /// A topic isn't one the manifest declares (400), or it can't be saved.
    pub async fn set_log_topics(&self, on: &[&str]) -> Result<(), Problem> {
        let declared = &self.manifest().declares.log_topics;
        if let Some(t) = on.iter().find(|t| !declared.iter().any(|d| d.id == **t)) {
            return Err(Problem::mismatch(format!("{t:?} isn't one of the module's log topics")));
        }
        let on: Vec<String> = declared.iter().map(|d| d.id.clone()).filter(|d| on.contains(&d.as_str())).collect();
        {
            let mut s = self.state();
            s.log_topics = on.clone();
            s.save()?;
        }
        // Set before anyone is told, so a process that starts meanwhile has it too.
        self.0.record.turn(on.clone());
        for (name, p) in self.processes().iter().filter(|(_, p)| matches!(p.state(), State::Running | State::Starting)) {
            let told = async {
                let within = Duration::from_secs(10);
                let c = p.acquire().await?.client(&self.asked(None, name, within))?;
                module::ModuleClient(c.0.within(within)).set_log_topics(&module::LogTopics { on: on.clone() }).await
            };
            if let Err(e) = told.await {
                let line = json!({"level": "warn", "message": format!("it couldn't be told which log topics are on: {e}")});
                self.0.record.log(name, &line.to_string());
            }
        }
        Ok(())
    }

    /// The entries of a playout session whose credits are squeezed to announce what is next
    /// (`PlayoutEntry.squeeze`), with where in the item each begins. Nothing if there is no such session.
    pub fn session_squeezes(&self, session: &str) -> Option<Vec<Squeezed>> {
        self.state().streams.get(session).map(|s| s.squeezes.clone())
    }

    /// Whether a transcode session copies the video stream: its request asked for it (`copyVideo`),
    /// and nothing in it needs another picture. Nothing if there is no such session.
    pub fn session_copies_video(&self, session: &str) -> Option<bool> {
        self.state().streams.get(session).map(|s| s.copy_video)
    }

    /// What the module's processes show on the host's Tasks page, by key. What a process set goes
    /// when it stops or crashes.
    pub fn activities(&self) -> Vec<Activity> {
        self.state().activities.values().cloned().collect()
    }

    /// How many play sessions are active on the server, as `getActivity` answers. This is the
    /// number a test gives, not a count of the host's own `plays` or `streams`.
    pub fn playing(&self) -> u32 {
        self.state().playing
    }

    /// Changes how many play sessions are active on the server. When that crosses between none and
    /// some (0 to more, or more to 0) the event `activity.changed` is sent with the new count, as
    /// the server does; any other change sends nothing.
    pub fn set_playing(&self, n: u32) {
        let before = std::mem::replace(&mut self.state().playing, n);
        if (before == 0) != (n == 0) {
            self.send(api::events::ACTIVITY_CHANGED, json!({"playing": n}));
        }
    }

    /// Says whether the requests that follow come from outside the home network, as a module sees
    /// in `cx.away()`.
    pub fn set_away(&self, away: bool) {
        self.state().away = away;
    }

    /// The wakes the module has set, by key.
    pub fn wakes(&self) -> BTreeMap<String, Wake> {
        self.state().wakes.clone()
    }

    /// Fires the wakes that are due as of a moment, in seconds since 1970, as the host's timer does
    /// when their time comes: each is removed, its process started, and the event `wake.due` sent
    /// with its key and time. Gives how many fired. For tests, which needn't wait for the time.
    pub async fn fire_wakes(&self, now: i64) -> usize {
        let due: Vec<(String, Wake)> = {
            let mut s = self.state();
            let keys: Vec<String> = s.wakes.iter().filter(|(_, w)| w.at <= now).map(|(k, _)| k.clone()).collect();
            let due: Vec<_> = keys.into_iter().filter_map(|k| s.wakes.remove(&k).map(|w| (k, w))).collect();
            if !due.is_empty()
                && let Err(e) = s.save()
            {
                self.0.record.log("", &format!("the wakes can't be kept: {e}"));
            }
            due
        };
        for (key, w) in &due {
            match self.process(&w.process) {
                Ok(p) => drop(p.acquire().await.map_err(|e| self.0.record.log(&w.process, &format!("a wake couldn't start it: {e}")))),
                Err(e) => self.0.record.log("", &format!("a wake names a process that isn't there: {e}")),
            }
            self.send(api::events::WAKE_DUE, json!({"key": key, "at": w.at}));
        }
        due.len()
    }

    /// Signs a person out: their play sessions end, and no new one starts.
    pub fn sign_out(&self, person: &str) {
        self.state().signed_out.insert(person.to_owned());
        self.stop_plays(person, "signed-out");
    }

    fn stop_plays(&self, person: &str, reason: &str) {
        let mut s = self.state();
        let ended: Vec<String> = s.plays.iter().filter(|(_, p)| p.person == person).map(|(k, _)| k.clone()).collect();
        for k in &ended {
            s.plays.remove(k);
        }
        drop(s);
        for session in ended {
            self.send(api::events::SESSION_STOPPED, json!({"session": session, "reason": reason}));
        }
    }

    /// The address a view opens a socket at, for the bridge's `socket`: a signed address on
    /// `base` (such as `http://127.0.0.1:1234`, which becomes `ws://`) for this person, view and
    /// route, good for a minute to connect. The route has to say `x-witty-socket`.
    pub fn socket_url(&self, base: &str, person: &Person, w: &Wanted) -> Result<String, Problem> {
        let routes = self.0.routes.as_ref().ok_or_else(|| Problem::not_answered("any route: the manifest has no routes"))?;
        if !self.0.o.manifest.views.contains_key(&w.view) {
            return Err(parental::no_view(&w.view));
        }
        self.may_open(person, &w.view)?;
        if self.hidden(Some(person), Part::Route, &w.operation) {
            return Err(parental::turned_off(&w.operation));
        }
        let ticket = self.0.sockets.ticket(&self.0.signer, &self.0.o.manifest.id, routes, person, w)?;
        let rest = base.trim_end_matches('/');
        let rest = rest
            .strip_prefix("https://")
            .map(|r| format!("wss://{r}"))
            .or_else(|| rest.strip_prefix("http://").map(|r| format!("ws://{r}")));
        let rest = rest.ok_or_else(|| Problem::mismatch("the base address is http or https"))?;
        Ok(format!("{rest}/api/socket/{}?ticket={ticket}", witty_api::rt::escape(&w.operation)))
    }

    /// Opens the module's side of a socket for a ticket from [`socket_url`](Self::socket_url).
    /// `from` is the person the connection is known to be from, when the host knows: a ticket
    /// made for another is refused. Join it to the view's with [`sockets::Opened::relay`].
    pub async fn open_socket(&self, ticket: &str, operation: &str, from: Option<&str>) -> Result<sockets::Opened, Problem> {
        let id = &self.0.o.manifest.id;
        let (person, w) = self.0.sockets.read(&self.0.signer, id, ticket, operation, from)?;
        self.socket_for(&person, &w).await
    }

    /// Opens the module's side of a socket for a person, for an app that shows the module itself and
    /// needs no address: what [`open_socket`](Self::open_socket) does for a ticket. `w.view` is empty
    /// when no view asks. Join it to this program with [`sockets::Opened::here`].
    pub async fn socket_for(&self, person: &Person, w: &Wanted) -> Result<sockets::Opened, Problem> {
        let operation = w.operation.as_str();
        self.may_open(person, &w.view)?;
        if self.hidden(Some(person), Part::Route, operation) {
            return Err(parental::turned_off(operation));
        }
        let routes = self.0.routes.as_ref().ok_or_else(|| Problem::not_answered("any route: the manifest has no routes"))?;
        let op = Sockets::may(routes, person, w)?;
        let slot = self.0.sockets.slot()?;
        let name = match routes::process(op) {
            "" => self.0.o.manifest.main().unwrap_or("main"),
            n => n,
        };
        let lease = self.process(name)?.acquire().await?;
        let mut asked = self.asked(Some(person), name, Duration::from_secs(30));
        asked.context.deadline = None; // it lasts as long as the person keeps it open
        asked.context.reached = self.state().reached.clone();
        let d = json!({"method": "GET", "path": Sockets::address(op, w)?, "socket": true, "for": person.name});
        let opened = sockets::open(lease, slot, &asked, op, w, self.0.sockets.limits()).await;
        let mut d = d;
        d["problem"] = json!(opened.as_ref().err().map(ToString::to_string));
        self.0.record.add(Kind::RouteCall, "", d);
        let over = self.until_off(person, &[(Part::Route, operation), (Part::View, &w.view)]);
        opened.map(|o| match over {
            Some(over) => o.until(over),
            None => o,
        })
    }

    /// Opens a socket from one process of the module to another, for the Host API's `openSocket`:
    /// `from` is the calling process and `person` who it acts for, if it does. The route that
    /// answers `operation` must say `x-witty-socket`, and run in another process than `from`.
    /// `target` is the `witty-socket` header: what stands in its path and query. Join the result to
    /// the caller's connection with [`sockets::Opened::relay`].
    pub async fn open_process_socket(
        &self,
        from: &str,
        person: Option<&Person>,
        operation: &str,
        target: Option<&str>,
    ) -> Result<sockets::Opened, Problem> {
        let routes = self.0.routes.as_ref().ok_or_else(|| Problem::not_answered("any route: the manifest has no routes"))?;
        let op = routes.named(operation).ok_or_else(|| Problem::new(404, "WM3007", "There is no such operation", operation.to_owned()))?;
        if !sockets::is_socket(op) {
            return Err(Problem::mismatch(format!("{} isn't a socket: its route doesn't say x-witty-socket, or isn't GET", op.id)));
        }
        let name = match routes::process(op) {
            "" => self.0.o.manifest.main().unwrap_or("main"),
            n => n,
        };
        if name == from {
            return Err(Problem::mismatch(format!(
                "{} is answered by the process {from}, which is the one that asked: a socket joins two processes",
                op.id
            )));
        }
        let target = match target {
            None => witty_api::wire::Opened::default(),
            Some(t) => witty_api::wire::Opened::parse(t)
                .ok_or_else(|| Problem::mismatch("the witty-socket header isn't base64url JSON of the route's path and query"))?,
        };
        let w = SocketWanted { view: String::new(), operation: op.id.clone(), path: target.path, query: target.query };
        let address = sockets::Sockets::address(op, &w)?; // refuses what can't be a call of it
        let slot = self.0.sockets.slot()?;
        let lease = self.process(name)?.acquire().await?;
        let mut asked = self.asked(person, name, Duration::from_secs(30));
        asked.context.deadline = None; // it lasts as long as the module keeps it open
        let d = json!({"method": "GET", "path": address, "socket": true, "from": from, "for": person.map(|p| &p.name)});
        let opened = sockets::open(lease, slot, &asked, op, &w, self.0.sockets.limits()).await;
        let mut d = d;
        d["problem"] = json!(opened.as_ref().err().map(ToString::to_string));
        self.0.record.add(Kind::RouteCall, "", d);
        opened
    }

    /// Answers a browser's request to open a socket, as a host's route for it does: a signed
    /// address's ticket, the route it was made for, and the person it is known to be from (when it
    /// is). The caller serves it at `/api/socket/{operation}`.
    pub async fn accept_socket(
        &self,
        ws: axum::extract::ws::WebSocketUpgrade,
        operation: &str,
        ticket: &str,
        from: Option<&str>,
    ) -> axum::response::Response {
        use axum::response::IntoResponse;
        match self.open_socket(ticket, operation, from).await {
            Ok(opened) => sockets::hold(ws, self.0.sockets.limits()).on_upgrade(|view| opened.relay(view)),
            Err(p) => p.into_response(),
        }
    }

    /// The address a view plays media from, for the bridge's `media`: a signed address on `base`
    /// for this person, view and GET route, good for ten minutes. The route streams audio or video
    /// and answers a `Range` as a file does. The caller serves it at `/api/media/{operationId}`
    /// with [`serve_media`](Self::serve_media).
    pub fn media_url(&self, base: &str, person: &Person, w: &Wanted) -> Result<String, Problem> {
        let routes = self.0.routes.as_ref().ok_or_else(|| Problem::not_answered("any route: the manifest has no routes"))?;
        if !self.0.o.manifest.views.contains_key(&w.view) {
            return Err(parental::no_view(&w.view));
        }
        self.may_open(person, &w.view)?;
        if self.hidden(Some(person), Part::Route, &w.operation) {
            return Err(parental::turned_off(&w.operation));
        }
        let ticket = self.0.sockets.media_ticket(&self.0.signer, &self.0.o.manifest.id, routes, person, w)?;
        Ok(format!("{}/api/media/{}?ticket={ticket}", base.trim_end_matches('/'), witty_api::rt::escape(&w.operation)))
    }

    /// The address a view plays a stream of its module's from, for the bridge's `media` with `stream`: what
    /// `startTranscode` answered the module with, made whole on `base`. Refused when the module has no such
    /// stream now, or when the address is another server's. This host makes streams up, so nothing plays there.
    pub fn stream_url(&self, base: &str, person: &Person, view: &str, stream: &str) -> Result<String, Problem> {
        if !self.0.o.manifest.views.contains_key(view) {
            return Err(parental::no_view(view));
        }
        self.may_open(person, view)?;
        let base = base.trim_end_matches('/');
        let path = stream.strip_prefix(base).unwrap_or(stream);
        let id = path.strip_prefix("/api/v2/playbacks/").and_then(|p| p.strip_suffix("/index.m3u8"));
        let s = self.state();
        if !id.is_some_and(|id| s.streams.contains_key(id) && s.started_by.get(id).is_some_and(|m| *m == self.0.o.manifest.id)) {
            return Err(Problem::new(404, "WM4001", "It isn't there", "the module has no such stream now"));
        }
        Ok(format!("{base}{path}"))
    }

    /// Answers a request for an address from [`media_url`](Self::media_url): the module's route,
    /// streamed as it comes, with the request's `Range`, `If-Range` and `If-None-Match` passed on
    /// and the answer's `206`, `Content-Range` and `Accept-Ranges` passed back. Only GET and HEAD.
    pub async fn serve_media(
        &self,
        ticket: &str,
        operation: &str,
        from: Option<&str>,
        r: &axum::http::HeaderMap,
    ) -> Result<Response<Body>, Problem> {
        let id = &self.0.o.manifest.id;
        let (person, w) = self.0.sockets.read_media(&self.0.signer, id, ticket, operation, from)?;
        self.may_open(&person, &w.view)?;
        if self.hidden(Some(&person), Part::Route, operation) {
            return Err(parental::turned_off(operation));
        }
        let routes = self.0.routes.as_ref().ok_or_else(|| Problem::not_answered("any route: the manifest has no routes"))?;
        let op = routes.named(operation).ok_or_else(|| Problem::not_answered(operation))?;
        let target = sockets::Sockets::address(op, &w)?;
        let mut req = Request::get(&target);
        for k in ["range", "if-range", "if-none-match", "if-modified-since", "accept"] {
            if let Some(v) = r.get(k) {
                req = req.header(k, v);
            }
        }
        let req = req.body(Body::empty()).map_err(|_| Problem::mismatch("the request can't be made"))?;
        let name = self.0.o.manifest.main().unwrap_or("main");
        let lease = self.process("")?.acquire().await?;
        let start = Instant::now();
        let mut asked = self.asked(Some(&person), name, Duration::from_secs(30));
        asked.context.deadline = None; // a film lasts as long as it is watched
        let answer = routes::forward(lease, &asked, req).await;
        let status = answer.as_ref().map_or_else(|p| p.status, |a| a.status().as_u16());
        let d = json!({"method": "GET", "path": target, "media": true, "for": person.name, "status": status,
            "ms": start.elapsed().as_millis() as u64, "problem": answer.as_ref().err().map(ToString::to_string)});
        self.0.record.add(Kind::RouteCall, "", d);
        let over = self.until_off(&person, &[(Part::Route, operation), (Part::View, &w.view)]);
        answer.map(|a| match over {
            Some(over) => a.map(|body| routes::cut(body, over)),
            None => a,
        })
    }

    /// What the module's sockets are held to.
    pub fn socket_limits(&self) -> &SocketLimits {
        self.0.sockets.limits()
    }

    /// How many sockets the module has open.
    pub fn open_sockets(&self) -> usize {
        self.0.sockets.count()
    }

    /// Runs one of the module's jobs, and waits for it.
    pub async fn run_job(&self, id: &str, why: module::JobRunWhy) -> Result<module::JobResult, Problem> {
        let job = self.0.o.manifest.extends.jobs.iter().find(|j| j.id == id);
        let job = job.ok_or_else(|| Problem::new(404, "WM3007", "There is no such operation", format!("the job {id}")))?;
        let within = witty_manifest::duration(&job.timeout).unwrap_or(Duration::from_secs(3600));
        let start = Instant::now();
        let run = module::JobRun { run: format!("{id}-{}", &witty_hostkit::secret()[..8]), why, deadline: Some(Timestamp::now() + within) };
        self.0.record.add(Kind::Job, &job.process, json!({"job": id, "run": run.run, "state": "started"}));
        let answer = async {
            let l = self.process(&job.process)?.acquire().await?;
            let c = module::ModuleClient(l.client(&self.asked(None, &job.process, within))?.0.within(within));
            c.run_job(id, &run).await
        }
        .await;
        let d = json!({"job": id, "run": run.run, "state": if answer.is_ok() { "done" } else { "failed" },
            "ms": start.elapsed().as_millis() as u64, "problem": answer.as_ref().err().map(ToString::to_string)});
        self.0.record.add(Kind::Job, &job.process, d);
        answer
    }

    /// Runs one of the module's checks, and waits for its answer.
    pub async fn run_check(&self, id: &str) -> Result<module::CheckResult, Problem> {
        let check = self.0.o.manifest.extends.checks.iter().find(|c| c.id == id);
        let check = check.ok_or_else(|| Problem::new(404, "WM3007", "There is no such operation", format!("the check {id}")))?;
        let within = Duration::from_secs(60);
        let start = Instant::now();
        self.0.record.add(Kind::Check, &check.process, json!({"check": id, "state": "started"}));
        let answer = async {
            let l = self.process(&check.process)?.acquire().await?;
            let c = module::ModuleClient(l.client(&self.asked(None, &check.process, within))?.0.within(within));
            c.run_check(id).await
        }
        .await;
        let state = match &answer {
            Ok(r) if r.ok => "ok",
            Ok(_) => "not ok",
            Err(_) => "failed",
        };
        let d = json!({"check": id, "state": state, "ms": start.elapsed().as_millis() as u64,
            "detail": answer.as_ref().ok().and_then(|r| r.detail.clone()),
            "problem": answer.as_ref().err().map(ToString::to_string)});
        self.0.record.add(Kind::Check, &check.process, d);
        answer
    }

    /// Asks the module's doctor for its checks, as an administrator's diagnostics do, and waits at
    /// most 5 seconds ([`Options::doctor_within`] shortens it). A module that doesn't say
    /// `extends.doctor` has none: 404. Anything that keeps the module from answering well is itself
    /// the answer, as one failed check: the time ran out, the process didn't start or answered with a
    /// problem, or it gave more than 32 checks.
    pub async fn doctor(&self) -> Result<module::DoctorAnswer, Problem> {
        if !self.0.o.manifest.extends.doctor {
            return Err(Problem::new(404, "WM3007", "There is no such operation", "the module doesn't say extends.doctor"));
        }
        let within = self.0.o.doctor_within;
        let name = self.0.o.manifest.main().unwrap_or("main");
        let start = Instant::now();
        self.0.record.add(Kind::Check, name, json!({"check": "doctor", "state": "started"}));
        let answer = tokio::time::timeout(within, async {
            let l = self.process("")?.acquire().await?;
            // The client waits a little longer, so it is the time here that ends it.
            let c = module::ModuleClient(l.client(&self.asked(None, name, within))?.0.within(within + Duration::from_secs(1)));
            c.doctor().await
        })
        .await;
        let failed = |detail: String, fix: &str| module::DoctorAnswer {
            checks: vec![module::DoctorCheck {
                id: "doctor".into(),
                title: "The module's own checks".into(),
                status: module::DoctorCheckStatus::Fail,
                detail: Some(detail),
                fix: Some(fix.into()),
            }],
        };
        let answer = match answer {
            Err(_) => failed(
                format!("It didn't answer within {} seconds.", within.as_secs_f64()),
                "Look at the module's log, and run the checks again.",
            ),
            Ok(Err(p)) => failed(format!("It couldn't answer: {p}"), "Look at the module's log, and run the checks again."),
            Ok(Ok(a)) if a.checks.len() > DOCTOR_MOST => failed(
                format!("It answered {} checks, and at most {DOCTOR_MOST} are shown.", a.checks.len()),
                "Report this to the module's publisher.",
            ),
            Ok(Ok(a)) => a,
        };
        let worst = |s: module::DoctorCheckStatus| answer.checks.iter().filter(|c| c.status == s).count();
        let d = json!({"check": "doctor", "state": "done", "ms": start.elapsed().as_millis() as u64, "checks": answer.checks.len(),
            "fail": worst(module::DoctorCheckStatus::Fail), "warn": worst(module::DoctorCheckStatus::Warn)});
        self.0.record.add(Kind::Check, name, d);
        Ok(answer)
    }

    /// The absolute path of an item's folder in the test library, made when it isn't there: where
    /// `writeBeside` puts files, and what `getItemLocation` answers.
    pub fn item_folder(&self, id: &str) -> Result<PathBuf, Problem> {
        self.state().item_folder(id)
    }

    /// Asks the module for a page of one of its SDUI sources, as a person.
    pub async fn source(&self, person: Option<&Person>, id: &str, r: &module::SourceRequest) -> Result<module::SourceAnswer, Problem> {
        if self.hidden(person, Part::Source, &format!("{}.{id}", self.0.o.manifest.id)) {
            return Err(Problem::not_answered(&format!("the source {id}")));
        }
        let name = self.0.o.manifest.main().unwrap_or("main");
        let l = self.process("")?.acquire().await?;
        let mut got = l.client(&self.asked(person, name, Duration::from_secs(30)))?.ui_source(id, r).await?;
        let allowed = self.launchable();
        let mut items = Value::Array(got.items.into_iter().map(|i| Value::Object(i.into_iter().collect())).collect());
        witty_screens::launch::clean(&mut items, &allowed);
        got.items = serde_json::from_value(items).unwrap_or_default();
        Ok(got)
    }

    /// Asks the module whether each file belongs to it, as a server does in a scan, in `library` of `kind`,
    /// and gives the answers in the order of `files`. For ten minutes after a file is sent the module may read its
    /// bytes with `readScanFile`, and the files that [`scan_folder_file`](Self::scan_folder_file) put directly beside it.
    ///
    /// - Without `extends.scan.batch` in the manifest, that is one scanIdentify call for each
    ///   `(path, bytes)`, in order.
    /// - With it, the files of each folder go in scanIdentifyBatch calls of at most 512 files, in place
    ///   of those, and an answer that doesn't have one result for each file is a WM3002.
    /// - With `extends.scan.hashes`, each file is sent with those hashes of its bytes.
    /// - The pictures a result names in `artwork` are taken in, as the item's: see [`artwork`](Self::artwork).
    ///
    /// The first call that fails ends it with its problem.
    pub async fn scan_identify(&self, library: &str, kind: &str, files: &[(&str, &[u8])]) -> Result<Vec<module::Identified>, Problem> {
        let wanted = self.0.o.manifest.extends.scan.clone().unwrap_or_default().hashes;
        let files: Vec<disk::ScanFile> = files
            .iter()
            .map(|(path, bytes)| disk::ScanFile {
                path: (*path).to_owned(),
                size: bytes.len() as u64,
                modified: None,
                hashes: (!wanted.is_empty()).then(|| hashes::of(bytes, &wanted)),
                bytes: disk::ScanBytes::Held(Arc::from(*bytes)),
            })
            .collect();
        self.identify_files(library, kind, &files, &mut |_, _| {}).await
    }

    /// Asks the module's identify hook about files, as [`scan_identify`](Self::scan_identify) says,
    /// and tells `progress` how many it has asked about and how many of those it claimed.
    async fn identify_files(
        &self,
        library: &str,
        kind: &str,
        files: &[disk::ScanFile],
        progress: &mut (dyn FnMut(usize, usize) + Send),
    ) -> Result<Vec<module::Identified>, Problem> {
        let scan = self.0.o.manifest.extends.scan.clone().unwrap_or_default();
        let name = if scan.process.is_empty() { self.0.o.manifest.main().unwrap_or("main").to_owned() } else { scan.process.clone() };
        let l = self.process(&name)?.acquire().await?;
        let c = l.client(&self.asked(None, &name, Duration::from_secs(30)))?;
        let file = |f: &disk::ScanFile| module::Identify {
            library: library.into(),
            kind: kind.into(),
            path: f.path.clone(),
            size: Some(i64::try_from(f.size).unwrap_or(i64::MAX)),
            modified: f.modified,
            hashes: f.hashes.clone(),
        };
        let claimed = |found: &[Option<module::Identified>]| found.iter().flatten().filter(|r| r.claim).count();
        let mut found: Vec<Option<module::Identified>> = vec![None; files.len()];
        let mut done = 0;
        if scan.batch {
            // A folder at a time, in the order its first file came.
            let mut folders: Vec<(String, Vec<usize>)> = vec![];
            for (i, f) in files.iter().enumerate() {
                let folder = f.path.rsplit_once('/').map_or("", |(f, _)| f);
                match folders.iter_mut().find(|(f, _)| f == folder) {
                    Some((_, at)) => at.push(i),
                    None => folders.push((folder.to_owned(), vec![i])),
                }
            }
            for (folder, at) in folders {
                for part in at.chunks(MOST_BATCH) {
                    for &i in part {
                        self.state().send_scan_file(library, &files[i].path, files[i].bytes.clone());
                    }
                    let batch = module::IdentifyBatch {
                        library: library.into(),
                        kind: kind.into(),
                        folder: folder.clone(),
                        files: part.iter().map(|&i| file(&files[i])).collect(),
                    };
                    let answer = c.scan_identify_batch(&batch).await?;
                    if answer.results.len() != part.len() {
                        return Err(Problem::mismatch(format!(
                            "scanIdentifyBatch answered {} files for the {} it was sent in {folder:?}: one answer for each file, in order",
                            answer.results.len(),
                            part.len()
                        )));
                    }
                    for (&i, r) in part.iter().zip(answer.results) {
                        found[i] = Some(r);
                    }
                    done += part.len();
                    progress(done, claimed(&found));
                }
            }
        } else {
            for (i, f) in files.iter().enumerate() {
                // Recorded before the call: the module reads the file while it identifies it.
                self.state().send_scan_file(library, &f.path, f.bytes.clone());
                found[i] = Some(c.scan_identify(&file(f)).await?);
                done += 1;
                progress(done, claimed(&found));
            }
        }
        let found: Vec<module::Identified> = found.into_iter().flatten().collect();
        let mut s = self.state();
        for (f, r) in files.iter().zip(&found) {
            if let Some(art) = &r.artwork {
                s.take_artwork(library, &f.path, art);
            }
        }
        Ok(found)
    }

    /// The pictures that identified files named in `artwork` and the host took in as their items'
    /// pictures, oldest first. A name that matched no file, or a file that isn't a picture, is not here.
    pub fn artwork(&self) -> Vec<ScanArtwork> {
        self.state().artwork.clone()
    }

    /// Every task the module's processes made with createTask, oldest first, with how each stands:
    /// running, or ended. What a process left open is failed when it stops or crashes.
    pub fn tasks(&self) -> Vec<Task> {
        let mut s = self.state();
        s.stall();
        s.tasks.clone()
    }

    /// Starts a diagnose as the server does when an administrator picks a folder or file for one of
    /// the kinds of the manifest's `extends.diagnose`: the host makes a cancellable task, and sends
    /// the module POST /v1/diagnose with the task's id, the kind, the path and `options`. Gives the
    /// task's id. Wait for it with [`wait_task`](Self::wait_task), cancel it with
    /// [`cancel_task`](Self::cancel_task), or use [`diagnose`](Self::diagnose), which does both.
    /// A kind the manifest doesn't list is 404.
    pub async fn start_diagnose(&self, kind: &str, path: &Path, options: Value) -> Result<String, Problem> {
        let m = &self.0.o.manifest;
        let d = m
            .extends
            .diagnose
            .as_ref()
            .ok_or_else(|| Problem::new(404, "WM3007", "There is no such operation", "the manifest has no extends.diagnose"))?;
        let k = d
            .kinds
            .iter()
            .find(|k| k.name == kind)
            .ok_or_else(|| Problem::new(404, "WM3007", "There is no such operation", format!("the diagnose kind {kind:?}")))?;
        let options = match options {
            Value::Object(o) => o.into_iter().collect(),
            Value::Null => BTreeMap::new(),
            _ => return Err(Problem::mismatch("options is an object")),
        };
        let name = if d.process.is_empty() { m.main().unwrap_or("main").to_owned() } else { d.process.clone() };
        let task = self.state().begin_diagnose(&m.id, &name, &format!("Diagnose: {}", k.title))?;
        let r = module::DiagnoseRequest { task: task.clone(), kind: kind.into(), path: path.to_string_lossy().into_owned(), options };
        self.0.record.add(Kind::Check, &name, json!({"diagnose": kind, "task": task, "state": "started"}));
        let sent = async {
            let l = self.process(&name)?.acquire().await?;
            l.client(&self.asked(None, &name, Duration::from_secs(30)))?.diagnose(&r).await
        }
        .await;
        if let Err(p) = sent {
            let failed = api::TaskPatch {
                state: Some(api::TaskPatchState::Failed),
                result: Some(p.to_string().chars().take(200).collect()),
                ..Default::default()
            };
            drop(self.state().patch_task(&m.id, &task, &failed));
            return Err(p);
        }
        Ok(task)
    }

    /// Waits until a task has ended, at most `within`, and gives it as it ended. The host fails a
    /// diagnose that goes quiet or doesn't stop when cancelled ([`Durations`]) while it waits.
    pub async fn wait_task(&self, id: &str, within: Duration) -> Result<Task, Problem> {
        let start = Instant::now();
        loop {
            let found = {
                let mut s = self.state();
                s.stall();
                s.tasks.iter().find(|t| t.id == id).cloned()
            };
            let t = found.ok_or_else(|| Problem::new(404, "WM4001", "It isn't there", format!("there is no task {id:?}")))?;
            if t.state != TaskState::Running {
                return Ok(t);
            }
            if start.elapsed() > within {
                return Err(Problem::new(504, "WM4060", "A diagnose went quiet", format!("the task {id:?} hadn't ended after {within:?}")));
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Diagnoses a folder or file as one of the manifest's kinds, as the server does, and waits for
    /// the report: [`start_diagnose`](Self::start_diagnose), then [`wait_task`](Self::wait_task)
    /// for at most an hour. A task that failed is a problem with its result (WM4060 when the host
    /// failed it for going quiet), and one that was cancelled is a 409.
    pub async fn diagnose(&self, kind: &str, path: &Path, options: Value) -> Result<api::DiagnoseReport, Problem> {
        let task = self.start_diagnose(kind, path, options).await?;
        let t = self.wait_task(&task, Duration::from_secs(3600)).await?;
        let why = t.result.clone().unwrap_or_default();
        match t.state {
            TaskState::Done => t.report.ok_or_else(|| Problem::mismatch("the diagnose ended without a report")),
            TaskState::Cancelled => Err(Problem::new(409, "WM4001", "It was cancelled", why)),
            _ if t.stalled => Err(Problem::new(504, "WM4060", "A diagnose went quiet", why)),
            _ => Err(Problem::new(502, "WM3004", "The module failed", why)),
        }
    }

    /// Cancels a task as an administrator does from the Tasks page: the module is sent the event
    /// `task.cancelled` with the task's id, and must still end the task itself. A task that isn't
    /// running, or wasn't made with `cancellable`, is refused.
    pub fn cancel_task(&self, id: &str) -> Result<(), Problem> {
        let mut s = self.state();
        s.stall();
        let t = s.tasks.iter().find(|t| t.id == id && t.state == TaskState::Running);
        let t = t.ok_or_else(|| Problem::new(404, "WM4001", "It isn't there", format!("there is no running task {id:?}")))?;
        if !t.cancellable {
            return Err(Problem::mismatch(format!("the task {id:?} can't be cancelled")));
        }
        // A diagnose has a while to stop, and then the host fails it.
        s.cancelling(id);
        drop(s);
        self.send(api::events::TASK_CANCELLED, json!({"id": id}));
        Ok(())
    }

    /// Says that a scan of a library started, as the server does: the library has a scan running
    /// that `getLibraryScan` tells of, and the event `library.scan.started` is sent. Gives the scan's id.
    /// A library that isn't there is 404, and one that is being scanned already is refused.
    pub fn scan_started(&self, library: &str) -> Result<String, Problem> {
        let scan = self.state().begin_scan(library)?;
        self.send(api::events::LIBRARY_SCAN_STARTED, json!({"library": library, "scan": scan}));
        Ok(scan)
    }

    /// Says how far a scan has got: `done` files looked at, `found` of them taken in. `getLibraryScan`
    /// tells it at once, and the event `library.scan.progress` is sent at most once a second for
    /// each scan (by the host's clock: [`advance`](Self::advance) moves it), so a faster call changes
    /// the numbers and sends nothing. A library with no scan running is 404.
    pub fn scan_progress(&self, library: &str, done: i64, found: i64) -> Result<(), Problem> {
        let (told, total) = {
            let mut s = self.state();
            (s.progress_scan(library, done, found)?, s.scans.get(library).and_then(|r| r.total))
        };
        if let Some(scan) = told {
            let mut data = json!({"library": library, "scan": scan, "done": done, "found": found});
            if let Some(total) = total {
                data["total"] = total.into();
            }
            self.send(api::events::LIBRARY_SCAN_PROGRESS, data);
        }
        Ok(())
    }

    /// Says how many files a scan will look at, as the host does once it has counted them: the
    /// `total` that `getLibraryScan` and the next `library.scan.progress` tell. A library with no scan
    /// running is 404.
    pub fn scan_total(&self, library: &str, total: i64) -> Result<(), Problem> {
        self.state().count_scan(library, total)
    }

    /// Says that a library's scan finished: the scan stops running, and the event
    /// `library.scan.finished` is sent with its id and what it found as added. A library with no scan
    /// running is 404.
    pub fn scan_finished(&self, library: &str) -> Result<(), Problem> {
        let run = self.state().end_scan(library)?;
        self.send(
            api::events::LIBRARY_SCAN_FINISHED,
            json!({"library": library, "scan": run.id, "added": run.found, "changed": 0, "removed": 0}),
        );
        Ok(())
    }

    /// Puts a file in a library's folder without sending it to scanIdentify, as the data file a sheet
    /// names lies beside the sheet. A module may read it with `readScanFile` while a file in the same
    /// folder, sent by [`scan_identify`](Self::scan_identify), is within its ten minutes, and by its
    /// path only: `path` is relative to the library, with `/` between folders.
    pub fn scan_folder_file(&self, library: &str, path: &str, bytes: &[u8]) {
        self.state().add_scan_folder_file(library, path, disk::ScanBytes::Held(Arc::from(bytes)));
    }

    /// Moves the clock the host goes by on, so a test needn't wait: for how long ago a file was sent
    /// to scanIdentify, which ends a module's right to read it after ten minutes, and for a job's
    /// `after`, which runs the job when its time has come on this clock.
    pub fn advance(&self, by: Duration) {
        self.state().advance(by);
        self.0.tick.notify_one();
    }

    /// Runs the jobs whose `after` has come by the host's clock, as its timer does when the time
    /// comes: each runs once for `after`, and goes on every `every` after that, if it has one. One the
    /// module is too busy for (WM4053) runs again after the time it says.
    /// Gives how many ran. For tests, which needn't wait for the timer.
    pub async fn run_due_jobs(&self) -> usize {
        let due: Vec<String> = {
            let mut s = self.state();
            let now = s.now();
            let due: Vec<String> = s.job_next.iter().filter(|(_, at)| **at <= now).map(|(id, _)| id.clone()).collect();
            for id in &due {
                let every = self.0.o.manifest.extends.jobs.iter().find(|j| j.id == *id).and_then(|j| witty_manifest::duration(&j.every));
                if let Some(every) = every.filter(|e| !e.is_zero()) {
                    s.job_next.insert(id.clone(), now + every);
                } else {
                    s.job_next.remove(id);
                }
            }
            due
        };
        for id in &due {
            let ran = self.run_job(id, module::JobRunWhy::Schedule).await;
            // A module that is busy says when to come back.
            if let Some(Failure::Busy(wait)) = ran.err().and_then(|p| p.failure()) {
                let mut s = self.state();
                let again = s.now() + wait;
                let next = s.job_next.entry(id.clone()).or_insert(again);
                *next = again.min(*next);
            }
        }
        due.len()
    }

    /// The folder a library has, if it has one: a held library made with `folder: true`, or one a test
    /// gave with [`give_library_folder`](Self::give_library_folder).
    pub fn library_folder(&self, library: &str) -> Option<PathBuf> {
        self.state().folders.get(library).cloned()
    }

    /// Gives a library a folder, as the server has for a library an administrator picked for the
    /// module: the folder is made if it isn't there.
    pub fn give_library_folder(&self, library: &str, folder: &Path) -> Result<(), Problem> {
        std::fs::create_dir_all(folder).map_err(|e| failed("the library's folder", e))?;
        self.state().folders.insert(library.to_owned(), folder.to_owned());
        Ok(())
    }

    /// Lets a person add files to a library, or not any more, as a server's own rules do: a module's
    /// call for them may write a file there (putLibraryFile, `Library.mayAdd`). An administrator always may.
    pub fn let_add(&self, person: &Person, library: &str, may: bool) {
        let who = (person.id.clone(), library.to_owned());
        let mut s = self.state();
        if may {
            s.adders.insert(who)
        } else {
            s.adders.remove(&who)
        };
    }

    /// The items a view's `witty.share` may hand to the app's share dialog for a person: all of them, or
    /// none. An app shares only what this gives.
    ///
    /// # Errors
    /// There are none or more than 500 (400), or the person may not see one of them (404).
    pub fn shareable(&self, person: &Person, items: &[String]) -> Result<Vec<api::Item>, Problem> {
        if !(1..=500).contains(&items.len()) {
            return Err(Problem::mismatch("share takes 1 to 500 items"));
        }
        let person = self.known(person);
        let s = self.state();
        items.iter().map(|i| s.item_for(Some(&person), i).cloned()).collect()
    }

    /// Makes a library read-only, or writable again: a module can write no file into one.
    pub fn set_library_read_only(&self, library: &str, read_only: bool) {
        let mut s = self.state();
        if read_only {
            s.read_only.insert(library.to_owned());
        } else {
            s.read_only.remove(library);
        }
    }

    /// Says how many bytes the disk has room for, so a test can fill it; `None` is as much as there is.
    pub fn set_free_space(&self, bytes: Option<u64>) {
        self.state().room = bytes;
    }

    /// Makes the scan of a file written into a library take longer than the host waits: the module
    /// is answered with `pending`, and [`finish_scans`](Self::finish_scans) makes the items.
    pub fn set_slow_scan(&self, slow: bool) {
        self.state().slow_scan = slow;
    }

    /// Finishes the scans that were slow: each file's item is made, and `library.item.added` is
    /// sent for it. Gives how many.
    pub fn finish_scans(&self) -> usize {
        let items = self.state().finish_scans();
        for i in &items {
            self.send(api::events::LIBRARY_ITEM_ADDED, json!({"item": i.id, "library": i.library, "kind": i.kind}));
        }
        items.len()
    }

    /// Whether a password is this person's. Everyone of a test's host has [`PASSWORD`]; an app's own host
    /// has no passwords, so nothing there is ever confirmed. Wrong ones are counted for the person, and
    /// slowed down past a few.
    fn is_password(&self, person: Option<&Person>, password: Option<&str>) -> Result<bool, Problem> {
        let (Some(person), Some(password), false) = (person, password, self.0.o.app) else { return Ok(false) };
        let mut s = self.state();
        s.guesses.begin(&person.id)?;
        let right = password == PASSWORD;
        if right {
            s.guesses.right(&person.id);
        }
        s.save()?;
        Ok(right)
    }

    /// Whether a page command runs only with the person's password: its `reauth` in the module's screens
    /// files. When one of them can't be read, every command does.
    fn needs_password(&self, name: &str) -> bool {
        let (o, op) = (&self.0.o, format!("{}:{name}", self.0.o.manifest.id));
        o.manifest.ui.documents.iter().flat_map(|p| witty_manifest::files(&o.dir, p)).any(|file| {
            let text = std::fs::read(o.dir.join(file)).ok();
            let Some(doc) = text.and_then(|t| serde_json::from_slice::<Value>(&t).ok()) else { return true };
            let commands = doc["commands"].as_array();
            commands.is_some_and(|all| all.iter().any(|c| c["op"] == *op && c.get("reauth").is_some_and(|r| *r != false)))
        })
    }

    /// Forwards an app's page command to the module that owns it, as a person. `name` is the
    /// command without the `<module>:` prefix. A command the module doesn't have is 404 WM4001.
    /// What the module answers must be an SDUI Answer, or it is a 502 that says why not. One whose
    /// `reauth` is set takes the person's password in `params.confirm`, `{password}`: without it, it is
    /// 403 WM4062. The module never gets `params.confirm`.
    ///
    /// A request whose `params.upload` is the id of an [`upload`](Self::upload) gives that upload to
    /// the module, as the server does for an action that takes a file: from then only this module
    /// may read it with readUpload, until a while after the command answered
    /// ([`Durations`]).
    pub async fn command(&self, person: Option<&Person>, name: &str, r: &module::CommandRequest) -> Result<witty_screens::Answer, Problem> {
        let main = self.0.o.manifest.main().unwrap_or("main");
        if self.hidden(person, Part::Command, &format!("{}:{name}", self.0.o.manifest.id)) {
            return Err(Problem::new(404, "WM4001", "It isn't there", format!("this module has no command {name:?}")));
        }
        let upload = r.params.get("upload").and_then(Value::as_str);
        if let Some(id) = upload {
            self.state().give_upload(id, &self.0.o.manifest.id);
        }
        let answer = async {
            // The password goes no further than this: the module hears only that it was right.
            let mut r = r.clone();
            let given = r.params.remove("confirm");
            let needs = self.needs_password(name);
            let given = given.filter(|_| needs).map(|c| self.is_password(person, c["password"].as_str())).transpose()?;
            let confirmed = routes::confirmed(needs, given)?;
            let mut asked = self.asked(person, main, Duration::from_secs(30));
            asked.context.confirmed = confirmed.then_some(true);
            let l = self.process("")?.acquire().await?;
            l.client(&asked)?.ui_command(name, &r).await
        }
        .await;
        if let Some(id) = upload {
            self.state().upload_answered(id);
        }
        let mut answer = Value::Object(answer?.into_iter().collect());
        witty_screens::launch::clean(&mut answer, &self.launchable());
        answer_of(name, serde_json::from_value(answer).unwrap_or_default())
    }

    /// The packages `witty.json` lists in `launches`: all a `launch` action of the module's may open.
    fn launchable(&self) -> Vec<&str> {
        self.manifest().launches.iter().map(|l| l.android.as_str()).collect()
    }

    /// Keeps a file as if a person had uploaded it to the server for one of the module's page
    /// actions, and gives its id. Run a command with it in `params.upload` ([`command`](Self::command),
    /// or [`upload_command`](Self::upload_command)) to give it to the module. `name` is sanitised as
    /// the server does: no folders, no control characters, at most 255 characters.
    pub fn upload(&self, bytes: Vec<u8>, name: &str, content_type: &str) -> String {
        self.state().add_upload(bytes, name, content_type)
    }

    /// Runs a page command of `screen` with an upload in `params.upload`, as the server does when an
    /// app uploads a file for one of the page's actions.
    pub async fn upload_command(
        &self,
        person: Option<&Person>,
        name: &str,
        screen: &str,
        upload: &str,
    ) -> Result<witty_screens::Answer, Problem> {
        let r = module::CommandRequest {
            screen: screen.into(),
            params: [("upload".to_owned(), Value::from(upload))].into(),
            ..Default::default()
        };
        self.command(person, name, &r).await
    }

    /// Sends an event to the module, if it subscribes to it. It is delivered soon, and again later
    /// if that fails.
    pub fn send(&self, kind: &str, data: Value) -> module::Event {
        let id = witty_hostkit::secret()[..16].to_owned();
        let e = module::Event { id, r#type: kind.into(), time: Timestamp::now(), source: "host".into(), data };
        self.queue(e.clone());
        self.gather(&e);
        let _ = self.0.heard.send(e.clone()); // nobody may be listening
        e
    }

    /// Tells those who listen here, not the module, that an item has another picture.
    pub(crate) fn pictured(&self, item: &str) {
        let data = serde_json::json!({"item": item});
        let e = module::Event {
            id: witty_hostkit::secret()[..16].to_owned(),
            r#type: api::events::LIBRARY_ITEM_CHANGED.into(),
            time: Timestamp::now(),
            source: "host".into(),
            data,
        };
        let _ = self.0.heard.send(e); // nobody may be listening
    }

    /// The events the host sends from now on (a scan's progress, an item that came or went), whether or
    /// not the module subscribes to them: what an app shows of them.
    pub fn heard(&self) -> tokio::sync::broadcast::Receiver<module::Event> {
        self.0.heard.subscribe()
    }

    /// Takes a change of an item into the `library.items.changed` that is sent for it a little
    /// later, with everything else that changed in its library until then.
    fn gather(&self, e: &module::Event) {
        let change = match e.r#type.as_str() {
            api::events::LIBRARY_ITEM_ADDED => gathered::Change::Added,
            api::events::LIBRARY_ITEM_CHANGED => gathered::Change::Changed,
            api::events::LIBRARY_ITEM_REMOVED => gathered::Change::Removed,
            _ => return,
        };
        let wanted = self.0.o.manifest.events.subscribe.iter().any(|s| s.r#type == api::events::LIBRARY_ITEMS_CHANGED);
        let text = |k: &str| e.data[k].as_str().unwrap_or_default().to_owned();
        if !wanted || !self.0.gathered.lock().expect("never held over a panic").add(text("library"), text("kind"), text("item"), change) {
            return;
        }
        // The first of a while: it, and what comes until then, go together.
        let (h, wait) = (self.weak(), self.0.o.durations.gather);
        if let Ok(on) = tokio::runtime::Handle::try_current() {
            on.spawn(async move {
                tokio::time::sleep(wait).await;
                if let Some(h) = h.get() {
                    h.send_gathered();
                }
            });
        }
    }

    /// Sends the `library.items.changed` events that wait, now.
    pub fn send_gathered(&self) {
        let all = self.0.gathered.lock().expect("never held over a panic").take();
        for change in all {
            self.send(api::events::LIBRARY_ITEMS_CHANGED, change);
        }
    }

    /// Changes what a person may see and play, as an administrator does: `max_age`, `kinds_off`, `channels_off`,
    /// `sees_places` and `limits`, which may name another module's parental features too (nothing else of the person changes). What the host answers for them follows at once, and a module
    /// that may read people hears `user.limits.changed`, with who and not what. Someone who isn't there is
    /// 404, and what changes nothing tells nobody.
    pub fn change_limits(&self, person: &str, change: impl FnOnce(&mut Person)) -> Result<(), Problem> {
        {
            let mut s = self.state();
            let p = s.people.iter_mut().find(|p| p.id == person).ok_or_else(|| host::missing("person", person))?;
            let (old, mut new) = (p.clone(), p.clone());
            change(&mut new);
            (p.max_age, p.kinds_off, p.channels_off, p.limits) = (new.max_age, new.kinds_off, new.channels_off, new.limits);
            p.sees_places = new.sees_places;
            p.limited = made::limited(p) || !p.limits.is_empty();
            if *p == old {
                return Ok(());
            }
        }
        self.0.changed.send_modify(|n| *n += 1);
        self.send(api::events::USER_LIMITS_CHANGED, json!({ "user": person }));
        Ok(())
    }

    fn queue(&self, e: module::Event) {
        let Some(s) = self.0.o.manifest.events.subscribe.iter().find(|s| s.r#type == e.r#type && s.takes(&e.data)) else { return };
        let name = if s.process.is_empty() { self.0.o.manifest.main().unwrap_or("main") } else { &s.process };
        // Whose limits change is for those who may read people, whatever the manifest subscribes to.
        if e.r#type == api::events::USER_LIMITS_CHANGED && !granted(&self.0.o, name).iter().any(|c| c == "users.read") {
            return;
        }
        match self.0.events.get(name).map(|b| b.push(e)) {
            Some(Ok(n @ 1..)) => self.0.record.log(name, &format!("too much waits for this process, so {n} old events were dropped")),
            Some(Err(e)) => self.0.record.log(name, &format!("the waiting events can't be written: {e}")),
            _ => {}
        }
    }

    /// Sends an event of a feature that [`Options::provide`] fakes, as its provider would: to the
    /// module as `<feature>.<type>`, when its manifest subscribes to that. The type is one the
    /// contract's events lists (kebab-case), and the data fits that event's schema.
    pub fn emit(&self, feature: &str, kind: &str, data: serde_json::Value) -> Result<(), Problem> {
        let p = self.0.o.provided.iter().find(|p| p.feature == feature);
        let p = p.ok_or_else(|| Problem::mismatch(format!("no feature {feature} is provided here")))?;
        let events = p.contract["events"].as_array().into_iter().flatten();
        let declared = events.into_iter().find(|e| e["type"] == kind);
        let declared = declared.ok_or_else(|| Problem::mismatch(format!("the contract of {feature} has no event {kind}")))?;
        let v = witty_schemas::compile(&declared["data"]).map_err(Problem::mismatch)?;
        if let Some(w) = witty_schemas::mismatches(&v, &data).first() {
            return Err(Problem::mismatch(format!("the event's data{}: {}", w.pointer, w.message)));
        }
        let e = module::Event { source: FAKE_PROVIDER.into(), ..Default::default() };
        self.queue(module::Event {
            id: witty_hostkit::secret()[..16].into(),
            r#type: format!("{feature}.{kind}"),
            time: jiff::Timestamp::now(),
            data,
            ..e
        });
        Ok(())
    }

    /// Delivers an event once, now. The record gets the event's row before the module hears it,
    /// so whatever the module does with it comes after; a delivery that fails adds a log row.
    pub async fn deliver(&self, e: &module::Event) -> Result<(), Problem> {
        let s = self.0.o.manifest.events.subscribe.iter().find(|s| s.r#type == e.r#type);
        let s = s.ok_or_else(|| Problem::not_answered(&format!("the event {}: the manifest doesn't subscribe to it", e.r#type)))?;
        self.0.record.add(Kind::Event, &s.process, json!({"type": e.r#type, "id": e.id, "data": e.data}));
        let answer = async {
            let l = self.process(&s.process)?.acquire().await?;
            l.client(&self.asked(None, &s.process, Duration::from_secs(30)))?.deliver_event(e).await
        }
        .await;
        if let Err(p) = &answer {
            let text = format!("the event {} ({}) wasn't handled: {p}", e.r#type, e.id);
            self.0.record.add(Kind::Log, &s.process, json!({"level": "error", "text": text}));
        }
        answer
    }

    /// The module's settings, with their defaults: the server's, and the defaults of the ones
    /// each person sets.
    pub fn settings(&self) -> BTreeMap<String, Value> {
        self.state().values()
    }

    /// What one person has set for themselves, with the defaults.
    pub fn person_settings(&self, person: &str) -> BTreeMap<String, Value> {
        self.state().person_values(person)
    }

    /// The names of the settings each person sets for themselves.
    pub fn person_setting_names(&self) -> Vec<String> {
        self.state().person_names()
    }

    /// Changes what a person has set for themselves, as they would, and tells the module.
    pub fn set_person_settings(&self, person: &str, changed: BTreeMap<String, Value>) -> Result<(), Problem> {
        let keys: Vec<&String> = changed.keys().collect();
        let data = json!({ "keys": keys });
        self.state().set_person_settings(person, changed)?;
        self.send(api::events::SETTINGS_CHANGED, data);
        Ok(())
    }

    /// Changes settings, as an administrator would, and tells the module.
    pub fn set_settings(&self, changed: BTreeMap<String, Value>) -> Result<(), Problem> {
        let keys: Vec<&String> = changed.keys().collect();
        let data = json!({ "keys": keys });
        self.state().check_picture_hosts(self.manifest(), &changed)?;
        self.state().set_settings(changed)?;
        self.send(api::events::SETTINGS_CHANGED, data);
        Ok(())
    }

    /// Sets a secret, as an administrator would.
    pub fn set_secret(&self, name: &str, value: &str) -> Result<(), Problem> {
        let mut s = self.state();
        s.secrets.insert(name.into(), value.into());
        s.save()
    }

    /// The files of an item on this computer's disk, the first one first. None for an item it doesn't have.
    pub fn disk_files(&self, item: &str) -> Vec<PathBuf> {
        let s = self.state();
        let Some(i) = s.item(item) else { return vec![] };
        i.files.iter().filter_map(|f| s.disk_file(i, &f.path)).collect()
    }

    /// Whether a program the module may start is there: `tool:<name>`, or one of its own.
    pub fn has_program(&self, name: &str) -> bool {
        self.program(name).is_some()
    }

    /// How far a person got in every item, by its id.
    pub fn history(&self, person: &str) -> BTreeMap<String, Recorded> {
        self.state().history.get(person).cloned().unwrap_or_default()
    }

    /// Takes in how far a person got in an item, as an app does with what it kept elsewhere. The item
    /// needn't be open.
    pub fn put_history(&self, person: &str, item: &str, r: Recorded) -> Result<(), Problem> {
        if r.position.is_some_and(|p| !p.is_finite() || p < 0.0) {
            return Err(Problem::mismatch("position is seconds, 0 or more"));
        }
        let mut s = self.state();
        s.history.entry(person.to_owned()).or_default().insert(item.to_owned(), r);
        s.save()
    }

    /// What the module said of its own version (`reportVersion`), oldest first.
    pub fn version_reports(&self) -> Vec<api::VersionReport> {
        self.state().reports.clone()
    }

    /// Sets what a person reacted to an item as they would (1 likes, -1 dislikes, 0 takes it
    /// away), and tells the module with `item.reaction.changed` when it changed. An unknown item
    /// or person is 404, another value is 400 with WM4051.
    pub fn react(&self, item: &str, person: &str, value: i64) -> Result<(), Problem> {
        let changed = self.state().react(item, person, value)?;
        if changed {
            self.send(api::events::ITEM_REACTION_CHANGED, json!({"item": item, "person": person, "value": value}));
        }
        Ok(())
    }

    /// Removes a person, and tells the module.
    pub fn delete_person(&self, id: &str) {
        let mut s = self.state();
        s.people.retain(|p| p.id != id);
        if s.mine.remove(id).is_some() | s.kept.remove(id).is_some() {
            let _ = s.save();
        }
        drop(s);
        self.send(api::events::USER_DELETED, json!({ "user": id }));
    }

    /// Chooses who may see statistics besides administrators, as the owner's setting does.
    pub fn set_stats_viewers(&self, who: Viewers) {
        self.state().stats.viewers = who;
    }

    /// Removes a library as an administrator would, and tells the module. A folder library's folder
    /// is no longer watched, and a scan of it that is going on keeps nothing.
    pub fn remove_library(&self, id: &str) -> Result<(), Problem> {
        let kind = self.state().remove_library(id)?;
        self.unwatch(id);
        self.send(api::events::LIBRARY_REMOVED, json!({ "library": id, "kind": kind }));
        Ok(())
    }

    /// The address of a picture of an item, for a view to show to a person: good for ten minutes,
    /// and only for this item. `kind` is poster, backdrop, logo or thumbnail.
    pub fn image_url(&self, base: &str, person: &Person, item: &str, kind: &str, width: Option<i64>) -> Result<String, Problem> {
        self.image_url_lasting(base, person, item, kind, width, picture::LASTS)
    }

    /// Like [`image_url`](Self::image_url), for a time of its own, which tests shorten.
    pub fn image_url_lasting(
        &self,
        base: &str,
        person: &Person,
        item: &str,
        kind: &str,
        width: Option<i64>,
        lasts: Duration,
    ) -> Result<String, Problem> {
        if !held::PICTURE_KINDS.contains(&kind) || width.is_some_and(|w| !(1..=picture::MAX_WIDTH).contains(&w)) {
            return Err(Problem::mismatch("kind is poster, backdrop, logo or thumbnail, and width is 1 to 4096"));
        }
        self.state().item_for(Some(person), item)?;
        let what = format!("image:{item}:{kind}:{}", width.unwrap_or(0));
        let claims =
            Claims { module: self.0.o.manifest.id.clone(), process: String::new(), person: Some(person.clone()), capabilities: vec![what] };
        let ticket = self.0.signer.mint(claims, lasts).0;
        Ok(format!("{}/api/items/{}/image?ticket={ticket}", base.trim_end_matches('/'), witty_api::rt::escape(item)))
    }

    /// The address of an item's motion clip, the video of a live photo, for a view to play for a
    /// person: good for ten minutes, and only for this item. An item with no clip gets WM4008.
    pub fn motion_url(&self, base: &str, person: &Person, item: &str) -> Result<String, Problem> {
        self.motion_url_lasting(base, person, item, picture::LASTS)
    }

    /// Like [`motion_url`](Self::motion_url), for a time of its own, which tests shorten.
    pub fn motion_url_lasting(&self, base: &str, person: &Person, item: &str, lasts: Duration) -> Result<String, Problem> {
        let s = self.state();
        let i = s.item_for(Some(person), item)?;
        if self.0.o.app || !picture::has_motion(&i.kind) {
            return Err(Problem::new(404, "WM4008", "The item has no motion clip", format!("item {item:?} has no motion clip")));
        }
        drop(s);
        let claims = Claims {
            module: self.0.o.manifest.id.clone(),
            process: String::new(),
            person: Some(person.clone()),
            capabilities: vec![format!("motion:{item}")],
        };
        let ticket = self.0.signer.mint(claims, lasts).0;
        Ok(format!("{}/api/items/{}/motion?ticket={ticket}", base.trim_end_matches('/'), witty_api::rt::escape(item)))
    }

    /// The clip an address made by [`motion_url`](Self::motion_url) serves: its type and bytes.
    /// An address that ran out, or was made for another item or for a picture, gets nothing.
    pub fn motion(&self, item: &str, ticket: &str) -> Result<(&'static str, Vec<u8>), Problem> {
        let c = self.0.signer.verify(ticket)?;
        let wrong = || Problem::new(403, "WM2003", "Not for this item", "the address was made for another item");
        let id = c.capabilities.first().and_then(|w| w.strip_prefix("motion:")).ok_or_else(wrong)?;
        if id != item || c.module != self.0.o.manifest.id {
            return Err(wrong());
        }
        let s = self.state();
        let i = s.item(item).ok_or_else(|| Problem::new(404, "WM4001", "It isn't there", format!("there is no item {item:?}")))?;
        if self.0.o.app || !picture::has_motion(&i.kind) {
            return Err(Problem::new(404, "WM4008", "The item has no motion clip", format!("item {item:?} has no motion clip")));
        }
        Ok(("video/mp4", picture::CLIP.to_vec()))
    }

    /// The picture an address made by [`image_url`](Self::image_url) serves: its type and bytes.
    /// An address that ran out, or was made for another item, gets nothing.
    pub fn picture(&self, item: &str, ticket: &str) -> Result<(&'static str, Vec<u8>), Problem> {
        let c = self.0.signer.verify(ticket)?;
        let wrong = || Problem::new(403, "WM2003", "Not for this item", "the address was made for another picture");
        let what = c.capabilities.first().and_then(|w| w.strip_prefix("image:")).ok_or_else(wrong)?;
        let mut parts = what.rsplitn(3, ':');
        let (width, kind, id) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
        if id != item || c.module != self.0.o.manifest.id {
            return Err(wrong());
        }
        let width = width.parse::<i64>().ok().filter(|w| *w > 0);
        let s = self.state();
        let i = s.item(item).ok_or_else(|| Problem::new(404, "WM4001", "It isn't there", format!("there is no item {item:?}")))?;
        if let Some(held) = s.image(item, kind) {
            return Ok(held);
        }
        if self.0.o.app {
            return Err(Problem::new(404, "WM4001", "It isn't there", format!("item {item:?} has no {kind}")));
        }
        let who = c.person.map(|p| p.name).unwrap_or_default();
        Ok(("image/svg+xml", picture::svg(&i.title, &i.id, kind, width, &who).into_bytes()))
    }

    /// How many things the module keeps in the host's store.
    pub fn stored(&self) -> Vec<String> {
        self.state().store.keys().cloned().collect()
    }

    fn state(&self) -> MutexGuard<'_, host::State> {
        self.0.state.lock().expect("never held over a panic")
    }
}

/// What an app answers a call only a server can carry out with.
fn only_a_server(capability: &str) -> Problem {
    let what = if capability == "transcode" { "converting media" } else { "a server's statistics" };
    Problem::new(501, "WM3001", "Only on a server", format!("{what} needs WittyMediaServer: this app runs the module alone"))
        .fix("Say so to the person, and go on without it.")
}

/// What a ticket's capability starts with, then the path prefix.
const TICKET: &str = "ticket-path:";

/// What a process was granted: everything it asks for, but what is refused.
fn granted(o: &Options, process: &str) -> Vec<String> {
    let refused = |c: &String| o.refuse.contains(c) && o.manifest.permission(c).is_some_and(|p| p.optional);
    o.manifest.capabilities(process).into_iter().filter(|c| !refused(c)).collect()
}

/// A host that is kept only as long as someone else wants it.
#[derive(Clone)]
struct Weak(std::sync::Weak<Inner>);

impl Weak {
    fn get(&self) -> Option<WittyHost> {
        self.0.upgrade().map(WittyHost)
    }
}

/// The longest the timer sleeps at once, so a change of the computer's clock is noticed.
const LONGEST_SLEEP: Duration = Duration::from_secs(300);

/// Fires the module's wakes when their time comes, and the ones that passed while the host was off
/// when it starts.
async fn wake_timer(h: Weak, bell: Arc<tokio::sync::Notify>) {
    loop {
        let Some(host) = h.get() else { return };
        let next = host.state().wakes.values().map(|w| w.at).min();
        let now = Timestamp::now().as_second();
        match next {
            Some(at) if at <= now => {
                host.fire_wakes(now).await;
                continue;
            }
            Some(at) => {
                drop(host);
                let wait = Duration::from_secs(u64::try_from(at - now).unwrap_or(1)).min(LONGEST_SLEEP);
                tokio::select! { () = tokio::time::sleep(wait) => {}, () = bell.notified() => {} }
            }
            None => {
                drop(host);
                bell.notified().await;
            }
        }
    }
}

/// Runs the jobs that have an `after` when it comes, by the host's clock, which a test may move on.
async fn job_timer(h: Weak, tick: Arc<tokio::sync::Notify>) {
    loop {
        let Some(host) = h.get() else { return };
        let (now, next) = {
            let s = host.state();
            (s.now(), s.job_next.values().min().copied())
        };
        match next {
            Some(at) if at <= now => {
                host.run_due_jobs().await;
                continue;
            }
            Some(at) => {
                drop(host);
                let wait = at.saturating_duration_since(now).min(LONGEST_SLEEP);
                tokio::select! { () = tokio::time::sleep(wait) => {}, () = tick.notified() => {} }
            }
            None => {
                drop(host);
                tick.notified().await;
            }
        }
    }
}

/// Delivers what waits for a process.
async fn deliver(h: Weak, name: String, events: Outbox) {
    let one = |e: module::Event| {
        let (h, name) = (h.clone(), name.clone());
        async move {
            let Some(h) = h.get() else { return Sent::Asleep };
            let wakes = h.0.o.manifest.events.subscribe.iter().any(|s| s.r#type == e.r#type && s.wake);
            if !wakes && h.0.processes.get(&name).is_none_or(|p| p.state() != State::Running) {
                return Sent::Asleep;
            }
            match h.deliver(&e).await {
                Ok(()) => Sent::Yes,
                // The supervisor's problems and no answer at all are about the process, not the event.
                Err(p) if p.code.starts_with("WM5") || p.code == "WM3005" => Sent::Unreachable,
                // It is busy: the event waits, and none of its tries is used up.
                Err(p) if matches!(p.failure(), Some(Failure::Busy(_))) => Sent::Unreachable,
                Err(_) => Sent::Refused,
            }
        }
    };
    let (h, n) = (h.clone(), name.clone());
    let log = move |l: String| {
        if let Some(h) = h.get() {
            h.0.record.log(&n, &l);
        }
    };
    events.run(one, log).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_ticket_is_for_this_module_and_its_path() {
        let dir = tempfile::tempdir().unwrap();
        let text = json!({"id":"test","name":"Test","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable",
            "api":"7","server":">=0.10.0-alpha","processes":{"main":{"limits":{"memory":"100MB","cpu":1}}}});
        let manifest = witty_manifest::parse(&text.to_string()).unwrap();
        let h = WittyHost::start(Options::new(dir.path(), manifest, None, BTreeMap::new())).unwrap();
        let sam = people()[1].clone();
        let t = h.mint_ticket("/hls/news", Some(sam.clone()), Duration::from_secs(60));
        assert_eq!(h.check_ticket(&t, "/hls/news").unwrap(), Some(sam));
        assert!(h.check_ticket(&t, "/hls/news/seg-1.ts").is_ok());
        for outside in ["/hls", "/hls/newsroom", "/other", "/hls/news/../x", "hls/news"] {
            assert_eq!(h.check_ticket(&t, outside).unwrap_err().code, "WM2003", "{outside}");
        }
        assert_eq!(h.check_ticket(&format!("{t}x"), "/hls/news").unwrap_err().code, "WM2001");
        // One made for another module, with the same key, isn't this module's.
        let other = Claims { module: "other".into(), process: String::new(), person: None, capabilities: vec![format!("{TICKET}/hls")] };
        let t = h.0.signer.mint(other, Duration::from_secs(60)).0;
        assert_eq!(h.check_ticket(&t, "/hls/a").unwrap_err().code, "WM2003");
        // A token that isn't a ticket isn't one.
        let token = Claims { module: "test".into(), process: "main".into(), person: None, capabilities: vec!["library.read".into()] };
        assert_eq!(h.check_ticket(&h.0.signer.mint(token, Duration::from_secs(60)).0, "/hls/a").unwrap_err().code, "WM2003");
        // After it runs out.
        let t = h.mint_ticket("/", None, Duration::from_millis(1));
        tokio::time::sleep(Duration::from_millis(1100)).await;
        assert_eq!(h.check_ticket(&t, "/a").unwrap_err().code, "WM2001");
        h.stop().await;
    }
}

/// A module's answer to a page command, as the SDUI Answer it must be.
fn answer_of(command: &str, body: module::CommandAnswer) -> Result<witty_screens::Answer, Problem> {
    let v = Value::Object(body.into_iter().collect());
    serde_json::from_value(v).map_err(|e| {
        Problem::new(502, "WM3005", "The module's answer is wrong", format!("the command {command:?} didn't answer an SDUI Answer: {e}"))
    })
}

#[cfg(test)]
mod answers {
    use super::*;

    #[test]
    fn a_command_answer_is_an_sdui_answer_or_an_error_that_says_why() {
        let ok = answer_of("save", [("refresh".to_owned(), Value::Bool(true))].into()).unwrap();
        assert_eq!(ok, witty_screens::Answer::refresh());
        let bad = answer_of("save", [("refesh".to_owned(), Value::Bool(true))].into()).unwrap_err();
        assert_eq!(bad.status, 502);
        assert!(bad.detail.contains("refesh") && bad.detail.contains("save"), "{}", bad.detail);
    }
}
