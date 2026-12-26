// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The module that the tests of `witty test` try, right in some ways and wrong in others. `cargo test`
//! builds it.

use serde_json::{Value, json};
use witty::{
    Cx, Module, Problem,
    module::Event,
    web::{Json, Path, Router, get},
};

/// Answers in the way its path names.
async fn answer(cx: Cx, Path(how): Path<String>) -> Result<Json<Value>, Problem> {
    let forecast = async || cx.host().call_feature("weather.forecast", "today", &json!({})).await;
    let refused = |status| Problem::new(status, "none", "That didn't work", "the forecast couldn't be read");
    match how.as_str() {
        // It needs another module, and says so with an error its document lists.
        "needs" => Ok(Json(forecast().await.map_err(|_| refused(400))?)),
        // It needs another module, and says so with an error its document doesn't list.
        "unlisted" => Ok(Json(forecast().await.map_err(|_| refused(409))?)),
        // It falls over without the other module.
        "breaks" => Ok(Json(forecast().await.map_err(|_| refused(500))?)),
        // It asks for a feature its manifest says nothing about.
        "undeclared" => Ok(Json(cx.host().call_feature("weather.radar", "today", &json!({})).await.map_err(|_| refused(400))?)),
        // It blames another module that it never asked.
        "blames" => Err(refused(400)),
        // It is an administrator's, whose id is an account number as on a server.
        "accounts" => match cx.person() {
            Some(p) if p.admin && p.id.parse::<u32>().is_ok() => Ok(Json(json!({}))),
            _ => Err(refused(403)),
        },
        // It does without the other module.
        _ => Ok(Json(json!({"forecast": forecast().await.ok()}))),
    }
}

/// Takes an event about an account, whose id is a number as on a server.
async fn account(_: Cx, e: Event) -> Result<(), Problem> {
    let user = e.data["user"].as_str().and_then(|u| u.parse::<u32>().ok());
    user.map(drop).ok_or_else(|| Problem::new(400, "none", "That didn't work", "the event names no account"))
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    Module::new()
        .routes(Router::new().route("/{how}", get(answer)))
        .event("user.deleted", account)
        .event("playback.stopped", account)
        // Wrong: this event is never about an account.
        .event("activity.changed", account)
        .run()
        .await
}
