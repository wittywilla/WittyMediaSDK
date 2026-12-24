//! The keyboard Android puts on the screen. A NativeActivity hears only keys, so a small Java view
//! (`android/java/com/wittywilla/shell/Typing.java`, which an app builds into its package) is what the keyboard types
//! into. It says what changed at the end of the field, words still being composed too, and how much of the window the
//! keyboard covers. An app without that class gets the keys alone, as before.

use witty_scene::{Access, Enter, Keyboard, NodeId, Role};

/// What Java said.
#[cfg(target_os = "android")]
#[derive(Debug, PartialEq)]
pub enum Heard {
    /// This many letters went from the end of the field, and then these words came.
    Typed { session: i64, serial: i64, erased: usize, words: String },
    /// The keyboard's Return key, whatever it says.
    Enter { session: i64 },
}

/// The field that is typed in, and how.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub id: NodeId,
    pub keyboard: Keyboard,
    pub enter: Enter,
    /// What it holds, where the scene says that.
    pub words: Option<String>,
}

impl Field {
    pub fn of(id: NodeId, access: Option<&Access>) -> Self {
        let (keyboard, enter) = access.map_or_else(Default::default, |access| (access.keyboard, access.enter));
        // The value of the others may be what is said of it, such as how many letters a password has.
        let plain = matches!(keyboard, Keyboard::Words | Keyboard::Url | Keyboard::Email);
        let words = access.filter(|access| plain && matches!(access.role, Role::TextField | Role::SearchField));
        Self { id, keyboard, enter, words: words.map(|access| access.value.clone().unwrap_or_default()) }
    }
}

/// What Java is to do.
#[derive(Debug, PartialEq)]
pub enum Do {
    Begin {
        session: i64,
        /// The last change that was heard, for the same field; `None` for another one, which brings the keyboard.
        seen: Option<i64>,
        field: Field,
    },
    Show,
    End,
}

/// Keeps what the keyboard thinks a field holds and what it does hold the same.
#[derive(Debug, Default)]
pub struct Typist {
    session: i64,
    /// The first session of the field that is typed in. What comes from one before was meant for another field.
    first: i64,
    serial: i64,
    field: Option<Field>,
    stale: bool,
    again: bool,
}

impl Typist {
    /// The person pressed the field: the keyboard comes back if it was put away.
    pub fn again(&mut self) {
        self.again = true;
    }

    /// The field was changed by something else than this keyboard.
    pub fn changed(&mut self) {
        self.stale = true;
    }

    #[cfg(target_os = "android")]
    pub fn on(&self) -> bool {
        self.field.is_some()
    }

    /// `field` is what is typed in now. `settled`: its words are as the app has them, not from before a change.
    pub fn wants(&mut self, field: Option<Field>, settled: bool) -> Option<Do> {
        let again = std::mem::take(&mut self.again);
        let Some(field) = field else { return self.field.take().map(|_| Do::End) };
        let same = self
            .field
            .as_ref()
            .is_some_and(|now| (now.id, now.keyboard, now.enter) == (field.id, field.keyboard, field.enter));
        if same {
            let differs = self.field.as_ref().is_some_and(|now| match (&now.words, &field.words) {
                // A field that makes capitals of what is typed needn't disturb the keyboard.
                (Some(ours), Some(real)) => ours.to_lowercase() != real.to_lowercase(),
                (ours, real) => ours.is_some() != real.is_some(),
            });
            if !settled || !(differs || self.stale) {
                return again.then_some(Do::Show);
            }
        }
        self.session += 1;
        if !same {
            self.first = self.session;
        }
        self.stale = false;
        self.field = Some(field.clone());
        let seen = (same && !again).then_some(self.serial);
        Some(Do::Begin { session: self.session, seen, field })
    }

    /// Whether this is for the field that is typed in, which then has the change.
    pub fn typed(&mut self, session: i64, serial: i64, erased: usize, words: &str) -> Option<NodeId> {
        self.serial = self.serial.max(serial);
        let field = self.field.as_mut().filter(|_| session >= self.first)?;
        // Typed before it heard what was asked of it last, which it then left out.
        self.stale |= session < self.session;
        if let Some(held) = &mut field.words {
            for _ in 0..erased {
                held.pop();
            }
            held.push_str(words);
        }
        Some(field.id)
    }

