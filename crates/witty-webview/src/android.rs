//! A module's view in Android System WebView, in a window of its own over the NativeActivity's: the same page, bridge,
//! content rules and lockdown as the other systems (`runtime`, `serve`, `page`), with a small Java class
//! (`packaging/android/java/.../Views.java`) holding the web views, because the web view can only be made, and its
//! requests answered, from Java. This calls it over JNI; it calls back through the three functions at the foot, which
//! the app's library exports (`witty-client`'s `android` module) so that the system finds them by name.
//!
//! Like every other host, what the page says and the files it asks for are the app's: the web view loads nothing from
//! the network itself but what the view's content rules let it, and a page of the server carries the sign-in as a
//! header and can't leave the server.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use jni::errors::Result as Jni;
use jni::objects::{JByteArray, JClass, JObject, JValue};
use jni::{Env, JavaVM, jni_sig, jni_str};
use raw_window_handle::RawWindowHandle;

use crate::runtime::{Backend, Event, Files, Open, Runtime, Surface, Waker};
use crate::serve::Origins;
use crate::session::Control;
use crate::{Bounds, Problem, Reply, Theme};

/// The Java class that holds the web views.
const CLASS: &str = "com.wittywilla.wittymediaclient.next.Views";

/// What Java asks of a view by its number.
struct Hosted {
    /// Serves the page and the view's files. A page of the server has none.
    files: Option<Arc<Files>>,
    /// What the page said.
    listen: Box<dyn Fn(String) + Send + Sync>,
    /// The person pressed Back where the page didn't see it.
    back: Box<dyn Fn() + Send + Sync>,
}

static HOSTED: Mutex<Option<HashMap<i64, Hosted>>> = Mutex::new(None);
static NEXT: AtomicI64 = AtomicI64::new(1);

fn hosted<T>(id: i64, then: impl FnOnce(&Hosted) -> T) -> Option<T> {
    let all = HOSTED.lock().unwrap_or_else(PoisonError::into_inner);
    all.as_ref()?.get(&id).map(then)
}

/// What Java calls when the page says something.
pub fn heard(id: i64, message: String) {
    hosted(id, |view| (view.listen)(message));
}

/// What Java calls when Back was pressed.
pub fn back(id: i64) {
    hosted(id, |view| (view.back)());
}

/// What Java calls for a file: the status, each header on a line, an empty line, and the body.
pub fn serve(id: i64, shell: bool, path: &str) -> Vec<u8> {
    let served =
        hosted(id, |view| view.files.as_ref().map(|files| if shell { files.shell(path) } else { files.file(path) }));
    let Some(Some(served)) = served else { return b"404\n\n".to_vec() };
    let mut out = format!("{}\n", served.status).into_bytes();
    for (name, value) in &served.headers {
        out.extend(format!("{name}: {value}\n").as_bytes());
    }
    out.push(b'\n');
    out.extend(served.body);
    out
}

/// Runs something in the app's Java: the activity, and the class that holds the web views.
fn with_java<T>(then: impl FnOnce(&mut Env, &JObject, &JClass) -> Jni<T>) -> Option<T> {
    let context = ndk_context::android_context();
    if context.vm().is_null() || context.context().is_null() {
        return None;
    }
    // SAFETY: the VM and the activity the system gave the app, which live as long as the app does.
    let vm = unsafe { JavaVM::from_raw(context.vm().cast()) };
    let done = vm.attach_current_thread(|env| {
        let activity = unsafe { JObject::from_raw(env, context.context().cast()) };
        let done = (|| {
            let class = match env.load_class(jni_str!("com.wittywilla.wittymediaclient.next.Views")) {
                Ok(class) => class,
                Err(_) => {
                    // This thread has only the system's loader; the activity has the app's.
                    env.exception_clear();
                    let loader = env
                        .call_method(&activity, jni_str!("getClassLoader"), jni_sig!("()Ljava/lang/ClassLoader;"), &[])?
                        .l()?;
                    let name = env.new_string(CLASS)?;
                    let args = [JValue::Object(&name)];
                    let found = env
                        .call_method(
                            &loader,
                            jni_str!("loadClass"),
                            jni_sig!("(Ljava/lang/String;)Ljava/lang/Class;"),
                            &args,
                        )?
                        .l()?;
                    env.cast_local::<JClass>(found)?
                }
            };
            then(env, &activity, &class)
        })();
        if done.is_err() {
            env.exception_clear();
        }
        // It isn't ours to let go of.
        let _ = activity.into_raw();
        done
    });
    match done {
        Ok(value) => Some(value),
        Err(error) => {
            log::warn!("The web view couldn't be reached: {error}");
            None
        }
    }
}

