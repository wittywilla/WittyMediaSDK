//! A system winit doesn't know, whose window, keys and controllers the app's own program brings: Vega OS, Amazon's
//! system for the Fire TVs that aren't Android. The program has winit's own traits for its window and its loop; what they
//! have no word for is here.

use std::ffi::c_void;
use std::sync::OnceLock;

use winit::application::ApplicationHandler;

use crate::Waker;
pub use crate::pads::hold;

/// The system the app runs on. All but [`Host::waker`] and the two about reading out is only called on the thread
/// [`Host::run`] is on, which has the window's OpenGL ES context.
pub trait Host: Send + Sync {
    /// Wakes the loop from any thread: [`ApplicationHandler::proxy_wake_up`] follows.
    fn waker(&self) -> Waker;
    /// Shows the app until it is done.
    fn run(&self, app: Box<dyn ApplicationHandler>) -> Result<(), String>;
    /// One of OpenGL ES's own functions by its name, or null.
    fn gl(&self, name: &str) -> *const c_void;
    /// What the window is drawn in.
    fn framebuffer(&self) -> u32;
    /// Shows what was drawn. It waits for the screen, and is `false` when nobody sees the window.
    fn present(&self) -> bool;
    /// Whether the person has the system's screen reader on.
    fn reads(&self) -> bool;
    /// Reads words out, instead of what is being read.
    fn read(&self, words: &str);
}

static HOST: OnceLock<Box<dyn Host>> = OnceLock::new();

pub(crate) fn set(host: Box<dyn Host>) -> Result<&'static dyn Host, String> {
    HOST.set(host).map_err(|_| "The app runs already.".to_owned())?;
    current().ok_or_else(|| "There is no system to run on.".into())
}

pub(crate) fn current() -> Option<&'static dyn Host> {
    HOST.get().map(Box::as_ref)
}
