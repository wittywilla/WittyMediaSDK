// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use crate::{BUNDLED, Contribution, FILE, Manifest, Opens, Run, release::Release};
use regex_lite::Regex;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::LazyLock,
};
use witty_diag::{Code, Diagnostic, pointer};
use witty_doc::Doc;

macro_rules! codes {
    ($($id:ident $title:literal $explain:literal $fix:literal)*) => {
        $(const $id: Code = Code { code: stringify!($id), title: $title, explain: $explain, fix: $fix };)*
        /// What these checks can find.
        pub const CODES: &[Code] = &[$($id),*];
    };
}

codes! {
    WM1001 "No manifest" "Every module has a witty.json at its root. It tells a host everything it needs to know before any of the module's code runs." "Run the command in the module's folder, or make a module with: witty new"
    WM1002 "Unreadable JSON" "The file isn't valid JSON, so nothing in it could be checked." "Fix the syntax at the line shown. JSON has no comments and no trailing commas."
    WM1003 "Doesn't match the schema" "The manifest has a field that isn't in its schema, or a value the schema doesn't allow. A host refuses such a module." "Compare the field with the schema: witty schema manifest. An editor that reads $schema shows the allowed values as you type."
    WM1004 "Missing file" "The manifest names a file or folder that isn't in the module, or that leads out of it." "Add the file, or correct the path. Paths are relative to witty.json and use forward slashes."
    WM1005 "Unknown process" "A job, check, scan hook, feature or migration names a process that isn't in processes." "Name one of the module's processes, or add it."
    WM1006 "Unknown view" "An entry opens a view that isn't in views." "Name one of the module's views, or add it."
    WM1007 "Unknown operation" "An entry calls an operation that isn't in the module's routes document, so picking it would always fail." "Use an operationId from the routes document, or add the operation."
    WM1008 "Duplicate id" "Two entries of the same extension point have the same id. Hosts and apps tell entries apart by it." "Give each entry an id of its own."
    WM1009 "Nothing runs it" "The manifest declares something only a process can answer, and the module has no process for it." "Add a process named main, or remove what needs one."
    WM1010 "A job that never runs" "The job has no schedule, doesn't run at start and can't be started by hand." "Give it every, at, after, atStart or byHand."
    WM1011 "Extensions that nothing sends" "The scan hook lists file name endings but doesn't set identify, so the host would never send those files to the module." "Set identify to true, or take extensions out."
    WM1012 "Facets that nothing fills" "The scan hook declares facets but doesn't set describe, so nothing would fill them in and they would always be empty." "Set describe to true and put each facet's id in the fields of the answer, or take facets out."
    WM1013 "Unknown settings scope" "A property of the settings schema has an x-witty-scope the host doesn't know. A host would treat the setting as the server's, and people would never see it." "Use \"person\" for a setting each person sets for themselves, \"server\" for one an admin sets, or leave x-witty-scope out."
    WM1014 "A setting each person sets can't be secret or required" "A property with \"x-witty-scope\": \"person\" is marked secret (x-witty-secret or writeOnly) or listed in required. People's own settings are shown to them and can be left unset, so they can't hold secrets or have to be there." "Take x-witty-secret, writeOnly or the property's name in required away, or make it a server setting: an admin enters secrets and values that must be there."
    WM1015 "A picture host that isn't an https origin" "views.<name>.images lists the outside hosts a view may load pictures from. Each must be an origin: https://, a host name in lower case and perhaps a port, with no path, query, user name or wildcard, because it is put into the view's content rules as it is. At most 8." "Write each as https://host or https://host:port, such as https://tiles.example.org. A host without https can't be listed."
    WM1016 "A view gives something but isn't a dialog" "views.<name>.gives says what a view hands back to whoever opened it, which only a dialog does: the app opens it over what the person was doing and takes its result when it closes." "Set display to \"dialog\" on the view, or take gives out."
    WM1017 "A socket route that can't be one" "A route says x-witty-socket, which makes it a WebSocket a view opens with the bridge's socket. A socket is opened with GET, and only for a person or a ticket, so the route has to be GET with x-witty-auth user or ticket (host is for the host's own reads, never a person), and x-witty-socket has to be true." "Make the operation GET with x-witty-auth user or ticket, or take x-witty-socket out."
    WM1018 "Ports that can't be bound" "A permission lists ports the module may bind on the home network, and a range runs backwards, overlaps another of the same protocol, or the module asks for more than 4 ranges or 1024 ports in all. A host can't give the module that." "Give each range from at most to, keep them apart, and ask for no more than 4 ranges and 1024 ports. A module that needs many ports may use a smaller range and let an administrator move it."
    WM1019 "A native list that isn't sound" "native.json lists the same file (name, os and arch) twice, or the module asks for native.run but names no native list, so nothing it downloads could ever be made runnable." "List each file once for each os and arch, and name the list in witty.json's native. A module that runs no native code doesn't ask for native.run."
    WM1020 "A player's stream that can't be played" "A player's stream names a route the app's own player plays, so playback goes on when the view closes. It has to be a GET route that says x-witty-auth user or ticket and takes a parameter named item, in its path or its query, so a person or a ticket can ask for it with an item and a Range." "Name a GET operation with x-witty-auth user or ticket whose item parameter is named item, or take stream out of the player."
    WM1021 "A request body that is too big to take" "x-witty-max-body says how many bytes a route takes in its request body, from 1 to 4294967296 (4 GB). A route that says none takes 1 MB. A body of bytes with no cap says x-witty-body: stream in place of it: the host passes it on as it comes, and the module reads it piece by piece." "Give a whole number of bytes from 1 to 4294967296, or x-witty-body: stream (and no x-witty-max-body) for a body of bytes with no cap."
    WM1022 "A setup step after nothing" "A setup step says after, the id of the step it comes after, and there is no such step in extends.setup (or it is the step itself)." "Give the id of another entry of extends.setup, or take after out."
    WM1023 "A setting on a page that isn't there" "A settings property says x-witty-page, and the manifest's settingsPages has no page with that id. The server would not know where to draw it." "Use the id of a page listed in settingsPages, or add the page."
    WM1024 "An address setting that can't be one" "A settings property says x-witty-egress, which lets the module reach the host of the address an administrator saves there. It has to be a string of format uri that the server sets (not x-witty-scope person: a person's setting could point the module anywhere), and the module needs the network capability." "Make it {\"type\": \"string\", \"format\": \"uri\", \"x-witty-egress\": true}, for the server, and ask for network."
    WM1025 "A settings group that isn't a title" "A settings property says x-witty-group, which is the title of the group the server draws the setting in. It has to be a text of 1 to 60 characters." "Write the group's title, such as \"Playback\"."
    WM1026 "A feature event the module doesn't use" "A subscription to <feature>.<type>, such as tv.tuner.channels-changed, is an event of a shared feature: its provider emits the type its contract lists, and the host delivers it to the modules that use the feature. The module neither lists the feature in uses nor provides it, so the host would never send it." "Add the feature to uses (and the permission features.use), or take the subscription out. A module that provides the feature may subscribe to its own events."
    WM1030 "A folder setting that isn't one" "A settings property with format folder is a folder an administrator picks for the module, which it reads or writes. It must be a string the server sets, with x-witty-access read or write." "Make it {\"type\": \"string\", \"format\": \"folder\", \"x-witty-access\": \"read\" or \"write\"}, without x-witty-scope person, and ask for files.read or files.write."
    WM1031 "A process that waits for a permission it can't wait for" "A process says optIn, the optional permission an administrator has to grant for it to run, and the host never starts it otherwise. The name has to be a permission of the module that says optional, the process has to list it in its own permissions, and it can't run always." "Name an optional permission of the module, list it in the process's permissions, and take run: always off."
    WM1032 "A route where the server's own pages are" "Under /api/v2/modules/<id>/ the server itself answers files/ (the files witty.json declares), settings/ (the module's settings pages), views/ (the module's views) and storage/ (what its views keep), so a route of the module can't start with any of them." "Give the route another path."
    WM1033 "A reader that takes books apart without the routes for it" "A reader entry says book: true, so the host asks the module for the book half of the reader bridge, and the module's routes document has to answer it with four operations, each with x-witty-auth host: readerInfo GET /reader/{item}/info, readerPage GET /reader/{item}/pages/{n}, readerChapter GET /reader/{item}/chapter with a query parameter path, and readerSearch GET /reader/{item}/search with a query parameter q." "Add the operation the message names, with that operationId, method, path and x-witty-auth host, or take book out of the reader."
    WM1034 "Batches that nothing sends" "The scan hook says batch, so the host would send each folder's files to scanIdentifyBatch, but it doesn't set identify, so no file is ever sent to the module." "Set identify to true, or take batch out. A module that says batch answers scanIdentifyBatch (Module::scan_identify_batch) and needs no scanIdentify."
    WM1035 "Hashes that nothing receives" "The scan hook lists hashes to send in Identify.hashes, but it doesn't set identify, so no file is ever sent to the module and nothing would be hashed." "Set identify to true, or take hashes out. A hash is one of crc32, md5 and sha1, each at most once."
    WM1036 "A native file that nothing credits" "Every shared library (.dll, .so, .so.N, .dylib) in the package, and every file under bundled/, has to be listed in the files of an entry of bundled in witty.json, so it is credited with its licence. An entry that ends in / lists every file of that folder tree, and the folder has to hold one. A helper's own program under bundled/<os>-<arch>/ is the only exception. An entry also can't list a file that isn't there, or one outside bundled/<os>-<arch>/ of the platform it is listed for." "Add the file to the files of its entry in bundled, under the platform it is for, or take it out of the module. Correct a path that names nothing."
    WM1037 "A bundled part without its credit" "An entry of bundled has to say the part's name, version, licence (an SPDX expression), source (where its source is) and text (its licence text, a file in the module), so the package's CREDITS.md and credits.json can credit it. A text or offer it names has to be in the module." "Fill in what is missing, and add the licence text as a file of the module, such as licenses/<name>.txt."
    WM1038 "A GPL part without its source" "A bundled part under a GPL, LGPL or AGPL licence is distributed with the module, so its source must be had: source has to be an https address of the source of this very version, or offer has to name a written offer of the source in the module." "Set source to an https address with the version in it, such as the release's tarball, or add a written source offer and name it in offer."
    WM1039 "A linked crate without a licence text" "A Rust crate a program of the module links ships no licence file, and its licence isn't one whose standard text the SDK has, so its credit would have no text." "Add the crate to bundled with its licence text in the module, ask its makers to publish their licence file, or use another crate."
    WM1040 "A helper or user library that can't work" "A helper process (helper: true) needs its program under bundled/<os>-<arch>/ for every platform the module is packed for. Its entry may be a path of folders inside that folder (jre/bin/java), never absolute, never with .. or an empty part. It takes at most 64 args of 1 to 1024 characters each, and only a helper takes args. A settings property that says x-witty-user-library holds the one library file an administrator supplies: it has to be a string the server sets, there can be only one, the module has to ask for native.userLibrary, and a helper has to be there to load it." "Make the helper's program buildable for that platform (a build entry, or the module's Cargo.toml), or put it under bundled/<os>-<arch>/. Ask for native.userLibrary as optional, add a helper process, and make the setting {\"type\": \"string\", \"x-witty-user-library\": true} without x-witty-scope person."
    WM1041 "A file that can't be in a package" "A file whose path names dvdcss, aacs or bdplus, in any case and anywhere in the path, is never packed. It can't be waived. A library an administrator supplies (native.userLibrary) is outside the package and isn't affected." "Take the file out of the module."
    WM1042 "A Windows program that needs the Visual C++ runtime" "A .exe or .dll in the package imports the Visual C++ runtime (vcruntime*.dll or msvcp*.dll) and doesn't have that very DLL in its own folder of the package, so it doesn't start on a computer without the Visual C++ Redistributable, and people install nothing. ucrtbase.dll and api-ms-win-crt-*.dll are part of Windows 10 and later, the oldest Windows a server runs on, so they need no copy. witty pack builds Windows programs with the C runtime linked in (-C target-feature=+crt-static); a program built another way, or a bundled third-party DLL, must be too." "Build it with the C runtime linked statically: for Rust, RUSTFLAGS=\"-C target-feature=+crt-static\" (witty pack does it); for C and C++, /MT. Rebuild a third-party DLL so, bundle the DLLs it names in the same folder, or leave it out."
    WM1043 "files.writeBeside and beside go together" "The capability files.writeBeside lets a module write files beside an item, and only under the names its beside list gives, so a permission for it has to list at least one, and beside is for no other capability. Without a list nothing could be written, and a list on another permission would show people names that mean nothing." "List the names in the files.writeBeside permission's beside, or take the capability out. Take beside off any other permission."
    WM1044 "A beside pattern that isn't one" "An entry of beside is an exact file name with no separator (cover.jpg), or *. and 1 to 16 letters or digits (*.nfo), and the list has at most 16 entries with none twice, without regard to ASCII case. Anything else, such as *, *.*, a path, .., or a pattern that is wider than a file name, is refused, because a module could then write over what isn't its own." "Write each entry as *.ext or as one plain file name, and list a name once."
    WM1050 "A library setting that isn't one" "A settings property with format library is a library an administrator picks for the module, which it writes new files into (putLibraryFile). It must be a string the server sets, with x-witty-access write: a module doesn't read a library this way, and a person can't pick one for the server." "Make it {\"type\": \"string\", \"format\": \"library\", \"x-witty-access\": \"write\"}, without x-witty-scope person, and ask for library.files.write."
    WM1051 "A job that waits too long, or not at all" "A job's after says how long after the module starts it first runs. It is a duration such as 90s, 10m or 2h, from 1ms to 24h: a job that waits longer than a day, or none, is a mistake, since a host that restarts often would never run it." "Write a duration of at most 24h, such as 15m. For a job that runs when the module starts, say atStart."
    WM1071 "A workflow that brings back the Go tool" "A workflow in .github/workflows sets up Go or runs the wittymodule tool of module API 6. Modules of API 7 are made with the witty CLI alone, and the old tool can't check, pack or sign them." "Delete the workflow, and run witty workflows --force for ci.yml, release.yml and withdraw.yml, which install only witty."
    WM1072 "A diagnose that can't be answered" "extends.diagnose has the host send POST /v1/diagnose of the module API (Module::diagnose) to the process it names, which reports with patchTask and stops when told task.cancelled. That process needs the capability diagnose among its own permissions, the module subscribes to task.cancelled, and options, when given, is a settings-like JSON Schema: an object with properties." "Give the process the diagnose permission, subscribe to task.cancelled, and make options {\"type\": \"object\", \"properties\": {...}}, or take options out."
    WM1073 "Diagnose kinds that can't be offered" "extends.diagnose.kinds lists 1 to 32 kinds of folder or file an administrator may pick. A marker is the plain name of a folder or file directly inside a picked folder, such as VIDEO_TS or BDMV: not empty, with no / or \\, and not . or ..; an extension is a dot and 1 to 10 lower case letters or digits, such as .iso." "List 1 to 32 kinds, with plain names as markers and endings such as .iso as extensions."
    WM1074 "Limits for a program it doesn't start" "programLimits says what one run of a program may use, by the program's name as programs lists it. This name isn't there." "Write the name as programs has it, or take the limits out."
    WM1075 "A test setup that can't be" "x-witty-test-setup names the operation witty test calls before this one, for a route that has nothing to give until then. witty test first expects one of the 4xx answers the route lists, then calls the setup with its example, then expects the good answer." "Name another operation that changes something (not a GET) by its operationId, and list the 4xx this route answers before."
    WM1076 "Kinds for an event that has none" "A subscription's kinds let through only events about items (or a library) of those kinds. This event says no kind, so with kinds none of them would ever come." "Take kinds out, or subscribe to library.items.changed, library.item.added, library.item.changed, library.item.removed or library.removed."
    WM1077 "Labels that don't fit a setting" "x-witty-enum-labels is what people read for each value of a setting's enum, in place of the value itself. Each value needs one, and nothing else may have one." "Write {\"enum\": [\"single\", \"double\"], \"x-witty-enum-labels\": {\"single\": \"One page\", \"double\": \"Two pages\"}}."
    WM1078 "A route limit that can't be kept" "A route may say x-witty-timeout (such as 45s or 10m), x-witty-max-answer (such as 4MB), x-witty-csp: sandboxed-page (a ticket route only) and x-witty-confirm: true (a route for a person or an administrator only, which the server asks the person's password for)." "Write a time such as 45s, a size such as 4MB, or take the line out."
    WM1079 "A setup step that saves nothing there" "extends.setup[].saves names properties of the module's settings schema, the only things the step may change." "Name a property of the settings, or take it out of saves."
    WM1080 "A hidden section with nothing in its place" "A settings page with hidden: true takes the server's own section with that id out of the menu, so it has to say in launch which page of the module opens instead." "Add launch, or take hidden out."
    WM1081 "A description that is too long" "The Markdown file description names is what a store shows about a module, and what a release changes and what stays with it go there too. It may have at most 8000 characters." "Shorten it, and link to the rest."
    WM1082 "An unfinished version" "status says experimental or incomplete. A server says so and installs it only when an administrator agrees. This is a note, and never fails a check." "Set status to stable or beta when the version is finished."
    WM1083 "The release line isn't as it should be" "A testing or nightly build has a date for a version, so it says in line which release it leads to: ranges are checked against that. A numbered version says it itself, and never has a line." "Leave line out of the module's own witty.json, and give version a number. witty pack --channel testing writes a date and its line into the package."
    WM1084 "Not a version" "A version is 1.2.3, or 1.2.3-alpha, 1.2.3-alpha.2, 1.2.3-beta or 1.2.3-beta.2 for one before it. A testing or nightly build has a real date and its number that day, such as 2026.12.22-testing.1. No other suffix is known, and no number starts with a zero." "Give the module a numbered version. witty pack --channel writes a date into the package."
    WM1085 "Data from a later format" "data.migratesFrom is the oldest format this version can bring up to data.format, so it can't be a later one." "Set it to data.format or lower, or leave it out when every earlier format can be brought up."
    WM1086 "A picture a store can't show" "The icon or a screenshot isn't a picture a store takes: an SVG or PNG icon of at most 1 MB, and PNG, JPEG or WebP screenshots of at most 4 MB each, all of 1 to 8192 pixels a side. An SVG needs a width and height, or a viewBox." "Save the picture again in one of those forms, or smaller."
    WM1090 "A player that plays nothing" "An extends.players entry has no view, no stream and not open, so nothing would happen when a person plays an item; or it has both stream and open, which are two answers to one question." "Give the entry a view, a stream (a GET route with item), or open: true, for which the module answers playOpen."
    WM1091 "A setting that can't hold a view's picture host" "views.<name>.imageSettings names the settings whose address the view may load pictures from. Each must be in settings.json as a string of format uri or address-template that the server sets and that isn't secret, and its default, if it has one, an https address of a host on the internet. Another would let a person, or an address in the home network, into the view's content rules." "Make the setting {\"type\": \"string\", \"format\": \"uri\"} for the server, with an https default or an empty one, or take it out of imageSettings."
    WM1092 "A container image that can change unseen" "The permission containers lists an image with no tag, or with latest. The administrator agrees to what is listed, and such a name stands for another image tomorrow." "Name a tag that says the version, such as :1.4.2, or the image's digest (@sha256:...)."
    WM1093 "An address template that isn't one" "A settings property with format address-template holds the address of a map's tiles or the like: https://, a host name on the internet, and {z}, {x} and {y} once each after it. The first part of the host may be a list, {s:a,b,c}, of 1 to 8 names to spread the calls over. It is a string the server sets, for an administrator chooses the host." "Make it {\"type\": \"string\", \"format\": \"address-template\"} without x-witty-scope person, with an empty default or one such as https://{s:a,b,c}.tiles.example.org/{z}/{x}/{y}.png."
    WM1094 "A command and its route don't agree on the password" "A page command says reauth and the route it calls doesn't say x-witty-confirm, so the route would run without the password for anyone who asks it by itself; or the route says so and the command doesn't, so the app wouldn't ask and the route would refuse." "Give the command \"reauth\": true and its route \"x-witty-confirm\": true, or neither."
    WM1095 "Unknown parental switch" "A parental in witty.json or the screens file, or an x-witty-parental on a route, names no switch of declares.parental. Nobody could turn it off, so a host treats it as off for everyone and the part is never shown." "Use the id of a switch in declares.parental, add the switch there, or take the field out."
    WM1096 "A switch that guards nothing" "declares.parental has a switch that no parental or x-witty-parental names, so a host hides and refuses nothing when it is off. Only the module's own checks, if it has any, act on it." "Put parental on what the switch is for, or take the switch out. A switch the module only checks itself may stay."
    WM1097 "Guarded in one place, open in another" "A source, command or route is used only by parts a parental switch guards, and isn't guarded itself. It can still be asked for by itself while the switch is off." "Give the source or command parental, or the route x-witty-parental, with the same switch."
    WM1098 "An app the module doesn't list" "A launch action in a screens file opens a package that launches doesn't list, so a host takes it out and nobody sees it." "List the package in launches, with why the module opens it."
    WM1099 "Unknown kind" "The kinds of an entry of players, readers, menus or actions name neither a library or media kind of the server's nor one the module declares, so who it is for can't be told." "Use one of the server's kinds, such as games or movie, or declare it in declares.libraryKinds or declares.mediaKinds."
    WM1100 "A room that can't be started" "rooms.<name> in witty.json is a program the host starts in a closed room. The native.json of the module lists no program by the name it gives, or the module asks for rooms.run and lists no rooms, so nothing could ever be started." "Name a file of native.json whose kind is program, or a program of the package, and take rooms.run out when there are no rooms."
    WM2002 "Capability not asked for" "The manifest uses something that needs a capability the module doesn't ask for. The host would refuse it." "Add the capability to permissions, with the reason an administrator will read."
    WM2004 "Process asks for more than the module" "A process lists a capability that isn't in the module's permissions, so no administrator was asked for it." "Add it to the module's permissions, or take it off the process."
    WM2005 "Capability asked for twice" "The same capability is in permissions more than once, so it isn't clear which reason and limits count." "Keep one entry for each capability."
    WM2008 "Ports without the home network" "A network permission lists ports, but it only reaches the listed hosts. Ports to bind belong to a module that reaches the home network: network.listen.lan, or network with any." "Put the ports on a network.listen.lan permission, or ask for network with any."
    WM3010 "Bad API document" "A routes document isn't an OpenAPI 3.1 document, or a feature's contract isn't in the form of schemas/7/feature.json (witty schema feature), so no client can be made from it." "Correct what the message names. The routes of a module made with witty new show the form."
    WM3011 "Route without access rules" "Every route says who may call it, in x-witty-auth. Without it the host wouldn't know whom to let in." "Add \"x-witty-auth\": \"user\", \"admin\", \"ticket\" or \"host\" to the operation."
    WM3012 "Unknown event" "The module subscribes to an event the host doesn't send, or keeps data about people without hearing when one is deleted." "Use an event from the Host API's webhooks (witty schema host-api), or <module>.<event> for another module's."
    WM7001 "View reaches outside its package" "The view's page loads a script, style or frame from another address, or by a path that starts with /. Views run with a policy that blocks other addresses, and the app opens a view at a signed address of its own files, where a path from / leads nowhere, so that part would be missing." "Put the file in the view's folder and refer to it with a relative path (witty.js, not /witty.js)."
    WM7002 "Nothing to show on some TVs" "The view is a web page, and Apple TV can't show one. People there would find an entry that opens nothing." "Name an SDUI page in fallback. If the view is of no use on a TV, set fallback to false, and the apps there leave it out."
}

/// Whether a text is an https origin and nothing more, as it is put into a view's content rules.
fn https_origin(s: &str) -> Result<(), &'static str> {
    static ORIGIN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^https://((?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)*[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?)(?::([0-9]{1,5}))?$")
            .expect("it is one")
    });
    let Some(rest) = s.strip_prefix("https://") else { return Err("isn't https: pictures from a host without https aren't allowed") };
    if rest.contains(['/', '?', '#', '@', '\\']) {
        return Err("has more than an origin: no path, query, fragment or user name");
    }
    if rest.contains('*') {
        return Err("has a wildcard: list each host");
    }
    let Some(m) = ORIGIN.captures(s) else { return Err("isn't a host name in lower case, with perhaps a port") };
    if m.get(2).is_some_and(|p| !(1..=65535).contains(&p.as_str().parse::<u32>().unwrap_or(0))) {
        return Err("has a port that isn't one");
    }
    Ok(())
}

/// The origin of an address an administrator may let a view load pictures from
/// (`views.<name>.imageSettings`), such as `https://tiles.example.com` for
/// `https://tiles.example.com/{z}/{x}/{y}.png`: https only, a full host name, and never an address in
/// numbers nor a name of the home network. Where a name leads is for the host to look at too
/// (`witty_hostkit::egress::picture_hosts`).
///
/// # Errors
/// Why the address can't be one, to go after the address in a sentence.
pub fn picture_origin(address: &str) -> Result<String, &'static str> {
    let a = address.trim();
    if !a.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("https://")) {
        return Err("isn't https: pictures from a host without https aren't allowed");
    }
    let rest = &a[8..];
    let host = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    if host.contains('@') {
        return Err("has a user name in it");
    }
    let origin = format!("https://{}", host.to_ascii_lowercase());
    https_origin(&origin)?;
    let name = origin[8..].split(':').next().unwrap_or_default();
    let Some((_, last)) = name.rsplit_once('.') else { return Err("is a name of the home network, not of the internet") };
    // A browser reads a name that ends in a number as an address (127.1, 0x7f.1).
    if last.starts_with(|c: char| c.is_ascii_digit()) {
        return Err("is an address in numbers: give the host's name");
    }
    let home = ["local", "localhost", "localdomain", "internal", "intranet", "lan", "home", "corp", "private"];
    if home.contains(&last) || name.ends_with(".home.arpa") {
        return Err("is a name of the home network, not of the internet");
    }
    Ok(origin)
}

