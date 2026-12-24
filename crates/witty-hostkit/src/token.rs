// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The tokens modules carry.

use axum::http::{header::AUTHORIZATION, request::Parts};
use base64::prelude::{BASE64_URL_SAFE_NO_PAD as B64, Engine};
use hmac::{Hmac, KeyInit, Mac};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Mutex, time::Duration};
use witty_api::{Operation, Problem, module::Person};

/// How long a process's token lasts. It renews it.
pub const PROCESS: Duration = Duration::from_secs(15 * 60);
/// How long after its end a process's token still gets a new one, and nothing else. A computer that slept wakes with
/// tokens that have run out, and its modules go on.
pub const RENEWABLE: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// How long a token to act for a person lasts. It can't be renewed.
pub const DELEGATED: Duration = Duration::from_secs(5 * 60);

/// What a token says. Modules treat a token as opaque: only the host reads it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Claims {
    /// The module it was given to.
    pub module: String,
    /// The process it was given to.
    pub process: String,
    /// Whose rights it has, for a delegated token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<Person>,
    /// What it may do.
    pub capabilities: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct Sealed {
    #[serde(flatten)]
    claims: Claims,
    expires: Timestamp,
    generation: u64,
}

/// Makes and reads tokens. Its key lives as long as the host, so a restart ends every token.
#[derive(Debug)]
pub struct Signer {
    key: Hmac<sha2::Sha256>,
    generations: Mutex<HashMap<String, u64>>,
}

impl Default for Signer {
    fn default() -> Self {
        Self { key: Hmac::new_from_slice(crate::secret().as_bytes()).expect("any length will do"), generations: Mutex::default() }
    }
}

impl Signer {
    fn generation(&self, module: &str) -> u64 {
        self.generations.lock().expect("never held over a panic").get(module).copied().unwrap_or_default()
    }

    /// Makes a token that lasts this long.
    pub fn mint(&self, claims: Claims, lasts: Duration) -> (String, Timestamp) {
        let generation = self.generation(&claims.module);
        let expires = Timestamp::now() + lasts;
        let payload = B64.encode(serde_json::to_vec(&Sealed { claims, expires, generation }).expect("claims are JSON"));
        let sum = self.key.clone().chain_update(&payload).finalize().into_bytes();
        (format!("wtk_{payload}.{}", B64.encode(sum)), expires)
    }

    /// Reads a token.
    pub fn verify(&self, token: &str) -> Result<Claims, Problem> {
        self.read(token, Duration::ZERO)
    }

    /// Reads a token that may have run out this long ago.
    fn read(&self, token: &str, late: Duration) -> Result<Claims, Problem> {
        let refuse = |why: &str| Problem::new(401, "WM2001", "The token isn't valid", why);
        let (payload, sum) =
            token.strip_prefix("wtk_").and_then(|t| t.split_once('.')).ok_or_else(|| refuse("it isn't one of a host's"))?;
        let sum = B64.decode(sum).unwrap_or_default();
        self.key.clone().chain_update(payload).verify_slice(&sum).map_err(|_| refuse("this host didn't make it"))?;
        let read = B64.decode(payload).ok().and_then(|b| serde_json::from_slice::<Sealed>(&b).ok());
        let s = read.ok_or_else(|| refuse("it can't be read"))?;
        // Late is only for a process's own: a person's rights end when their token does.
        let late = if s.claims.person.is_none() { late } else { Duration::ZERO };
        if s.expires <= Timestamp::now() - late {
            return Err(refuse("it has run out"));
        }
        if s.generation != self.generation(&s.claims.module) {
            return Err(refuse("it was taken back"));
        }
        Ok(s.claims)
    }

    /// Ends every token of a module: when it is turned off or removed, or its grants change.
    pub fn revoke(&self, module: &str) {
        *self.generations.lock().expect("never held over a panic").entry(module.into()).or_default() += 1;
    }