    pub fn entered(&mut self, session: i64) -> Option<NodeId> {
        self.field.as_ref().filter(|_| session >= self.first).map(|field| field.id)
    }
}

#[cfg(target_os = "android")]
pub use java::{covered, listen, tell};

#[cfg(target_os = "android")]
pub fn take() -> Vec<Heard> {
    java::take()
}

#[cfg(target_os = "android")]
mod java {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Mutex, OnceLock, PoisonError};

    use accesskit_android::jni::errors::{LogErrorAndDefault, Result as Jni};
    use accesskit_android::jni::objects::{JClass, JObject, JString, JValue};
    use accesskit_android::jni::sys::{jint, jlong};
    use accesskit_android::jni::{self, Env, EnvUnowned, NativeMethod, jni_sig, jni_str};
    use winit::platform::android::activity::AndroidApp;

    use super::{Do, Heard};

    static HEARD: Mutex<Vec<Heard>> = Mutex::new(Vec::new());
    static COVERED: AtomicU32 = AtomicU32::new(0);
    static WAKER: OnceLock<crate::Waker> = OnceLock::new();
    /// Whether the app has the class, once it was looked for.
    static THERE: OnceLock<bool> = OnceLock::new();

    pub fn listen(waker: crate::Waker) {
        let _ = WAKER.set(waker);
    }

    pub fn take() -> Vec<Heard> {
        std::mem::take(&mut HEARD.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// How many pixels of the window's foot the keyboard covers.
    pub fn covered() -> u32 {
        COVERED.load(Ordering::Relaxed)
    }

    extern "system" fn heard<'local>(
        mut env: EnvUnowned<'local>,
        _: JClass<'local>,
        what: jint,
        session: jlong,
        serial: jlong,
        count: jint,
        words: JString<'local>,
    ) {
        env.with_env(|env| -> Jni<()> {
            let count = u32::try_from(count).unwrap_or(0);
            let said = match what {
                0 => Heard::Typed { session, serial, erased: count as usize, words: words.try_to_string(env)? },
                1 => Heard::Enter { session },
                _ => {
                    if COVERED.swap(count, Ordering::Relaxed) != count {
                        wake();
                    }
                    return Ok(());
                }
            };
            HEARD.lock().unwrap_or_else(PoisonError::into_inner).push(said);
            wake();
            Ok(())
        })
        .resolve::<LogErrorAndDefault>();
    }

    fn wake() {
        if let Some(waker) = WAKER.get() {
            waker.wake();
        }
    }

    fn class<'a>(env: &mut Env<'a>, activity: &JObject) -> Jni<JClass<'a>> {
        // This thread has only the system's loader; the activity has the app's.
        let sig = jni_sig!(jni = jni, "()Ljava/lang/ClassLoader;");
        let loader = env.call_method(activity, jni_str!(jni = jni, "getClassLoader"), sig, &[])?.l()?;
        let name = env.new_string("com.wittywilla.shell.Typing")?;
        let sig = jni_sig!(jni = jni, "(Ljava/lang/String;)Ljava/lang/Class;");
        let found = env.call_method(&loader, jni_str!(jni = jni, "loadClass"), sig, &[(&name).into()])?.l()?;
        env.cast_local::<JClass>(found)
    }

    fn there(app: &AndroidApp) -> bool {
        *THERE.get_or_init(|| {
            let bound = crate::activity::with_java(app, |env, activity| {
                let class = class(env, activity)?;
                let name = jni_str!(jni = jni, "heard");
                let sig = jni_str!(jni = jni, "(IJJILjava/lang/String;)V");
                // SAFETY: `heard` takes what its signature in Typing.java says, and is static there, as it is here.
                unsafe {
                    let method = NativeMethod::from_raw_parts(name, sig, heard as *mut std::ffi::c_void);
                    env.register_native_methods(&class, &[method])
                }
            });
            if let Err(error) = &bound {
                log::warn!("The app has no Typing.java, so the keyboard on the screen types plain keys only: {error}");
            }
            bound.is_ok()
        })
    }

    /// `false` when the app has no such class.
    pub fn tell(app: &AndroidApp, what: &Do) -> bool {
        if !there(app) {
            return false;
        }
        let told = crate::activity::with_java(app, |env, activity| {
            let class = class(env, activity)?;
            let only = jni_sig!(jni = jni, "(Landroid/app/Activity;)V");
            match what {
                Do::Show => env.call_static_method(&class, jni_str!(jni = jni, "show"), only, &[activity.into()]),
                Do::End => env.call_static_method(&class, jni_str!(jni = jni, "end"), only, &[activity.into()]),
                Do::Begin { session, seen, field } => {
                    let words = env.new_string(field.words.as_deref().unwrap_or_default())?;
                    let args = [
                        JValue::Object(activity),
                        JValue::Long(*session),
                        JValue::Long(seen.unwrap_or(-1)),
                        JValue::Int(field.keyboard as i32),
                        JValue::Int(field.enter as i32),
                        JValue::Object(&words),
                    ];
                    let sig = jni_sig!(jni = jni, "(Landroid/app/Activity;JJIILjava/lang/String;)V");
                    env.call_static_method(&class, jni_str!(jni = jni, "begin"), sig, &args)
                }
            }
            .map(drop)
        });
        if let Err(error) = told {
            log::warn!("The keyboard couldn't be reached: {error}");
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(name: &str, words: Option<&str>) -> Option<Field> {
        let (keyboard, enter) = (Keyboard::Words, Enter::Done);
        Some(Field { id: NodeId::of(name), keyboard, enter, words: words.map(str::to_owned) })
    }

    fn begun(what: Option<Do>) -> (i64, Option<i64>) {
        let Some(Do::Begin { session, seen, .. }) = what else { panic!("{what:?}") };
        (session, seen)
    }

    #[test]
    fn a_word_that_is_composed_is_taken_back_and_typed_again() {
        let mut typist = Typist::default();
        let (session, seen) = begun(typist.wants(field("a", Some("")), true));
        assert_eq!(seen, None);
        typist.typed(session, 1, 0, "ni");
        assert_eq!(typist.typed(session, 2, 2, "你"), Some(NodeId::of("a")));
        assert_eq!(typist.wants(field("a", Some("你")), true), None, "both have the same");
        assert_eq!(typist.wants(None, true), Some(Do::End));
        assert_eq!(typist.wants(None, true), None);
        assert_eq!(typist.typed(session, 3, 0, "x"), None);
    }

    #[test]
    fn the_keyboard_hears_what_the_app_made_of_it() {
        let mut typist = Typist::default();
        let (session, _) = begun(typist.wants(field("a", Some("")), true));
        typist.typed(session, 1, 0, "ab1");
        assert_eq!(typist.wants(field("a", Some("")), false), None, "the scene is from before");
        assert_eq!(typist.wants(field("a", Some("AB1")), true), None, "only capitals");
        let (next, seen) = begun(typist.wants(field("a", Some("AB")), true));
        assert_eq!(seen, Some(1));
        // One that was on its way counts, and the keyboard is told again.
        assert!(typist.typed(session, 2, 0, "c").is_some());
        let (last, seen) = begun(typist.wants(field("a", Some("ABc")), true));
        assert_eq!((last, seen), (next + 1, Some(2)));
    }

    #[test]
    fn what_was_typed_for_another_field_is_left_out() {
        let mut typist = Typist::default();
        let (session, _) = begun(typist.wants(field("a", None), true));
        let (next, seen) = begun(typist.wants(field("b", None), true));
        assert_eq!(seen, None);
        assert_eq!((typist.typed(session, 1, 0, "x"), typist.entered(session)), (None, None));
        assert_eq!(typist.entered(next), Some(NodeId::of("b")));
        typist.again();
        assert_eq!(typist.wants(field("b", None), true), Some(Do::Show));
        typist.changed();
        assert_eq!(begun(typist.wants(field("b", None), true)).1, Some(1));
    }

    #[test]
    fn a_password_is_never_given_to_the_keyboard() {
        let secret =
            Access::new(Role::TextField, "Password").value("3 characters").typing(Keyboard::Password, Enter::Go);
        assert_eq!(Field::of(NodeId::of("p"), Some(&secret)).words, None);
        let search = Access::new(Role::SearchField, "Search").value("abc");
        let search = Field::of(NodeId::of("s"), Some(&search));
        assert_eq!((search.words.as_deref(), search.enter), (Some("abc"), Enter::Search));
    }
}