/// The most names the `{s:…}` list of an address template may have.
pub const MOST_TEMPLATE_NAMES: usize = 8;

/// Reads the value of a setting of format `address-template`, such as
/// `https://{s:a,b,c}.tiles.example.org/{z}/{x}/{y}.png`, and gives the origins it leads to: one, or one
/// for each name of the `{s:…}` list, which may only be the first part of the host. `{z}`, `{x}` and
/// `{y}` are each there once, after the host. Every origin is held to [`picture_origin`]'s rules.
///
/// # Errors
/// Why it can't be one, to go after the address in a sentence.
pub fn address_template(text: &str) -> Result<Vec<String>, &'static str> {
    let a = text.trim();
    if a.len() > 2048 || a.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("is over 2048 characters, or has a space in it");
    }
    if !a.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("https://")) {
        return Err("isn't https: pictures from a host without https aren't allowed");
    }
    let rest = &a[8..];
    let (names, rest) = match rest.strip_prefix("{s:") {
        None => (vec![], rest),
        Some(list) => {
            let (list, rest) = list.split_once('}').ok_or("has a {s:…} list that doesn't end")?;
            let names: Vec<String> = list.split(',').map(str::to_ascii_lowercase).collect();
            let fine = |n: &String| {
                (1..=63).contains(&n.len())
                    && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                    && !n.starts_with('-')
                    && !n.ends_with('-')
            };
            let twice = names.iter().enumerate().any(|(i, n)| names[..i].contains(n));
            if names.len() > MOST_TEMPLATE_NAMES || twice || !names.iter().all(fine) || !rest.starts_with('.') {
                return Err("has a {s:…} list that isn't 1 to 8 different names before the rest of the host, as in {s:a,b,c}.example.org");
            }
            (names, rest)
        }
    };
    let end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(end);
    if host.contains(['{', '}']) {
        return Err("has a placeholder in its host, where only {s:…} may be, first");
    }
    if !path.starts_with('/') || path.contains(['#', '\\']) {
        return Err("has no path after its host, or a # or a backslash in it");
    }
    let mut left = path.to_owned();
    for p in ["{z}", "{x}", "{y}"] {
        if path.matches(p).count() != 1 {
            return Err("needs {z}, {x} and {y} once each after its host");
        }
        left = left.replace(p, "");
    }
    if left.contains(['{', '}']) {
        return Err("has a placeholder other than {z}, {x}, {y} and {s:…}");
    }
    if names.is_empty() {
        return Ok(vec![picture_origin(&format!("https://{host}"))?]);
    }
    names.iter().map(|n| picture_origin(&format!("https://{n}{host}"))).collect()
}

/// The origins of an address an administrator saved in one of `views.<name>.imageSettings`: of an
/// address template, or of a plain address.
///
/// # Errors
/// Why it can't be one, to go after the address in a sentence.
pub fn picture_origins(address: &str, template: bool) -> Result<Vec<String>, &'static str> {
    if template { address_template(address) } else { picture_origin(address).map(|o| vec![o]) }
}

/// Checks one SDUI document: the module's folder, and the document's path in it.
pub type UiCheck = fn(&Path, &str) -> Vec<Diagnostic>;

/// What checking a module gave.
#[derive(Debug)]
pub struct Checked {
    /// The manifest, unless it couldn't be read or doesn't match its schema.
    pub manifest: Option<Manifest>,
    /// The module's routes document, when it has one that can be read.
    pub routes: Option<Doc>,
    /// Everything wrong.
    pub found: Vec<Diagnostic>,
}

/// The most `witty.json` may be, in bytes.
pub const LARGEST: usize = 256 << 10;

/// The most characters of the Markdown file that `description` names.
pub const LONGEST_DESCRIPTION: usize = 8000;

/// The server's own setup steps, which a module's step may come after or before.
pub const SETUP_ANCHORS: [&str; 6] = ["modules", "libraries", "details", "people", "remote", "ready"];

/// Reads a manifest and checks it against its schema.
pub fn parse(text: &str) -> Result<Manifest, Vec<Diagnostic>> {
    if text.len() > LARGEST {
        let why = format!("it is {} bytes, and may be {LARGEST}", text.len());
        return Err(vec![Diagnostic::new(&WM1002, why).at(FILE, "")]);
    }
    let bad = |e: serde_json::Error| {
        let mut d = Diagnostic::new(&WM1002, e.to_string()).at(FILE, "");
        (d.line, d.col) = (e.line() as u32, e.column() as u32);
        vec![d]
    };
    let doc: Value = serde_json::from_str(text).map_err(bad)?;
    let wrong: Vec<_> = witty_schemas::check_manifest(&doc)
        .into_iter()
        .map(|m| {
            let code = if m.pointer == "/version" && m.keyword == "pattern" { &WM1084 } else { &WM1003 };
            let mut d = Diagnostic::new(code, m.message).at(FILE, &m.pointer).locate(text);
            let hint = match m.keyword.as_str() {
                _ if ["/delivery", "/minServer"].contains(&m.pointer.as_str()) => {
                    "That is the manifest of module API 6. Module API 7 has one kind of module: witty schema manifest"
                }
                _ if m.pointer.ends_with("/capability") => "List the capabilities with: witty schema capabilities",
                "additionalProperties" | "unevaluatedProperties" => "Remove it, or check its spelling and where it belongs.",
                "required" => "Add it.",
                _ => "",
            };
            if !hint.is_empty() {
                d = d.fix(hint);
            }
            d
        })
        .collect();
    if !wrong.is_empty() {
        return Err(wrong);
    }
    let m: Manifest = serde_json::from_value(doc).map_err(bad)?;
    let wrong = |code, at: &str, why: String| Err(vec![Diagnostic::new(code, why).at(FILE, at).locate(text)]);
    match m.version.parse::<Release>() {
        Err(why) => return wrong(&WM1084, "/version", why),
        Ok(r) => {
            if let Err(why) = r.line(m.said_line()) {
                return wrong(&WM1083, if m.line.is_empty() { "/version" } else { "/line" }, why);
            }
        }
    }
    if let Some(d) = m.keeps().filter(|d| d.migrates_from > d.format) {
        let why = format!("it brings up data from format {}, and keeps format {}", d.migrates_from, d.format);
        return wrong(&WM1085, "/data/migratesFrom", why);
    }
    Ok(m)
}

/// What [`check_with`] checks besides the manifest itself.
#[derive(Debug, Clone, Copy)]
pub struct CheckOptions {
    /// The views' built files: that each view's folder and page are there, and that the page loads
    /// nothing from another address (WM7001). Off for a module whose views aren't built yet, such as
    /// one an app embeds before its views are.
    pub views: bool,
    /// Checks each SDUI document; without one, each is only read as JSON.
    pub ui: Option<UiCheck>,
}

impl Default for CheckOptions {
    fn default() -> Self {
        Self { views: true, ui: None }
    }
}

/// Reads and checks the module in a folder: everything, as [`check_with`] does with the views on.
pub fn check(dir: &Path, ui: Option<UiCheck>) -> Checked {
    check_with(dir, CheckOptions { views: true, ui })
}

/// Reads and checks an unpacked package made for one platform, as [`check`] does for a module's own folder: the files
/// other platforms bundle aren't in it, so only those of `platform` have to be.
pub fn check_packed(dir: &Path, platform: &str, ui: Option<UiCheck>) -> Checked {
    checked(dir, CheckOptions { views: true, ui }, Some(platform))
}

/// Reads and checks the module in a folder, with what `o` says.
pub fn check_with(dir: &Path, o: CheckOptions) -> Checked {
    checked(dir, o, None)
}

fn checked(dir: &Path, o: CheckOptions, platform: Option<&str>) -> Checked {
    let ui = o.ui;
    let none = |found| Checked { manifest: None, routes: None, found };
    let text = match std::fs::read_to_string(dir.join(FILE)) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return none(vec![Diagnostic::new(&WM1001, format!("there is no {FILE} in {}", dir.display()))]);
        }
        Err(e) => return none(vec![Diagnostic::new(&WM1001, format!("{FILE}: {e}"))]),
    };
    let m = match parse(&text) {
        Ok(m) => m,
        Err(found) => return none(found),
    };
    let mut c = Checker { dir, text: &text, m: &m, found: vec![] };
    c.permissions();
    c.ports();
    c.beside();
    c.native();
    c.rooms();
    c.bundled(platform);
    c.helpers();
    let routes = c.routes();
    let ops = routes.iter().flat_map(|d| &d.ops).map(|o| o.id.clone()).collect();
    c.views(o.views);
    let gets = routes
        .iter()
        .flat_map(|d| &d.ops)
        .filter(|o| o.method == "GET" && o.ext.get("x-witty-auth").and_then(Value::as_str).is_some_and(|a| ["user", "ticket"].contains(&a)))
        .map(|o| (o.id.clone(), o.params.iter().any(|p| p.name == "item")))
        .collect();
    c.extends(&ops, &gets);
    c.book(routes.as_ref());
    c.features();
    c.events();
    c.workflows();
    c.rest(ui);
    c.parental(routes.as_ref());
    c.launches();
    c.kinds();
    let found = c.found;
    Checked { manifest: Some(m), routes, found }
}

/// The files of a folder that match a pattern: `*` is any part of a name, and `**` any folders.
/// Any `target`, dependencies, hidden folders and the packages in the folder's own `dist` are left out.
pub fn files(dir: &Path, pattern: &str) -> Vec<String> {
    let mut re = String::from("^");
    let mut rest = pattern;
    while !rest.is_empty() {
        let (part, n) = match rest {
            r if r.starts_with("**/") => ("(?:.*/)?".to_owned(), 3),
            r if r.starts_with("**") => (".*".to_owned(), 2),
            r if r.starts_with('*') => ("[^/]*".to_owned(), 1),
            r => {
                let n = r.chars().next().map_or(1, char::len_utf8);
                (regex_lite::escape(&r[..n]), n)
            }
        };
        re += &part;
        rest = &rest[n..];
    }
    let re = Regex::new(&(re + "$")).expect("made of escaped parts");
    let mut out = Vec::new();
    walk(dir, "", &mut |name| {
        if re.is_match(name) {
            out.push(name.to_owned());
        }
    });
    out.sort();
    out
}

/// Everything the manifest names, and the manifest, as paths in the module's folder: what is
/// packed for every platform. A platform's own `bundled/<platform>/` and the programs come on
/// top. Nothing else of the folder is packed, so a key or a note left in it isn't published.
pub fn packed(dir: &Path, m: &Manifest) -> std::collections::BTreeSet<String> {
    let mut out = std::collections::BTreeSet::from([FILE.to_owned()]);
    for f in ["LICENSE", "THIRD-PARTY-NOTICES.txt"] {
        if dir.join(f).is_file() {
            out.insert(f.into());
        }
    }
    let one = [&m.description, &m.icon, &m.routes, &m.settings, &m.native].into_iter();
    let credits = m.bundled.iter().flat_map(|b| [&b.text, &b.offer]);
    out.extend(
        one.chain(credits)
            .chain(&m.screenshots)
            .chain(m.provides.iter().map(|p| &p.contract))
            .chain(m.events.emit.iter().map(|e| &e.schema))
            .chain(m.extends.diagnose.iter().map(|d| &d.options))
            .filter(|f| !f.is_empty())
            .cloned(),
    );
    for d in m.views.values().map(|v| &v.root).chain([&m.locales]).filter(|d| !d.is_empty()) {
        out.extend(files(dir, &format!("{}/**", d.trim_end_matches('/'))));
    }
    out.extend(m.ui.documents.iter().flat_map(|p| files(dir, p)));
    if let Some(v) = &m.extends.visualizer {
        for p in [&v.effects, &v.library, &v.transitions, &v.palettes, &v.guard].into_iter().filter(|p| !p.is_empty()) {
            let pattern = if dir.join(p).is_dir() { format!("{}/**", p.trim_end_matches('/')) } else { p.clone() };
            out.extend(files(dir, &pattern));
        }
    }
    out
}

/// The folders and patterns the manifest names that match no file, so that a package would lack them.
pub fn unpacked(dir: &Path, m: &Manifest) -> Vec<Diagnostic> {
    let mut named: Vec<(String, &str)> = m.views.iter().map(|(n, v)| (pointer!["views", n, "root"], v.root.as_str())).collect();
    named.push(("/locales".into(), &m.locales));
    named.extend(m.ui.documents.iter().enumerate().map(|(i, p)| (pointer!["ui", "documents", i], p.as_str())));
    if let Some(v) = &m.extends.visualizer {
        for (n, p) in [
            ("effects", &v.effects),
            ("library", &v.library),
            ("transitions", &v.transitions),
            ("palettes", &v.palettes),
            ("guard", &v.guard),
        ] {
            named.push((pointer!["extends", "visualizer", n], p));
        }
    }
    named.retain(|(_, p)| {
        let folder = dir.join(p).is_dir();
        let pattern = if folder { format!("{}/**", p.trim_end_matches('/')) } else { (*p).to_owned() };
        !p.is_empty() && files(dir, &pattern).is_empty()
    });
    named.into_iter().map(|(at, p)| Diagnostic::new(&WM1004, format!("{p} has no file to pack")).at(FILE, &at)).collect()
}

/// The most arguments a helper takes, and the most characters in one.
const MOST_ARGS: usize = 64;
const MOST_ARG: usize = 1024;

/// Whether a file is a shared library: `.dll`, `.dylib`, `.so`, or a versioned `.so.N`.
pub fn is_library(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    if name.ends_with(".dll") || name.ends_with(".dylib") || name.ends_with(".so") {
        return true;
    }
    // libx.so.2, libx.so.2.1.0
    name.split_once(".so.")
        .is_some_and(|(_, v)| !v.is_empty() && v.split('.').all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())))
}

/// Whether a path is one no package may hold (WM1041): it names dvdcss, aacs or bdplus, in any
/// case and anywhere. There is no way around it.
pub fn is_refused(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    ["dvdcss", "aacs", "bdplus"].iter().any(|w| p.contains(w))
}

/// Says why a package can't hold a file (WM1041), or nothing.
pub fn refuse(path: &str) -> Option<Diagnostic> {
    is_refused(path).then(|| Diagnostic::new(&WM1041, format!("{path} can't be in a package")).at(path, ""))
}

/// The DLLs a Windows program or library (a PE file) imports, normal and delay-loaded, as they are
/// written. `None` when it isn't a PE file that can be read. It reads only the headers and the
/// import tables, and gives up on anything that runs off the end or is too large.
pub fn pe_imports(b: &[u8]) -> Option<Vec<String>> {
    const MOST: usize = 4096;
    let u16_at = |o: usize| Some(u16::from_le_bytes(b.get(o..o.checked_add(2)?)?.try_into().ok()?));
    let u32_at = |o: usize| Some(u32::from_le_bytes(b.get(o..o.checked_add(4)?)?.try_into().ok()?));
    if b.get(..2)? != b"MZ" {
        return None;
    }
    let nt = u32_at(0x3c)? as usize;
    if b.get(nt..nt.checked_add(4)?)? != b"PE\0\0" {
        return None;
    }
    let sections = usize::from(u16_at(nt + 6)?);
    let optional = nt + 24;
    let optional_size = usize::from(u16_at(nt + 20)?);
    let (count_at, dirs) = match u16_at(optional)? {
        0x10b => (optional + 92, optional + 96),
        0x20b => (optional + 108, optional + 112),
        _ => return None,
    };
    let count = u32_at(count_at)? as usize;
    let table = optional.checked_add(optional_size)?;
    let offset = |rva: u32| -> Option<usize> {
        (0..sections.min(96)).find_map(|i| {
            let h = table + i * 40;
            let (size, va, raw, at) = (u32_at(h + 8)?, u32_at(h + 12)?, u32_at(h + 16)?, u32_at(h + 20)?);
            let end = va.checked_add(size.max(raw))?;
            (rva >= va && rva < end).then(|| (at as usize).checked_add((rva - va) as usize)).flatten()
        })
    };
    let name = |rva: u32| -> Option<String> {
        let start = offset(rva)?;
        let rest = b.get(start..)?;
        let len = rest.iter().take(256).position(|c| *c == 0)?;
        Some(String::from_utf8_lossy(&rest[..len]).into_owned())
    };
    let mut out = Vec::new();
    // The import directory (1): 20-byte entries, the name at 12. The delay-load one (13): 32-byte
    // entries, the name at 4, an address in the image when bit 0 of the first field is set.
    for (dir, size, name_at) in [(1usize, 20usize, 12usize), (13, 32, 4)] {
        if dir >= count {
            continue;
        }
        let rva = u32_at(dirs + dir * 8)?;
        if rva == 0 {
            continue;
        }
        let Some(mut at) = offset(rva) else { continue };
        for _ in 0..MOST {
            let entry = b.get(at..at.checked_add(size)?)?;
            if entry.iter().all(|c| *c == 0) {
                break;
            }
            if dir == 13 && u32_at(at)? & 1 == 0 {
                at += size;
                continue;
            }
            if let Some(n) = name(u32_at(at + name_at)?) {
                out.push(n);
            }
            at += size;
        }
    }
    Some(out)
}

/// The Visual C++ runtime DLLs a PE file imports, which aren't on a computer without the
/// redistributable (WM1042). The universal C runtime (`ucrtbase.dll`, `api-ms-win-crt-*.dll`) isn't
/// one of them: Windows 10 and later have it, and nothing older runs a server.
pub fn vc_runtime(b: &[u8]) -> Vec<String> {
    let needs = |n: &str| {
        let n = n.to_ascii_lowercase();
        (n.starts_with("vcruntime") || n.starts_with("msvcp")) && n.ends_with(".dll")
    };
    pe_imports(b).unwrap_or_default().into_iter().filter(|n| needs(n)).collect()
}

/// [`lacks_vc_runtime`] for a file on its own: any import of the Visual C++ runtime counts.
pub fn needs_vc_runtime(path: &str, bytes: &[u8]) -> Option<Diagnostic> {
    lacks_vc_runtime(path, bytes, [])
}

/// Says why a package can't hold a Windows program or library (WM1042), or nothing: it imports a DLL
/// of the Visual C++ runtime that isn't in its own folder among `package`, the package's files. Only
/// `.exe` and `.dll` files are looked at.
pub fn lacks_vc_runtime<'a>(path: &str, bytes: &[u8], package: impl IntoIterator<Item = &'a str>) -> Option<Diagnostic> {
    let lower = path.to_ascii_lowercase();
    if !lower.ends_with(".exe") && !lower.ends_with(".dll") {
        return None;
    }
    let mut found = vc_runtime(bytes);
    if !found.is_empty() {
        // Windows doesn't tell small letters from capitals.
        let package: HashSet<String> = package.into_iter().map(str::to_ascii_lowercase).collect();
        let folder = lower.rfind('/').map_or("", |i| &lower[..=i]);
        found.retain(|dll| !package.contains(&format!("{folder}{}", dll.to_ascii_lowercase())));
    }
    (!found.is_empty()).then(|| Diagnostic::new(&WM1042, format!("{path} imports {}", found.join(", "))).at(path, ""))
}

/// Whether a licence expression has a part under a GPL, LGPL or AGPL licence.
pub fn copyleft(license: &str) -> bool {
    witty_credits::Expr::parse(license)
        .is_ok_and(|x| x.ids().iter().any(|i| ["GPL-*", "LGPL-*", "AGPL-*"].iter().any(|p| witty_credits::matches(p, i))))
}

fn walk(dir: &Path, under: &str, f: &mut impl FnMut(&str)) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(kind) = e.file_type() else { continue };
        let made = ["target", "node_modules"].contains(&name.as_str());
        // Packages are put in the project's own dist. What else is in it is the module's.
        if under == "dist" && [".wmod", ".new"].iter().any(|e| name.ends_with(e)) {
            continue;
        }
        if name.starts_with('.') || (kind.is_dir() && made) {
            continue;
        }
        let path = if under.is_empty() { name } else { format!("{under}/{name}") };
        if kind.is_dir() {
            walk(&e.path(), &path, f);
        } else if kind.is_file() {
            f(&path); // never a link: it could lead anywhere
        }
    }
}

/// Whether an entry of a `beside` list is one: `*.` and 1 to 16 letters or digits, or an exact name
/// that is a plain file name, which has no separator, `..`, `:`, `*`, `?` or control character and is
/// at most 255 bytes. The same rule is [`beside_name`]'s, so a host holds a module to what check let in.
pub fn beside_pattern(p: &str) -> bool {
    match p.strip_prefix("*.") {
        Some(ext) => (1..=16).contains(&ext.len()) && ext.bytes().all(|c| c.is_ascii_alphanumeric()),
        None => plain_name(p) && !p.contains(['*', '?']),
    }
}

/// Whether a text is a plain file name: not empty, not `.` or `..`, at most 255 bytes, with no `/`,
/// `\\` or `:` and no control character (a `:` names a stream of a file on Windows).
pub fn plain_name(n: &str) -> bool {
    !n.is_empty() && n != "." && n != ".." && n.len() <= 255 && !n.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
}

/// Whether a file name is one a `beside` list allows: it is a plain file name, and equals an exact
/// entry or ends in a `*.ext` entry's extension with something before the dot, without regard to ASCII case.
pub fn beside_name(list: &[String], name: &str) -> bool {
    plain_name(name)
        && list.iter().any(|p| match p.strip_prefix("*.") {
            Some(ext) => {
                name.len() > ext.len() + 1
                    && name.as_bytes()[name.len() - ext.len() - 1] == b'.'
                    && name.as_bytes()[name.len() - ext.len()..].eq_ignore_ascii_case(ext.as_bytes())
            }
            None => p.eq_ignore_ascii_case(name),
        })
}

struct Checker<'a> {
    dir: &'a Path,
    text: &'a str,
    m: &'a Manifest,
    found: Vec<Diagnostic>,
}

