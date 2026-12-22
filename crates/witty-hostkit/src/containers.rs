// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The container engine of this computer, for a module with the capability `containers`: whether one
//! answers, which it is and where. It only looks: nothing here installs, starts or changes one.

use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use serde_json::Value;
use std::time::Duration;
use witty_api::{
    host::{ContainerEngine, ContainerEngineEngine},
    rt::Http,
};

/// How long an engine has to say what it is.
const PATIENCE: Duration = Duration::from_secs(2);

/// The most an engine's answer may be.
const MOST: usize = 256 << 10;

/// Where the engines listen on this system, the usual place first.
fn places() -> Vec<String> {
    if cfg!(windows) {
        return vec![r"\\.\pipe\docker_engine".into(), r"\\.\pipe\podman-machine-default".into()];
    }
    let under = |var: &str, rest: &str| std::env::var(var).ok().filter(|v| v.starts_with('/')).map(|v| format!("{v}/{rest}"));
    [
        Some("/var/run/docker.sock".to_owned()),
        under("XDG_RUNTIME_DIR", "docker.sock"),
        under("HOME", ".docker/run/docker.sock"),
        under("XDG_RUNTIME_DIR", "podman/podman.sock"),
        Some("/run/podman/podman.sock".into()),
        under("HOME", ".local/share/containers/podman/machine/podman.sock"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The address as the Host API says it: `unix:///path`, or `npipe:////./pipe/name`.
fn address(place: &str) -> String {
    if place.starts_with('\\') { format!("npipe://{}", place.replace('\\', "/")) } else { format!("unix://{place}") }
}

/// What an engine says of itself (`GET /version`): both name themselves in `Components`.
fn read(v: &Value, place: &str) -> Option<ContainerEngine> {
    let version = v["Version"].as_str()?;
    let podman = v["Components"].as_array().into_iter().flatten().any(|c| c["Name"].as_str().is_some_and(|n| n.contains("Podman")));
    Some(ContainerEngine {
        there: true,
        engine: Some(if podman { ContainerEngineEngine::Podman } else { ContainerEngineEngine::Docker }),
        version: Some(version.to_owned()),
        address: Some(address(place)),
        why: None,
    })
}

async fn ask(place: &str) -> Option<ContainerEngine> {
    let r = Request::get("http://engine/version").body(Body::empty()).ok()?;
    let a = Http::new(place).send(r).await.ok().filter(|a| a.status().is_success())?;
    read(&serde_json::from_slice(&to_bytes(a.into_body(), MOST).await.ok()?).ok()?, place)
}

/// Whether an engine is one a permission lists in `engines`: any, when it lists none.
pub fn wanted(e: &ContainerEngine, engines: &[String]) -> bool {
    let name = match e.engine {
        Some(ContainerEngineEngine::Docker) => "docker",
        Some(ContainerEngineEngine::Podman) => "podman",
        None => return false,
    };
    e.there && (engines.is_empty() || engines.iter().any(|w| w == name))
}

/// What there is when no engine is: with why, for an administrator.
pub fn none(engines: &[String]) -> ContainerEngine {
    let which = if engines.is_empty() { "Docker or Podman".to_owned() } else { engines.join(" or ") };
    let why = format!("No container engine ({which}) answers on this computer. Install one and start it, then look again.");
    ContainerEngine { there: false, why: Some(why), ..Default::default() }
}

/// Looks for an engine of the kinds a permission lists. Each place has two seconds to answer.
pub async fn find(engines: &[String]) -> ContainerEngine {
    for place in places() {
        if let Ok(Some(e)) = tokio::time::timeout(PATIENCE, ask(&place)).await
            && wanted(&e, engines)
        {
            return e;
        }
    }
    none(engines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_engine_says_which_it_is() {
        let docker = read(&json!({"Version": "28.0.1", "Components": [{"Name": "Engine"}]}), "/var/run/docker.sock").unwrap();
        assert_eq!(docker.engine, Some(ContainerEngineEngine::Docker));
        assert_eq!(docker.address.as_deref(), Some("unix:///var/run/docker.sock"));
        // Podman behind the other's usual address is still Podman.
        let podman = read(&json!({"Version": "5.4.0", "Components": [{"Name": "Podman Engine"}]}), "/var/run/docker.sock").unwrap();
        assert_eq!(podman.engine, Some(ContainerEngineEngine::Podman));
        assert!(read(&json!({"message": "no"}), "/x").is_none(), "what doesn't say a version isn't an engine");
        assert_eq!(address(r"\\.\pipe\docker_engine"), "npipe:////./pipe/docker_engine");
        let only = ["podman".to_owned()];
        assert!(wanted(&docker, &[]) && !wanted(&docker, &only) && wanted(&podman, &only));
        assert!(!wanted(&none(&only), &[]), "none is never one");
        assert!(none(&only).why.unwrap().contains("(podman)"));
    }
}