/// Starts the system's chooser of a picture (`PickImage.java`, which `witty-client` hears from). `false` when it
/// couldn't be started.
pub fn pick_image() -> bool {
    with_java(|env, activity, class| {
        env.call_static_method(
            class,
            jni_str!("pickImage"),
            jni_sig!("(Landroid/app/Activity;)V"),
            &[JValue::Object(activity)],
        )?;
        Ok(())
    })
    .is_some()
}

/// Starts the system's chooser of a theme's file. `false` when it couldn't be started.
pub fn pick_theme(most: i32) -> bool {
    with_java(|env, activity, class| {
        env.call_static_method(
            class,
            jni_str!("pickTheme"),
            jni_sig!("(Landroid/app/Activity;I)V"),
            &[JValue::Object(activity), JValue::Int(most)],
        )?;
        Ok(())
    })
    .is_some()
}

/// Turns the camera that reads a QR code on or off (`QrCamera.java`). `false` when it couldn't be reached.
pub fn camera(on: bool) -> bool {
    with_java(|env, activity, class| {
        env.call_static_method(
            class,
            jni_str!("camera"),
            jni_sig!("(Landroid/app/Activity;Z)V"),
            &[JValue::Object(activity), JValue::Bool(on)],
        )?;
        Ok(())
    })
    .is_some()
}

/// Seals a secret for a server with the key in the system's store (`Keeper.java`). `None` when the store wouldn't.
pub fn seal(secret: &[u8], server: &[u8]) -> Option<Vec<u8>> {
    with_java(|env, _, class| {
        let (secret, server) = (env.byte_array_from_slice(secret)?, env.byte_array_from_slice(server)?);
        let sealed = env
            .call_static_method(
                class,
                jni_str!("seal"),
                jni_sig!("([B[B)[B"),
                &[JValue::Object(&secret), JValue::Object(&server)],
            )?
            .l()?;
        bytes(env, sealed)
    })
    .flatten()
}

/// What [`seal`] sealed for this server. `None` when it is another's, or the key is gone.
pub fn unseal(sealed: &[u8], server: &[u8]) -> Option<Vec<u8>> {
    with_java(|env, _, class| {
        let (sealed, server) = (env.byte_array_from_slice(sealed)?, env.byte_array_from_slice(server)?);
        let secret = env
            .call_static_method(
                class,
                jni_str!("unseal"),
                jni_sig!("([B[B)[B"),
                &[JValue::Object(&sealed), JValue::Object(&server)],
            )?
            .l()?;
        bytes(env, secret)
    })
    .flatten()
}

/// A Java array of bytes, or nothing for null.
fn bytes(env: &mut Env, array: JObject) -> Jni<Option<Vec<u8>>> {
    if array.is_null() {
        return Ok(None);
    }
    let array = env.cast_local::<JByteArray>(array)?;
    env.convert_byte_array(&array).map(Some)
}

/// Asks for leave to show notifications.
pub fn ask_to_notify() {
    with_java(|env, activity, class| {
        env.call_static_method(
            class,
            jni_str!("askToNotify"),
            jni_sig!("(Landroid/app/Activity;)V"),
            &[JValue::Object(activity)],
        )?;
        Ok(())
    });
}

/// Shows a notification of the app's, and the link that pressing it opens the app with. An empty one only opens the app.
pub fn notify(title: &str, body: &str, link: &str) {
    with_java(|env, activity, class| {
        let (title, body, link) = (env.new_string(title)?, env.new_string(body)?, env.new_string(link)?);
        env.call_static_method(
            class,
            jni_str!("notify"),
            jni_sig!("(Landroid/app/Activity;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V"),
            &[JValue::Object(activity), JValue::Object(&title), JValue::Object(&body), JValue::Object(&link)],
        )?;
        Ok(())
    });
}

