# {{name}}

A module for WittyMediaServer.

```bash
witty dev     # run it here, and again after every change
witty check   # find mistakes without running it
witty test    # run everything a host counts on, and measure what it uses
witty pack    # make the package people install
```

- `witty.json`: what the module is, what it may do, and what it adds to the server.
- `api.json`: its own routes. The server lets in only whom each route's `x-witty-auth` says.
- `src/main.rs`: what answers them.
- `settings.json`: what an administrator can set. The server draws the form.

To release it, see `docs/RELEASING.md` in WittyModule: `.github/workflows` already calls the reusable CI and release workflows, and a `v<version>` tag makes a release signed in the `release` environment.
