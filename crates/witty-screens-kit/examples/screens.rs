// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `witty screens` on its own, for working on this crate. People run it as part of `witty`.

use clap::Parser;
use std::{path::PathBuf, process::ExitCode};
use witty_screens_kit::cli::{Command, run};

#[derive(Parser)]
#[command(name = "screens")]
struct Args {
    #[arg(short = 'C', long, global = true, default_value = ".")]
    dir: PathBuf,
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[tokio::main]
async fn main() -> ExitCode {
    let a = Args::parse();
    run(a.command, &a.dir, a.json).await
}