/// Calls a static method of the Java class that takes the activity and the view's name first, then a flag or none.
fn call_flag(key: &str, show: Option<bool>, method: &str) -> bool {
    with_java(|env, activity, class| {
        let name = env.new_string(key)?;
        match (method, show) {
            ("show", Some(visible)) => env.call_static_method(
                class,
                jni_str!("show"),
                jni_sig!("(Landroid/app/Activity;Ljava/lang/String;Z)V"),
                &[JValue::Object(activity), JValue::Object(&name), JValue::Bool(visible)],
            )?,
            ("focus", Some(into)) => env.call_static_method(
                class,
                jni_str!("focus"),
                jni_sig!("(Landroid/app/Activity;Ljava/lang/String;Z)V"),
                &[JValue::Object(activity), JValue::Object(&name), JValue::Bool(into)],
            )?,
            _ => env.call_static_method(
                class,
                jni_str!("closeOn"),
                jni_sig!("(Landroid/app/Activity;Ljava/lang/String;)V"),
                &[JValue::Object(activity), JValue::Object(&name)],
            )?,
        };
        Ok(())
    })
    .is_some()
}

/// Puts text in the page of a view.
struct Run(String);

impl Surface for Run {
    fn run(&mut self, script: &str) {
        with_java(|env, activity, class| {
            let (key, script) = (env.new_string(&self.0)?, env.new_string(script)?);
            env.call_static_method(
                class,
                jni_str!("run"),
                jni_sig!("(Landroid/app/Activity;Ljava/lang/String;Ljava/lang/String;)V"),
                &[JValue::Object(activity), JValue::Object(&key), JValue::Object(&script)],
            )?;
            Ok(())
        });
    }
}

enum Kind {
    View(Box<Runtime>),
    /// `None`: the person went back. `Some`: focus went past this edge.
    Page(Receiver<Option<String>>),
}

struct Shown {
    id: i64,
    kind: Kind,
    at: Option<Bounds>,
    visible: bool,
}

/// The views that are open, by the name the app gave each.
pub struct WebHost {
    attached: bool,
    wake: Waker,
    shown: HashMap<String, Shown>,
    early: Vec<(String, Event)>,
    origins: Origins,
}

fn argb((r, g, b, a): (u8, u8, u8, u8)) -> i32 {
    i32::from_be_bytes([a, r, g, b])
}

impl WebHost {
    pub fn new(wake: Waker) -> Self {
        Self { attached: false, wake, shown: HashMap::new(), early: Vec::new(), origins: Origins::here() }
    }

    /// The app's window is there. The web views are children of the activity, which `ndk_context` has.
    pub fn attach(&mut self, _: RawWindowHandle) {
        self.attached = true;
    }

    pub fn available(&self) -> bool {
        self.attached && !ndk_context::android_context().context().is_null()
    }

    pub fn is_open(&self, key: &str) -> bool {
        self.shown.contains_key(key)
    }

    pub fn open(&mut self, key: &str, open: Open, backend: Arc<dyn Backend>) -> Result<(), String> {
        if !self.available() {
            return Err("There is no window to show a view in yet.".into());
        }
        self.close(key);
        let background = open.theme.surface_rgba();
        let runtime = Runtime::new(open, backend, Box::new(Run(key.to_owned())), self.wake.clone())?;
        let files = Arc::new(runtime.files(self.origins.clone()));
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let listen = runtime.listener();
        let (nonce, tell) = (runtime.nonce().to_owned(), runtime.listener());
        let back = move || tell(format!("{nonce}\n{}", serde_json::json!({"shell": "back"})));
        let url = files.start();
        HOSTED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert_with(HashMap::new)
            .insert(id, Hosted { files: Some(files), listen: Box::new(listen), back: Box::new(back) });
        let started = with_java(|env, activity, class| {
            let (name, address) = (env.new_string(key)?, env.new_string(&url)?);
            env.call_static_method(
                class,
                jni_str!("open"),
                jni_sig!("(Landroid/app/Activity;Ljava/lang/String;JLjava/lang/String;I)V"),
                &[
                    JValue::Object(activity),
                    JValue::Object(&name),
                    JValue::Long(id),
                    JValue::Object(&address),
                    JValue::Int(argb(background)),
                ],
            )?;
            Ok(())
        });
        if started.is_none() {
            forget(id);
            return Err("The system's web view can't open.".into());
        }
        self.shown.insert(key.to_owned(), Shown { id, kind: Kind::View(Box::new(runtime)), at: None, visible: false });
        Ok(())
    }