impl Checker<'_> {
    fn bad(&mut self, code: &Code, at: &str, message: impl Into<String>) {
        self.found.push(Diagnostic::new(code, message).at(FILE, at).locate(self.text));
    }

    fn bad_in(&mut self, code: &Code, file: &str, at: &str, message: impl Into<String>) {
        let mut d = Diagnostic::new(code, message).at(file, at);
        if !at.is_empty() {
            d = d.locate(&std::fs::read_to_string(self.dir.join(file)).unwrap_or_default());
        }
        self.found.push(d);
    }

    /// Every `kinds` names a kind there is.
    fn kinds(&mut self) {
        let m = self.m;
        let own = m.declares.library_kinds.iter().chain(&m.declares.media_kinds);
        let known: HashSet<&str> = crate::parental::KINDS.into_iter().chain(own.map(|k| k.id.as_str())).collect();
        let e = &m.extends;
        let entries = [("menus", &e.menus), ("actions", &e.actions)];
        let mut said: Vec<(&str, usize, &Vec<String>)> =
            entries.iter().flat_map(|(key, l)| l.iter().enumerate().map(move |(i, x)| (*key, i, &x.kinds))).collect();
        for (key, l) in [("players", &e.players), ("readers", &e.readers)] {
            said.extend(l.iter().enumerate().map(|(i, x)| (key, i, &x.kinds)));
        }
        for (key, i, kinds) in said {
            for (j, k) in kinds.iter().enumerate().filter(|(_, k)| !known.contains(k.as_str())) {
                self.bad(&WM1099, &pointer!["extends", key, i, "kinds", j], format!("there is no kind {k:?}"));
            }
        }
    }

    /// Every `launch` written in a screens file opens a package the manifest lists.
    fn launches(&mut self) {
        for (file, screens) in crate::parental::screens(self.dir, self.m) {
            let mut todo = vec![(String::new(), &screens)];
            while let Some((at, v)) = todo.pop() {
                match v {
                    serde_json::Value::Object(o) => {
                        let package = v["params"]["android"]["package"].as_str().unwrap_or_default();
                        if v["type"] == "launch" && !self.m.launches.iter().any(|l| l.android == package) {
                            self.bad_in(&WM1098, &file, &at, format!("{package:?} isn't in launches"));
                        }
                        todo.extend(o.iter().map(|(k, v)| (format!("{at}/{}", k.replace('~', "~0").replace('/', "~1")), v)));
                    }
                    serde_json::Value::Array(a) => todo.extend(a.iter().enumerate().map(|(i, v)| (format!("{at}/{i}"), v))),
                    _ => {}
                }
            }
        }
    }

    /// What the parental switches guard, and what they should.
    fn parental(&mut self, routes: Option<&Doc>) {
        use crate::parental::Finding;
        let screens = crate::parental::screens(self.dir, self.m);
        for f in crate::parental::findings(self.m, routes, &screens) {
            match f {
                Finding::Unknown { file, at, said } => {
                    let why = format!("there is no switch {said:?} in declares.parental");
                    if file == FILE { self.bad(&WM1095, &at, why) } else { self.bad_in(&WM1095, &file, &at, why) }
                }
                Finding::GuardsNothing { place, id } => {
                    let d = Diagnostic::new(&WM1096, format!("the switch {id:?} guards nothing"));
                    self.found.push(d.at(FILE, pointer!["declares", "parental", place]).locate(self.text).warning());
                }
                Finding::Unguarded { part, name, switches, users } => {
                    let switches = switches.into_iter().collect::<Vec<_>>().join(", ");
                    let why = format!(
                        "the {} {name} is used only by what the switch {switches} guards ({}), and isn't guarded by it",
                        format!("{part:?}").to_lowercase(),
                        users.join(", ")
                    );
                    self.found.push(Diagnostic::new(&WM1097, why).at(FILE, "/declares/parental").locate(self.text).warning());
                }
            }
        }
    }

    fn permissions(&mut self) {
        let mut seen = HashSet::new();
        for (i, p) in self.m.permissions.iter().enumerate() {
            if !seen.insert(&p.capability) {
                self.bad(&WM2005, &pointer!["permissions", i, "capability"], format!("{} is asked for twice", p.capability));
            }
            for (j, image) in p.images.iter().enumerate() {
                let (name, digest) = image.split_once('@').map_or((image.as_str(), false), |(n, _)| (n, true));
                let tag = name.rsplit('/').next().and_then(|last| last.split_once(':')).map(|(_, t)| t);
                if !digest && tag.is_none_or(|t| t == "latest") {
                    self.bad(&WM1092, &pointer!["permissions", i, "images", j], format!("{image} has no tag that stays, and no digest"));
                }
            }
            for name in p.program_limits.keys().filter(|n| !p.programs.contains(n)) {
                self.bad(
                    &WM1074,
                    &pointer!["permissions", i, "programLimits", name],
                    format!("{name} isn't in programs, so nothing would be held to its limits"),
                );
            }
        }
        for (name, p) in &self.m.processes {
            for (i, c) in p.permissions.iter().flatten().enumerate().filter(|(_, c)| !seen.contains(c)) {
                self.bad(
                    &WM2004,
                    &pointer!["processes", name, "permissions", i],
                    format!("the process {name} asks for {c}, which the module doesn't"),
                );
            }
            if p.opt_in.is_empty() {
                continue;
            }
            let at = pointer!["processes", name, "optIn"];
            let c = &p.opt_in;
            let why = if !self.m.permission(c).is_some_and(|q| q.optional) {
                format!("the process {name} runs only with {c}, which isn't an optional permission of the module")
            } else if !self.m.capabilities(name).contains(c) {
                format!("the process {name} runs only with {c}, and has to list it in its own permissions")
            } else if p.run == "always" {
                format!("the process {name} always runs, so it can't wait for an administrator to grant {c}")
            } else {
                continue;
            };
            self.bad(&WM1031, &at, why);
        }
    }

    /// The ports a module may bind: their shape, and what they need.
    fn ports(&mut self) {
        const MOST_RANGES: usize = 4;
        const MOST_PORTS: u64 = 1024;
        let mut taken: Vec<(String, u32, u32)> = vec![];
        let mut total = 0u64;
        for (i, p) in self.m.permissions.iter().enumerate() {
            if !p.ports.is_empty() && p.capability == "network" && !p.any {
                self.bad(
                    &WM2008,
                    &pointer!["permissions", i, "ports"],
                    "network reaches only its hosts; ports need network.listen.lan or any",
                );
            }
            for (j, r) in p.ports.iter().enumerate() {
                let at = pointer!["permissions", i, "ports", j];
                if r.from > r.to {
                    self.bad(&WM1018, &at, format!("{}..{} runs backwards", r.from, r.to));
                    continue;
                }
                if let Some((_, a, b)) = taken.iter().find(|(proto, a, b)| *proto == r.protocol && r.from <= *b && *a <= r.to) {
                    self.bad(&WM1018, &at, format!("{} {}..{} overlaps {a}..{b}", r.protocol, r.from, r.to));
                }
                taken.push((r.protocol.clone(), r.from, r.to));
                total += u64::from(r.to - r.from) + 1;
                if taken.len() > MOST_RANGES {
                    self.bad(&WM1018, &at, format!("more than {MOST_RANGES} ranges"));
                } else if total > MOST_PORTS {
                    self.bad(&WM1018, &at, format!("more than {MOST_PORTS} ports in all"));
                }
            }
        }
    }

    /// The names a module may write beside an item: the list and the capability go together, and each
    /// entry is a pattern a host can hold the module to.
    fn beside(&mut self) {
        const MOST: usize = 16;
        for (i, p) in self.m.permissions.iter().enumerate() {
            let at = pointer!["permissions", i, "beside"];
            if p.capability != "files.writeBeside" {
                if !p.beside.is_empty() {
                    self.bad(&WM1043, &at, format!("beside is for files.writeBeside, not {}", p.capability));
                }
                continue;
            }
            if p.beside.is_empty() {
                self.bad(&WM1043, &pointer!["permissions", i], "files.writeBeside needs beside, the names it may write");
                continue;
            }
            if p.beside.len() > MOST {
                self.bad(&WM1044, &at, format!("{} entries, at most {MOST}", p.beside.len()));
            }
            let mut seen = HashSet::new();
            for (j, pattern) in p.beside.iter().enumerate() {
                let at = pointer!["permissions", i, "beside", j];
                if !beside_pattern(pattern) {
                    self.bad(&WM1044, &at, format!("{pattern:?} is neither a plain file name nor *. and 1 to 16 letters or digits"));
                } else if !seen.insert(pattern.to_ascii_lowercase()) {
                    self.bad(&WM1044, &at, format!("{pattern:?} is listed twice"));
                }
            }
        }
    }

    /// The module's list of native files, and the capability that goes with it.
    fn native(&mut self) {
        let file = self.m.native.clone();
        if file.is_empty() {
            if let Some(i) = self.m.permissions.iter().position(|p| p.capability == "native.run") {
                self.bad(&WM1019, &pointer!["permissions", i], "native.run needs the list of native files: name it in native");
            }
            return;
        }
        self.needs("native.run", "/native", "a list of native files");
        if self.path(&file, "/native", false).is_none() {
            return;
        }
        let Some(list) = self.json(&file) else { return };
        let wrong = witty_schemas::check_native(&list);
        for m in &wrong {
            self.bad_in(&WM1003, &file, &m.pointer, m.message.clone());
        }
        if !wrong.is_empty() {
            return;
        }
        let mut seen = HashSet::new();
        for (i, e) in list.as_array().into_iter().flatten().enumerate() {
            let key = ["name", "os", "arch"].map(|k| e[k].as_str().unwrap_or_default().to_owned());
            if !seen.insert(key.clone()) {
                self.bad_in(&WM1019, &file, &pointer![i], format!("{} for {} {} is listed twice", key[0], key[1], key[2]));
            }
        }
    }

    /// The programs it has started in rooms, and the capabilities that go with them.
    fn rooms(&mut self) {
        let m = self.m;
        if m.rooms.is_empty() {
            if let Some(i) = m.permissions.iter().position(|p| p.capability == "rooms.run") {
                self.bad(&WM1100, &pointer!["permissions", i], "rooms.run needs a room: list its program in rooms");
            }
            return;
        }
        self.needs("rooms.run", "/rooms", "starting programs in rooms");
        if m.rooms.values().all(|r| r.program.native.is_empty()) {
            return;
        }
        self.needs("native.run", "/rooms", "a room whose program is in native.json");
        let list = if m.native.is_empty() { None } else { self.json(&m.native) };
        for (name, r) in m.rooms.iter().filter(|(_, r)| !r.program.native.is_empty()) {
            let native = &r.program.native;
            let listed = list.as_ref().and_then(Value::as_array).into_iter().flatten().any(|e| {
                let called = e["name"].as_str().unwrap_or_default();
                e["kind"] == "program" && (called == native || e["os"] == "windows" && called.strip_suffix(".exe") == Some(native))
            });
            if !listed {
                self.bad(&WM1100, &pointer!["rooms", name, "program", "native"], format!("native.json lists no program {native:?}"));
            }
        }
    }

    /// The bundled native parts: their credits, their files, and what may be packed at all. In a package, only the
    /// files of its own platform are looked for.
    fn bundled(&mut self, only: Option<&str>) {
        let m = self.m;
        let mut listed: HashSet<String> = HashSet::new();
        for (i, b) in m.bundled.iter().enumerate() {
            let at = pointer!["bundled", i];
            let what = if b.name.is_empty() { format!("entry {i} of bundled") } else { b.name.clone() };
            let fields = [("name", &b.name), ("version", &b.version), ("license", &b.license), ("source", &b.source), ("text", &b.text)];
            let missing: Vec<&str> = fields.iter().filter(|(_, v)| v.trim().is_empty()).map(|(k, _)| *k).collect();
            if !missing.is_empty() {
                self.bad(&WM1037, &at, format!("{what} doesn't say its {}", missing.join(", ")));
            }
            for (k, f) in [("text", &b.text), ("offer", &b.offer)] {
                if !f.is_empty() && !self.dir.join(f).is_file() {
                    self.bad(&WM1037, &format!("{at}/{k}"), format!("{what}: {f} isn't in the module"));
                }
            }
            match witty_credits::Expr::parse(&b.license) {
                Err(why) if !b.license.is_empty() => {
                    self.bad(&WM1037, &format!("{at}/license"), format!("{what}: {:?} isn't an SPDX expression: {why}", b.license));
                }
                Ok(_) if copyleft(&b.license) && !b.source.starts_with("https://") && b.offer.is_empty() => {
                    self.bad(&WM1038, &at, format!("{what} is under {}, and has neither an https source nor an offer", b.license));
                }
                _ => {}
            }
            for (platform, list) in &b.files {
                for (j, f) in list.iter().enumerate() {
                    let at = pointer!["bundled", i, "files", platform, j];
                    if !f.starts_with(&format!("{BUNDLED}/{platform}/")) {
                        self.bad(&WM1036, &at, format!("{f} isn't under {BUNDLED}/{platform}/"));
                    } else if only.is_some_and(|p| p != platform) {
                        // In another platform's package.
                    } else if f.ends_with('/') {
                        // A folder: every file under it is listed.
                        let tree = files(self.dir, &format!("{f}**"));
                        if tree.is_empty() {
                            self.bad(&WM1036, &at, format!("the folder {f} isn't in the module, or holds no file"));
                        }
                        listed.extend(tree);
                    } else if !self.dir.join(f).is_file() {
                        self.bad(&WM1036, &at, format!("{f} isn't in the module"));
                    }
                    listed.insert(f.clone());
                }
            }
        }
        // A helper's program, built or put there by hand, is the module's own.
        let helper = |f: &str| {
            let mut parts = f.splitn(3, '/');
            let (Some(BUNDLED), Some(_), Some(file)) = (parts.next(), parts.next(), parts.next()) else { return false };
            m.processes
                .iter()
                .filter(|(_, p)| p.helper)
                .any(|(n, p)| file == p.program(n) || file.strip_suffix(".exe") == Some(p.program(n)))
        };
        let under = files(self.dir, &format!("{BUNDLED}/**"));
        let packed = packed(self.dir, m);
        for f in &under {
            if !listed.contains(f) && !helper(f) {
                self.bad(&WM1036, "/bundled", format!("{f} is under {BUNDLED}/, and no entry of bundled lists it"));
            }
        }
        for f in packed.iter().filter(|f| is_library(f) && !listed.contains(*f)) {
            self.bad(&WM1036, "/bundled", format!("{f} is a shared library, and no entry of bundled lists it"));
        }
        let whole: Vec<&str> = under.iter().chain(&packed).map(String::as_str).collect();
        for f in under.iter().chain(&packed) {
            if let Some(d) = refuse(f) {
                self.found.push(d);
            }
            let lower = f.to_ascii_lowercase();
            if (lower.ends_with(".exe") || lower.ends_with(".dll"))
                && let Some(d) = std::fs::read(self.dir.join(f)).ok().and_then(|b| lacks_vc_runtime(f, &b, whole.iter().copied()))
            {
                self.found.push(d);
            }
        }
    }

    /// A process's program and a helper's arguments (WM1040).
    fn helpers(&mut self) {
        for (name, p) in &self.m.processes {
            let entry = pointer!["processes", name, "entry"];
            let e = &p.entry;
            if !e.is_empty() {
                let bad = e.starts_with('/')
                    || e.contains('\\')
                    || e.split('/').any(|part| part.is_empty() || part == "." || part == "..")
                    || e.split('/').next().is_some_and(|first| first.ends_with(':'));
                if bad {
                    let why = format!(
                        "the entry {e:?} of {name} has to be a relative path of folders and a file, with no .., no empty part and no drive"
                    );
                    self.bad(&WM1040, &entry, why);
                } else if e.split('/').any(|part| part.len() > 64 || !part.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)))
                {
                    let why = format!(
                        "the entry {e:?} of {name} has a name with more than letters, digits, dots, dashes and underscores, or over 64 of them"
                    );
                    self.bad(&WM1040, &entry, why);
                } else if e.contains('/') && !p.helper {
                    self.bad(&WM1040, &entry, format!("the entry {e:?} of {name} has a folder in it, and only a helper's program may"));
                }
            }
            let at = pointer!["processes", name, "args"];
            if !p.args.is_empty() && !p.helper {
                self.bad(&WM1040, &at, format!("{name} takes args, and only a helper (helper: true) does"));
            }
            if p.args.len() > MOST_ARGS {
                self.bad(&WM1040, &at, format!("{name} has {} args, and at most {MOST_ARGS} are allowed", p.args.len()));
            }
            for (i, a) in p.args.iter().enumerate() {
                let n = a.chars().count();
                if !(1..=MOST_ARG).contains(&n) {
                    self.bad(
                        &WM1040,
                        &pointer!["processes", name, "args", i],
                        format!("an arg of {name} has {n} characters, and has to have 1 to {MOST_ARG}"),
                    );
                }
            }
        }
    }
    // TODO(helper): media.read.direct is for a process that says `helper: true`. When the manifest has
    // that flag, check here that only such a process lists the capability (and that no other does), and
    // add its code. Until then the capability is checked as any other: it has to be a known one.

    fn needs(&mut self, capability: &str, at: &str, what: &str) {
        if self.m.permission(capability).is_none() {
            self.bad(&WM2002, at, format!("{what} needs the capability {capability}"));
        }
    }

    fn process(&mut self, name: &str, at: &str) {
        if name.is_empty() {
            if self.m.main().is_none() {
                self.bad(&WM1009, at, "no process of the module answers this");
            }
        } else if !self.m.processes.contains_key(name) {
            self.bad(&WM1005, at, format!("there is no process {name:?}"));
        }
    }

    /// Finds a file or folder the manifest names, or reports that it isn't there.
    fn path(&mut self, name: &str, at: &str, folder: bool) -> Option<PathBuf> {
        let here = self.dir.join(name);
        let real = here.canonicalize().ok().filter(|p| self.dir.canonicalize().is_ok_and(|d| p.starts_with(d)));
        match real {
            None => self.bad(&WM1004, at, format!("{name} isn't in the module")),
            Some(p) if p.is_dir() != folder => {
                self.bad(&WM1004, at, format!("{name} should be a {}", if folder { "folder" } else { "file" }))
            }
            Some(p) => return Some(p),
        }
        None
    }

    fn document(&mut self, name: &str, at: &str) -> Option<Doc> {
        let p = self.path(name, at, false)?;
        match std::fs::read_to_string(p).map_err(|e| e.to_string()).and_then(|t| Doc::load(&t)) {
            Ok(d) => Some(d),
            Err(e) => {
                self.bad_in(&WM3010, name, "", e);
                None
            }
        }
    }

    /// A provided feature's contract: the file is a contract in the form of schemas/7/feature.json,
    /// for this feature and this version.
    fn contract(&mut self, p: &crate::Provide, at: &str) {
        let Some(path) = self.path(&p.contract, &format!("{at}/contract"), false) else { return };
        let read = std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| e.to_string()));
        let doc = match read {
            Ok(d) => d,
            Err(e) => return self.bad_in(&WM3010, &p.contract, "", e),
        };
        for m in witty_schemas::check_feature(&doc) {
            self.bad_in(&WM3010, &p.contract, &m.pointer, m.message);
        }
        for (what, said, has) in [("name", &p.name, &doc["name"]), ("version", &p.version, &doc["version"])] {
            if has.as_str().is_some_and(|h| h != said) {
                self.bad_in(&WM3010, &p.contract, &format!("/{what}"), format!("provides says {said} but the contract is for {has}"));
            }
        }
    }

    fn routes(&mut self) -> Option<Doc> {
        if self.m.routes.is_empty() {
            return None;
        }
        let file = &self.m.routes;
        let d = self.document(file, "/routes")?;
        self.process("", "/routes");
        for op in &d.ops {
            let first = op.path.trim_start_matches('/').split('/').next().unwrap_or_default();
            if ["files", "settings", "views", "storage"].contains(&first) {
                let at = pointer!["paths", op.path];
                self.bad_in(&WM1032, file, &at, format!("{}: the server answers {first}/ itself", op.id));
            }
            // A route another process answers, such as one that needs much more memory now and then.
            if let Some(name) = op.ext.get("x-witty-process") {
                let at = format!("{}/x-witty-process", pointer!["paths", op.path, op.method.to_lowercase()]);
                match name.as_str() {
                    Some(n) if self.m.processes.contains_key(n) => {}
                    _ => self.bad_in(&WM1005, file, &at, format!("{} names the process {name}, which the manifest doesn't have", op.id)),
                }
            }
            if let Some(v) = op.ext.get("x-witty-test-setup") {
                let why = match v.as_str().and_then(|n| d.ops.iter().find(|o| o.id == n)) {
                    None => Some(format!("x-witty-test-setup names {v}, and no operation has that operationId")),
                    Some(o) if o.method == "GET" => Some(format!("{} only reads, so it sets nothing up", o.id)),
                    Some(o) if o.id == op.id => Some("it can't set itself up".to_owned()),
                    Some(_) if !op.codes.iter().any(|c| c.starts_with('4')) => {
                        Some("its document lists no 4xx, which it answers before it is set up".to_owned())
                    }
                    Some(_) => None,
                };
                if let Some(why) = why {
                    let at = pointer!["paths", op.path, op.method.to_lowercase(), "x-witty-test-setup"];
                    self.bad_in(&WM1075, file, &at, format!("{}: {why}", op.id));
                }
            }
            if let Some(v) = op.ext.get("x-witty-socket") {
                let auth = op.ext.get("x-witty-auth").and_then(Value::as_str).unwrap_or_default();
                let why = if *v != true {
                    Some("x-witty-socket has to be true")
                } else if op.method != "GET" {
                    Some("a socket is opened with GET")
                } else if !["user", "ticket"].contains(&auth) {
                    Some("a socket is for a person or a ticket: x-witty-auth user or ticket, and host is for the host's own reads only")
                } else {
                    None
                };
                if let Some(why) = why {
                    let at = pointer!["paths", op.path, op.method.to_lowercase(), "x-witty-socket"];
                    self.bad_in(&WM1017, file, &at, format!("{}: {why}", op.id));
                }
            }
            if op.max_body.is_some_and(|n| n == 0 || n > 4 << 30) || op.ext.get("x-witty-max-body").is_some_and(|v| v.as_u64().is_none()) {
                let at = pointer!["paths", op.path, op.method.to_lowercase(), "x-witty-max-body"];
                self.bad_in(&WM1021, file, &at, format!("{}: from 1 to 4294967296 bytes", op.id));
            }
            let auth = op.ext.get("x-witty-auth").and_then(Value::as_str).unwrap_or_default();
            let text = |v: &Value| v.as_str().map(str::to_owned);
            for (key, ok) in [
                (
                    "x-witty-timeout",
                    op.ext.get("x-witty-timeout").map(|v| text(v).and_then(|s| crate::duration(&s)).is_some_and(|d| !d.is_zero())),
                ),
                (
                    "x-witty-max-answer",
                    op.ext.get("x-witty-max-answer").map(|v| text(v).and_then(|s| crate::size(&s)).is_some_and(|n| n > 0)),
                ),
                ("x-witty-csp", op.ext.get("x-witty-csp").map(|v| v == "sandboxed-page" && auth == "ticket")),
                ("x-witty-confirm", op.ext.get("x-witty-confirm").map(|v| *v == true && ["user", "admin"].contains(&auth))),
            ] {
                if ok == Some(false) {
                    let at = pointer!["paths", op.path, op.method.to_lowercase(), key];
                    let why = format!("{}: {key} is {}, which it can't be here", op.id, op.ext[key]);
                    self.bad_in(&WM1078, file, &at, why);
                }
            }
            if !op.ext.get("x-witty-auth").and_then(Value::as_str).is_some_and(|a| ["user", "admin", "ticket", "host"].contains(&a)) {
                self.bad_in(
                    &WM3011,
                    file,
                    &pointer!["paths", op.path, op.method.to_lowercase()],
                    format!("{} doesn't say who may call it", op.id),
                );
            }
        }
        Some(d)
    }

    /// The module's own GitHub workflows: none may set up Go or run the API 6 tool.
    fn workflows(&mut self) {
        static GO: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
                r"(?i)\b(actions/setup-go|go\s+(?:run|install)\b|wittymodule/(?:cmd|kit|[a-z]+@)|github\.com/wittywilla/wittymodule\b)",
            )
            .expect("it is one")
        });
        let Ok(dir) = std::fs::read_dir(self.dir.join(".github/workflows")) else { return };
        let mut names: Vec<String> = dir
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|n| n.ends_with(".yml") || n.ends_with(".yaml"))
            .collect();
        names.sort();
        for n in names {
            let file = format!(".github/workflows/{n}");
            let text = std::fs::read_to_string(self.dir.join(&file)).unwrap_or_default();
            if let Some(m) = GO.find(&text) {
                let mut d = Diagnostic::new(&WM1071, format!("{file} uses {}", m.as_str())).at(&file, "");
                (d.line, d.col) = witty_diag::line_col(&text, m.start());
                self.found.push(d);
            }
        }
    }

    fn views(&mut self, built: bool) {
        static OUTSIDE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#"(?i)<(?:script|link|iframe|img|video|audio|source)\b[^>]*?\b(?:src|href)\s*=\s*["']?((?:https?:)?//[^"'\s>]+|/[^/"'\s>][^"'\s>]*)"#)
                .expect("it is one")
        });
        for (name, v) in &self.m.views {
            if v.fallback.is_null() {
                let d = Diagnostic::new(&WM7002, format!("the view {name:?} doesn't say what TVs without web pages show"));
                self.found.push(d.at(FILE, pointer!["views", name]).warning());
            }
            if !v.gives.is_empty() && v.display != "dialog" {
                self.bad(
                    &WM1016,
                    &pointer!["views", name, "gives"],
                    format!(
                        "the view {name:?} gives {} but its display is {:?}",
                        v.gives,
                        if v.display.is_empty() { "page" } else { &v.display }
                    ),
                );
            }
            for (i, h) in v.images.iter().enumerate() {
                if let Err(why) = https_origin(h) {
                    self.bad(&WM1015, &pointer!["views", name, "images", i], format!("{h:?} {why}"));
                }
            }
            for (i, k) in v.image_settings.iter().enumerate() {
                if let Err(why) = self.image_setting(k) {
                    self.bad(&WM1091, &pointer!["views", name, "imageSettings", i], format!("{k:?} {why}"));
                }
            }
            if !built {
                continue;
            }
            let at = pointer!["views", name, "root"];
            let page = format!("{}/index.html", v.root.trim_end_matches('/'));
            if self.path(&v.root, &at, true).is_none() {
                continue;
            }
            let Some(p) = self.path(&page, &at, false) else { continue };
            let text = std::fs::read_to_string(p).unwrap_or_default();
            for m in OUTSIDE.captures_iter(&text) {
                let mut d = Diagnostic::new(&WM7001, format!("the page loads {}", &m[1])).at(&page, "");
                (d.line, d.col) = witty_diag::line_col(&text, m.get(1).expect("matched").start());
                self.found.push(d);
            }
        }
    }

    /// Whether a setting can hold the address of a view's picture host.
    fn image_setting(&self, key: &str) -> Result<(), String> {
        let text = std::fs::read_to_string(self.dir.join(&self.m.settings)).unwrap_or_default();
        let schema: Value = serde_json::from_str(&text).unwrap_or_default();
        let p = &schema["properties"][key];
        if p.is_null() {
            return Err("isn't a property of the module's settings".into());
        }
        let template = p["format"] == "address-template";
        if p["type"] != "string" || (p["format"] != "uri" && !template) {
            return Err("isn't a string of format uri or address-template".into());
        }
        if p.get(witty_schemas::SCOPE).is_some_and(|s| *s != "server") {
            return Err("is set by each person, and only an administrator may choose the host".into());
        }
        if p["x-witty-secret"] == true || p["writeOnly"] == true {
            return Err("is secret, and the view's content rules show it".into());
        }
        match p["default"].as_str().filter(|d| !d.is_empty()) {
            Some(d) => picture_origins(d, template).map(drop).map_err(|why| format!("has a default that {why}")),
            None => Ok(()),
        }
    }

    fn view(&mut self, name: &str, at: &str) {
        if !self.m.views.contains_key(name) {
            self.bad(&WM1006, at, format!("there is no view {name:?}"));
        }
    }

    fn run(&mut self, r: &Run, at: &str, ops: &HashSet<String>) {
        if let Some(c) = r.call.as_ref().filter(|c| !ops.contains(*c)) {
            self.bad(&WM1007, &format!("{at}/call"), format!("no route has the operationId {c:?}"));
        }
        if let Some(v) = &r.view {
            self.view(v, &format!("{at}/view"));
        }
    }

    /// `gets` are the GET routes a person or a ticket may ask for, each with whether it takes `item`.
    fn extends(&mut self, ops: &HashSet<String>, gets: &HashMap<String, bool>) {
        let e = &self.m.extends;
        let lists: [(&str, &[Contribution]); 4] =
            [("menus", &e.menus), ("actions", &e.actions), ("playerControls", &e.player_controls), ("setup", &e.setup)];
        for (point, list) in lists {
            let mut seen = HashSet::new();
            for (i, x) in list.iter().enumerate() {
                if !seen.insert(&x.id) {
                    self.bad(&WM1008, &pointer!["extends", point, i, "id"], format!("{:?} is already an entry", x.id));
                }
                self.run(&x.run, &pointer!["extends", point, i, "run"], ops);
            }
        }
        let mut seen = HashSet::new();
        for (i, j) in e.jobs.iter().enumerate() {
            if !seen.insert(&j.id) {
                self.bad(&WM1008, &pointer!["extends", "jobs", i, "id"], format!("{:?} is already a job", j.id));
            }
            self.process(&j.process, &pointer!["extends", "jobs", i, "process"]);
            if j.every.is_empty() && j.after.is_empty() && j.at.is_empty() && !j.at_start && !j.by_hand {
                self.bad(&WM1010, &pointer!["extends", "jobs", i], format!("the job {:?} never runs", j.id));
            }
            if !j.after.is_empty() && !crate::duration(&j.after).is_some_and(|d| !d.is_zero() && d <= crate::JOB_AFTER_MOST) {
                self.bad(
                    &WM1051,
                    &pointer!["extends", "jobs", i, "after"],
                    format!("the job {:?} waits {:?}, which isn't from 1ms to 24h", j.id, j.after),
                );
            }
        }
        if e.doctor {
            // What it finds is its own: no way to check from here what it will answer.
            self.process("", "/extends/doctor");
        }
        if let Some(s) = &e.scan {
            self.process(&s.process, "/extends/scan/process");
            if !s.extensions.is_empty() && !s.identify {
                self.bad(&WM1011, "/extends/scan/extensions", "nothing is sent to scanIdentify without identify");
            }
            if s.batch && !s.identify {
                self.bad(&WM1034, "/extends/scan/batch", "nothing is sent to scanIdentifyBatch without identify");
            }
            if !s.hashes.is_empty() && !s.identify {
                self.bad(&WM1035, "/extends/scan/hashes", "nothing is sent to be hashed without identify");
            }
            if !s.facets.is_empty() && !s.describe {
                self.bad(&WM1012, "/extends/scan/facets", "nothing fills the facets without describe");
            }
            let mut seen = HashSet::new();
            for (i, f) in s.facets.iter().enumerate() {
                if !seen.insert(&f.id) {
                    self.bad(&WM1008, &pointer!["extends", "scan", "facets", i, "id"], format!("{:?} is already a facet", f.id));
                }
            }
        }
        for (i, x) in e.setup.iter().enumerate() {
            for (key, other) in [("after", &x.after), ("before", &x.before)] {
                let known = SETUP_ANCHORS.contains(&other.as_str()) || e.setup.iter().any(|o| o.id == *other);
                if !other.is_empty() && (*other == x.id || !known) {
                    self.bad(&WM1022, &pointer!["extends", "setup", i, key], format!("there is no other setup step {other:?}"));
                }
            }
            if !x.after.is_empty() && !x.before.is_empty() {
                self.bad(&WM1022, &pointer!["extends", "setup", i, "before"], "a step comes after another or before one, not both");
            }
        }
        self.saves();
        for (i, g) in self.m.settings_pages.iter().enumerate() {
            if g.hidden && g.launch.is_empty() {
                let why = format!("{:?} hides a section and opens nothing in its place", g.id);
                self.bad(&WM1080, &pointer!["settingsPages", i, "hidden"], why);
            }
        }
        if let Some(v) = &e.visualizer {
            for (k, name) in [
                ("effects", &v.effects),
                ("library", &v.library),
                ("transitions", &v.transitions),
                ("palettes", &v.palettes),
                ("guard", &v.guard),
            ] {
                if !name.is_empty() {
                    let folder = self.dir.join(name).is_dir();
                    self.path(name, &pointer!["extends", "visualizer", k], folder);
                }
            }
        }
        let mut seen = HashSet::new();
        for (i, t) in self.m.declares.log_topics.iter().enumerate() {
            if !seen.insert(&t.id) {
                self.bad(&WM1008, &pointer!["declares", "logTopics", i, "id"], format!("{:?} is already a log topic", t.id));
            }
        }
        let mut seen = HashSet::new();
        for (i, g) in self.m.settings_pages.iter().enumerate() {
            if !seen.insert(&g.id) {
                self.bad(&WM1008, &pointer!["settingsPages", i, "id"], format!("{:?} is already a settings page", g.id));
            }
        }
        if let Some(d) = &e.diagnose {
            self.diagnose(d);
        }
        let mut seen = HashSet::new();
        for (i, c) in e.checks.iter().enumerate() {
            if !seen.insert(&c.id) {
                self.bad(&WM1008, &pointer!["extends", "checks", i, "id"], format!("{:?} is already a check", c.id));
            }
            self.process(&c.process, &pointer!["extends", "checks", i, "process"]);
        }
        let lists: [(&str, &[Opens]); 2] = [("players", &e.players), ("readers", &e.readers)];
        for (point, list) in lists {
            for (i, x) in list.iter().enumerate() {
                if point == "readers" || !x.view.is_empty() {
                    self.view(&x.view, &pointer!["extends", point, i, "view"]);
                }
                if point == "players" {
                    let at = pointer!["extends", point, i];
                    if x.open && !x.stream.is_empty() {
                        self.bad(&WM1090, &at, "stream and open both say what the app's own player plays");
                    } else if !x.open && x.stream.is_empty() && x.view.is_empty() {
                        self.bad(&WM1090, &at, "it has no view, no stream and not open");
                    }
                    if x.open {
                        self.process("", &format!("{at}/open"));
                    }
                }
                if x.stream.is_empty() {
                    continue;
                }
                let at = pointer!["extends", point, i, "stream"];
                if !ops.contains(&x.stream) {
                    self.bad(&WM1007, &at, format!("no route has the operationId {:?}", x.stream));
                } else {
                    match gets.get(&x.stream) {
                        None => self.bad(&WM1020, &at, format!("{} isn't a GET route for a person or a ticket", x.stream)),
                        Some(false) => {
                            self.bad(&WM1020, &at, format!("{} takes no parameter named item, which the host fills in", x.stream));
                        }
                        Some(true) => {}
                    }
                }
            }
        }
    }

    /// A reader that says book needs the four routes that answer the book half of the reader bridge, and may
    /// have a fifth for the words of a page.
    fn book(&mut self, routes: Option<&Doc>) {
        let Some(first) = self.m.extends.readers.iter().position(|r| r.book) else { return };
        let at = pointer!["extends", "readers", first, "book"];
        const NEEDS: [(&str, &str, &str, Option<&str>); 5] = [
            ("readerInfo", "GET", "/reader/{item}/info", None),
            ("readerPage", "GET", "/reader/{item}/pages/{n}", None),
            ("readerChapter", "GET", "/reader/{item}/chapter", Some("path")),
            ("readerSearch", "GET", "/reader/{item}/search", Some("q")),
            ("readerWords", "GET", "/reader/{item}/pages/{n}/words", None),
        ];
        for (id, method, path, query) in NEEDS {
            let want = format!(
                "{id} is {method} {path}{}, x-witty-auth host",
                query.map(|q| format!(" with a query parameter {q}")).unwrap_or_default()
            );
            match routes.and_then(|d| d.ops.iter().find(|o| o.id == id)) {
                None if id == "readerWords" => {}
                None => self.bad(&WM1033, &at, format!("the routes document has no operation {id}: add {want}")),
                Some(o) => {
                    let host = o.ext.get("x-witty-auth").and_then(Value::as_str) == Some("host");
                    let q = query.is_none_or(|q| o.params.iter().any(|p| p.name == q && p.place == witty_doc::Place::Query));
                    if o.method != method || o.path != path || !host || !q {
                        self.bad(&WM1033, &at, format!("{id} is {} {}, but a book reader needs {want}", o.method, o.path));
                    }
                }
            }
        }
    }

    /// extends.diagnose: its process can answer it and be told to stop, its kinds can be offered,
    /// and its options are a settings-like schema.
    fn diagnose(&mut self, d: &crate::Diagnose) {
        const MOST_KINDS: usize = 32;
        self.process(&d.process, "/extends/diagnose/process");
        self.needs("diagnose", "/extends/diagnose", "diagnosing what an administrator picks");
        let name = if d.process.is_empty() { self.m.main().unwrap_or("main").to_owned() } else { d.process.clone() };
        if self.m.processes.contains_key(&name) && !self.m.capabilities(&name).iter().any(|c| c == "diagnose") {
            self.bad(
                &WM1072,
                "/extends/diagnose/process",
                format!("the process {name:?} that answers it doesn't have the diagnose permission"),
            );
        }
        if !self.m.events.subscribe.iter().any(|s| s.r#type == "task.cancelled") {
            self.bad(&WM1072, "/extends/diagnose", "nothing tells the module to stop a diagnose: subscribe to task.cancelled");
        }
        if d.kinds.is_empty() || d.kinds.len() > MOST_KINDS {
            self.bad(&WM1073, "/extends/diagnose/kinds", format!("{} kinds: from 1 to {MOST_KINDS}", d.kinds.len()));
        }
        static ENDING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\.[a-z0-9]{1,10}$").expect("it is one"));
        let plain = |m: &str| !m.is_empty() && m != "." && m != ".." && !m.contains(['/', '\\']) && !m.chars().any(char::is_control);
        let mut seen = HashSet::new();
        for (i, k) in d.kinds.iter().enumerate() {
            if !seen.insert(&k.name) {
                self.bad(&WM1008, &pointer!["extends", "diagnose", "kinds", i, "name"], format!("{:?} is already a kind", k.name));
            }
            for (j, m) in k.markers.iter().enumerate() {
                if !plain(m) {
                    self.bad(&WM1073, &pointer!["extends", "diagnose", "kinds", i, "markers", j], format!("{m:?} isn't a plain name"));
                }
            }
            for (j, x) in k.extensions.iter().enumerate() {
                if !ENDING.is_match(x) {
                    self.bad(
                        &WM1073,
                        &pointer!["extends", "diagnose", "kinds", i, "extensions", j],
                        format!("{x:?} isn't an ending such as .iso"),
                    );
                }
            }
        }
        if !d.options.is_empty() {
            self.schema(&d.options, "/extends/diagnose/options");
            let read = std::fs::read_to_string(self.dir.join(&d.options)).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
            if read.is_some_and(|s| s["type"] != "object" || !s["properties"].is_object()) {
                self.bad(&WM1072, "/extends/diagnose/options", format!("{} isn't an object with properties, as settings are", d.options));
            }
        }
    }

    fn features(&mut self) {
        for (i, p) in self.m.provides.iter().enumerate() {
            let at = pointer!["provides", i];
            self.contract(p, &at);
            self.process(&p.process, &at);
            self.needs("features.provide", &at, "offering a shared feature");
        }
        for i in 0..self.m.uses.len() {
            self.needs("features.use", &pointer!["uses", i], "using a shared feature");
        }
    }

    fn events(&mut self) {
        // Each event the host sends, with the capability a module needs to subscribe to it, or an empty string.
        static HOST: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
            Doc::load(witty_schemas::HOST_API).expect("the SDK's own").events.into_iter().map(|e| (e.name, e.capability)).collect()
        });
        const DELETED: &str = "user.deleted";
        const KINDS: [&str; 5] =
            ["library.item.added", "library.item.changed", "library.item.removed", "library.items.changed", "library.removed"];
        for (i, s) in self.m.events.subscribe.iter().enumerate() {
            let at = pointer!["events", "subscribe", i];
            self.process(&s.process, &at);
            if !s.kinds.is_empty() && !KINDS.contains(&s.r#type.as_str()) {
                self.bad(&WM1076, &format!("{at}/kinds"), format!("{} has no kind, so none would come", s.r#type));
            }
            let first = s.r#type.split('.').next().unwrap_or_default();
            // <feature>.<type>: a feature's name has two to four parts, a type one.
            let feature = s.r#type.rsplit_once('.').map(|(f, _)| f).filter(|f| f.contains('.'));
            let known = |f: &str| self.m.uses.iter().any(|u| u.name == f) || self.m.provides.iter().any(|p| p.name == f);
            if feature.is_some_and(known) {
                continue;
            }
            if HOST.keys().any(|h| h.split('.').next() == Some(first)) {
                match HOST.get(&s.r#type) {
                    None => self.bad(&WM3012, &at, format!("the host doesn't send {}", s.r#type)),
                    // One of several capabilities, such as tasks|diagnose.
                    Some(c) if !c.is_empty() && !c.split('|').any(|one| self.m.permission(one).is_some()) => {
                        self.needs(&c.replace('|', " or "), &at, &format!("hearing {}", s.r#type));
                    }
                    Some(_) => {}
                }
            } else if let Some(f) = feature {
                self.bad(&WM1026, &at, format!("{f} is neither in uses nor in provides, so {} would never come", s.r#type));
            }
        }
        let personal = self.m.data.as_ref().is_some_and(|d| d.personal);
        if personal && !self.m.events.subscribe.iter().any(|s| s.r#type == DELETED) {
            self.bad(&WM3012, "/data/personal", format!("data about people needs a subscription to {DELETED}, to delete it"));
        }
        for (i, e) in self.m.events.emit.iter().enumerate() {
            let at = pointer!["events", "emit", i];
            self.needs("events.emit", &at, "sending events");
            self.schema(&e.schema, &format!("{at}/schema"));
        }
    }

    /// What a setup step saves is a property of the settings.
    fn saves(&mut self) {
        let m = self.m;
        if m.extends.setup.iter().all(|s| s.saves.is_empty()) {
            return;
        }
        let schema = std::fs::read_to_string(self.dir.join(&m.settings)).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
        for (i, x) in m.extends.setup.iter().enumerate() {
            for (j, key) in x.saves.iter().enumerate() {
                if schema.as_ref().and_then(|s| s["properties"].get(key)).is_none() {
                    let why = format!("{key:?} isn't a setting of the module");
                    self.bad(&WM1079, &pointer!["extends", "setup", i, "saves", j], why);
                }
            }
        }
    }

    fn json(&mut self, name: &str) -> Option<Value> {
        let text = std::fs::read_to_string(self.dir.join(name)).unwrap_or_default();
        serde_json::from_str(&text)
            .map_err(|e| {
                let mut d = Diagnostic::new(&WM1002, e.to_string()).at(name, "");
                (d.line, d.col) = (e.line() as u32, e.column() as u32);
                self.found.push(d);
            })
            .ok()
    }

    fn schema(&mut self, name: &str, at: &str) {
        if self.path(name, at, false).is_none() {
            return;
        }
        if let Some(Err(e)) = self.json(name).map(|v| witty_schemas::compile(&v)) {
            self.bad_in(&WM1002, name, "", format!("not a JSON Schema: {e}"));
        }
    }

    /// Whose each property of the settings schema is: only the server's and each person's exist.
    fn scopes(&mut self) {
        let file = self.m.settings.clone();
        let Some(schema) = std::fs::read_to_string(self.dir.join(&file)).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else {
            return;
        };
        let required: Vec<&str> = schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let mut user_libraries = 0;
        for (k, p) in schema["properties"].as_object().into_iter().flatten() {
            let at = pointer!["properties", k];
            if let Some(page) =
                p.get("x-witty-page").filter(|v| !v.as_str().is_some_and(|id| self.m.settings_pages.iter().any(|g| g.id == id)))
            {
                self.bad_in(&WM1023, &file, &format!("{at}/x-witty-page"), format!("{k}: {page} isn't a page in settingsPages"));
            }
            if p.get("x-witty-group").is_some_and(|g| !g.as_str().is_some_and(|t| !t.trim().is_empty() && t.chars().count() <= 60)) {
                self.bad_in(&WM1025, &file, &format!("{at}/x-witty-group"), format!("{k}: a group is a title of 1 to 60 characters"));
            }
            if let Some(egress) = p.get("x-witty-egress") {
                let person = p.get(witty_schemas::SCOPE).and_then(Value::as_str) == Some(witty_schemas::SCOPE_PERSON);
                if *egress != true || p["type"] != "string" || p["format"] != "uri" || person {
                    self.bad_in(
                        &WM1024,
                        &file,
                        &format!("{at}/x-witty-egress"),
                        format!("{k}: an address the module may reach is a server setting, a string of format uri"),
                    );
                } else if self.m.permission("network").is_none() && self.m.permission("network.internet").is_none() {
                    self.bad(
                        &WM2002,
                        "/settings",
                        format!("reaching the address in the setting {k} needs the capability network or network.internet"),
                    );
                }
            }
            if p["format"] == "address-template" {
                let person = p.get(witty_schemas::SCOPE).and_then(Value::as_str) == Some(witty_schemas::SCOPE_PERSON);
                let default = p["default"].as_str().filter(|d| !d.is_empty());
                let why = match default.map(address_template) {
                    _ if p["type"] != "string" || person => Some("an address template is a string the server sets".to_owned()),
                    Some(Err(why)) => Some(format!("its default {why}")),
                    _ => None,
                };
                if let Some(why) = why {
                    self.bad_in(&WM1093, &file, &at, format!("{k}: {why}"));
                }
            }
            if p["format"] == "library" {
                let person = p.get(witty_schemas::SCOPE).and_then(Value::as_str) == Some(witty_schemas::SCOPE_PERSON);
                if p["type"] == "string" && p.get("x-witty-access").and_then(Value::as_str) == Some("write") && !person {
                    self.needs("library.files.write", "/settings", &format!("the library setting {k}"));
                } else {
                    self.bad_in(
                        &WM1050,
                        &file,
                        &at,
                        format!("{k}: a library setting is a string the server sets, with x-witty-access write"),
                    );
                }
            }
            if let Some(v) = p.get(crate::USER_LIBRARY) {
                let person = p.get(witty_schemas::SCOPE).and_then(Value::as_str) == Some(witty_schemas::SCOPE_PERSON);
                let why = if *v != true || p["type"] != "string" || person {
                    Some(format!("{k}: the library an administrator supplies is a string the server sets"))
                } else if self.m.permission(crate::USER_LIBRARY_CAPABILITY).is_none() {
                    Some(format!("{k}: a library an administrator supplies needs the capability {}", crate::USER_LIBRARY_CAPABILITY))
                } else if !self.m.processes.values().any(|p| p.helper) {
                    Some(format!("{k}: no helper process (helper: true) is there to load the library"))
                } else if user_libraries > 0 {
                    Some(format!("{k}: only one setting can hold the library an administrator supplies"))
                } else {
                    None
                };
                user_libraries += 1;
                if let Some(why) = why {
                    self.bad_in(&WM1040, &file, &format!("{at}/{}", crate::USER_LIBRARY), why);
                }
            }
            if p["format"] == "folder" {
                let access = p.get("x-witty-access").map_or(Some("read"), Value::as_str);
                let person = p.get(witty_schemas::SCOPE).and_then(Value::as_str) == Some(witty_schemas::SCOPE_PERSON);
                match access {
                    Some(a @ ("read" | "write")) if p["type"] == "string" && !person => {
                        self.needs(&format!("files.{a}"), "/settings", &format!("the folder setting {k}"));
                    }
                    _ => self.bad_in(
                        &WM1030,
                        &file,
                        &at,
                        format!("{k}: a folder setting is a string the server sets, with x-witty-access read or write"),
                    ),
                }
            }
            if let Some(labels) = p.get("x-witty-enum-labels") {
                let values: Vec<&str> = p["enum"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                let why = match labels.as_object() {
                    None => Some("they are an object: each value of enum, with what people read for it".to_owned()),
                    Some(l) if l.values().any(|v| v.as_str().is_none_or(|v| v.trim().is_empty())) => {
                        Some("each label is some text".to_owned())
                    }
                    Some(l) => match (l.keys().find(|k| !values.contains(&k.as_str())), values.iter().find(|v| !l.contains_key(**v))) {
                        (Some(k), _) => Some(format!("{k:?} isn't a value of its enum")),
                        (None, Some(v)) => Some(format!("{v:?} has no label")),
                        (None, None) => None,
                    },
                };
                if let Some(why) = why {
                    self.bad_in(&WM1077, &file, &format!("{at}/x-witty-enum-labels"), format!("{k}: {why}"));
                }
            }
            match p.get(witty_schemas::SCOPE) {
                None => continue,
                Some(Value::String(s)) if s == "server" => continue,
                Some(Value::String(s)) if s == witty_schemas::SCOPE_PERSON => {}
                Some(other) => {
                    let message = format!("{k}: {other} isn't a scope; use \"person\" or \"server\"");
                    self.bad_in(&WM1013, &file, &format!("{at}/{}", witty_schemas::SCOPE), message);
                    continue;
                }
            }
            let secret = p["x-witty-secret"] == true || p["writeOnly"] == true;
            if secret || required.contains(&k.as_str()) {
                let what = if secret { "secret" } else { "required" };
                self.bad_in(&WM1014, &file, &at, format!("{k} is set by each person, so it can't be {what}"));
            }
        }
    }

    fn rest(&mut self, ui: Option<UiCheck>) {
        for (at, name) in [("/description", &self.m.description), ("/icon", &self.m.icon)] {
            if !name.is_empty() {
                self.path(name, at, false);
            }
        }
        for (i, name) in self.m.screenshots.iter().enumerate() {
            self.path(name, &pointer!["screenshots", i], false);
        }
        let long = std::fs::read_to_string(self.dir.join(&self.m.description)).unwrap_or_default().chars().count();
        if !self.m.description.is_empty() && long > LONGEST_DESCRIPTION {
            let why = format!("{} has {long} characters, and may have {LONGEST_DESCRIPTION}", self.m.description);
            self.bad(&WM1081, "/description", why);
        }
        if ["experimental", "incomplete"].contains(&self.m.status.as_str()) {
            let why = format!("this version says it is {}: {}", self.m.status, self.m.status_note.trim_end_matches('.'));
            let note = Diagnostic::new(&WM1082, why).at(FILE, "/status").locate(self.text).info();
            self.found.push(note);
        }
        if !self.m.settings.is_empty() {
            self.schema(&self.m.settings, "/settings");
            self.scopes();
        }
        if !self.m.locales.is_empty() && self.path(&self.m.locales, "/locales", true).is_some() {
            for f in files(self.dir, &format!("{}/*.json", self.m.locales.trim_end_matches('/'))) {
                self.json(&f);
            }
        }
        for (i, pattern) in self.m.ui.documents.iter().enumerate() {
            let all = files(self.dir, pattern);
            if all.is_empty() {
                self.bad(&WM1004, &pointer!["ui", "documents", i], format!("nothing matches {pattern}"));
            }
            for f in all {
                match ui {
                    Some(check) => self.found.extend(check(self.dir, &f)),
                    None => drop(self.json(&f)),
                }
            }
        }
        if self.m.library_files.is_some() {
            self.needs("library.files.write", "/libraryFiles", "the limit of the files it writes into libraries");
        }
        if let Some(d) = &self.m.data {
            if !d.migrations.is_empty() {
                self.process(&d.migrations, "/data/migrations");
            }
            self.needs("data", "/data", "keeping data");
        }
        for name in self.m.build.keys().filter(|n| !self.m.own_programs().any(|p| p == n.as_str())) {
            self.process(name, &pointer!["build", name]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ROUTES: &str = r##"{"openapi":"3.1.0","info":{"title":"T","version":"1.0.0"},"paths":{"/hello":{"get":{"operationId":"hello","x-witty-auth":"user","parameters":[{"name":"item","in":"query","schema":{"type":"string"}}],"responses":{"200":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/Hi"}}}}}}}},"components":{"schemas":{"Hi":{"type":"object","properties":{"hi":{"type":"string"}}}}}}"##;

    fn module(more: Value) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let mut m = json!({"id":"hello","name":"Hello","version":"1.0.0-alpha","publisher":"someone","license":"MIT",
            "status":"stable","api":"7","server":">=0.10.0-alpha","processes":{"main":{"limits":{"memory":"32MB","cpu":0.5}}},"routes":"api.json"});
        m.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        std::fs::write(d.path().join(FILE), serde_json::to_string_pretty(&m).unwrap()).unwrap();
        std::fs::write(d.path().join("api.json"), ROUTES).unwrap();
        std::fs::create_dir_all(d.path().join("web")).unwrap();
        std::fs::write(d.path().join("web/index.html"), "<script type=module src=./app.js></script>").unwrap();
        d
    }

    /// A manifest whose main process says `optIn`, with `notify` declared (optional or not).
    fn opt_in(name: &str, optional: bool, own: Option<&[&str]>, run: &str) -> Value {
        let mut p = json!({"run": run, "optIn": name, "limits": {"memory": "32MB", "cpu": 0.5}});
        if let Some(own) = own {
            p["permissions"] = json!(own);
        }
        json!({"permissions": [{"capability": "notify", "why": "Because it needs to.", "optional": optional}], "processes": {"main": p}})
    }

    #[test]
    fn a_workflow_may_not_bring_back_go() {
        let d = module(json!({}));
        let w = d.path().join(".github/workflows");
        std::fs::create_dir_all(&w).unwrap();
        for (file, text) in [
            ("ci.yml", GOOD_WORKFLOW),
            ("old.yml", "jobs:\n  a:\n    steps:\n      - uses: actions/setup-go@v5\n"),
            ("pack.yaml", "run: go run github.com/wittywilla/wittymodule/cmd/wittymodule@v0.6.0 pack\n"),
            ("notes.txt", "actions/setup-go"),
        ] {
            std::fs::write(w.join(file), text).unwrap();
        }
        let found: Vec<_> = check(d.path(), None).found.into_iter().filter(|f| f.code == "WM1071").map(|f| (f.file, f.line)).collect();
        assert_eq!(found, [(".github/workflows/old.yml".to_owned(), 4), (".github/workflows/pack.yaml".to_owned(), 1)]);
    }

    const GOOD_WORKFLOW: &str = "jobs:\n  ci:\n    uses: wittywilla/WittyMediaSDK/.github/workflows/module-ci.yml@testing\n";

    fn codes(d: &Path) -> Vec<String> {
        check(d, None).found.into_iter().map(|d| format!("{} {}", d.code, d.pointer)).collect()
    }

    #[test]
    fn kinds_are_ones_there_are_and_a_launch_is_of_a_listed_app() {
        let menu = |kind: &str| {
            json!({"declares":{"libraryKinds":[{"id":"rig","label":"PC"}]},
            "extends":{"menus":[{"id":"m","label":"M","menu":"account","kinds":[kind],"run":{"page":"p"}}]}})
        };
        for good in ["rig", "games", "movie"] {
            assert!(!codes(module(menu(good)).path()).iter().any(|c| c.starts_with("WM1099")), "{good}");
        }
        assert!(codes(module(menu("gmaes")).path()).contains(&"WM1099 /extends/menus/0/kinds/0".to_owned()));
        let d = module(json!({"launches":[{"android":"com.example.one","why":"Plays"}]}));
        let page = |p: &str| format!(r#"{{"pages":[{{"a":{{"type":"launch","params":{{"android":{{"package":"{p}"}}}}}}}}]}}"#);
        put(d.path(), "screens.json", &page("com.example.one"));
        assert!(!codes(d.path()).iter().any(|c| c.starts_with("WM1098")));
        put(d.path(), "screens.json", &page("com.example.two"));
        assert!(codes(d.path()).contains(&"WM1098 /pages/0/a".to_owned()));
    }

    fn put(d: &Path, f: &str, text: &str) {
        let p = d.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn part(license: &str, source: &str, more: Value) -> Value {
        let mut b = json!({"name": "libpart", "version": "2.1.0", "license": license, "source": source, "text": "licenses/libpart.txt"});
        b.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        b
    }

    #[test]
    fn a_bundled_part_says_its_credit() {
        let d = module(json!({"bundled": [{"name": "libpart", "version": "2.1.0"}]}));
        assert_eq!(codes(d.path()), ["WM1037 /bundled/0"], "no licence, source or text");
        let d = module(json!({"bundled": [part("MIT", "https://example.org/libpart-2.1.0.tar.gz", json!({}))]}));
        assert_eq!(codes(d.path()), ["WM1037 /bundled/0/text"], "the text isn't there");
        put(d.path(), "licenses/libpart.txt", "MIT License");
        assert_eq!(codes(d.path()), Vec::<String>::new());
        let d = module(json!({"bundled": [part("MIT AND", "https://example.org/x", json!({}))]}));
        put(d.path(), "licenses/libpart.txt", "t");
        assert_eq!(codes(d.path()), ["WM1037 /bundled/0/license"], "not SPDX");
        let d = module(json!({"bundled": [part("MIT", "https://example.org/x", json!({"offer": "licenses/offer.txt"}))]}));
        put(d.path(), "licenses/libpart.txt", "t");
        assert_eq!(codes(d.path()), ["WM1037 /bundled/0/offer"], "the offer isn't there");
    }

    #[test]
    fn a_gpl_part_has_its_source_or_an_offer() {
        for (license, source, offer, want) in [
            ("LGPL-2.1-or-later", "http://example.org/libpart-2.1.0.tar.gz", false, vec!["WM1038 /bundled/0"]),
            ("GPL-2.0-only", "", false, vec!["WM1037 /bundled/0", "WM1038 /bundled/0"]),
            ("MIT OR LGPL-2.1-only", "ftp://example.org/x", false, vec!["WM1038 /bundled/0"]),
            ("LGPL-2.1-or-later", "https://example.org/libpart-2.1.0.tar.gz", false, vec![]),
            ("GPL-3.0-or-later", "http://example.org/x", true, vec![]),
            ("MIT", "http://example.org/x", false, vec![]),
        ] {
            let more = if offer { json!({"offer": "licenses/offer.txt"}) } else { json!({}) };
            let d = module(json!({"bundled": [part(license, source, more)]}));
            put(d.path(), "licenses/libpart.txt", "t");
            put(d.path(), "licenses/offer.txt", "Write to us for the source.");
            assert_eq!(codes(d.path()), want, "{license} {source}");
        }
    }

    #[test]
    fn beside_goes_with_files_write_beside_and_holds_patterns() {
        let why = "Because it needs to.";
        let beside = |list: Value| json!({"permissions": [{"capability": "files.writeBeside", "why": why, "beside": list}]});
        let long = format!("{}.txt", "a".repeat(251));
        let too_long = format!("{}.txt", "a".repeat(252));
        let seventeen: Vec<String> = (0..17).map(|i| format!("f{i}.txt")).collect();
        let sixteen: Vec<String> = (0..16).map(|i| format!("*.e{i}")).collect();
        for (more, want) in [
            (beside(json!(["*.nfo", "cover.jpg", "*.srt"])), vec![]),
            (beside(json!(["*.a", "*.abcdefghijklmnop"])), vec![]),
            (beside(json!(sixteen)), vec![]),
            (beside(json!([long])), vec![]),
            (beside(json!([])), vec!["WM1043 /permissions/0"]),
            (json!({"permissions": [{"capability": "files.writeBeside", "why": why}]}), vec!["WM1043 /permissions/0"]),
            (json!({"permissions": [{"capability": "notify", "why": why, "beside": ["*.nfo"]}]}), vec!["WM1043 /permissions/0/beside"]),
            (beside(json!(seventeen)), vec!["WM1044 /permissions/0/beside"]),
            (beside(json!(["*"])), vec!["WM1044 /permissions/0/beside/0"]),
            (beside(json!(["*.*"])), vec!["WM1044 /permissions/0/beside/0"]),
            (beside(json!(["*."])), vec!["WM1044 /permissions/0/beside/0"]),
            (beside(json!(["*.abcdefghijklmnopq"])), vec!["WM1044 /permissions/0/beside/0"]),
            (beside(json!(["*.n-o"])), vec!["WM1044 /permissions/0/beside/0"]),
            (beside(json!(["*.nfo", "*.NFO"])), vec!["WM1044 /permissions/0/beside/1"]),
            (beside(json!(["a/b.txt"])), vec!["WM1044 /permissions/0/beside/0"]),
            (beside(json!(["a\\b.txt"])), vec!["WM1044 /permissions/0/beside/0"]),
            (beside(json!([".."])), vec!["WM1044 /permissions/0/beside/0"]),
            (beside(json!(["."])), vec!["WM1044 /permissions/0/beside/0"]),
            (beside(json!([""])), vec!["WM1044 /permissions/0/beside/0"]),
            (beside(json!(["a:b"])), vec!["WM1044 /permissions/0/beside/0"]),
            (beside(json!(["cover?.jpg"])), vec!["WM1044 /permissions/0/beside/0"]),
            (beside(json!([too_long])), vec!["WM1044 /permissions/0/beside/0"]),
            (beside(json!([5])), vec!["WM1003 /permissions/0/beside/0"]),
        ] {
            assert_eq!(codes(module(more.clone()).path()), want, "{more}");
        }
    }

    #[test]
    fn a_name_is_matched_against_the_beside_list() {
        let list: Vec<String> = ["*.nfo", "cover.jpg"].map(Into::into).into();
        for (name, want) in [
            ("movie.nfo", true),
            ("MOVIE.NFO", true),
            ("a.b.nfo", true),
            (".nfo", false),
            ("movie.nfo.exe", false),
            ("movie.nfo ", false),
            ("movie_nfo", false),
            ("cover.jpg", true),
            ("Cover.JPG", true),
            ("cover.jpeg", false),
            ("x/cover.jpg", false),
            ("..", false),
            ("é.nfo", true),
            ("éé", false),
            ("", false),
        ] {
            assert_eq!(beside_name(&list, name), want, "{name:?}");
        }
        assert!(!beside_name(&[], "cover.jpg"));
    }

    #[test]
    fn extends_doctor_is_a_flag_that_needs_a_process() {
        for (more, want) in [
            (json!({"extends": {"doctor": true}}), vec![]),
            (json!({"extends": {"doctor": false}}), vec![]),
            (json!({"extends": {"doctor": "yes"}}), vec!["WM1003 /extends/doctor"]),
            (json!({"extends": {"doctor": 1}}), vec!["WM1003 /extends/doctor"]),
            (json!({"extends": {"doctor": true}, "processes": {}}), vec!["WM1009 /extends/doctor", "WM1009 /routes"]),
        ] {
            let found = codes(module(more.clone()).path());
            assert!(want.iter().all(|w| found.contains(&(*w).to_owned())), "{more}: {found:?}");
            assert_eq!(found.is_empty(), want.is_empty(), "{more}: {found:?}");
        }
    }

    #[test]
    fn media_read_direct_is_a_known_capability() {
        let more = json!({"permissions": [{"capability": "media.read.direct", "why": "Opens a disc folder.", "optional": true}]});
        assert!(codes(module(more).path()).is_empty());
    }

    #[test]
    fn every_native_file_is_listed_and_every_listed_one_is_there() {
        let files = json!({"files": {"linux-x64": ["bundled/linux-x64/libpart.so.2"], "windows-x64": ["bundled/windows-x64/part.dll"]}});
        let more = json!({"bundled": [part("MIT", "https://example.org/x", files)], "views": {"home": {"root": "web", "fallback": false}},
            "processes": {"main": {"limits": {"memory": "32MB", "cpu": 0.5}}, "conv": {"helper": true, "limits": {"memory": "32MB", "cpu": 0.5}}}});
        let d = module(more);
        put(d.path(), "licenses/libpart.txt", "t");
        assert_eq!(codes(d.path()), ["WM1036 /bundled/0/files/linux-x64/0", "WM1036 /bundled/0/files/windows-x64/0"], "not there");
        let packed = |platform: &str| -> Vec<String> {
            check_packed(d.path(), platform, None).found.iter().filter(|x| x.code == "WM1036").map(|x| x.pointer.clone()).collect()
        };
        assert_eq!(packed("linux-x64"), ["/bundled/0/files/linux-x64/0"], "a package has its own platform's files");
        put(d.path(), "bundled/linux-x64/libpart.so.2", "elf");
        assert!(packed("linux-x64").is_empty(), "and not another's");
        put(d.path(), "bundled/windows-x64/part.dll", "pe");
        put(d.path(), "bundled/linux-x64/conv", "the helper");
        put(d.path(), "bundled/windows-x64/conv.exe", "the helper");
        assert_eq!(codes(d.path()), Vec::<String>::new(), "listed, and the helper's own programs");
        put(d.path(), "bundled/macos-arm64/libother.dylib", "macho");
        put(d.path(), "web/libsneaky.so.1.2", "elf");
        put(d.path(), "web/fine.so.txt", "text");
        assert_eq!(codes(d.path()), ["WM1036 /bundled", "WM1036 /bundled"], "unlisted, under bundled/ or anywhere packed");

        let wrong = json!({"files": {"linux-x64": ["bundled/macos-x64/libpart.dylib"]}});
        let d = module(json!({"bundled": [part("MIT", "https://example.org/x", wrong)]}));
        put(d.path(), "licenses/libpart.txt", "t");
        put(d.path(), "bundled/macos-x64/libpart.dylib", "macho");
        assert_eq!(codes(d.path()), ["WM1036 /bundled/0/files/linux-x64/0"], "under another platform's folder");
    }

    #[test]
    fn a_folder_entry_lists_its_whole_tree() {
        let procs = json!({"main": {"limits": {"memory": "32MB", "cpu": 0.5}},
            "jvm": {"helper": true, "entry": "jre/bin/java", "args": ["-jar", "$WITTY_BUNDLED/app.jar"], "limits": {"memory": "32MB", "cpu": 0.5}}});
        let files = |list: Value| json!({"files": {"linux-x64": list}, "text": "bundled/linux-x64/jre/legal/LICENSE"});
        let build = |list: Value| {
            let d = module(json!({"bundled": [part("MIT", "https://example.org/x", files(list))], "processes": procs}));
            put(d.path(), "licenses/libpart.txt", "t");
            d
        };
        let d = build(json!(["bundled/linux-x64/jre/"]));
        put(d.path(), "bundled/linux-x64/jre/bin/java", "the helper");
        put(d.path(), "bundled/linux-x64/jre/lib/modules", "m");
        put(d.path(), "bundled/linux-x64/jre/legal/LICENSE", "t");
        assert_eq!(codes(d.path()), Vec::<String>::new(), "the tree is listed, a text may be inside it, and the helper is in it");
        put(d.path(), "bundled/linux-x64/other/x", "x");
        assert_eq!(codes(d.path()), ["WM1036 /bundled"], "a file outside the listed tree");

        let d = build(json!(["bundled/linux-x64/jre/"]));
        let found = codes(d.path());
        assert!(found.contains(&"WM1036 /bundled/0/files/linux-x64/0".to_owned()), "a folder that isn't there: {found:?}");
        std::fs::create_dir_all(d.path().join("bundled/linux-x64/jre/empty")).unwrap();
        assert!(codes(d.path()).contains(&"WM1036 /bundled/0/files/linux-x64/0".to_owned()), "a folder with no file");
        let d = build(json!(["bundled/macos-x64/jre/"]));
        put(d.path(), "bundled/macos-x64/jre/x", "x");
        assert!(codes(d.path()).contains(&"WM1036 /bundled/0/files/linux-x64/0".to_owned()), "another platform's folder");
    }

    #[test]
    fn a_helper_has_a_program_path_and_args_that_make_sense() {
        let process = |p: Value| {
            let mut v = json!({"limits": {"memory": "32MB", "cpu": 0.5}});
            v.as_object_mut().unwrap().extend(p.as_object().unwrap().clone());
            json!({"main": {"limits": {"memory": "32MB", "cpu": 0.5}}, "conv": v})
        };
        let many: Vec<String> = (0..65).map(|i| format!("a{i}")).collect();
        let long = "x".repeat(1025);
        let at = "WM1040 /processes/conv";
        for (p, want) in [
            (json!({"helper": true, "entry": "jre/bin/java", "args": ["-x", "$WITTY_BUNDLED/a", "$WITTY_DATA"]}), vec![]),
            (json!({"helper": true, "entry": "jre//java"}), vec![format!("{at}/entry")]),
            (json!({"helper": true, "entry": "jre/../java"}), vec![format!("{at}/entry")]),
            (json!({"helper": true, "entry": "./java"}), vec![format!("{at}/entry")]),
            (json!({"helper": true, "entry": "jre/"}), vec![format!("{at}/entry")]),
            (json!({"helper": true, "entry": "C:/java"}), vec![format!("{at}/entry")]),
            (json!({"entry": "sub/prog"}), vec![format!("{at}/entry")]),
            (json!({"helper": true, "args": [""]}), vec![format!("{at}/args/0")]),
            (json!({"helper": true, "args": ["ok", long]}), vec![format!("{at}/args/1")]),
            (json!({"helper": true, "args": many}), vec![format!("{at}/args")]),
            (json!({"args": ["x"]}), vec![format!("{at}/args")]),
        ] {
            let d = module(json!({"processes": process(p.clone())}));
            let mut found = codes(d.path());
            found.retain(|c| c.starts_with("WM1040"));
            assert_eq!(found, want, "{p}");
        }
    }

    #[test]
    fn packages_in_the_projects_own_dist_are_left_out() {
        let d = tempfile::tempdir().unwrap();
        for f in [
            "dist/old.wmod",
            "dist/old.new",
            "dist/effects/a.glsl",
            "web/dist/player/index.html",
            "web/node_modules/a/index.html",
            "crates/a/target/x",
        ] {
            std::fs::create_dir_all(d.path().join(f).parent().unwrap()).unwrap();
            std::fs::write(d.path().join(f), "x").unwrap();
        }
        assert_eq!(files(d.path(), "**"), ["dist/effects/a.glsl", "web/dist/player/index.html"]);
    }

    #[test]
    fn what_the_manifest_names_has_to_be_there_to_be_packed() {
        let d = module(json!({"views": {"home": {"root": "dist", "fallback": false}}}));
        let m = check(d.path(), None).manifest.unwrap();
        assert_eq!(unpacked(d.path(), &m).iter().map(|f| f.pointer.as_str()).collect::<Vec<_>>(), ["/views/home/root"]);
        put(d.path(), "dist/index.html", "x");
        assert!(unpacked(d.path(), &m).is_empty());
        assert!(packed(d.path(), &m).contains("dist/index.html"));
    }

    #[test]
    fn some_files_are_never_packed() {
        for name in ["web/libdvdcss.so.2", "web/KEYDB-AACS.cfg", "bundled/linux-x64/BDPlus/x", "web/libDvdCss-2.dll"] {
            let d = module(json!({"views": {"home": {"root": "web", "fallback": false}}}));
            put(d.path(), name, "x");
            let found = codes(d.path());
            assert!(found.contains(&"WM1041 ".to_owned()), "{name}: {found:?}");
            assert_eq!(check(d.path(), None).found.iter().find(|f| f.code == "WM1041").unwrap().file, name);
        }
        assert!(is_refused("a/b/LIBAACS.so") && !is_refused("web/aac.js"));
        assert!(is_library("x/libz.so") && is_library("libz.so.1") && is_library("libz.so.1.2.13") && is_library("Z.DLL"));
        assert!(!is_library("libz.so.txt") && !is_library("libz.so.") && !is_library("so"));
    }

    /// A PE32+ file with one section that imports these DLLs.
    fn pe(dlls: &[&str]) -> Vec<u8> {
        let mut b = vec![0u8; 0x400];
        let w16 = |b: &mut Vec<u8>, o: usize, v: u16| b[o..o + 2].copy_from_slice(&v.to_le_bytes());
        let w32 = |b: &mut Vec<u8>, o: usize, v: u32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        b[..2].copy_from_slice(b"MZ");
        w32(&mut b, 0x3c, 0x40);
        b[0x40..0x44].copy_from_slice(b"PE\0\0");
        w16(&mut b, 0x44, 0x8664); // x64
        w16(&mut b, 0x46, 1); // one section
        w16(&mut b, 0x54, 240); // the optional header's size
        let opt = 0x58;
        w16(&mut b, opt, 0x20b);
        w32(&mut b, opt + 108, 16);
        let names = 0x1000 + (dlls.len() as u32 + 1) * 20;
        w32(&mut b, opt + 112 + 8, 0x1000); // the import directory
        w32(&mut b, opt + 112 + 12, (dlls.len() as u32 + 1) * 20);
        let sec = opt + 240;
        b[sec..sec + 6].copy_from_slice(b".idata");
        w32(&mut b, sec + 8, 0x200);
        w32(&mut b, sec + 12, 0x1000);
        w32(&mut b, sec + 16, 0x200);
        w32(&mut b, sec + 20, 0x200);
        let mut at = names;
        for (i, d) in dlls.iter().enumerate() {
            let e = 0x200 + i * 20;
            w32(&mut b, e, 0x1100); // something non-zero
            w32(&mut b, e + 12, at);
            let o = (0x200 + at - 0x1000) as usize;
            b[o..o + d.len()].copy_from_slice(d.as_bytes());
            at += d.len() as u32 + 1;
        }
        b
    }

    #[test]
    fn reads_the_imports_of_a_windows_program() {
        assert_eq!(pe_imports(&pe(&["KERNEL32.dll", "VCRUNTIME140.dll"])).unwrap(), ["KERNEL32.dll", "VCRUNTIME140.dll"]);
        assert_eq!(vc_runtime(&pe(&["KERNEL32.dll", "VCRUNTIME140.dll", "api-ms-win-crt-heap-l1-1-0.dll"])), ["VCRUNTIME140.dll"]);
        assert!(vc_runtime(&pe(&["KERNEL32.dll", "ws2_32.dll", "ntdll.dll"])).is_empty());
        assert_eq!(vc_runtime(&pe(&["MSVCP140.DLL", "ucrtbase.dll"])), ["MSVCP140.DLL"]);
        for broken in [&b""[..], &b"MZ"[..], &b"\x7fELF and more"[..], &pe(&["a.dll"])[..0x150]] {
            assert!(vc_runtime(broken).is_empty());
        }
        assert_eq!(pe_imports(b"not a program"), None);
    }

    #[test]
    fn a_windows_file_that_needs_the_visual_cpp_runtime_is_refused() {
        let files = json!({"files": {"windows-x64": ["bundled/windows-x64/part.dll"]}});
        let more = json!({"bundled": [part("MIT", "https://example.org/x", files)],
            "processes": {"main": {"limits": {"memory": "32MB", "cpu": 0.5}}, "conv": {"helper": true, "limits": {"memory": "32MB", "cpu": 0.5}}}});
        let d = module(more);
        put(d.path(), "licenses/libpart.txt", "t");
        let write = |f: &str, b: Vec<u8>| {
            std::fs::create_dir_all(d.path().join(f).parent().unwrap()).unwrap();
            std::fs::write(d.path().join(f), b).unwrap();
        };
        write("bundled/windows-x64/part.dll", pe(&["KERNEL32.dll"]));
        write("bundled/windows-x64/conv.exe", pe(&["KERNEL32.dll", "bcrypt.dll"]));
        assert_eq!(codes(d.path()), Vec::<String>::new(), "only the system's own DLLs");
        write("bundled/windows-x64/part.dll", pe(&["KERNEL32.dll", "VCRUNTIME140.dll"]));
        write("bundled/windows-x64/conv.exe", pe(&["vcruntime140_1.dll"]));
        let found = check(d.path(), None).found;
        let mut wm1042: Vec<&str> = found.iter().filter(|f| f.code == "WM1042").map(|f| f.file.as_str()).collect();
        wm1042.sort_unstable();
        assert_eq!(wm1042, ["bundled/windows-x64/conv.exe", "bundled/windows-x64/part.dll"], "{found:?}");
    }

    #[test]
    fn a_visual_cpp_runtime_dll_counts_only_in_the_importers_own_folder() {
        let needs = pe(&["KERNEL32.dll", "VCRUNTIME140.dll"]);
        let b = |f: &str| format!("bundled/windows-x64/{f}");
        let fine =
            |bytes: &[u8], path: &str, package: &[String]| lacks_vc_runtime(path, bytes, package.iter().map(String::as_str)).is_none();
        // Programs and libraries alike, in any case.
        for f in ["bin/tool.exe", "bin/part.dll"] {
            assert!(fine(&needs, &b(f), &[b(f), b("bin/VCRuntime140.dll")]), "{f}");
            assert!(!fine(&needs, &b(f), &[b(f)]), "{f}: it isn't in the package");
            for other in ["vcruntime140.dll", "lib/vcruntime140.dll", "bin/server/vcruntime140.dll", "bin/vcruntime140_1.dll"] {
                assert!(!fine(&needs, &b(f), &[b(f), b(other)]), "{f}: {other} isn't it");
            }
        }
        // A library below a program that has the DLL needs a copy of its own.
        let (exe, below) = (b("bin/tool.exe"), b("bin/server/part.dll"));
        let mut package = vec![exe, below.clone(), b("bin/vcruntime140.dll")];
        assert!(!fine(&needs, &below, &package));
        package.push(b("bin/server/vcruntime140.dll"));
        assert!(fine(&needs, &below, &package));
        // Each DLL it names has to be there, and only the missing one is said.
        let two = pe(&["VCRUNTIME140.dll", "MSVCP140.dll"]);
        let said = lacks_vc_runtime(&below, &two, package.iter().map(String::as_str)).unwrap().to_string();
        assert!(said.contains("MSVCP140.dll") && !said.contains("VCRUNTIME140.dll"), "{said}");
        // What Windows 10 has itself needs no copy.
        assert!(fine(&pe(&["ucrtbase.dll", "api-ms-win-crt-heap-l1-1-0.dll"]), &b("bin/tool.exe"), &[]));
        assert!(!fine(&pe(&["ucrtbase.dll", "msvcp140.dll"]), &b("bin/tool.exe"), &[b("bin/ucrtbase.dll")]));
    }

    #[test]
    fn a_user_library_needs_its_capability_and_a_helper() {
        let helper =
            json!({"main": {"limits": {"memory": "32MB", "cpu": 0.5}}, "conv": {"helper": true, "limits": {"memory": "32MB", "cpu": 0.5}}});
        let plain = json!({"main": {"limits": {"memory": "32MB", "cpu": 0.5}}});
        let cap = json!([{"capability": "native.userLibrary", "why": "Loads the library you supply.", "optional": true}]);
        let lib = json!({"type": "string", "x-witty-user-library": true});
        let at = "WM1040 /properties/lib/x-witty-user-library";
        for (processes, permissions, props, want) in [
            (helper.clone(), cap.clone(), json!({"lib": lib}), vec![]),
            (helper.clone(), json!([]), json!({"lib": lib}), vec![at]),
            (plain.clone(), cap.clone(), json!({"lib": lib}), vec![at]),
            (
                helper.clone(),
                cap.clone(),
                json!({"lib": {"type": "string", "x-witty-user-library": true, "x-witty-scope": "person"}}),
                vec![at],
            ),
            (helper.clone(), cap.clone(), json!({"lib": {"type": "integer", "x-witty-user-library": true}}), vec![at]),
            (helper.clone(), cap.clone(), json!({"a": lib, "lib": lib}), vec![at]),
        ] {
            let d = module(json!({"settings": "settings.json", "processes": processes, "permissions": permissions}));
            put(d.path(), "settings.json", &json!({"type": "object", "properties": props}).to_string());
            assert_eq!(codes(d.path()), want, "{props}");
        }
        // The capability is asked for as optional, or the manifest doesn't match its schema.
        let d = module(json!({"permissions": [{"capability": "native.userLibrary", "why": "Loads the library you supply."}]}));
        assert!(codes(d.path()).iter().all(|c| c.starts_with("WM1003")), "{:?}", codes(d.path()));
        assert!(!codes(d.path()).is_empty());
    }

    #[test]
    fn the_table_is_sound() {
        witty_diag::check_codes(CODES).unwrap();
    }

    #[test]
    fn finds_what_is_wrong_and_where() {
        let why = "Because it needs to.";
        for (more, want) in [
            (json!({}), vec![]),
            (
                json!({"views":{"a":{"root":"web","fallback":false}},"extends":{"menus":[{"id":"a","label":"A","menu":"add","run":{"view":"a"}}]}}),
                vec![],
            ),
            (
                json!({"extends":{"menus":[{"id":"a","label":"A","menu":"add","run":{"call":"bye"}}]}}),
                vec!["WM1007 /extends/menus/0/run/call"],
            ),
            (
                json!({"extends":{"menus":[{"id":"a","label":"A","menu":"add","run":{"view":"b"}}]}}),
                vec!["WM1006 /extends/menus/0/run/view"],
            ),
            (
                json!({"extends":{"jobs":[{"id":"a","label":"A","process":"x"}]}}),
                vec!["WM1005 /extends/jobs/0/process", "WM1010 /extends/jobs/0"],
            ),
            (
                json!({"extends":{"scan":{"libraryKinds":["games"],"process":"main","extensions":[".rom"]}}}),
                vec!["WM1011 /extends/scan/extensions"],
            ),
            (json!({"extends":{"scan":{"libraryKinds":["games"],"process":"main","identify":true,"extensions":[".rom"]}}}), vec![]),
            (
                json!({"extends":{"scan":{"libraryKinds":["games"],"process":"main","facets":[{"id":"console","label":"Console"}]}}}),
                vec!["WM1012 /extends/scan/facets"],
            ),
            (
                json!({"extends":{"scan":{"libraryKinds":["games"],"process":"main","describe":true,"facets":[{"id":"a","label":"A"},{"id":"a","label":"B"}]}}}),
                vec!["WM1008 /extends/scan/facets/1/id"],
            ),
            (json!({"extends":{"checks":[{"id":"a","label":"A","process":"main"}]}}), vec![]),
            (
                json!({"extends":{"checks":[{"id":"a","label":"A","process":"x"},{"id":"a","label":"B","process":"main"}]}}),
                vec!["WM1005 /extends/checks/0/process", "WM1008 /extends/checks/1/id"],
            ),
            (json!({"processes":{}}), vec!["WM1009 /routes"]),
            (json!({"processes":{"main":{}}}), vec!["WM1003 /processes/main"]),
            (json!({"icon":"none.svg"}), vec!["WM1004 /icon"]),
            (json!({"icon":"web"}), vec!["WM1004 /icon"]),
            (json!({"data":{"format":1}}), vec!["WM2002 /data"]),
            (json!({"data":{"personal":true},"permissions":[{"capability":"data","why":why}]}), vec!["WM3012 /data/personal"]),
            (
                json!({"processes":{"main":{"permissions":["notify"],"limits":{"memory":"32MB","cpu":0.5}}}}),
                vec!["WM2004 /processes/main/permissions/0"],
            ),
            (opt_in("notify", true, Some(&["notify"]), "on-demand"), vec![]),
            (opt_in("notify", true, None, "on-demand"), vec![]),
            (opt_in("store", true, Some(&["notify"]), "on-demand"), vec!["WM1031 /processes/main/optIn"]),
            (opt_in("notify", false, Some(&["notify"]), "on-demand"), vec!["WM1031 /processes/main/optIn"]),
            (opt_in("notify", true, Some(&[]), "on-demand"), vec!["WM1031 /processes/main/optIn"]),
            (opt_in("notify", true, Some(&["notify"]), "always"), vec!["WM1031 /processes/main/optIn"]),
            (
                json!({"permissions":[{"capability":"notify","why":why},{"capability":"notify","why":why}]}),
                vec!["WM2005 /permissions/1/capability"],
            ),
            (json!({"extends":{"scan":{"libraryKinds":["games"],"process":"main","batch":true}}}), vec!["WM1034 /extends/scan/batch"]),
            (json!({"extends":{"scan":{"libraryKinds":["games"],"process":"main","identify":true,"batch":true}}}), vec![]),
            (
                json!({"extends":{"scan":{"libraryKinds":["games"],"process":"main","hashes":["crc32"]}}}),
                vec!["WM1035 /extends/scan/hashes"],
            ),
            (
                json!({"extends":{"scan":{"libraryKinds":["games"],"process":"main","identify":true,"hashes":["crc32","md5","sha1"]}}}),
                vec![],
            ),
            (
                json!({"extends":{"scan":{"libraryKinds":["games"],"process":"main","identify":true,"hashes":["crc32","crc32"]}}}),
                vec!["WM1003 /extends/scan/hashes"],
            ),
            (
                json!({"extends":{"scan":{"libraryKinds":["games"],"process":"main","identify":true,"hashes":["sha256"]}}}),
                vec!["WM1003 /extends/scan/hashes/0"],
            ),
            (
                json!({"extends":{"scan":{"libraryKinds":["games"],"process":"main","identify":true,"hashes":[]}}}),
                vec!["WM1003 /extends/scan/hashes"],
            ),
            (json!({"events":{"subscribe":["library.scan.started"]}}), vec!["WM2002 /events/subscribe/0"]),
            (json!({"events":{"subscribe":["library.scan.progress"]}}), vec!["WM2002 /events/subscribe/0"]),
            (json!({"events":{"subscribe":["library.scan.finished"]}}), vec![]),
            (
                json!({"events":{"subscribe":["library.scan.started","library.scan.progress"]},
                    "permissions":[{"capability":"scans.read","why":why}]}),
                vec![],
            ),
            (json!({"events":{"subscribe":["task.cancelled"]}}), vec!["WM2002 /events/subscribe/0"]),
            (json!({"events":{"subscribe":["room.ended"]}}), vec!["WM2002 /events/subscribe/0"]),
            (json!({"events":{"subscribe":["task.cancelled"]},"permissions":[{"capability":"tasks","why":why}]}), vec![]),
            (json!({"events":{"subscribe":["item.reaction.changed"]}}), vec!["WM2002 /events/subscribe/0"]),
            (
                json!({"events":{"subscribe":["item.reaction.changed"]},"permissions":[{"capability":"reactions.write","why":why}]}),
                vec!["WM2002 /events/subscribe/0"],
            ),
            (json!({"events":{"subscribe":["item.reaction.changed"]},"permissions":[{"capability":"reactions.read","why":why}]}), vec![]),
            (json!({"events":{"subscribe":["user.limits.changed"]}}), vec!["WM2002 /events/subscribe/0"]),
            (json!({"events":{"subscribe":["user.limits.changed"]},"permissions":[{"capability":"users.read","why":why}]}), vec![]),
            (json!({"events":{"subscribe":["library.exploded"]}}), vec!["WM3012 /events/subscribe/0"]),
            (json!({"events":{"subscribe":["othermodule.done"]}}), vec![]),
            (json!({"events":{"subscribe":["othermodule.done-now"]}}), vec![]),
            (json!({"events":{"subscribe":["tv.tuner.channels-changed"]}}), vec!["WM1026 /events/subscribe/0"]),
            (
                json!({"events":{"subscribe":[{"type":"tv.tuner.channels-changed","wake":true}]},"uses":[{"name":"tv.guide","range":">=1.0.0"}],
                    "permissions":[{"capability":"features.use","why":why}]}),
                vec!["WM1026 /events/subscribe/0"],
            ),
            (
                json!({"events":{"subscribe":["tv.tuner.channels-changed"]},"uses":[{"name":"tv.tuner","range":">=1.0.0"}],
                    "permissions":[{"capability":"features.use","why":why}]}),
                vec![],
            ),
            (json!({"ui":{"documents":["ui/*.json"]}}), vec!["WM1004 /ui/documents/0"]),
        ] {
            let d = module(more.clone());
            assert_eq!(codes(d.path()), want, "{more}");
        }
    }

    #[test]
    fn a_socket_route_is_get_for_a_person_or_a_ticket() {
        let d = module(json!({}));
        for (extra, want) in [
            (r#""x-witty-socket":true,"x-witty-auth":"user","#, vec![]),
            (r#""x-witty-socket":true,"x-witty-auth":"ticket","#, vec![]),
            (r#""x-witty-socket":true,"x-witty-auth":"admin","#, vec!["WM1017 /paths/~1hello/get/x-witty-socket"]),
            (r#""x-witty-socket":true,"x-witty-auth":"host","#, vec!["WM1017 /paths/~1hello/get/x-witty-socket"]),
            (r#""x-witty-socket":false,"x-witty-auth":"user","#, vec!["WM1017 /paths/~1hello/get/x-witty-socket"]),
            (r#""x-witty-socket":"yes","x-witty-auth":"user","#, vec!["WM1017 /paths/~1hello/get/x-witty-socket"]),
        ] {
            std::fs::write(d.path().join("api.json"), ROUTES.replace(r#""x-witty-auth":"user","#, extra)).unwrap();
            assert_eq!(codes(d.path()), want, "{extra}");
        }
        let post = ROUTES.replace(
            r#""get":{"operationId":"hello","x-witty-auth":"user","#,
            r#""post":{"operationId":"hello","x-witty-socket":true,"x-witty-auth":"user","#,
        );
        std::fs::write(d.path().join("api.json"), post).unwrap();
        assert_eq!(codes(d.path()), ["WM1017 /paths/~1hello/post/x-witty-socket"]);
    }

    fn setup(entries: Value) -> Value {
        json!({"extends":{"setup":entries}})
    }

    #[test]
    fn setup_steps_come_after_one_another_and_can_be_shown_again() {
        let step = |id: &str, more: Value| {
            let mut s = json!({"id":id,"label":"A step","run":{"page":"home"}});
            s.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            s
        };
        for (entries, want) in [
            (json!([step("a", json!({})), step("b", json!({"after":"a","version":2,"later":"In Settings, under Connections."}))]), vec![]),
            (json!([step("b", json!({"after":"a"})), step("a", json!({}))]), vec![]),
            (json!([step("a", json!({"after":"a"}))]), vec!["WM1022 /extends/setup/0/after"]),
            (json!([step("a", json!({"after":"nothing"}))]), vec!["WM1022 /extends/setup/0/after"]),
            (json!([step("a", json!({"version":0}))]), vec!["WM1003 /extends/setup/0/version"]),
            (json!([step("a", json!({"version":1.5}))]), vec!["WM1003 /extends/setup/0/version"]),
            (json!([step("a", json!({"later":"x".repeat(80)}))]), vec![]),
            (json!([step("a", json!({"later":"x".repeat(81)}))]), vec!["WM1003 /extends/setup/0/later"]),
            (json!([step("a", json!({"later":""}))]), vec!["WM1003 /extends/setup/0/later"]),
        ] {
            assert_eq!(codes(module(setup(entries.clone())).path()), want, "{entries}");
        }
    }

    #[test]
    fn setup_steps_name_anchors_what_they_save_and_when_they_show() {
        let step = |more: Value| {
            let mut s = json!({"id":"a","label":"A step","run":{"page":"home"}});
            s.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            s
        };
        for (entries, want) in [
            (json!([step(json!({"before":"libraries","libraryKinds":["games"]}))]), vec![]),
            (json!([step(json!({"after":"ready"}))]), vec![]),
            (json!([step(json!({"before":"nothing"}))]), vec!["WM1022 /extends/setup/0/before"]),
            (json!([step(json!({"after":"people","before":"ready"}))]), vec!["WM1022 /extends/setup/0/before"]),
            (json!([step(json!({"libraryKinds":[]}))]), vec!["WM1003 /extends/setup/0/libraryKinds"]),
            (json!([step(json!({"saves":["nope"]}))]), vec!["WM1079 /extends/setup/0/saves/0"]),
        ] {
            assert_eq!(codes(module(setup(entries.clone())).path()), want, "{entries}");
        }
        let d = module(json!({"settings":"settings.json","extends":{"setup":[step(json!({"saves":["a"]}))]}}));
        std::fs::write(d.path().join("settings.json"), r#"{"type":"object","properties":{"a":{"type":"string"}}}"#).unwrap();
        assert!(codes(d.path()).is_empty(), "{:?}", codes(d.path()));
    }

    #[test]
    fn a_settings_page_can_be_for_administrators_or_open_a_page_in_place_of_a_section() {
        let pages = |more: Value| {
            let mut p = json!({"id":"plugins","title":"T"});
            p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            json!({"settingsPages":[p]})
        };
        assert!(
            codes(module(pages(json!({"admin":true,"launch":"store","hidden":true,"keywords":["cores"],"after":"about"}))).path())
                .is_empty()
        );
        assert_eq!(codes(module(pages(json!({"hidden":true}))).path()), ["WM1080 /settingsPages/0/hidden"]);
    }

    #[test]
    fn a_version_is_a_number_or_a_date_with_its_line() {
        for (version, line, want) in [
            ("0.5.0-beta.2", None, vec![]),
            ("2026.12.22-testing.1", Some("0.5"), vec![]),
            ("2026.12.22-nightly.12", Some("0.10"), vec![]),
            ("0.5.0", Some("0.5"), vec!["WM1083 /line"]),
            ("2026.12.22", Some("0.5"), vec!["WM1083 /line"]),
            ("2026.12.22-testing.1", None, vec!["WM1083 /version"]),
            ("2026.12.22-testing.1", Some("0.5.0"), vec!["WM1003 /line"]),
            ("2026.12.22-testing.1", Some("0.05"), vec!["WM1003 /line"]),
            ("0.5.0-rc.1", None, vec!["WM1084 /version"]),
            ("0.5.0-dev", None, vec!["WM1084 /version"]),
            ("0.5.0-alpha.01", None, vec!["WM1084 /version"]),
            ("0.5.0-testing.1", None, vec!["WM1084 /version"]),
            ("2026.12.22-testing", Some("0.5"), vec!["WM1084 /version"]),
            ("2026.12.22-testing.0", Some("0.5"), vec!["WM1084 /version"]),
            ("2026.02.03-testing.1", Some("0.5"), vec!["WM1084 /version"]),
            // The schema can't know which months are short.
            ("2026.2.30-testing.1", Some("0.5"), vec!["WM1084 /version"]),
        ] {
            let mut m = json!({"version": version});
            if let Some(l) = line {
                m["line"] = json!(l);
            }
            assert_eq!(codes(module(m).path()), want, "{version} {line:?}");
        }
    }

    #[test]
    fn data_is_brought_up_from_an_earlier_format() {
        let of = |data: &str| {
            let text = r#"{"id":"hello","name":"H","version":"1.0.0","publisher":"someone","license":"MIT","status":"stable","api":"7","server":">=0.10.0-alpha""#;
            parse(&format!("{text}{data}}}")).map(|m| m.keeps().map(|d| (d.format, d.migrates_from)))
        };
        assert_eq!(of("").unwrap(), None);
        assert_eq!(of(r#","data":{"backup":"library"}"#).unwrap(), Some((1, 1)), "format 1, when it doesn't say");
        assert_eq!(of(r#","data":{"format":4,"migrations":"main"}"#).unwrap(), Some((4, 1)));
        assert_eq!(of(r#","data":{"format":4,"migratesFrom":3,"migrations":"main"}"#).unwrap(), Some((4, 3)));
        let e = of(r#","data":{"format":2,"migratesFrom":3,"migrations":"main"}"#).unwrap_err();
        assert_eq!((e[0].code.as_str(), e[0].pointer.as_str()), ("WM1085", "/data/migratesFrom"));
    }

    #[test]
    fn a_screenshot_is_a_file_that_is_packed() {
        let d = module(json!({"screenshots":["shots/one.png"]}));
        assert_eq!(codes(d.path()), ["WM1004 /screenshots/0"]);
        std::fs::create_dir(d.path().join("shots")).unwrap();
        std::fs::write(d.path().join("shots/one.png"), "x").unwrap();
        assert!(codes(d.path()).is_empty());
        let m = check(d.path(), None).manifest.unwrap();
        assert!(packed(d.path(), &m).contains("shots/one.png"));
    }

    #[test]
    fn a_manifest_and_its_description_have_a_size_limit_and_an_unfinished_one_is_noted() {
        let d = module(json!({"description":"about.md"}));
        std::fs::write(d.path().join("about.md"), "x".repeat(LONGEST_DESCRIPTION)).unwrap();
        assert!(codes(d.path()).is_empty(), "{:?}", codes(d.path()));
        std::fs::write(d.path().join("about.md"), "x".repeat(LONGEST_DESCRIPTION + 1)).unwrap();
        assert_eq!(codes(d.path()), ["WM1081 /description"]);
        let big = format!("{{\"id\":\"{}\"}}", "a".repeat(LARGEST));
        assert_eq!(parse(&big).unwrap_err()[0].code, "WM1002");
        let d = module(json!({"status":"incomplete","statusNote":"No sound yet."}));
        let found = check(d.path(), None).found;
        assert_eq!(found.iter().map(|f| (f.code.as_str(), f.severity)).collect::<Vec<_>>(), [("WM1082", witty_diag::Severity::Info)]);
    }

    #[test]
    fn a_program_name_is_a_plain_name() {
        for (entry, want) in [
            ("server_2.x-y", vec![]),
            ("my server", vec!["WM1040 /processes/main/entry"]),
            ("a".repeat(65).as_str(), vec!["WM1040 /processes/main/entry"]),
        ] {
            let d = module(json!({"processes":{"main":{"entry":entry,"limits":{"memory":"32MB","cpu":0.5}}}}));
            assert_eq!(codes(d.path()), want, "{entry}");
        }
    }

    #[test]
    fn a_route_limit_that_cant_be_kept_is_refused() {
        let routes = |more: &str| {
            format!(
                r#"{{"openapi":"3.1.0","info":{{"title":"T","version":"1"}},"paths":{{"/a":{{"get":{{"operationId":"a",{more}"responses":{{"200":{{"description":"ok"}}}}}}}}}}}}"#
            )
        };
        for (more, want) in [
            (r#""x-witty-auth":"user","x-witty-timeout":"45s","x-witty-max-answer":"4MB","x-witty-confirm":true,"#, vec![]),
            (r#""x-witty-auth":"ticket","x-witty-csp":"sandboxed-page","#, vec![]),
            (r#""x-witty-auth":"user","x-witty-timeout":"soon","#, vec!["WM1078 /paths/~1a/get/x-witty-timeout"]),
            (r#""x-witty-auth":"user","x-witty-max-answer":"0B","#, vec!["WM1078 /paths/~1a/get/x-witty-max-answer"]),
            (r#""x-witty-auth":"user","x-witty-csp":"sandboxed-page","#, vec!["WM1078 /paths/~1a/get/x-witty-csp"]),
            (r#""x-witty-auth":"ticket","x-witty-confirm":true,"#, vec!["WM1078 /paths/~1a/get/x-witty-confirm"]),
        ] {
            let d = module(json!({"routes":"api.json","processes":{"main":{"limits":{"memory":"32MB","cpu":0.5}}}}));
            std::fs::write(d.path().join("api.json"), routes(more)).unwrap();
            assert_eq!(codes(d.path()), want, "{more}");
        }
    }

    #[test]
    fn log_topics_have_a_label() {
        let topics = |t: Value| json!({"declares":{"logTopics":t}});
        for (t, want) in [
            (json!([{"id":"scan","label":"Scanning"},{"id":"cache","label":"Cache","description":"Hits and misses."}]), vec![]),
            (json!([{"id":"scan","label":"Scanning"},{"id":"scan","label":"Again"}]), vec!["WM1008 /declares/logTopics/1/id"]),
            (json!(["scan"]), vec!["WM1003 /declares/logTopics/0"]),
            (json!([{"id":"scan"}]), vec!["WM1003 /declares/logTopics/0"]),
            (json!([{"id":"Scan","label":"Scanning"}]), vec!["WM1003 /declares/logTopics/0/id"]),
            (json!([{"id":"scan","label":"S","icon":"x"}]), vec!["WM1003 /declares/logTopics/0/icon"]),
            (json!((0..9).map(|i| json!({"id":format!("t{i}"),"label":"T"})).collect::<Vec<_>>()), vec!["WM1003 /declares/logTopics"]),
        ] {
            assert_eq!(codes(module(topics(t.clone())).path()), want, "{t}");
        }
    }

    #[test]
    fn a_scan_may_name_up_to_256_extensions() {
        let scan = |n: usize| {
            let e: Vec<String> = (0..n).map(|i| format!(".e{i}")).collect();
            json!({"extends":{"scan":{"libraryKinds":["games"],"process":"main","identify":true,"extensions":e}}})
        };
        assert_eq!(codes(module(scan(256)).path()), Vec::<String>::new());
        assert_eq!(codes(module(scan(257)).path()), ["WM1003 /extends/scan/extensions"]);
    }

    #[test]
    fn settings_are_drawn_on_pages_in_groups_and_may_name_an_address() {
        let pages = json!([{"id":"general","title":"General"},{"id":"advanced","title":"Advanced","after":"network","keywords":["cache","speed"],
            "notes":[{"label":"Careful","text":"These change how it runs."}]}]);
        let d = module(json!({"settings":"settings.json","settingsPages":pages}));
        for (props, want) in [
            (json!({"a":{"x-witty-page":"advanced","x-witty-group":"Playback"},"b":{}}), vec![]),
            (json!({"a":{"x-witty-page":"nope"}}), vec!["WM1023 /properties/a/x-witty-page"]),
            (json!({"a":{"x-witty-page":4}}), vec!["WM1023 /properties/a/x-witty-page"]),
            (json!({"a":{"x-witty-group":""}}), vec!["WM1025 /properties/a/x-witty-group"]),
            (json!({"a":{"x-witty-group":"x".repeat(61)}}), vec!["WM1025 /properties/a/x-witty-group"]),
            (json!({"a":{"x-witty-group":3}}), vec!["WM1025 /properties/a/x-witty-group"]),
            (json!({"a":{"type":"string","format":"uri","x-witty-egress":true}}), vec!["WM2002 /settings"]),
            (
                json!({"a":{"type":"string","format":"uri","x-witty-egress":true,"x-witty-scope":"person"}}),
                vec!["WM1024 /properties/a/x-witty-egress"],
            ),
            (json!({"a":{"type":"string","x-witty-egress":true}}), vec!["WM1024 /properties/a/x-witty-egress"]),
            (json!({"a":{"type":"integer","format":"uri","x-witty-egress":true}}), vec!["WM1024 /properties/a/x-witty-egress"]),
            (json!({"a":{"type":"string","format":"uri","x-witty-egress":"yes"}}), vec!["WM1024 /properties/a/x-witty-egress"]),
        ] {
            let schema = json!({"type":"object","properties":props});
            std::fs::write(d.path().join("settings.json"), schema.to_string()).unwrap();
            assert_eq!(codes(d.path()), want, "{schema}");
        }
        // With the network capability, an address is fine for the server.
        let net = json!({"settings":"settings.json","permissions":[{"capability":"network","why":"Reaches the server it was told.","hosts":["example.com"]}]});
        let d = module(net);
        let schema = json!({"type":"object","properties":{"a":{"type":"string","format":"uri","x-witty-egress":true}}});
        std::fs::write(d.path().join("settings.json"), schema.to_string()).unwrap();
        assert_eq!(codes(d.path()), Vec::<String>::new());
        // No pages at all: any x-witty-page is unknown.
        let d = module(json!({"settings":"settings.json"}));
        std::fs::write(d.path().join("settings.json"), json!({"type":"object","properties":{"a":{"x-witty-page":"general"}}}).to_string())
            .unwrap();
        assert_eq!(codes(d.path()), ["WM1023 /properties/a/x-witty-page"]);
    }

    #[test]
    fn settings_pages_are_few_and_each_has_an_id() {
        let page = |id: &str| json!({"id":id,"title":"A page"});
        for (pages, want) in [
            (json!([page("a"), page("b"), page("c"), page("d")]), vec![]),
            (json!([page("a"), page("b"), page("c"), page("d"), page("e")]), vec!["WM1003 /settingsPages"]),
            (json!([page("a"), page("a")]), vec!["WM1008 /settingsPages/1/id"]),
            (json!([{"id":"a"}]), vec!["WM1003 /settingsPages/0"]),
            (json!([{"id":"A","title":"T"}]), vec!["WM1003 /settingsPages/0/id"]),
            (json!([{"id":"a","title":"T","keywords":(0..16).map(|i| format!("w{i}")).collect::<Vec<_>>()}]), vec![]),
            (
                json!([{"id":"a","title":"T","keywords":(0..17).map(|i| format!("w{i}")).collect::<Vec<_>>()}]),
                vec!["WM1003 /settingsPages/0/keywords"],
            ),
            (json!([{"id":"a","title":"T","notes":(0..4).map(|_| json!({"label":"L","text":"T"})).collect::<Vec<_>>()}]), vec![]),
            (
                json!([{"id":"a","title":"T","notes":(0..5).map(|_| json!({"label":"L","text":"T"})).collect::<Vec<_>>()}]),
                vec!["WM1003 /settingsPages/0/notes"],
            ),
            (json!([{"id":"a","title":"T","notes":[{"label":"L"}]}]), vec!["WM1003 /settingsPages/0/notes/0"]),
        ] {
            assert_eq!(codes(module(json!({"settingsPages":pages})).path()), want, "{pages}");
        }
    }

    #[test]
    fn the_visualizer_files_are_in_the_package() {
        let d = module(
            json!({"extends":{"visualizer":{"effects":"viz/effects.json","library":"viz","palettes":"viz/palettes.json","guard":"viz/guard.json"}}}),
        );
        assert_eq!(
            codes(d.path()),
            [
                "WM1004 /extends/visualizer/effects",
                "WM1004 /extends/visualizer/library",
                "WM1004 /extends/visualizer/palettes",
                "WM1004 /extends/visualizer/guard"
            ]
        );
        std::fs::create_dir_all(d.path().join("viz")).unwrap();
        std::fs::write(d.path().join("viz/effects.json"), "{}").unwrap();
        std::fs::write(d.path().join("viz/palettes.json"), "{}").unwrap();
        std::fs::write(d.path().join("viz/guard.json"), "{}").unwrap();
        assert_eq!(codes(d.path()), Vec::<String>::new());
        let escape = module(json!({"extends":{"visualizer":{"effects":"../x.json"}}}));
        assert!(codes(escape.path()).iter().all(|c| c == "WM1003 /extends/visualizer/effects"));
        assert!(!codes(escape.path()).is_empty());
        let none = module(json!({"extends":{"visualizer":{}}}));
        assert_eq!(codes(none.path()), ["WM1003 /extends/visualizer"], "it brings something");
    }

    /// A routes document with the four operations of a book reader, `change` applied to its text.
    fn book_routes(change: impl Fn(String) -> String) -> String {
        let op = |id: &str, path: &str, query: &str| {
            let q = if query.is_empty() {
                String::new()
            } else {
                format!(r#"{{"name":"{query}","in":"query","schema":{{"type":"string"}}}},"#)
            };
            let n = if path.contains("{n}") { r#",{"name":"n","in":"path","required":true,"schema":{"type":"integer"}}"# } else { "" };
            format!(
                r#""{path}":{{"get":{{"operationId":"{id}","x-witty-auth":"host","parameters":[{q}{{"name":"item","in":"path","required":true,"schema":{{"type":"string"}}}}{n}],"responses":{{"200":{{"description":"ok"}}}}}}}}"#
            )
        };
        let paths = [
            op("readerInfo", "/reader/{item}/info", ""),
            op("readerPage", "/reader/{item}/pages/{n}", ""),
            op("readerChapter", "/reader/{item}/chapter", "path"),
            op("readerSearch", "/reader/{item}/search", "q"),
        ]
        .join(",");
        change(format!(r#"{{"openapi":"3.1.0","info":{{"title":"T","version":"1.0.0"}},"paths":{{{paths}}}}}"#))
    }

    #[test]
    fn a_book_reader_has_the_four_routes_for_the_host() {
        let d = module(
            json!({"views":{"home":{"root":"web","fallback":false}},"extends":{"readers":[{"formats":["epub"],"view":"home","book":true}]}}),
        );
        let at = "WM1033 /extends/readers/0/book";
        for (change, want) in [
            (None, vec![]),
            (Some(("readerSearch", "readerFind")), vec![at]),
            (
                Some((
                    "\"x-witty-auth\":\"host\",\"parameters\":[{\"name\":\"q\"",
                    "\"x-witty-auth\":\"user\",\"parameters\":[{\"name\":\"q\"",
                )),
                vec![at],
            ),
            (Some(("/pages/{n}", "/page/{n}")), vec![at]),
            (Some(("\"name\":\"path\"", "\"name\":\"p\"")), vec![at]),
            (Some(("\"name\":\"q\",\"in\":\"query\"", "\"name\":\"q\",\"in\":\"header\"")), vec![at]),
        ] {
            let text = book_routes(|t| match change {
                Some((a, b)) => t.replace(a, b),
                None => t,
            });
            std::fs::write(d.path().join("api.json"), text).unwrap();
            assert_eq!(codes(d.path()), want, "{change:?}");
        }
        // The routes document is ROUTES: none of the four is there.
        std::fs::write(d.path().join("api.json"), ROUTES).unwrap();
        assert_eq!(codes(d.path()), [at; 4]);
        // Without book: true nothing is asked of the routes.
        let plain =
            module(json!({"views":{"home":{"root":"web","fallback":false}},"extends":{"readers":[{"formats":["epub"],"view":"home"}]}}));
        assert_eq!(codes(plain.path()), Vec::<String>::new());
    }

    #[test]
    fn a_player_has_something_to_play() {
        let with = |p: Value| module(json!({"views":{"home":{"root":"web","fallback":false}},"extends":{"players":[p]}}));
        for (p, want) in [
            (json!({"mediaKinds":["music"],"open":true}), vec![]),
            (json!({"mediaKinds":["music"],"open":true,"view":"home"}), vec![]),
            (json!({"mediaKinds":["music"],"stream":"hello"}), vec![]),
            (json!({"mediaKinds":["music"]}), vec!["WM1090 /extends/players/0"]),
            (json!({"mediaKinds":["music"],"open":false}), vec!["WM1090 /extends/players/0"]),
            (json!({"mediaKinds":["music"],"open":true,"stream":"hello"}), vec!["WM1090 /extends/players/0"]),
        ] {
            assert_eq!(codes(with(p.clone()).path()), want, "{p}");
        }
    }

    #[test]
    fn a_view_s_picture_host_is_a_server_setting_and_an_https_name_on_the_internet() {
        let with = |setting: Value| {
            let d = module(json!({"settings":"settings.json","views":{"home":{"root":"web","fallback":false,"imageSettings":["tiles"]}}}));
            std::fs::write(d.path().join("settings.json"), json!({"type":"object","properties":{"tiles":setting}}).to_string()).unwrap();
            d
        };
        let found = |s: Value| codes(with(s).path()).iter().any(|c| c == "WM1091 /views/home/imageSettings/0");
        assert!(!found(json!({"type":"string","format":"uri","default":""})));
        assert!(!found(json!({"type":"string","format":"uri","default":"https://tiles.example.org/{z}.png"})));
        for bad in [
            json!({"type":"string","default":""}),
            json!({"type":"string","format":"uri","x-witty-scope":"person","default":""}),
            json!({"type":"string","format":"uri","default":"http://tiles.example.org/"}),
            json!({"type":"string","format":"uri","default":"https://192.168.1.2/"}),
        ] {
            assert!(found(bad.clone()), "{bad}");
        }
        assert_eq!(picture_origin("https://Tiles.example.org:8443/{z}/x?key=1").as_deref(), Ok("https://tiles.example.org:8443"));
        for bad in [
            "",
            "tiles.example.org",
            "https://",
            "https://a b.example.org",
            "https://nas",
            "https://x.home.arpa",
            "https://1.2.3.4",
            "https://0x7f.1",
            "https://*.example.org",
        ] {
            assert!(picture_origin(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn an_address_template_leads_only_to_names_on_the_internet() {
        let one = "https://Tiles.example.org:8443/{z}/{x}/{y}.png?key=1";
        assert_eq!(address_template(one).unwrap(), ["https://tiles.example.org:8443"]);
        let two = "https://{s:a,b}.tiles.example.org/{z}/{y}/{x}";
        assert_eq!(address_template(two).unwrap(), ["https://a.tiles.example.org", "https://b.tiles.example.org"]);
        for bad in [
            "",
            "http://tiles.example.org/{z}/{x}/{y}",
            "https://tiles.example.org/{z}/{x}",
            "https://tiles.example.org/{z}/{x}/{y}/{y}",
            "https://tiles.example.org/{z}/{x}/{y}/{q}",
            "https://tiles.example.org/{z}/{x}/{y} b",
            "https://tiles.example.org/{s:a,b}/{z}/{x}/{y}",
            "https://tiles.{s:a,b}.example.org/{z}/{x}/{y}",
            "https://{x}.example.org/{z}/{x}/{y}",
            "https://{s:}.example.org/{z}/{x}/{y}",
            "https://{s:a,a}.example.org/{z}/{x}/{y}",
            "https://{s:a,b.evil}.example.org/{z}/{x}/{y}",
            "https://{s:1,2,3,4,5,6,7,8,9}.example.org/{z}/{x}/{y}",
            "https://{s:a,b/{z}/{x}/{y}",
            "https://{s:a,b}/{z}/{x}/{y}",
            "https://{s:192,193}.168.1.2/{z}/{x}/{y}",
            "https://{s:a,b}.lan/{z}/{x}/{y}",
            "https://me@tiles.example.org/{z}/{x}/{y}",
            "https://10.0.0.1/{z}/{x}/{y}",
        ] {
            assert!(address_template(bad).is_err(), "{bad:?}");
        }
        let with = |setting: Value| {
            let d = module(json!({"settings":"settings.json","views":{"home":{"root":"web","fallback":false,"imageSettings":["tiles"]}}}));
            std::fs::write(d.path().join("settings.json"), json!({"type":"object","properties":{"tiles":setting}}).to_string()).unwrap();
            codes(d.path()).into_iter().filter(|c| c.starts_with("WM109")).collect::<Vec<_>>()
        };
        assert!(with(json!({"type":"string","format":"address-template","default":two})).is_empty());
        for bad in [
            json!({"type":"string","format":"address-template","default":"https://10.0.0.1/{z}/{x}/{y}"}),
            json!({"type":"string","format":"address-template","x-witty-scope":"person","default":""}),
        ] {
            assert_eq!(with(bad.clone()).len(), 2, "both the setting and the view that names it: {bad}");
        }
    }

    #[test]
    fn a_container_image_can_t_change_unseen() {
        let with = |more: Value| {
            let mut p = json!({"capability":"containers","why":"It runs a program."});
            p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            codes(module(json!({"permissions":[p]})).path())
        };
        let digest = format!("example/emulator@sha256:{}", "a".repeat(64));
        assert_eq!(with(json!({"images":["registry.example.org:5000/a/b:1.4.2", digest],"engines":["podman"]})), Vec::<String>::new());
        for bad in ["example/emulator", "example/emulator:latest", "registry.example.org:5000/emulator"] {
            assert_eq!(with(json!({"images":[bad]})), ["WM1092 /permissions/0/images/0"], "{bad}");
        }
        assert!(!with(json!({})).is_empty(), "the images are always named");
        let wrong = json!({"permissions":[{"capability":"jobs","why":"It tidies up.","images":["a:1"]}]});
        assert!(!codes(module(wrong).path()).is_empty(), "images are for containers only");
    }

    #[test]
    fn a_player_streams_from_a_get_route_for_a_person_or_a_ticket() {
        let with = |stream: &str| json!({"views":{"home":{"root":"web","fallback":false}},"extends":{"players":[{"mediaKinds":["video"],"view":"home","stream":stream}]}});
        let d = module(with("hello"));
        assert_eq!(codes(d.path()), Vec::<String>::new());
        assert_eq!(codes(module(with("nothing")).path()), ["WM1007 /extends/players/0/stream"]);
        assert_eq!(codes(module(with("../x")).path()), ["WM1003 /extends/players/0/stream"]);
        let nope = json!({"views":{"home":{"root":"web","fallback":false}},"extends":{"players":[{"mediaKinds":["video"],"view":"home"}]}});
        assert_eq!(codes(module(nope).path()), Vec::<String>::new(), "a player needn't stream");
        for (route, want) in [
            (ROUTES.replace(r#""x-witty-auth":"user","#, r#""x-witty-auth":"ticket","#), vec![]),
            (ROUTES.replace(r#""x-witty-auth":"user","#, r#""x-witty-auth":"admin","#), vec!["WM1020 /extends/players/0/stream"]),
            (ROUTES.replace(r#""x-witty-auth":"user","#, r#""x-witty-auth":"host","#), vec!["WM1020 /extends/players/0/stream"]),
            (ROUTES.replace(r#""name":"item""#, r#""name":"id""#), vec!["WM1020 /extends/players/0/stream"]),
            (
                ROUTES.replace(r#""get":{"operationId":"hello""#, r#""post":{"operationId":"hello""#),
                vec!["WM1020 /extends/players/0/stream"],
            ),
        ] {
            std::fs::write(d.path().join("api.json"), route).unwrap();
            assert_eq!(codes(d.path()), want);
        }
    }

    #[test]
    fn a_route_keeps_out_of_the_servers_own_paths() {
        let d = module(json!({}));
        for (path, want) in [
            ("/files", vec!["WM1032 /paths/~1files"]),
            ("/files/logo", vec!["WM1032 /paths/~1files~1logo"]),
            ("/settings/main", vec!["WM1032 /paths/~1settings~1main"]),
            ("/views/home", vec!["WM1032 /paths/~1views~1home"]),
            ("/storage", vec!["WM1032 /paths/~1storage"]),
            ("/filesystem", vec![]),
            ("/my/files", vec![]),
        ] {
            std::fs::write(d.path().join("api.json"), ROUTES.replace(r#""/hello""#, &format!("{path:?}"))).unwrap();
            assert_eq!(codes(d.path()), want, "{path}");
        }
    }

    #[test]
    fn a_diagnose_can_be_answered_stopped_and_offered() {
        let why = "It looks at discs an administrator picks.";
        let kinds = json!([{"name": "dvd", "title": "DVD folder", "markers": ["VIDEO_TS"]}, {"name": "iso", "title": "Disc image", "extensions": [".iso"]}]);
        let good = |diagnose: Value| {
            json!({"extends": {"diagnose": diagnose}, "events": {"subscribe": ["task.cancelled"]},
                "permissions": [{"capability": "diagnose", "why": why}]})
        };
        let d = module(good(json!({"kinds": kinds})));
        assert_eq!(codes(d.path()), Vec::<String>::new());
        // With a settings-like schema of options.
        std::fs::write(d.path().join("options.json"), r#"{"type":"object","properties":{"deep":{"type":"boolean"}}}"#).unwrap();
        let d2 = module(good(json!({"kinds": kinds, "options": "options.json"})));
        std::fs::copy(d.path().join("options.json"), d2.path().join("options.json")).unwrap();
        assert_eq!(codes(d2.path()), Vec::<String>::new());
        std::fs::write(d2.path().join("options.json"), r#"{"type":"string"}"#).unwrap();
        assert_eq!(codes(d2.path()), ["WM1072 /extends/diagnose/options"]);
        // Nothing to stop it with, a process without the permission, or none for the module.
        let mut m = good(json!({"kinds": kinds}));
        m["events"]["subscribe"] = json!([]);
        assert_eq!(codes(module(m).path()), ["WM1072 /extends/diagnose"]);
        let mut m = good(json!({"kinds": kinds}));
        m["processes"] = json!({"main": {"permissions": [], "limits": {"memory": "32MB", "cpu": 0.5}}});
        assert_eq!(codes(module(m).path()), ["WM1072 /extends/diagnose/process"]);
        let mut m = good(json!({"kinds": kinds}));
        m["permissions"] = json!([{"capability": "tasks", "why": why}]);
        assert_eq!(codes(module(m).path()), ["WM2002 /extends/diagnose", "WM1072 /extends/diagnose/process"]);
        // task.cancelled is heard with tasks or with diagnose.
        let mut m = good(json!({"kinds": kinds}));
        m["permissions"] = json!([{"capability": "notify", "why": why}]);
        m["extends"] = json!({});
        assert_eq!(codes(module(m).path()), ["WM2002 /events/subscribe/0"]);
        // Kinds that can't be offered.
        for (k, want) in [
            (json!([]), "WM1073 /extends/diagnose/kinds"),
            (json!((0..33).map(|i| json!({"name": format!("k{i}"), "title": "K"})).collect::<Vec<_>>()), "WM1073 /extends/diagnose/kinds"),
            (json!([{"name": "a", "title": "A", "markers": ["VIDEO_TS/VOB"]}]), "WM1073 /extends/diagnose/kinds/0/markers/0"),
            (json!([{"name": "a", "title": "A", "markers": ["BDMV", ".."]}]), "WM1073 /extends/diagnose/kinds/0/markers/1"),
            (json!([{"name": "a", "title": "A", "markers": [""]}]), "WM1073 /extends/diagnose/kinds/0/markers/0"),
            (json!([{"name": "a", "title": "A", "markers": ["a\\b"]}]), "WM1073 /extends/diagnose/kinds/0/markers/0"),
            (json!([{"name": "a", "title": "A", "extensions": ["iso"]}]), "WM1073 /extends/diagnose/kinds/0/extensions/0"),
            (json!([{"name": "a", "title": "A", "extensions": [".ISO"]}]), "WM1073 /extends/diagnose/kinds/0/extensions/0"),
            (json!([{"name": "a", "title": "A", "extensions": [".toolongending"]}]), "WM1073 /extends/diagnose/kinds/0/extensions/0"),
            (json!([{"name": "a", "title": "A"}, {"name": "a", "title": "B"}]), "WM1008 /extends/diagnose/kinds/1/name"),
        ] {
            assert_eq!(codes(module(good(json!({"kinds": k}))).path()), [want], "{k}");
        }
    }

    #[test]
    fn an_event_is_asked_for_by_kind_only_when_it_has_one() {
        let on = |t: &str| module(json!({"events": {"subscribe": [{"type": t, "kinds": ["comic"]}]}}));
        assert_eq!(codes(on("library.items.changed").path()), Vec::<String>::new());
        assert_eq!(codes(on("library.scan.finished").path()), ["WM1076 /events/subscribe/0/kinds"]);
        let s: crate::Subscription = serde_json::from_value(json!({"type": "library.item.added", "kinds": ["comic"]})).unwrap();
        assert!(s.takes(&json!({"kind": "comic"})) && !s.takes(&json!({"kind": "song"})) && !s.takes(&json!({})));
        assert!(crate::Subscription::default().takes(&json!({})));
    }

    #[test]
    fn the_values_of_a_setting_have_labels() {
        let with = |labels: Value| {
            let d = module(json!({"settings": "settings.json"}));
            let p = json!({"layout": {"type": "string", "enum": ["single", "double"], "default": "single", "x-witty-enum-labels": labels}});
            std::fs::write(d.path().join("settings.json"), json!({"type": "object", "properties": p}).to_string()).unwrap();
            codes(d.path())
        };
        assert_eq!(with(json!({"single": "One page", "double": "Two pages"})), Vec::<String>::new());
        for bad in [
            json!({"single": "One page"}),
            json!({"single": "a", "double": "b", "strip": "c"}),
            json!({"single": "", "double": "b"}),
            json!(["a"]),
        ] {
            assert_eq!(with(bad.clone()), ["WM1077 /properties/layout/x-witty-enum-labels"], "{bad}");
        }
    }

    #[test]
    fn a_program_of_its_own_may_say_how_it_is_built() {
        let with = |programs: Value| {
            module(json!({"permissions": [{"capability": "programs", "why": "Runs games.", "programs": programs}],
                "build": {"runner": {"kind": "rust", "main": "runner"}}}))
        };
        assert_eq!(codes(with(json!(["runner", "main"])).path()), Vec::<String>::new());
        assert_eq!(codes(with(json!(["main"])).path()), ["WM1005 /build/runner"]);
    }

    #[test]
    fn a_programs_limits_name_one_it_starts() {
        let with = |limits: Value| {
            let programs = json!({"capability": "programs", "why": "Runs games.", "programs": ["tool:ffmpeg", "game-runner"],
                "programLimits": limits});
            module(json!({"permissions": [programs]}))
        };
        let l = json!({"memory": "4GB", "cpu": 8, "reason": "Large games need it."});
        assert_eq!(codes(with(json!({"game-runner": l, "tool:ffmpeg": l})).path()), Vec::<String>::new());
        assert_eq!(codes(with(json!({"ffmpeg": l})).path()), ["WM1074 /permissions/0/programLimits/ffmpeg"]);
    }

    #[test]
    fn a_test_setup_is_another_operation_that_changes_something() {
        let d = module(json!({}));
        let try_it = |setup: &str, answers: &str| {
            let text = format!(
                r##"{{"openapi":"3.1.0","info":{{"title":"T","version":"1.0.0"}},"paths":{{
                "/picture":{{"get":{{"operationId":"getPicture","x-witty-auth":"user","x-witty-test-setup":{setup},"responses":{{{answers}}}}},
                "put":{{"operationId":"putPicture","x-witty-auth":"user","responses":{{"204":{{"description":"Kept."}}}}}}}}}}}}"##
            );
            std::fs::write(d.path().join("api.json"), text).unwrap();
            codes(d.path())
        };
        let both = r#""204":{"description":"It is there."},"404":{"description":"None."}"#;
        let bad = vec!["WM1075 /paths/~1picture/get/x-witty-test-setup"];
        assert_eq!(try_it("\"putPicture\"", both), Vec::<String>::new());
        assert_eq!(try_it("\"nothing\"", both), bad);
        assert_eq!(try_it("\"getPicture\"", both), bad);
        assert_eq!(try_it("true", both), bad);
        assert_eq!(try_it("\"putPicture\"", r#""204":{"description":"It is there."}"#), bad);
    }

    #[test]
    fn a_route_takes_from_one_byte_to_four_gigabytes() {
        let d = module(json!({}));
        for (max, want) in [
            ("1", vec![]),
            ("4294967296", vec![]),
            ("0", vec!["WM1021 /paths/~1hello/get/x-witty-max-body"]),
            ("4294967297", vec!["WM1021 /paths/~1hello/get/x-witty-max-body"]),
            ("\"big\"", vec!["WM1021 /paths/~1hello/get/x-witty-max-body"]),
            ("-5", vec!["WM1021 /paths/~1hello/get/x-witty-max-body"]),
        ] {
            let route = ROUTES.replace(r#""x-witty-auth":"user","#, &format!(r#""x-witty-auth":"user","x-witty-max-body":{max},"#));
            std::fs::write(d.path().join("api.json"), route).unwrap();
            assert_eq!(codes(d.path()), want, "{max}");
        }
        // Bytes in a body need a limit, and nothing but bytes or JSON is a body.
        let raw = |extra: &str, kind: &str| {
            ROUTES.replace(r#""get":{"operationId":"hello","x-witty-auth":"user","#, &format!(r#""put":{{"operationId":"hello","x-witty-auth":"user",{extra}"requestBody":{{"content":{{"{kind}":{{"schema":{{"type":"string"}}}}}}}},"#))
        };
        std::fs::write(d.path().join("api.json"), raw(r#""x-witty-max-body":5000000,"#, "application/octet-stream")).unwrap();
        assert_eq!(codes(d.path()), Vec::<String>::new());
        std::fs::write(d.path().join("api.json"), raw("", "application/octet-stream")).unwrap();
        assert_eq!(codes(d.path()).len(), 1, "no limit");
        std::fs::write(d.path().join("api.json"), raw(r#""x-witty-max-body":5,"#, "text/plain")).unwrap();
        assert_eq!(codes(d.path()).len(), 1, "only bytes or JSON");
        // A stream of bytes has no cap, and says so in place of one.
        std::fs::write(d.path().join("api.json"), raw(r#""x-witty-body":"stream","#, "application/octet-stream")).unwrap();
        assert_eq!(codes(d.path()), Vec::<String>::new());
        std::fs::write(d.path().join("api.json"), raw(r#""x-witty-body":"stream","x-witty-max-body":5,"#, "application/octet-stream"))
            .unwrap();
        assert_eq!(codes(d.path()).len(), 1, "a stream and a cap");
    }

    #[test]
    fn ports_are_a_few_ranges_on_the_home_network() {
        let why = "Listens for the game's stream.";
        let lan = |ports: Value| json!({"permissions":[{"capability":"network.listen.lan","why":why,"ports":ports}]});
        let r = |proto: &str, from: u32, to: u32| json!({"protocol":proto,"from":from,"to":to,"why":why});
        for (more, want) in [
            (lan(json!([r("udp", 47998, 48000), r("tcp", 47984, 47984), r("udp", 1024, 65535 - 64511 + 1024 - 1 - 1000)])), vec![]),
            (lan(json!([r("udp", 5000, 4000)])), vec!["WM1018 /permissions/0/ports/0"]),
            (lan(json!([r("udp", 5000, 5010), r("udp", 5010, 5020)])), vec!["WM1018 /permissions/0/ports/1"]),
            (lan(json!([r("udp", 5000, 5010), r("tcp", 5000, 5010)])), vec![]),
            (lan(json!([r("udp", 5000, 6023)])), vec![]),
            (lan(json!([r("udp", 5000, 6024)])), vec!["WM1018 /permissions/0/ports/0"]),
            (
                lan(json!([r("udp", 5000, 5000), r("udp", 5002, 5002), r("udp", 5004, 5004), r("udp", 5006, 5006), r("udp", 5008, 5008)])),
                vec!["WM1003 /permissions/0/ports"],
            ),
            (lan(json!([r("udp", 80, 90)])), vec!["WM1003 /permissions/0/ports/0/from", "WM1003 /permissions/0/ports/0/to"]),
            (lan(json!([r("udp", 5000, 70000)])), vec!["WM1003 /permissions/0/ports/0/to"]),
            (lan(json!([r("sctp", 5000, 5001)])), vec!["WM1003 /permissions/0/ports/0/protocol"]),
            (json!({"permissions":[{"capability":"network","why":why,"any":true,"ports":[r("udp", 5000, 5001)]}]}), vec![]),
            (
                json!({"permissions":[{"capability":"network","why":why,"hosts":["api.example.com"],"ports":[r("udp", 5000, 5001)]}]}),
                vec!["WM2008 /permissions/0/ports"],
            ),
            (json!({"permissions":[{"capability":"notify","why":why,"ports":[r("udp", 5000, 5001)]}]}), vec!["WM1003 /permissions/0"]),
            (
                json!({"permissions":[
                    {"capability":"network.listen.lan","why":why,"ports":[r("udp", 5000, 5600)]},
                    {"capability":"network","why":why,"any":true,"ports":[r("tcp", 6000, 6600)]}]}),
                vec!["WM1018 /permissions/1/ports/0"],
            ),
        ] {
            let d = module(more.clone());
            assert_eq!(codes(d.path()), want, "{more}");
        }
    }

    #[test]
    fn a_room_runs_a_program_the_module_has() {
        let why = "Runs the emulator, which reads files nobody can vouch for.";
        let ask = |all: &[&str]| all.iter().map(|c| json!({"capability":c,"why":why})).collect::<Vec<_>>();
        let room = |program: Value| json!({"game":{"program":program,"memoryMb":2048,"seconds":3600,"why":why}});
        let of_package = room(json!({"package":"game-runner"}));
        let e =
            |name: &str, os: &str, kind: &str| json!({"name":name,"sha256":"a".repeat(64),"os":os,"arch":"x86_64","kind":kind,"size":1});
        for (more, want) in [
            (json!({"rooms":of_package,"permissions":ask(&["rooms.run"])}), vec![]),
            (json!({"rooms":of_package}), vec!["WM2002 /rooms"]),
            (json!({"permissions":ask(&["rooms.run"])}), vec!["WM1100 /permissions/0"]),
            (json!({"rooms":room(json!({"package":"../sh"})),"permissions":ask(&["rooms.run"])}), vec!["WM1003 /rooms/game/program"]),
            (
                json!({"rooms":room(json!({"native":"runner"})),"native":"native.json","permissions":ask(&["rooms.run","native.run"])}),
                vec![],
            ),
            (
                json!({"rooms":room(json!({"native":"core"})),"native":"native.json","permissions":ask(&["rooms.run","native.run"])}),
                vec!["WM1100 /rooms/game/program/native"],
            ),
        ] {
            let d = module(more.clone());
            let list = json!([e("runner", "linux", "program"), e("runner.exe", "windows", "program"), e("core", "linux", "library")]);
            std::fs::write(d.path().join("native.json"), list.to_string()).unwrap();
            assert_eq!(codes(d.path()), want, "{more}");
        }
    }

    #[test]
    fn native_code_is_a_signed_list_and_a_capability() {
        let why = "Runs the emulator cores it downloads.";
        let more = json!({"native":"native.json","permissions":[{"capability":"native.run","why":why}]});
        let hash = "a".repeat(64);
        let e = |name: &str, os: &str| json!({"name":name,"sha256":hash,"os":os,"arch":"aarch64","kind":"library","size":10});
        let d = module(more.clone());
        let put = |l: Value| std::fs::write(d.path().join("native.json"), l.to_string()).unwrap();
        put(json!([e("core.dylib", "macos"), e("core.so", "linux"), e("core.dylib", "windows")]));
        assert_eq!(codes(d.path()), Vec::<String>::new());
        put(json!([]));
        assert_eq!(codes(d.path()), Vec::<String>::new());
        put(json!([e("core.so", "linux"), e("core.so", "linux")]));
        assert_eq!(codes(d.path()), ["WM1019 /1"]);
        for (bad, want) in [
            (json!([{"name":"a/b","sha256":hash,"os":"linux","arch":"aarch64","kind":"library","size":1}]), "WM1003 /0/name"),
            (json!([{"name":"a","sha256":"ABC","os":"linux","arch":"aarch64","kind":"library","size":1}]), "WM1003 /0/sha256"),
            (json!([{"name":"a","sha256":hash,"os":"plan9","arch":"aarch64","kind":"library","size":1}]), "WM1003 /0/os"),
            (json!([{"name":"a","sha256":hash,"os":"linux","arch":"mips","kind":"library","size":1}]), "WM1003 /0/arch"),
            (json!([{"name":"a","sha256":hash,"os":"linux","arch":"aarch64","kind":"script","size":1}]), "WM1003 /0/kind"),
            (json!([{"name":"a","sha256":hash,"os":"linux","arch":"aarch64","kind":"library","size":-1}]), "WM1003 /0/size"),
            (json!([{"name":"a","sha256":hash,"os":"linux","arch":"aarch64","kind":"library"}]), "WM1003 /0"),
            (json!({"a": 1}), "WM1003 "),
        ] {
            put(bad.clone());
            assert_eq!(codes(d.path()), [want], "{bad}");
        }
        let many: Vec<Value> = (0..4097).map(|i| e(&format!("f{i}"), "linux")).collect();
        put(json!(many));
        assert_eq!(codes(d.path()), ["WM1003 "], "at most 4096");
        std::fs::remove_file(d.path().join("native.json")).unwrap();
        assert_eq!(codes(d.path()), ["WM1004 /native"], "the file has to be there");
        // The list needs the capability, and the capability a list.
        assert_eq!(codes(module(json!({"native":"native.json"})).path()), ["WM2002 /native", "WM1004 /native"]);
        let d = module(json!({"permissions":[{"capability":"native.run","why":why}]}));
        assert_eq!(codes(d.path()), ["WM1019 /permissions/0"]);
    }

    #[test]
    fn settings_belong_to_the_server_or_to_each_person() {
        let d = module(json!({"settings":"settings.json"}));
        for (props, want) in [
            (
                json!({"a":{"type":"string"},"b":{"type":"integer","default":1,"x-witty-scope":"person"},"c":{"x-witty-scope":"server"}}),
                vec![],
            ),
            (json!({"a":{"x-witty-scope":"everyone"}}), vec!["WM1013 /properties/a/x-witty-scope"]),
            (json!({"a":{"x-witty-scope":3}}), vec!["WM1013 /properties/a/x-witty-scope"]),
            (json!({"a":{"x-witty-scope":"person","x-witty-secret":true}}), vec!["WM1014 /properties/a"]),
            (json!({"a":{"x-witty-scope":"person","writeOnly":true}}), vec!["WM1014 /properties/a"]),
            (json!({"a":{"x-witty-scope":"person","x-witty-secret":false}}), vec![]),
            (json!({"a":{"x-witty-secret":true},"b":{"writeOnly":true,"x-witty-scope":"server"}}), vec![]),
        ] {
            let schema = json!({"type":"object","properties":props});
            std::fs::write(d.path().join("settings.json"), schema.to_string()).unwrap();
            assert_eq!(codes(d.path()), want, "{schema}");
        }
        let required = json!({"type":"object","required":["a"],"properties":{"a":{"x-witty-scope":"person"}}});
        // A folder an administrator picks: read or write, the server's, and asked for.
        for (props, want) in [
            (json!({"dvr":{"type":"string","format":"folder","x-witty-access":"write"}}), vec!["WM2002 /settings"]),
            (json!({"dvr":{"type":"string","format":"folder"}}), vec!["WM2002 /settings"]),
            (json!({"dvr":{"type":"string","format":"folder","x-witty-access":"all"}}), vec!["WM1030 /properties/dvr"]),
            (json!({"dvr":{"type":"integer","format":"folder"}}), vec!["WM1030 /properties/dvr"]),
            (json!({"dvr":{"type":"string","format":"folder","x-witty-scope":"person"}}), vec!["WM1030 /properties/dvr"]),
        ] {
            let schema = json!({"type":"object","properties":props});
            std::fs::write(d.path().join("settings.json"), schema.to_string()).unwrap();
            assert_eq!(codes(d.path()), want, "{schema}");
        }
        std::fs::write(d.path().join("settings.json"), required.to_string()).unwrap();
        assert_eq!(codes(d.path()), ["WM1014 /properties/a"]);
    }

    #[test]
    fn a_library_an_administrator_picks_is_written_to_and_its_files_have_a_limit() {
        let why = "Writes the files it makes.";
        let files = json!({"capability":"library.files.write","why":why});
        let d = module(json!({"settings":"settings.json"}));
        let with = |props: Value| std::fs::write(d.path().join("settings.json"), json!({"type":"object","properties":props}).to_string());
        for (props, want) in [
            (json!({"radio":{"type":"string","format":"library","x-witty-access":"write"}}), vec!["WM2002 /settings"]),
            (json!({"radio":{"type":"string","format":"library"}}), vec!["WM1050 /properties/radio"]),
            (json!({"radio":{"type":"string","format":"library","x-witty-access":"read"}}), vec!["WM1050 /properties/radio"]),
            (json!({"radio":{"type":"integer","format":"library","x-witty-access":"write"}}), vec!["WM1050 /properties/radio"]),
            (
                json!({"radio":{"type":"string","format":"library","x-witty-access":"write","x-witty-scope":"person"}}),
                vec!["WM1050 /properties/radio"],
            ),
        ] {
            with(props.clone()).unwrap();
            assert_eq!(codes(d.path()), want, "{props}");
        }
        let d = module(json!({"settings":"settings.json","permissions":[files.clone()]}));
        std::fs::write(
            d.path().join("settings.json"),
            json!({"type":"object","properties":{"radio":{"type":"string","format":"library","x-witty-access":"write"}}}).to_string(),
        )
        .unwrap();
        assert_eq!(codes(d.path()), Vec::<String>::new(), "asked for, it is fine");

        // The most a file may be is the manifest's to say, and asks for the capability.
        let limit = |n: Value, permissions: Value| json!({"libraryFiles":{"maxBytes":n},"permissions":permissions});
        assert_eq!(codes(module(limit(json!(1000), json!([]))).path()), ["WM2002 /libraryFiles"]);
        for n in [json!(1), json!(4_294_967_296_u64), json!(68_719_476_736_u64)] {
            assert_eq!(codes(module(limit(n.clone(), json!([files.clone()]))).path()), Vec::<String>::new(), "{n}");
        }
        for n in [json!(0), json!(-1), json!(68_719_476_737_u64), json!("4GB"), json!(1.5)] {
            let found = codes(module(limit(n.clone(), json!([files.clone()]))).path());
            assert!(!found.is_empty() && found.iter().all(|c| c.starts_with("WM1003")), "{n}: {found:?}");
        }
        let m = witty_manifest_of(json!({"libraryFiles":{}}));
        assert_eq!(m.library_file_most(), 4 << 30, "four GiB without a word");
        assert_eq!(witty_manifest_of(json!({"libraryFiles":{"maxBytes":5000}})).library_file_most(), 5000);
    }

    /// A manifest with more than the plain one has.
    fn witty_manifest_of(more: Value) -> Manifest {
        let mut m = json!({"id":"hello","name":"Hello","version":"1.0.0-alpha","publisher":"someone","license":"MIT",
            "status":"stable","api":"7","server":">=0.10.0-alpha"});
        m.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        parse(&m.to_string()).unwrap()
    }

    #[test]
    fn a_job_may_wait_up_to_a_day_after_the_module_starts() {
        let job = |after: &str| json!({"extends":{"jobs":[{"id":"a","label":"A","process":"main","after":after}]}});
        for ok in ["1ms", "90s", "15m", "2h", "24h", "1440m", "86400s"] {
            assert_eq!(codes(module(job(ok)).path()), Vec::<String>::new(), "{ok}: a schedule of its own");
        }
        for (bad, want) in [("25h", "WM1051"), ("1441m", "WM1051"), ("86401s", "WM1051"), ("0s", "WM1051"), ("0ms", "WM1051")] {
            let found = codes(module(job(bad)).path());
            assert_eq!(found, [format!("{want} /extends/jobs/0/after")], "{bad}");
        }
        for bad in ["2d", "1.5h", "-1m", "", "soon"] {
            let found = codes(module(job(bad)).path());
            assert!(found.iter().any(|c| c.starts_with("WM1003")), "{bad}: {found:?}");
        }
        // It combines with every, and leaves a job with neither it nor any other schedule at WM1010.
        let both = json!({"extends":{"jobs":[{"id":"a","label":"A","process":"main","after":"5m","every":"1h"}]}});
        assert_eq!(codes(module(both).path()), Vec::<String>::new());
        let none = json!({"extends":{"jobs":[{"id":"a","label":"A","process":"main"}]}});
        assert_eq!(codes(module(none).path()), ["WM1010 /extends/jobs/0"]);
    }

    #[test]
    fn the_internet_is_a_capability_of_its_own() {
        let why = "Fetches pictures from the web.";
        let net = |more: Value| {
            let mut p = json!({"capability":"network.internet","why":why});
            p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            json!({"permissions":[p]})
        };
        assert_eq!(codes(module(net(json!({}))).path()), Vec::<String>::new());
        for more in [json!({"hosts":["example.com"]}), json!({"any":true})] {
            assert!(codes(module(net(more.clone())).path()).iter().all(|c| c.starts_with("WM1003")), "{more}: it has no list of hosts");
            assert!(!codes(module(net(more.clone())).path()).is_empty(), "{more}");
        }
        // An address an administrator typed may be reached with it.
        let mut m = net(json!({}));
        m["settings"] = json!("settings.json");
        let d = module(m);
        let schema = json!({"type":"object","properties":{"feed":{"type":"string","format":"uri","x-witty-egress":true}}});
        std::fs::write(d.path().join("settings.json"), schema.to_string()).unwrap();
        assert_eq!(codes(d.path()), Vec::<String>::new());
    }

    #[test]
    fn a_settings_schema_with_a_keyword_the_checker_lacks_is_refused_by_name() {
        let d = module(json!({"settings":"settings.json"}));
        let schema = json!({"type":"object","properties":{"a":{"type":"string"}},"dependentSchemas":{"a":true}});
        std::fs::write(d.path().join("settings.json"), schema.to_string()).unwrap();
        let found = check(d.path(), None).found;
        assert_eq!(found[0].code, "WM1002");
        assert!(found[0].message.contains("dependentSchemas"), "{}", found[0].message);
    }

    #[test]
    fn a_parental_switch_names_one_the_module_declares_and_guards_something() {
        let d = module(json!({"declares": {"parental": [{"id": "dvr", "label": "Recording"}]}}));
        put(d.path(), "screens.json", r#"{"commands":[{"op":"m:rec","label":"Record","parental":"nope"}]}"#);
        let found: Vec<_> = codes(d.path()).into_iter().filter(|c| c.starts_with("WM109")).collect();
        assert_eq!(found, ["WM1095 /commands/0/parental", "WM1096 /declares/parental/0"]);
    }

    #[test]
    fn a_view_lists_only_https_origins_to_load_pictures_from() {
        let views = |images: Value| json!({"views":{"a":{"root":"web","fallback":"home","images":images}}});
        for (images, want) in [
            (json!([]), vec![]),
            (json!(["https://tiles.example.org", "https://a.b.example.com:8443", "https://localhost", "https://203.0.113.7:443"]), vec![]),
            (json!(["http://tiles.example.org"]), vec!["WM1015 /views/a/images/0"]),
            (json!(["tiles.example.org", "//tiles.example.org"]), vec!["WM1015 /views/a/images/0", "WM1015 /views/a/images/1"]),
            (json!(["https://tiles.example.org/"]), vec!["WM1015 /views/a/images/0"]),
            (json!(["https://tiles.example.org/a.png"]), vec!["WM1015 /views/a/images/0"]),
            (json!(["https://user@tiles.example.org"]), vec!["WM1015 /views/a/images/0"]),
            (json!(["https://*.example.org"]), vec!["WM1015 /views/a/images/0"]),
            (json!(["https://Tiles.Example.org"]), vec!["WM1015 /views/a/images/0"]),
            (
                json!(["https://tiles.example.org:0", "https://tiles.example.org:65536", "https://tiles.example.org:"]),
                vec!["WM1015 /views/a/images/0", "WM1015 /views/a/images/1", "WM1015 /views/a/images/2"],
            ),
            (
                json!(["https://a.example.org", "https://b.example.org?x=1", "https://c.example.org#x"]),
                vec!["WM1015 /views/a/images/1", "WM1015 /views/a/images/2"],
            ),
            (json!(["https://[::1]"]), vec!["WM1015 /views/a/images/0"]),
            // More than 8 are the schema's to refuse, and so is a repeat.
            (json!((0..9).map(|i| format!("https://h{i}.example.org")).collect::<Vec<_>>()), vec!["WM1003 /views/a/images"]),
            (json!(["https://a.example.org", "https://a.example.org"]), vec!["WM1003 /views/a/images"]),
        ] {
            let d = module(views(images.clone()));
            assert_eq!(codes(d.path()), want, "{images}");
        }
    }

    #[test]
    fn a_route_says_user_admin_or_ticket_and_nothing_else() {
        for (auth, want) in [
            ("user", vec![]),
            ("admin", vec![]),
            ("ticket", vec![]),
            ("host", vec![]),
            ("public", vec!["WM3011 /paths/~1hello/get"]),
            ("adult", vec!["WM3011 /paths/~1hello/get"]),
            ("", vec!["WM3011 /paths/~1hello/get"]),
            ("User", vec!["WM3011 /paths/~1hello/get"]),
        ] {
            let d = module(json!({}));
            std::fs::write(d.path().join("api.json"), ROUTES.replace(r#""x-witty-auth":"user""#, &format!(r#""x-witty-auth":"{auth}""#)))
                .unwrap();
            assert_eq!(codes(d.path()), want, "{auth:?}");
        }
    }

    #[test]
    fn a_route_may_be_answered_by_another_process_the_manifest_has() {
        for (process, want) in [
            (r#""main""#, vec![]),
            (r#""java""#, vec!["WM1005 /paths/~1hello/get/x-witty-process"]),
            ("3", vec!["WM1005 /paths/~1hello/get/x-witty-process"]),
        ] {
            let d = module(json!({}));
            std::fs::write(
                d.path().join("api.json"),
                ROUTES.replace(r#""x-witty-auth":"user""#, &format!(r#""x-witty-auth":"user","x-witty-process":{process}"#)),
            )
            .unwrap();
            assert_eq!(codes(d.path()), want, "{process}");
        }
    }

    #[test]
    fn a_module_hears_the_events_of_a_feature_it_provides() {
        let d = module(json!({"provides":[{"name":"example.echo","version":"1.0.0","contract":"echo.json"}],
            "permissions":[{"capability":"features.provide","why":"Offers the echo."}],
            "events":{"subscribe":["example.echo.echoed", "example.other.echoed"]}}));
        std::fs::write(d.path().join("echo.json"), witty_schemas::EXAMPLE_FEATURE).unwrap();
        assert_eq!(codes(d.path()), ["WM1026 /events/subscribe/1"]);
    }

    #[test]
    fn a_provided_feature_has_a_contract_that_fits() {
        let provides = json!({"provides":[{"name":"example.echo","version":"1.0.0","contract":"echo.json"}],
            "permissions":[{"capability":"features.provide","why":"Offers the echo."}]});
        let with = |contract: &str| {
            let d = module(provides.clone());
            std::fs::write(d.path().join("echo.json"), contract).unwrap();
            d
        };
        assert_eq!(codes(with(witty_schemas::EXAMPLE_FEATURE).path()), Vec::<String>::new());
        let good: Value = serde_json::from_str(witty_schemas::EXAMPLE_FEATURE).unwrap();
        let changed = |f: &dyn Fn(&mut Value)| {
            let mut v = good.clone();
            f(&mut v);
            v.to_string()
        };
        for (what, text, want) in [
            ("another name", changed(&|v| v["name"] = json!("example.other")), "WM3010 /name"),
            ("another version", changed(&|v| v["version"] = json!("2.0.0")), "WM3010 /version"),
            ("no examples", changed(&|v| v["calls"][0]["examples"] = json!([])), "WM3010 /calls/0/examples"),
            (
                "an example that doesn't fit",
                changed(&|v| v["calls"][0]["examples"][0]["response"] = json!({"text": 1})),
                "WM3010 /calls/0/examples/0/response/text",
            ),
            ("a document of routes", r#"{"openapi":"3.1.0","info":{"title":"T","version":"1"},"paths":{}}"#.to_owned(), "WM3010 "),
            ("not JSON", "{".to_owned(), "WM3010 "),
        ] {
            let found = codes(with(&text).path());
            assert!(found.iter().any(|f| f.starts_with(want)), "{what}: {found:?}");
        }
        let d = module(provides.clone());
        assert_eq!(codes(d.path()), ["WM1004 /provides/0/contract"], "a contract that isn't there");
    }

    #[test]
    fn a_check_without_the_views_needs_no_built_view() {
        // A view whose folder isn't built yet, and one whose page loads from another address.
        let d = module(json!({"views":{"a":{"root":"web","fallback":"home"},"b":{"root":"later","fallback":"home"},"c":{"root":"web"}}}));
        std::fs::write(d.path().join("web/index.html"), "<script src='https://cdn.example.com/x.js'></script>").unwrap();
        let all = |o: CheckOptions| check_with(d.path(), o).found.into_iter().map(|d| d.code).collect::<Vec<_>>();
        let everything = all(CheckOptions::default());
        assert!(everything.contains(&"WM1004".to_owned()) && everything.contains(&"WM7001".to_owned()), "{everything:?}");
        assert_eq!(check(d.path(), None).found.len(), everything.len(), "check is check_with everything on");
        // Off, the built files aren't looked for, and what the manifest says of its views still is.
        assert_eq!(all(CheckOptions { views: false, ui: None }), ["WM7002"]);
    }

    #[test]
    fn only_a_dialog_gives_something() {
        let view = |extra: Value| {
            let mut v = json!({"root":"web","fallback":"home"});
            v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            json!({"views":{"a":v}})
        };
        for (extra, want) in [
            (json!({}), vec![]),
            (json!({"display":"page"}), vec![]),
            (json!({"display":"dialog"}), vec![]),
            (json!({"display":"dialog","gives":"folders"}), vec![]),
            (json!({"gives":"folders"}), vec!["WM1016 /views/a/gives"]),
            (json!({"display":"page","gives":"folders"}), vec!["WM1016 /views/a/gives"]),
            // What a view may give is a closed set, and the schema's to refuse.
            (json!({"display":"dialog","gives":"movies"}), vec!["WM1003 /views/a/gives"]),
            (json!({"display":"window"}), vec!["WM1003 /views/a/display"]),
        ] {
            let d = module(view(extra.clone()));
            assert_eq!(codes(d.path()), want, "{extra}");
        }
    }

    #[test]
    fn reads_the_files_it_names() {
        let d = module(json!({"views":{"a":{"root":"web","fallback":"home"}}}));
        std::fs::write(d.path().join("web/index.html"), "<p>\n<script src='https://cdn.example.com/x.js'></script>").unwrap();
        std::fs::write(d.path().join("api.json"), ROUTES.replace(r#""x-witty-auth":"user","#, "")).unwrap();
        let found = check(d.path(), None).found;
        assert_eq!((found[0].code.as_str(), found[0].pointer.as_str(), found[0].line > 0), ("WM3011", "/paths/~1hello/get", true));
        assert_eq!((found[1].code.as_str(), found[1].line), ("WM7001", 2));
        std::fs::write(
            d.path().join("web/index.html"),
            "<script src=\"/api/v2/modules/x/witty.js\"></script>\n<script src=\"witty.js\"></script>",
        )
        .unwrap();
        let sevens: Vec<_> = check(d.path(), None).found.into_iter().filter(|f| f.code == "WM7001").map(|f| f.line).collect();
        assert_eq!(sevens, [1], "a path from / is outside; a relative one is fine");

        std::fs::write(d.path().join(FILE), "{").unwrap();
        assert_eq!(check(d.path(), None).found[0].code, "WM1002");
        std::fs::remove_file(d.path().join(FILE)).unwrap();
        assert_eq!(check(d.path(), None).found[0].code, "WM1001");
    }

    #[cfg(unix)]
    #[test]
    fn links_out_of_the_module_are_refused() {
        let d = module(json!({"icon":"icon.svg"}));
        std::os::unix::fs::symlink("/etc/hosts", d.path().join("icon.svg")).unwrap();
        assert_eq!(codes(d.path()), ["WM1004 /icon"]);
    }

    #[test]
    fn patterns() {
        let d = tempfile::tempdir().unwrap();
        for f in ["ui/a.json", "ui/b.txt", "ui/deep/c.json", "target/d.json", ".e/f.json"] {
            std::fs::create_dir_all(d.path().join(f).parent().unwrap()).unwrap();
            std::fs::write(d.path().join(f), "{}").unwrap();
        }
        assert_eq!(files(d.path(), "ui/*.json"), ["ui/a.json"]);
        assert_eq!(files(d.path(), "**/*.json"), ["ui/a.json", "ui/deep/c.json"]);
        assert_eq!(files(d.path(), "**"), ["ui/a.json", "ui/b.txt", "ui/deep/c.json"]);
    }

    #[test]
    fn writes_what_it_reads() {
        let text = r#"{"id":"a","statusNote":"x","processes":{"main":{"permissions":[]}},"events":{"subscribe":["user.deleted",{"type":"a.b","wake":true}]},"data":{"format":2}}"#;
        let m: Manifest = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::to_string(&m).unwrap(), text);
        assert_eq!(crate::duration("90s").unwrap().as_secs(), 90);
        assert_eq!((crate::duration("5 m"), crate::size("2MB"), crate::size("99999999999999999999GB")), (None, Some(2 << 20), None));
    }
}
