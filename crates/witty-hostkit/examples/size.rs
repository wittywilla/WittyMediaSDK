// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Links what the media server links (witty-api, witty-doc, witty-hostkit, witty-manifest) and
//! uses one thing of each, so the size of the release binary can be measured:
//! `cargo build --release --example size --config 'profile.release.opt-level="s"' ...`.

fn main() {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    let socket = std::env::args().nth(1).unwrap_or_default();
    let auth = witty_api::rt::bearer(&witty_hostkit::secret()).expect("a token");
    let host = witty_api::host::HostClient(witty_api::Caller::new(witty_api::rt::Http::new(&socket), auth));
    let hello = rt.block_on(host.hello());
    let manifest = witty_manifest::parse(&std::env::args().nth(2).unwrap_or_default());
    let sdk = witty_doc::Doc::load(witty_schemas::HOST_API);
    println!("{} {} {}", hello.is_ok(), manifest.is_ok(), sdk.map(|d| d.ops.len()).unwrap_or(0));
}
