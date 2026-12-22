// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A helper process for witty-host's tests: a module program that answers on the socket `nat`
//! with what a helper is given. `cargo test` builds it; the tests copy it into a module's
//! `bundled/<platform>/`, where the host starts it from.

use serde_json::json;
use witty::{Message, Module, env};

#[tokio::main]
async fn main() -> std::process::ExitCode {
    Module::new()
        .socket("nat", |_, mut s| async move {
            while let Some(Message::Text(name)) = s.recv().await {
                let var = |k: &str| std::env::var(k).ok();
                let said = json!({
                    "bundled": var(env::BUNDLED),
                    "userLibrary": witty::bundled::user_library(),
                    "ldLibraryPath": var("LD_LIBRARY_PATH"),
                    "path": witty::bundled::path(&name),
                    "process": var(env::PROCESS),
                    "args": std::env::args().skip(1).collect::<Vec<_>>(),
                });
                s.send(said.to_string()).await?;
            }
            Ok(())
        })
        .run()
        .await
}
