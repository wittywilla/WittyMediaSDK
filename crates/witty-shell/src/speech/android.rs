//! Android's `SpeechRecognizer`, through two methods of the app's activity (`Main.java`).

use std::sync::{Mutex, OnceLock, PoisonError};

use accesskit_android::jni::{self, jni_sig, jni_str};

use super::{Report, Speech, Spoken};

static REPORT: Mutex<Option<Report>> = Mutex::new(None);

pub struct Recognizer;

impl Recognizer {
    pub fn here() -> Option<&'static dyn Speech> {
        static HERE: OnceLock<bool> = OnceLock::new();
        let here = *HERE.get_or_init(|| {
            let mut can = false;
            let asked = crate::system::with_activity(|env, activity| {
                let name = jni_str!(jni = jni, "canListen");
                can = env.call_method(activity, name, jni_sig!(jni = jni, "()Z"), &[])?.z()?;
                Ok(())
            });
            asked.is_ok() && can
        });
        here.then_some(&Self as &dyn Speech)
    }
}

impl Speech for Recognizer {
    fn start(&self, report: Report) -> Result<(), String> {
        *REPORT.lock().unwrap_or_else(PoisonError::into_inner) = Some(report);
        crate::system::with_activity(|env, activity| {
            env.call_method(activity, jni_str!(jni = jni, "listen"), jni_sig!(jni = jni, "()V"), &[]).map(drop)
        })
    }

    fn stop(&self) {
        let stopped = crate::system::with_activity(|env, activity| {
            env.call_method(activity, jni_str!(jni = jni, "quiet"), jni_sig!(jni = jni, "()V"), &[]).map(drop)
        });
        if let Err(error) = stopped {
            log::warn!("Listening couldn't be stopped: {error}");
        }
    }
}

/// What `Main.java` says: 0 words so far, 1 the last of them, 2 that it stopped, 3 why it can't listen.
pub fn heard(kind: i32, words: String) {
    let mut held = REPORT.lock().unwrap_or_else(PoisonError::into_inner);
    let report = if kind >= 2 { held.take() } else { held.clone() };
    drop(held);
    let Some(report) = report else { return };
    report(match kind {
        0 => Spoken::Words { words, done: false },
        1 => Spoken::Words { words, done: true },
        2 => Spoken::Stopped,
        _ => Spoken::Failed(words),
    });
}
