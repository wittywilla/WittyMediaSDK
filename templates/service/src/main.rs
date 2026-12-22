//! {{name}}: a module for WittyMediaServer.

use serde::Serialize;
use witty::{
    Cx, Module, Problem, events,
    host::{ListStoreParams, StorePut},
    module::{Event, JobRun},
    web::{Json, Router, get},
};

#[derive(Serialize)]
struct Greeting {
    text: String,
    times: i64,
}

/// Where a person's count is kept.
fn key(person: &str) -> String {
    format!("hello/{person}")
}

fn me(cx: &Cx) -> Result<&str, Problem> {
    cx.person().map(|p| p.id.as_str()).ok_or_else(|| Problem::new(401, "HELLO1", "Sign in first", ""))
}

async fn times(cx: &Cx) -> Result<i64, Problem> {
    match cx.host().get_store(&key(me(cx)?)).await {
        Ok(v) => Ok(v.value.as_i64().unwrap_or(0)),
        Err(p) if p.status == 404 => Ok(0),
        Err(p) => Err(p),
    }
}

async fn greeting(cx: &Cx, times: i64) -> Result<Json<Greeting>, Problem> {
    let settings = cx.host().get_settings().await?;
    let word = settings.values.get("greeting").and_then(|v| v.as_str()).unwrap_or("Hello").to_owned();
    // "shout" is one each person sets for themselves: this is theirs, or its default for a job.
    let loud = settings.get("shout").and_then(|v| v.as_bool()).unwrap_or(false);
    let name = cx.person().map_or("", |p| &p.name);
    let text = format!("{word}, {name}");
    Ok(Json(Greeting { text: if loud { text.to_uppercase() } else { text }, times }))
}

/// GET /hello
async fn hello(cx: Cx) -> Result<Json<Greeting>, Problem> {
    let times = times(&cx).await?;
    greeting(&cx, times).await
}

/// POST /hello
async fn say_hello(cx: Cx) -> Result<Json<Greeting>, Problem> {
    let times = times(&cx).await? + 1;
    cx.host().put_store(&key(me(&cx)?), &Default::default(), &StorePut { value: times.into() }).await?;
    greeting(&cx, times).await
}

/// The job "tidy": forgets counts of zero, a page at a time, so it never holds them all.
async fn tidy(cx: Cx, run: JobRun) -> Result<(), Problem> {
    let mut q = ListStoreParams { prefix: Some("hello/".into()), ..Default::default() };
    loop {
        let page = cx.host().list_store(&q).await?;
        for e in page.entries.iter().filter(|e| e.value == 0) {
            cx.host().delete_store(&e.key).await?;
        }
        q.cursor = page.next;
        if q.cursor.is_none() {
            return cx.progress(&run, 1.0, "Done").await;
        }
    }
}

/// An account was deleted, so everything kept about it goes too.
async fn forget(cx: Cx, event: Event) -> Result<(), Problem> {
    let person = event.data["user"].as_str().ok_or_else(|| Problem::missing("user"))?;
    cx.host().delete_store(&key(person)).await
}

// One thread is enough for work that is mostly waiting, and it keeps the module small.
#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    Module::new()
        .routes(Router::new().route("/hello", get(hello).post(say_hello)))
        .job("tidy", tidy)
        .event(events::USER_DELETED, forget)
        .run()
        .await
}

#[cfg(test)]
mod tests {
    #[test]
    fn each_person_has_a_key_of_their_own() {
        assert_ne!(super::key(1), super::key(11));
    }
}
