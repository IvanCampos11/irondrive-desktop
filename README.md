# IronDrive Desktop

Desktop client for [IronDrive](https://github.com/IvanCampos11/IronDrive).
It shows your IronDrive library as a drive on your computer: files appear
right away, download when you open them, and upload when you save. Sync,
caching, conflicts and end-to-end encryption happen in the background.

Status: early development. The app has a tray icon, an About window and
self-updates; the drive itself isn't there yet. The design lives in
`docs/design.md`.

## Development

Needs Node 22, stable Rust and the
[Tauri system packages](https://v2.tauri.app/start/prerequisites/).

```sh
npm ci
npm run tauri dev
```

Licensed under the GNU AGPL v3, like the server.
