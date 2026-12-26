# Spreadsheet preview on Mog 1.0

This branch keeps the spreadsheet app at its last pre-removal revision
(`11dda5e`) and builds a browser module from the engine commit pinned in
[build.sh](./build.sh). Its Rust workspace uses the engine's generated bridge
descriptors and the archived browser binding generator. The build extracts the
engine under `target-wasm/engine-v1` and writes the bindings to the ignored
`compute/wasm/npm` outputs. Use a dedicated worktree. Running the legacy WASM
build in that worktree replaces the bindings.

## Build and run

From the worktree root, use Node 24, pnpm 11, Rust with the
`wasm32-unknown-unknown` target, and wasm-bindgen-cli 0.2.122. The pinned
commit must be available locally or fetchable from the Mog origin.

```sh
pnpm install --frozen-lockfile --ignore-scripts
node infra/icons/scripts/ensure-generated.mjs
bash dev/engine-v1/build.sh
pnpm --dir dev/app exec vite build --config vite.preview.config.ts
```

Supply a locally trusted loopback certificate and private key in the ignored
paths below. With an existing trusted mkcert CA, generate them once.

```sh
mkcert -cert-file dev/app/preview/loopback.pem -key-file dev/app/preview/loopback-key.pem 127.0.0.1 localhost
node dev/app/preview/serve.mjs
```

Open [the local preview](https://127.0.0.1:3917/). Only static assets on
loopback are served. **Open .xlsx** reads a local workbook into memory and
**Save a copy** requests a new browser download. Check the download before
closing. There is no autosave, recovery, collaboration, version history or
cell-level access control in this preview.

For local development with live source, run
`pnpm --dir dev/app exec vite --config vite.preview.config.ts --host 127.0.0.1`
after building the browser module. The config checks for a 1.0-only export to
catch accidental rebuilds against the archived engine.

## Verify

Run these from the worktree root. The last check drives a separate muted Chrome
session through selection, formula recalculation, editing, downloading and
reopening a copy, switching sheets, scrolling and keyboard save. It requires
the HTTPS server above and Chrome.

```sh
pnpm --filter @mog/transport test
node tools/devtools/test-engine-v1.mjs
```