    /// Puts a view where the app says, in points from the window's top left corner, or hides it with `None`.
    pub fn place(&mut self, key: &str, at: Option<Bounds>) {
        let Some(shown) = self.shown.get_mut(key) else { return };
        match at {
            Some(bounds) => {
                if shown.at != Some(bounds) {
                    with_java(|env, activity, class| {
                        let name = env.new_string(key)?;
                        env.call_static_method(
                            class,
                            jni_str!("place"),
                            jni_sig!("(Landroid/app/Activity;Ljava/lang/String;FFFF)V"),
                            &[
                                JValue::Object(activity),
                                JValue::Object(&name),
                                JValue::Float(bounds.x),
                                JValue::Float(bounds.y),
                                JValue::Float(bounds.width),
                                JValue::Float(bounds.height),
                            ],
                        )?;
                        Ok(())
                    });
                    shown.at = Some(bounds);
                }
                if !shown.visible {
                    call_flag(key, Some(true), "show");
                    shown.visible = true;
                    if let Kind::View(runtime) = &mut shown.kind {
                        runtime.visibility(true);
                    }
                }
            }
            None => {
                if shown.visible {
                    call_flag(key, Some(false), "show");
                    shown.visible = false;
                    if let Kind::View(runtime) = &mut shown.kind {
                        runtime.visibility(false);
                    }
                }
            }
        }
    }

    /// Moves keyboard focus into the view, or back to the app.
    pub fn focus(&mut self, key: &str, into: bool) {
        if self.shown.contains_key(key) {
            call_flag(key, Some(into), "focus");
        }
    }

    /// An arrow or OK that reached the app while the view has its focus.
    pub fn nav(&mut self, key: &str, way: &str) {
        if self.shown.contains_key(key) {
            Run(key.to_owned()).run(&crate::nav_script(way));
        }
    }

    pub fn pump(&mut self, now: Instant) -> Vec<(String, Event)> {
        let mut all = std::mem::take(&mut self.early);
        for (key, shown) in &mut self.shown {
            match &mut shown.kind {
                Kind::View(runtime) => all.extend(runtime.pump(now).into_iter().map(|event| (key.clone(), event))),
                Kind::Page(heard) => {
                    while let Ok(said) = heard.try_recv() {
                        all.push((key.clone(), said.map_or(Event::BackKey, Event::Edge)));
                    }
                }
            }
        }
        all
    }

    pub fn due(&self, _: Instant) -> Option<Instant> {
        self.shown
            .values()
            .filter_map(|shown| match &shown.kind {
                Kind::View(runtime) => runtime.due(),
                Kind::Page(_) => None,
            })
            .min()
    }

    pub fn ask_back(&mut self, key: &str, now: Instant) {
        match self.shown.get_mut(key).map(|shown| &mut shown.kind) {
            Some(Kind::View(runtime)) => drop(runtime.ask_back(now)),
            Some(Kind::Page(_)) => self.early.push((key.to_owned(), Event::Back(false))),
            None => {}
        }
    }

    pub fn control(&mut self, key: &str, what: Control, now: Instant) {
        if let Some(Kind::View(runtime)) = self.shown.get_mut(key).map(|shown| &mut shown.kind) {
            let _ = runtime.control(what, now);
        }
    }

    pub fn restyle(&mut self, theme: &Theme) {
        for shown in self.shown.values_mut() {
            if let Kind::View(runtime) = &mut shown.kind {
                let _ = runtime.restyle(theme.clone());
            }
        }
    }

    /// The person's settings of a view's module changed.
    pub fn settings_changed(&mut self, key: &str, values: serde_json::Map<String, serde_json::Value>) {
        if let Some(Kind::View(runtime)) = self.shown.get_mut(key).map(|shown| &mut shown.kind) {
            runtime.settings_changed(values);
        }
    }