    /// Checks a Host API call: the token first, then the operation's capability. It is what a
    /// host's router takes as its guard.
    pub fn guard(&self, op: &'static Operation, p: &Parts) -> Result<Claims, Problem> {
        let token = p.headers.get(AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "));
        let token = token.ok_or_else(|| Problem::new(401, "WM2001", "A host call needs a token", "there is none"))?;
        let c = self.read(token, if op.id == "renewToken" { RENEWABLE } else { Duration::ZERO })?;
        // A call that several capabilities allow names them with | between.
        if !op.capability.is_empty() && !op.capability.split('|').any(|w| c.capabilities.iter().any(|x| x == w)) {
            return Err(Problem::new(
                403,
                "WM2003",
                "The module may not do this",
                format!("{} needs the capability {}", op.id, op.capability.replace('|', " or ")),
            )
            .fix(format!("Ask for {} in witty.json's permissions.", op.capability.replace('|', " or "))));
        }
        if op.id == "renewToken" && c.person.is_some() {
            return Err(Problem::new(403, "WM2003", "A person's token can't be renewed", "it lasts as long as the request it came with"));
        }
        Ok(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use witty_api::host;

    fn claims(person: bool) -> Claims {
        let person = person.then(|| Person { id: "1".into(), ..Default::default() });
        Claims { module: "a".into(), process: "main".into(), person, capabilities: vec!["library.read".into()] }
    }

    fn call(s: &Signer, op: &'static Operation, token: &str) -> Result<Claims, Problem> {
        let r = axum::http::Request::builder().header("authorization", format!("Bearer {token}")).body(()).unwrap();
        s.guard(op, &r.into_parts().0)
    }

    #[test]
    fn only_what_this_host_made_and_only_while_it_lasts() {
        let s = Signer::default();
        let (t, _) = s.mint(claims(false), PROCESS);
        assert_eq!(s.verify(&t).unwrap(), claims(false));
        for bad in
            [String::new(), "wtk_".into(), t.replace("wtk_", ""), t[..t.len() - 1].into(), t.replace("wtk_e", "wtk_f"), format!("{t}A")]
        {
            assert_eq!(s.verify(&bad).unwrap_err().code, "WM2001", "{bad}");
        }
        assert!(Signer::default().verify(&t).is_err(), "another host's");
        assert!(s.verify(&s.mint(claims(false), Duration::ZERO).0).unwrap_err().detail.contains("run out"));
        s.revoke("b");
        s.verify(&t).unwrap();
        s.revoke("a");
        assert!(s.verify(&t).unwrap_err().detail.contains("taken back"));
        s.verify(&s.mint(claims(false), PROCESS).0).unwrap();
    }

    /// Only a process's own token, only for a new one, and not once it was taken back.
    #[test]
    fn one_that_ran_out_still_gets_a_new_one() {
        let s = Signer::default();
        let ago = |person, d: Duration| {
            let sealed = Sealed { claims: claims(person), expires: Timestamp::now() - d, generation: s.generation("a") };
            let payload = B64.encode(serde_json::to_vec(&sealed).unwrap());
            let sum = s.key.clone().chain_update(&payload).finalize().into_bytes();
            format!("wtk_{payload}.{}", B64.encode(sum))
        };
        let hour = Duration::from_secs(3600);
        call(&s, &host::RENEW_TOKEN, &ago(false, hour)).unwrap();
        assert_eq!(call(&s, &host::GET_ITEM, &ago(false, hour)).unwrap_err().status, 401);
        assert_eq!(call(&s, &host::RENEW_TOKEN, &ago(false, RENEWABLE + hour)).unwrap_err().status, 401);
        assert_eq!(call(&s, &host::RENEW_TOKEN, &ago(true, Duration::from_secs(1))).unwrap_err().status, 401);
        let old = ago(false, hour);
        s.revoke("a");
        assert_eq!(call(&s, &host::RENEW_TOKEN, &old).unwrap_err().status, 401);
    }

    #[test]
    fn a_call_needs_its_capability() {
        let s = Signer::default();
        let (own, _) = s.mint(claims(false), PROCESS);
        let (theirs, _) = s.mint(claims(true), DELEGATED);
        call(&s, &host::GET_ITEM, &own).unwrap();
        assert_eq!(call(&s, &host::UPDATE_ITEM, &own).unwrap_err().code, "WM2003");
        assert_eq!(call(&s, &host::GET_ITEM, "").unwrap_err().status, 401);
        call(&s, &host::RENEW_TOKEN, &own).unwrap();
        assert_eq!(call(&s, &host::RENEW_TOKEN, &theirs).unwrap_err().code, "WM2003");
    }
}
