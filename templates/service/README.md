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
  Its schemas use a small part of JSON Schema, so every language's client can be made from
  them: `type` (one type, not a list), `properties`, `required`, `additionalProperties`, `items`,
  `enum`, `$ref` to `#/components/schemas/…`, `format`, `minimum`, `maximum`, `minLength`,
  `maxLength`, `minItems`, `maxItems`, `pattern`, `default`, `examples`, `description` and `x-…`.
  Anything else, such as `oneOf`, `anyOf` or `type: [..]`, is WM3010. Leave a field out of
  `required` instead of making it nullable.
- `src/main.rs`: what answers them.
- `settings.json`: what an administrator can set. The server draws the form.

To release it, see `docs/RELEASING.md` in https://github.com/{{sdkRepo}}: `.github/workflows` already calls the reusable CI and release workflows, and a `v<version>` tag makes a release signed in the `release` environment.
