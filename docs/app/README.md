# The app building blocks

What an app for WittyMediaServer is made of, apart from the app: a window, a scene, drawing, words, pages and web views. WittyMediaClient is built on them, and so is an app that shows a module without a server ([../APP.md](../APP.md)). None of them signs in anywhere, knows a server's address or depends on the server, the client, the player or a module.

| Crate | What it is |
|---|---|
| `witty-shell` | The window: input, focus, controllers, drawing when something changed, and the screen reader's tree. An app implements `App` |
| `witty-scene` | What is on the screen: places, focus, scrolling, moving with the arrows |
| `witty-paint` | Draws a scene, with the graphics card or without one |
| `witty-text` | Shapes and measures words |
| `witty-page` | A page of WittyScreens as a scene: its controls, forms, menus, live sections and countdowns, and the frame around it |
| `witty-webview` | Hosts a module's own view in the system's web view, and decides what the view may load |
| `witty-webview-system` | The system's web view on Windows, macOS, iOS, Linux and FreeBSD |
| `witty-webview-gtk` | The same as a library an app opens with its first view, on Linux and FreeBSD |
| `witty-visualizer` | Draws the visualizer for music |
| `witty-mock-server` | A made-up server for tests, with made-up titles |
| `witty-credits`, feature `app` | An app's open-source credits: made from `cargo about` and a list of native parts, and shown by the app |

## Using them

By full revision, the same one for every crate of this repository, or an app has two copies of what they share:

```toml
witty-shell = { git = "https://github.com/wittywilla/WittyMediaSDK", rev = "<commit>" }
witty-page = { git = "https://github.com/wittywilla/WittyMediaSDK", rev = "<commit>" }
```

An app that uses `winit`, `wgpu`, `vello_gpu`, `vello_cpu`, `parley` or `accesskit` itself takes the version in this repository's `Cargo.toml`. They move together.

### What a page asks its app for

`Page::wake` answers with outcomes. Besides what someone chose there are two that come by themselves:

- `Outcome::Reread(url)`: a live section is due. Ask for it without saying so, and give the answer to `Page::fill`.
- `Outcome::RereadPage`: the whole page is due. Give the new one to `Page::replace`.

Tell the page what it can't know: `Page::changed(topic)` when the server says something changed, `Page::answered` with a command's answer, `Page::set_hidden` when the window can't be seen, and `Page::key` before a colour key, Play, Info or Menu does what it usually does.

### Web views

`WebHost::new(name, wake)` of `witty-webview-system`, and `Library::new(name, wake)` on Linux and FreeBSD, take the app's name, which a view with a window of its own has in its title.

A page (`open_page`) has the controllers through the browser's Gamepad API, and so has a view whose `Open::gamepad` is true: set it when the view's `features` in `witty.json` list `gamepad`. The app reads them only while such a page or view is on the screen. A frame in the page has them when its `allow` gives it `gamepad`, or when it is of the page's own origin and `allow` says nothing. `vibrationActuator` plays `dual-rumble` for at most 5 seconds on Windows and Linux, and is null on macOS, where `gilrs` can't shake a controller.

## Linux and FreeBSD

Building needs the development packages of the system's web view and of udev. On Debian and Ubuntu:

```bash
sudo apt-get install pkg-config libwebkit2gtk-4.1-dev libudev-dev
```

On Fedora:

```bash
sudo dnf install webkit2gtk4.1-devel systemd-devel
```

`witty-webview-gtk` makes `libwitty_webview_gtk.so`, which goes beside the app or in its library folder; `witty-webview` opens it with the first view, so an app starts without a web view. The folders it looks in are in `witty-webview/src/library.rs` and have WittyMediaClient's package name in them. On every other system the crate is empty and needs none of these packages.

A library in a git dependency isn't built by `cargo build` of an app's workspace. An app has a small crate of its own for it: a `cdylib` named `witty_webview_gtk` with `pub use` of this one, which is also an `rlib`.

## Android

winit leaves out the sticks of a game controller. `vendor/winit-android` is a copy with that one change, and `witty-shell` needs it. Cargo takes patches from the workspace that is built, so an app for Android has this in its own `Cargo.toml`:

```toml
[patch.crates-io]
winit-android = { git = "https://github.com/wittywilla/WittyMediaSDK", rev = "<commit>" }
```

The keyboard on the screen types into a small Java class, `crates/witty-shell/android/java/com/wittywilla/shell/Typing.java`. An app compiles it into its package from the checkout Cargo made, so that it is always the one its `witty-shell` was built with:

```bash
shell=$(cargo metadata --format-version 1 | python3 -c 'import json,sys; print(next(p["manifest_path"] for p in json.load(sys.stdin)["packages"] if p["name"] == "witty-shell"))')
javac ... $(find packaging/android/java "$(dirname "$shell")/android/java" -name '*.java')
```

An app that shrinks its classes keeps `com.wittywilla.shell.Typing`, which is found by name. Without the class only keys are heard: no composed words, and nothing of how much the keyboard covers.

A field says what is typed in it with `Access::typing(Keyboard::Password, Enter::Go)`, which chooses the keyboard and what its Return key says. Without that it is `Keyboard::Plain`: nothing is suggested or learned. With `Words`, `Url` and `Email` the access's `value` has to be what the field holds. While the keyboard is up it counts in `Viewport::insets.bottom`, and the shell moves the screen up when the field would still be under it.

## Licences

These crates came from WittyMediaClient and keep its licence, GPL-3.0-only: each has it in its `LICENSE`. In `witty-credits` only `src/app` does. The rest of the repository is AGPL-3.0-or-later.
