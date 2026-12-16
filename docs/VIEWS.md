# Custom views

A view is a static web app in `views.<name>.root`, run by the app in a sandboxed frame with an opaque origin and no token. It can't reach the network, the app around it or the module's routes itself: it asks over the view bridge (`sdk/ts/bridge.js`, copied into a new view as `web/witty.js`; the messages are `schemas/7/view-bridge.json`), and the host makes the call as the person looking.

```js
import { connect } from './witty.js'
const witty = await connect()
```

| Method | What it does |
| --- | --- |
| `witty.hello` | Who is looking, the theme, the language and what opened the view. |
| `witty.call(operation, { path, query, body })` | Calls one of the module's own routes, as the person. |
| `witty.navigate(to)`, `witty.play(item, position)` | Opens something in the app, or plays an item. |
| `witty.notify(text, tone)` | Shows a short message. |
| `witty.resize(height)`, `witty.close()` | For a view inside another page. |
| `witty.image(item, { kind, width })` | The address of an item's picture, below. |

## Pictures of the server

A view's content rules allow its own files and nothing from outside, so the server's pictures need the bridge. `await witty.image(item, { kind, width })` answers `{ url }`:

- `kind` is `"primary"` (the poster or cover, the default), `"backdrop"` or `"thumb"`. `width` is at most 4096.
- The address serves that item's picture to this view, for the person looking, and only if they may see the item. In WittyMediaServer it is the server's own `/api/items/{id}/image` with a signed ticket. It works for at most 10 minutes, so ask again when it has run out (an `<img>` that fails to load is the time).
- The server's address is in the view's `img-src`, so `img.src = url` works with no more in the manifest.

```js
img.src = (await witty.image(item.id, { kind: 'thumb', width: 200 })).url
```

`witty dev` answers with made-up pictures of its test library, and its view frame has the same rules.

## Pictures from outside hosts

A map needs its tile servers. List their origins in the manifest:

```json
"views": { "map": { "root": "web", "images": ["https://tiles.example.org"] } }
```

- Origins only: `https://host` or `https://host:port`, in lower case, no path, query, user name or wildcard. At most 8. Anything else is refused by `witty check` with WM1015.
- They are added to that view's `img-src` and to nothing else: scripts, styles, fonts, frames and `fetch` still can't leave.
- They let the person's browser reach outside, so they are shown to an administrator with the module's permissions when it is installed, as `network` hosts are. A catalogue lists them in `viewImages` of each version, so a store can show them before anything is downloaded.