    pub fn answer(&mut self, key: &str, id: u64, answer: Result<Reply, Problem>) {
        if let Some(Kind::View(runtime)) = self.shown.get_mut(key).map(|shown| &mut shown.kind) {
            let _ = runtime.answer(id, answer);
        }
    }

    pub fn close(&mut self, key: &str) {
        if let Some(shown) = self.shown.remove(key) {
            forget(shown.id);
            call_close(key);
        }
    }

    pub fn close_all(&mut self) {
        let keys: Vec<String> = self.shown.keys().cloned().collect();
        for key in keys {
            self.close(&key);
        }
        self.early.clear();
    }

    pub fn hide_all(&mut self) {
        let keys: Vec<String> = self.shown.keys().cloned().collect();
        for key in keys {
            self.place(&key, None);
        }
    }

    /// Gives a view another name, replacing one that has it.
    pub fn rename(&mut self, from: &str, to: &str) {
        if from == to {
            return;
        }
        self.close(to);
        if let Some(shown) = self.shown.remove(from) {
            with_java(|env, activity, class| {
                let (before, after) = (env.new_string(from)?, env.new_string(to)?);
                env.call_static_method(
                    class,
                    jni_str!("rename"),
                    jni_sig!("(Landroid/app/Activity;Ljava/lang/String;Ljava/lang/String;)V"),
                    &[JValue::Object(activity), JValue::Object(&before), JValue::Object(&after)],
                )?;
                Ok(())
            });
            self.shown.insert(to.to_owned(), shown);
        }
    }

    /// A page of the server itself (a game, a web player): the sign-in goes as a header on its first request, and it
    /// can't leave the server. A file it offers goes to the system's download manager.
    pub fn open_page(
        &mut self,
        key: &str,
        server: &str,
        path: &str,
        bearer: &str,
        background: (u8, u8, u8, u8),
        _save_to: Option<std::path::PathBuf>,
    ) -> Result<(), String> {
        if !self.available() {
            return Err("There is no window to show a page in yet.".into());
        }
        self.close(key);
        let origin = server.trim_end_matches('/').to_owned();
        let url = format!("{origin}/{}", path.trim_start_matches('/'));
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let (told, heard): (Sender<Option<String>>, Receiver<Option<String>>) = channel();
        let wake = self.wake.clone();
        let tell = move |said: Option<String>| {
            if told.send(said).is_ok() {
                wake();
            }
        };
        let nonce = crate::runtime::unguessable();
        let script = crate::page::page_script(&nonce);
        let (said, back) = (tell.clone(), tell);
        let listen = move |message: String| match crate::page::edge_of(&nonce, &message) {
            Some(way) => said(Some(way.to_owned())),
            None if message == nonce => said(None),
            None => {}
        };
        HOSTED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert_with(HashMap::new)
            .insert(id, Hosted { files: None, listen: Box::new(listen), back: Box::new(move || back(None)) });
        let started = with_java(|env, activity, class| {
            let (name, address, token, from) =
                (env.new_string(key)?, env.new_string(&url)?, env.new_string(bearer)?, env.new_string(&origin)?);
            let script = env.new_string(&script)?;
            env.call_static_method(
                class,
                jni_str!("openPage"),
                jni_sig!("(Landroid/app/Activity;Ljava/lang/String;JLjava/lang/String;Ljava/lang/String;Ljava/lang/String;ILjava/lang/String;)V"),
                &[
                    JValue::Object(activity),
                    JValue::Object(&name),
                    JValue::Long(id),
                    JValue::Object(&address),
                    JValue::Object(&token),
                    JValue::Object(&from),
                    JValue::Int(argb(background)),
                    JValue::Object(&script),
                ],
            )?;
            Ok(())
        });
        if started.is_none() {
            forget(id);
            return Err("The system's web view can't open.".into());
        }
        self.shown.insert(key.to_owned(), Shown { id, kind: Kind::Page(heard), at: None, visible: false });
        self.early.push((key.to_owned(), Event::Ready));
        Ok(())
    }
}

fn forget(id: i64) {
    if let Some(all) = HOSTED.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
        all.remove(&id);
    }
}

fn call_close(key: &str) {
    call_flag(key, None, "close");
}
