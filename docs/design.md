# IronDrive Desktop: design

Status: design. Nothing here is implemented yet. This is the plan the code
follows, slice by slice (§12).

IronDrive Desktop shows an IronDrive account as a drive on the computer. The
whole library appears at once. Files download when something opens them,
saved changes upload in the background, recently used files stay in a cache
of limited size, and anything can be pinned to stay available offline. It
keeps working offline and catches up when the network is back. End-to-end
encrypted spaces work the same way, with decryption on this computer only.

This is the model of on-demand cloud drives such as Seafile's SeaDrive or
OneDrive's Files On-Demand. It replaces the sync-folder model that
IronDrive's `docs/design/e2ee.md` §12.3 described first.

Related documents in the IronDrive repository:

- `docs/design/e2ee.md`: the end-to-end encryption spec. §11 (devices,
  recovery), §12 (clients), §7 (writes, conflicts) and §19 (slices) matter
  most here.
- `docs/design/storage-safety.md`: the storage rules. Rules 1–4 apply to
  this app as much as to the server.
- Server issues the drive builds on: #97 stable IDs, #99 fingerprints and
  `If-Match`, #98 change feed, #100 per-device tokens.

## 0. Decisions in short

- **One Rust core, thin OS layers.** Everything that decides what to
  download, upload, keep or evict lives in a shared Rust core. Each OS gets a
  thin layer over its own on-demand file API: Cloud Files on Windows, File
  Provider on macOS, FUSE on Linux (§4).
- **The drive runs in its own process.** A small drive host runs the core.
  The Tauri app is the UI and tray, and talks to the host over a local
  channel. On macOS the host is the File Provider extension, which the system
  starts. Closing the UI doesn't take the drive down with it (§3).
- **Local database plus content cache.** SQLite holds the tree, versions,
  cache state and a journal of pending operations. The cache has a size
  limit and least-recently-used eviction, and it never evicts pinned files or
  files with changes that aren't uploaded yet (§5.1, §5.2).
- **Nothing is overwritten.** Every upload carries `If-Match` (#99). A
  conflict becomes a conflict copy next to the original. Remote changes never
  replace a local edit that hasn't been uploaded (§5.5).
- **Missing is not deleted.** Large deletes in either direction pause and
  ask. A missing cache, drive folder or database pauses the drive. It's never
  read as "everything was deleted" (§5.9).
- **E2EE natively.** The `irondrive-crypto` crate from the IronDrive
  repository is linked into the core. Device keys live in the OS key store.
  Decrypted content only exists in the local cache, and names are decrypted
  on this computer (§7).
- **Same release flow as our other desktop client.** Tauri 2, `dev`/`main`,
  semver labels, signed auto-updates with a pre-release channel, releases
  built in CI (§9).
- **Linux first, then Windows, then macOS.** Linux can be tested end to end
  on free CI runners and needs no signing. macOS needs a paid Apple developer
  account before its drive can ship (§12, §13).

## 1. What people see

```
IronDrive/                         (Explorer sidebar, Finder sidebar, or ~/IronDrive)
├── My Library/                    personal library
│   ├── Taxes/                     pinned: always available offline
│   └── holiday.mp4                online only, opens and seeks on demand
├── Team/                          a server-encrypted space
└── Family/                        an end-to-end encrypted space
    └── passport.pdf               decrypted on this computer only
```

- The top level lists the personal library and every space the account can
  see. Spaces appear and disappear as access is granted or removed.
- Opening a file that isn't on the computer downloads it. Small files open
  after a short wait. Large files start right away: only the parts an app
  reads are fetched first (video seeking works).
- Saving uploads in the background. The file shows as "syncing" until the
  server has it.
- Each item shows its state in the file manager: online only, downloading,
  available on this computer, always available, syncing, conflict, error
  (§8.2).
- Offline, everything that's cached or pinned still opens. New files and
  edits wait in a queue and upload when the network is back.

## 2. Goals and non-goals

Goals:

- The whole library is browsable immediately, with no initial download,
  whatever its size (tested with 100,000 entries).
- No edit is ever lost: not to a conflict, a crash, a full disk, a revoked
  device, a power cut, or the server going away mid-upload.
- The cache never fills the disk, and never throws away something that
  exists only on this computer.
- E2EE spaces work like any other folder, with keys that never leave the
  computer unwrapped.
- One core, tested headless in CI against a real IronDrive server.

Not in the first version:

- Native mobile apps. Phones use the browser (e2ee.md §12.2.10).
- Sharing a folder with someone outside a space (not in IronDrive v1).
- Search inside file contents. File managers search names, which works on
  every OS through the normal file system.
- Server-made thumbnails for E2EE files. Client-made thumbnails come later
  (§12, slice 8).

## 3. Architecture

### 3.1 Processes

| | Drive host (runs the core) | UI |
|---|---|---|
| Windows | `irondrive-drive.exe`, one per user, started at sign-in | Tauri app with tray icon |
| macOS | File Provider extension inside the app, started by the system on demand | Tauri app with menu bar icon |
| Linux | `irondrive-drive`, a systemd user unit (`Restart=on-failure`), or XDG autostart where there's no systemd user session | Tauri app with tray icon |

- One host process per user serves every signed-in account, with one engine
  per account.
- The host holds the keys, the database and the network connections. The UI
  only gets names, sizes, states and progress, never keys (e2ee.md §12.3.2).
- The UI talks to the host with JSON messages: a named pipe on Windows,
  restricted to the current user's SID; a Unix socket in
  `$XDG_RUNTIME_DIR/irondrive/` (folder mode 0700) on Linux; XPC through the
  File Provider service API on macOS. The messages are the same on all three.
- The webview loads only bundled assets under a strict CSP, never pages
  from the IronDrive server, and links open in the system browser. Tauri
  capabilities allow only the commands the UI needs (e2ee.md §12.3.2).
- Why a separate host: a crash or restart of the UI doesn't break open files.
  macOS forces the split anyway (the extension has to work while the app is
  closed), so doing it everywhere gives one design. The same host binary also
  runs headless in CI and on machines without a desktop (§10).
- On Windows and Linux, "Quit" in the tray stops the drive, after a warning
  if changes are still waiting to upload. On macOS the system keeps the
  extension running. "Pause" stops transfers there.

### 3.2 Repository layout

```
crates/
  drive-core/     engine: database, cache, hydration, write-back, queue, change feed.
                  No OS APIs, no HTTP.
  drive-api/      IronDrive HTTP client (reqwest + rustls), capabilities, retries,
                  bandwidth limits
  drive-e2ee/     glue to irondrive-crypto: key cache, names, IDE1 read/write streams
  drive-windows/  Cloud Files layer (windows crate)
  drive-fuse/     FUSE layer (fuser)
  drive-mirror/   plain-folder fallback (notify)
  drive-ffi/      C interface for the macOS extension (cbindgen)
  drive-host/     the irondrive-drive binary: runs engines, serves the UI channel,
                  test CLI
src-tauri/        the app: tray, windows, first run, settings, updater
src/              Svelte 5 + TypeScript UI
macos/            Xcode project for the File Provider extension (Swift), links drive-ffi
```

Modules stay under about 600 lines. The OS layers are behind one trait, so
the core never has `cfg(target_os)` branches for drive behaviour.

### 3.3 Dependencies

| Purpose | Choice | Notes |
|---|---|---|
| App shell | Tauri 2 (`tray-icon`), plugins `updater`, `autostart`, `notification`, `single-instance`, `log`, `opener`, `dialog` | Same set as our other desktop client |
| HTTP | `reqwest` with `rustls-tls` | No OpenSSL |
| Database | `rusqlite` (bundled SQLite) | WAL, `synchronous=FULL` |
| Key store | `keyring` 3 (`apple-native`, `windows-native`, `sync-secret-service`) | As in e2ee.md §12.3.3 |
| Crypto | `irondrive-crypto` (feature `client`), git dependency pinned to an IronDrive release tag | Same crate the server and the browser use |
| Windows | `windows` crate: `Win32::Storage::CloudFilters`, `Storage::Provider` | The community `cloud-filter` crate wraps the same API; we check its state when slice 4 starts and use it if it's maintained, otherwise our own thin wrapper |
| Linux | `fuser` (FUSE protocol in Rust, mounts through `fusermount3`, no libfuse link) | The most used FUSE crate in Rust |
| macOS | Swift for the extension (Apple requires an app extension), Rust core as a static library | No usable Rust binding for File Provider exists |
| Watching (fallback only) | `notify` | |
| Fault injection in tests | `fail` | Compiled out of release builds |

## 4. Platform layer

### 4.1 Between the core and the OS layers

The core calls the OS layer to change what the file manager shows. The OS
layer calls the core when the OS needs something.

```rust
/// Implemented once per OS.
trait Platform: Send + Sync {
    fn upsert(&self, items: &[ItemView]) -> Result<()>;      // create or update placeholders
    fn remove(&self, id: EntryId) -> Result<()>;
    fn moved(&self, id: EntryId, parent: EntryId, name: &LocalName) -> Result<()>;
    fn content_changed(&self, id: EntryId) -> Result<()>;   // remote version changed
    fn evict(&self, id: EntryId) -> Result<Evicted>;        // only if closed and in sync
    fn set_state(&self, id: EntryId, state: ItemState) -> Result<()>;
    fn signal(&self);                                       // "something changed, re-read"
}

/// Called by the OS layer.
impl Engine {
    fn list(&self, folder: EntryId) -> Result<Vec<ItemView>>;
    fn read(&self, id: EntryId, range: Range<u64>, out: &mut dyn ContentSink,
            cancel: &CancelToken) -> Result<()>;
    fn opened(&self, id: EntryId);
    fn content_saved(&self, id: EntryId, source: LocalContent) -> Result<()>;
    fn created(&self, parent: EntryId, name: &str, kind: Kind,
               source: Option<LocalContent>) -> Result<EntryId>;
    fn renamed(&self, id: EntryId, parent: EntryId, name: &str) -> Result<()>;
    fn deleted(&self, id: EntryId) -> Result<()>;
    fn set_pinned(&self, id: EntryId, pinned: bool) -> Result<()>;
}
```

`ItemView` carries ID, parent, local name, kind, size, times, version and
state. `LocalContent` says where the new bytes are (a file path, an APFS
clone, or our own working copy) and the file's identity when it was read
(size, modification time, OS file ID, and the USN on Windows).

A fake `Platform` that records calls is what the core's tests use (§10.1).

### 4.2 Windows: Cloud Files API

The Cloud Files API (`cfapi`, Windows 10 1709 and later) is the system's own
support for on-demand files. A file system filter driver that ships with
Windows (`cldflt.sys`) keeps placeholder files on NTFS and calls the
provider when someone reads data that isn't there. Explorer shows the cloud
states and offers "Always keep on this device" and "Free up space" by itself.
Using it means Explorer, Office, the shell and antivirus tools all see
ordinary NTFS files, and no driver of ours is needed.

- **Sync root.** Registered with `StorageProviderSyncRootManager.Register`,
  id `IronDrive!<user SID>!<account id>`, display name "IronDrive" (or
  "IronDrive – <label>" with several accounts), our icon, hydration policy
  `Progressive` with `AutoDehydrationAllowed`, population policy `Full`,
  in-sync tracking on. Default folder `%USERPROFILE%\IronDrive`. It shows in
  Explorer's navigation pane like other cloud drives. The location can be
  changed at setup. It must be on an NTFS volume and not inside another
  provider's sync root (checked with `CfGetSyncRootInfoByPath`).
- **Drive letter (optional).** `DefineDosDevice` maps a free letter to the
  sync root at every sign-in. Explorer's cloud states through such a letter
  need checking in slice 4. If they don't work, the option goes.
- **Listing.** With population policy `Full`, Windows asks for a folder's
  children the first time it's opened (`FETCH_PLACEHOLDERS`). We answer from
  the local database with `CfCreatePlaceholders`, then turn on-demand
  population off for that folder. The whole library is visible instantly,
  and only opened folders get placeholders on disk. Remote changes to
  folders that have been listed are applied directly. Unlisted folders only
  change in the database.
- **Identity.** Each placeholder's file identity blob holds the entry ID and
  version ID, so callbacks map straight to database rows, whatever the file
  is called now.
- **Hydration.** `FETCH_DATA` gives the required range and an optional
  larger range. We send data with `CfExecute(TRANSFER_DATA)` in 4 KiB-aligned
  pieces as it arrives, report progress with `CfReportProviderProgress`
  (Explorer shows a progress bar), and stop on `CANCEL_FETCH_DATA`.
  Progressive hydration lets a video player read the end of a file first.
- **Opens and saves.** `NOTIFY_FILE_OPEN_COMPLETION` updates "last used" for
  the cache. A write clears a placeholder's in-sync state. On
  `NOTIFY_FILE_CLOSE_COMPLETION` we check that state and queue an upload if
  it's not in sync. A `ReadDirectoryChangesW` watcher on the sync root
  catches files created inside it (new files are ordinary files until we
  convert them with `CfConvertToPlaceholder` after their first upload) and
  pin-attribute changes.
- **No lost writes during upload.** We read the file's USN before
  uploading, and after the commit call `CfSetInSyncState` with that USN. If
  the file was written meanwhile, Windows refuses, the file stays "not in
  sync", and it uploads again.
- **Renames and deletes.** `NOTIFY_RENAME` and `NOTIFY_DELETE` arrive before
  the operation. We write the operation to the journal and then acknowledge
  it, so a crash can't lose it. In read-only spaces we refuse them.
- **Pinning.** Explorer's "Always keep on this device" sets
  `FILE_ATTRIBUTE_PINNED`, "Free up space" sets `FILE_ATTRIBUTE_UNPINNED`.
  We watch both. Pinned items are fetched in the background, unpinned ones
  dehydrated with `CfDehydratePlaceholder`. The app's own pin command sets
  the same attributes through `CfSetPinState`, so Explorer and the app always
  agree.
- **States.** The cloud, downloading, available, always-available and
  syncing icons are built in. Conflict and error states are custom states
  set through `StorageProviderItemProperties`.
- **Read-only spaces.** Placeholders get `FILE_ATTRIBUTE_READONLY`, renames
  and deletes are refused in the callbacks. The API has no callback before a
  file is created, so a new file in a read-only folder gets the error state
  and a notice ("You can't add files here; this space is read-only").
- **The top level** holds one folder per library or space. A file created
  directly in it gets the error state and the notice offers "Move to My
  Library".
- **Packaging.** Registration works from an ordinary installer without an
  app package, as other unpackaged clients do. The Windows 11 cloud status
  flyout (`IStorageProviderStatusUISource`) needs package identity (a signed
  sparse package), so it's a later item. The uninstaller unregisters the sync
  root, otherwise Explorer keeps a dead entry.
- **The provider must be running** for files to download. The host starts at
  sign-in. While it's not running, opening an online-only file fails with
  Windows' "cloud file provider is not running" message, and cached files
  still open.
- **Requirements.** Windows 10 1809 or later, or Windows 11, x64 first, and
  Arm64 later. WebView2 for the UI.

### 4.3 macOS: File Provider

File Provider (`NSFileProviderReplicatedExtension`, macOS 11 and later, with
major fixes through macOS 13) is Apple's supported way to put a cloud drive
in Finder. Kernel extensions are effectively gone, and macFUSE needs a kernel
extension or a newer user-space backend that people have to install and
approve separately. File Provider gives Finder integration, on-demand
download, eviction under disk pressure and progress for free.

- **Domain.** One `NSFileProviderDomain` per account. The system places it
  at `~/Library/CloudStorage/IronDrive-<name>` and lists it under Locations
  in Finder. The location can't be chosen (the system manages it), so on
  macOS the setup step only names the drive.
- **The core runs inside the extension**, linked as a static library through
  `drive-ffi`. The Swift side is a thin translation of File Provider calls
  into the engine's API (§4.1). The database and cache metadata live in the
  app group container, shared with the app.
- **Listing.** `enumerator(for:)` returns items from the database. Changes
  use our own change sequence as the sync anchor (`enumerateChanges(for:
  from:)`). When the change feed brings something new, the engine calls
  `signalEnumerator(for: .workingSet)`.
- **Versions.** `NSFileProviderItemVersion.contentVersion` is the server
  version ID, `metadataVersion` the #99 etag. `modifyItem` brings the base
  version, which becomes `If-Match`.
- **Hydration.** `fetchContents` streams the file into a temp file the
  system takes over, and returns an `NSProgress`, which Finder shows.
  Cancelling the progress cancels the transfer. Large files use
  `NSFileProviderPartialContentFetching` (macOS 12.3 and later) so a player
  can read a range without fetching everything.
- **Saves.** The system calls `createItem`/`modifyItem` after the writing app
  is done, and folds "safe saves" (write a temp file, swap it in) into a
  modification of the same item. We clone the contents into our staging
  folder (`clonefile`, instant on APFS), write the journal entry, and
  complete the call with `isUploaded = false`. The upload then runs from the
  queue, and the item is signalled with `isUploaded = true` once the server
  commits it. Finder shows the upload state in between.
- **Pinning.** Where File Provider supports content policies, pinning maps
  to `downloadEagerlyAndKeepDownloaded`, and Finder's own "Keep Downloaded"
  uses it. On older versions the app offers "Always keep on this Mac" as a
  Finder action (`NSExtensionFileProviderActions`) and keeps pinned items
  downloaded with `requestDownloadForItem`. The minimum macOS version is
  settled in slice 6 against what each version actually supports.
- **Eviction.** `evictItem(identifier:)` frees an item. We learn what's on
  disk through the materialized-items enumerator. The system also evicts
  under disk pressure. It never evicts items with pending uploads, and we
  mark pinned items so it leaves them alone.
- **States.** Finder shows online-only, downloading and uploading itself.
  Conflict, error and "locked" (E2EE) are decorations
  (`NSFileProviderItemDecorating`) declared in the extension's `Info.plist`.
- **Deletes.** A delete in Finder becomes a move to the IronDrive trash on
  the server, never a permanent delete.
- **Packaging and signing.** The extension is an `.appex` in
  `IronDrive.app/Contents/PlugIns/`, built with `xcodebuild` before the Tauri
  bundle step and copied in through the bundle's extra files. It must be
  sandboxed and needs entitlements for the app group and a shared keychain
  access group. Both the extension and the app need a Developer ID signature
  (the extension signed first, then the app), hardened runtime, notarization
  and a stapled ticket. Without a paid Apple developer account none of this
  can be signed, and the system won't load the extension. Distribution is a
  notarized `.dmg` outside the App Store. Universal binary (Apple silicon
  and Intel).
- **Updates.** The updater replaces the app bundle, extension included. The
  app then asks the system to reconnect the domains.
- **Requirements.** macOS 13 or later (to be confirmed in slice 6).

### 4.4 Linux: FUSE

Linux has no system-wide placeholder API, so the drive is a FUSE file system
(fuse3) mounted in the user's home. We own the whole stack there, which is
also the easiest place to test it.

- **Mount.** `fuser` mounts through `fusermount3` without root. Default
  mount point `~/IronDrive` (must be empty or not exist). Options:
  `fsname=irondrive`, `subtype=irondrive`, `default_permissions`, and no
  `allow_other`, so other users on the computer can't see into it. On start,
  a stale mount from a crash is unmounted first (`fusermount3 -u`).
- **Inodes.** Entry IDs map to stable inode numbers stored in the database,
  so they survive restarts and renames.
- **Listing and attributes** come from the database. Attribute and entry
  timeouts are short (1 s). Remote changes call `notify_inval_entry` and
  `notify_inval_inode` so the kernel drops stale data.
- **Reads.** `open` doesn't wait for the network. `read` waits for the
  requested range only (§5.3), so `ls -l`, file managers and media players
  stay responsive. Unchanged cached content opens with `FOPEN_KEEP_CACHE`.
- **Writes** go to a working copy in our data folder (§5.2). Writing to a
  file that isn't fully cached first fetches the rest, unless it was opened
  with `O_TRUNC`. On `release` of the last handle that wrote, and on
  `fsync`, the file is marked changed. The upload starts after two quiet
  seconds, so editors' save sequences collapse into one upload.
- **Rename over an existing file** (how most editors save) keeps the target's
  entry ID and becomes a new version of it, not a delete plus a new file.
- **Pinning and state** through extended attributes:
  `user.irondrive.state` reads `online`, `partial`, `local`, `pinned`,
  `syncing`, `conflict` or `error`. Setting `user.irondrive.pinned` to `1`
  pins (`setfattr -n user.irondrive.pinned -v 1 file`). The app and
  `irondrive-drive pin <path>` do the same.
- **File manager emblems** need small extensions: a `nautilus-python`
  extension for Nautilus (and Nemo or Caja), and a `KOverlayIconPlugin` for
  Dolphin. Both read the state attribute. Optional packages, later (slice 8).
- **Sidebar.** First run offers to add the mount to the GTK bookmarks and
  KDE places. It's unticked if the file already has an entry for it.
- **Read-only spaces** have no write bits, and writes fail with `EACCES`.
- **Errors.** An online-only file that can't be fetched (offline, server
  error) fails `read` with `EIO` after at most 10 seconds, rather than
  hanging an app. A tray notification says why.
- **Known limits.** Programs that watch files with inotify see local
  changes, but may not see changes that arrive from the server. File
  managers pick them up when they refresh.
- **Requirements.** `/dev/fuse` and `fusermount3` (package `fuse3`, a
  dependency of our `.deb` and `.rpm`). Flatpak and Snap are out of scope,
  because their sandboxes don't allow FUSE mounts without extra
  permissions.

### 4.5 Fallback: mirror folder

When a platform API isn't usable, the drive can still run as a plain local
folder in which everything is pinned: the selected spaces and folders are
fully downloaded and kept in sync both ways, with a watcher (`notify`) and a
periodic full scan. This is the sync-folder model from the first version of
e2ee.md §12.3.4, and it uses the same core with every item pinned. Where
it's used:

- Windows: the chosen folder isn't on NTFS, or Cloud Files isn't available.
- macOS: no signed extension (see §9.3), or a macOS older than the minimum.
- Linux: no `/dev/fuse` or `fusermount3` (containers, some locked-down
  systems).

The app says plainly which mode it's in and why. The fallback has selective
sync instead of on-demand files. It's built only if one of these cases
turns out to matter (slice 9).

### 4.6 What each OS gives us

| | Windows (Cloud Files) | macOS (File Provider) | Linux (FUSE) |
|---|---|---|---|
| Where it appears | Explorer sidebar, `%USERPROFILE%\IronDrive`, optional drive letter | Finder sidebar, `~/Library/CloudStorage/IronDrive-…` | Mount point, default `~/IronDrive` |
| Placeholders | NTFS placeholder files | System-managed items | Our database |
| Where cached content lives | Inside the placeholders (NTFS) | System-managed storage | Our cache folder |
| Range reads | Progressive hydration | Partial content fetching | Every `read` is a range |
| Detecting saves | Close callback plus in-sync state | `modifyItem` from the system | `release`/`fsync` |
| Pin from the file manager | "Always keep on this device" | "Keep Downloaded" where supported, or our Finder action | xattr, app, CLI |
| Status icons | Built in, plus custom states | Built in, plus decorations | xattr; emblems through extensions |
| Who evicts | We do (plus Storage Sense) | We do (plus the system under pressure) | We do |
| Signing needed to work | No (but SmartScreen warns) | Yes, Developer ID | No |

## 5. Core

### 5.1 Local database

One SQLite database per account: `%LOCALAPPDATA%\IronDrive\accounts\<id>\`
on Windows, the app group container on macOS, and
`$XDG_DATA_HOME/irondrive/accounts/<id>/` on Linux. WAL mode,
`synchronous=FULL`, migrations additive-only (the same rule as the server).

| Table | Holds |
|---|---|
| `spaces` | Library and spaces: ID, kind, mode (server-encrypted or E2EE), change-feed cursor, root entry, permission, capability flags |
| `entries` | The tree by entry ID (#97): parent, kind, server name, local name (§5.12), size, mtime, current version ID, etag and content hash (#99), deleted flag, pin (explicit), populated (Windows), newest version seen (e2ee.md §7.6) |
| `cache` | Per entry and version: where the bytes are, bytes on disk, which ranges are present, state (`partial`, `complete`, `dirty`, `uploading`), last used, verified |
| `ops` | The journal and offline queue: sequence number, kind (`upload`, `mkdir`, `rename`, `delete`, `pin`, …), entry ID, base etag, payload, state, attempts, next try, last error |
| `uploads` | Resumable upload sessions: server session ID, version ID, transport chunks sent and their hashes, file identity, and for E2EE the nonce seed and the version key wrapped under the device-local key (e2ee.md §7.1) |
| `conflicts` | Conflict copies made, for the UI |
| `node_keys` | E2EE node keys wrapped under the device-local key (§7.2) |
| `changes` | Local change sequence, used as the macOS sync anchor and for the UI's activity list (capped) |
| `settings` | Per-account settings |

- The database is the source of truth for the tree on this computer. The
  server is the source of truth for content and history.
- After an unclean shutdown, `PRAGMA quick_check` runs at start. A damaged
  database is moved aside (never deleted) and rebuilt from the server and
  the local cache (§5.10).
- "Last used" updates are batched (every 30 s) to keep writes low.

### 5.2 Content cache

- **Where the bytes are.** On Windows and macOS, the OS keeps cached content
  in its placeholders or its own storage, and the core keeps the books (what
  is local, how big, last used). On Linux and in the fallback, the core
  stores it: complete or partial files under
  `$XDG_CACHE_HOME/irondrive/<account>/objects/`, and working copies with
  local changes under `$XDG_DATA_HOME/irondrive/<account>/dirty/`. Cache
  cleaners empty `~/.cache` now and then, so nothing that exists only here
  ever lives there. An emptied cache folder only means files download again.
- **Size limit.** Default 10 GB or 10% of the disk, whichever is smaller, and
  at least 1 GB. Set in Settings. The limit covers the recently used cache.
  Pinned files are counted separately and shown next to it.
- **Eviction.** When the cache is over its limit, or free disk falls below
  the reserve (§5.11), files are evicted least recently used first until
  the cache is at 90% of its limit. A file is evicted only if it's complete,
  in sync with the server, not pinned (directly or through a folder), not
  open, and not part of a pending operation. So pinned files, files with
  changes not yet uploaded, files being uploaded and unuploaded conflict
  copies are never evicted. Evicting means dehydrating the placeholder
  (Windows), `evictItem` (macOS) or deleting our cached copy (Linux). It
  never touches the server.
- **Pinning.** Pinning a folder pins everything in it, including files added
  later. Pinned files download in the background at low priority, and new
  versions of them download as soon as the change feed reports them.
  Pinning more than fits (free disk minus the reserve) is refused with a
  message that gives the size. Unpinning returns files to the normal cache
  and doesn't free them at once. "Free up space" does that.
- **Atomic writes.** Downloads go to a temp file in the same folder, are
  verified, fsynced, renamed into place, and the folder is fsynced, before
  the database marks them complete (storage-safety rule 1, applied on the
  client). Partial files record a range only after its bytes are synced.
  After a crash, unrecorded ranges download again.
- **Verification.** For server-encrypted files, the SHA-256 of a complete
  download must equal the #99 content hash. A file read only in ranges is
  "unverified" until it's complete. A mismatch drops the cached copy,
  records an integrity event, retries once, then fails the read. For E2EE
  files every chunk is authenticated, so only verified bytes are ever
  returned.

### 5.3 Hydration (downloading on demand)

- **Ranges first.** A read waits only for the range it needs. Behind it, a
  read-ahead window (default 8 MiB, growing while reads are sequential)
  keeps streaming. Files under 16 MiB are fetched whole on first read. A
  large file read from start to end is complete afterwards. Large files
  read at random, like a video being scrubbed, stay partial and are evicted
  like anything else.
- **From the server.** Server-encrypted files use `GET
  /api/v1/files/<id>/download` with `Range`. E2EE files fetch the `IDE1`
  header once per version (at most 64 KiB, cached), check the commitment,
  then map plaintext ranges to crypto chunks (chunk `i` starts at
  `H + i·(2^s + 16)`, e2ee.md §5.3), and fetch and decrypt only those.
- **One fetch per range.** Two apps reading the same file share in-flight
  requests.
- **Priorities.** A read an app is blocked on comes first, then read-ahead,
  then pinned prefetch. Downloads run 4 at a time per account by default.
- **Progress** goes to the OS (Explorer's progress bar, Finder's progress)
  and to the tray. On Linux, a download that takes longer than 3 seconds
  shows in the tray menu.
- **Cancellation.** If the OS cancels (`CANCEL_FETCH_DATA`, a cancelled
  `NSProgress`, a FUSE interrupt), the transfer stops after the current
  chunk. Bytes already fetched stay in the cache.
- **Offline.** A read that needs the network while offline fails within 10
  seconds with the OS's "not available" error, and a notification says the
  file isn't available offline (grouped, at most one a minute). Cached and
  pinned files open normally.

### 5.4 Write-back (uploading saves)

- **When.** A file is queued for upload when the OS says it was saved
  (§4.2–§4.4). The upload starts after a short quiet period (2 s), and
  never while an app still has the file open for writing. A file kept open
  for writing for over an hour shows "Waiting for the app to close the file"
  in the tray. Files that only exist for a moment (an editor's temp file
  renamed over the original) never upload.
- **What gets uploaded.** The upload must read a stable copy. On Linux the
  core owns the working copy, so it freezes it, and a write during the
  upload starts a new working copy (a reflink where the file system has
  them). On macOS the system's contents are cloned with `clonefile`. On
  Windows, files up to 256 MiB are copied to the staging folder first.
  Larger files upload straight from the placeholder, with the file's
  identity and USN checked before and after. A change restarts the upload.
- **How.** Every upload uses the chunked upload API (#110), with transport
  chunks of the size the server announces, 4 in parallel, and retries with
  backoff. Sessions are stored in `uploads`, so an upload resumes after a
  restart or a dropped connection from the last confirmed chunk. For E2EE,
  resuming follows e2ee.md §7.1 exactly: re-encrypt from the start, compare
  each transport chunk with its recorded hash, and start over with a new
  version ID and key if anything differs.
- **`If-Match`, always.** Every upload, rename, move and delete carries the
  etag of the version this computer last saw (#99). Mismatches are §5.5.
- **New files** are created by their first upload. Folders are created
  top-down before their contents, and the new entry ID replaces the
  temporary local ID in the database in the same transaction that records
  the commit.
- **After the commit**, the database gets the new version and etag, the
  placeholder is marked in sync (Windows: with the USN check from §4.2), and
  the item's state turns to "available".

### 5.5 Conflicts

Nothing is overwritten. Ever.

- **Upload conflict.** The server answers `412` because someone else saved a
  newer version. The local edit is kept as a new entry next to the original:
  `report (conflict, <device>, 2026-12-22 14.05).docx`. For server-encrypted
  spaces the client commits it under that name (from the staged upload if
  the server keeps it, otherwise by uploading again). For E2EE spaces the
  server has already stored the upload as a conflict version, and the client
  commits it as a new entry from that blob without uploading again (e2ee.md
  §7.2, §7.3). The original name then shows the server's current version.
  Other devices see both files.
- **Remote change to a file with local edits.** The change feed never
  replaces a local edit that isn't uploaded yet. The upload will meet a
  `412` and become a conflict copy as above.
- **Remote delete of a file with local edits.** The edit is uploaded as a new
  entry in the same folder, so nothing is lost (e2ee.md §12.3.5).
- **Remote rename or move of a file with local edits.** Applied by ID (the
  content isn't affected), and the upload goes to the same entry afterwards.
- **Folder operations.** A `412` on a rename or move re-reads the entry. If
  the result is already what we wanted, it's done. Otherwise the local view
  is put back and a notice explains. A name already taken on the server
  (`409`) does the same: the local item takes a ` (2)` suffix, and the server
  name stays as it was.
- **What people see.** A conflict state icon on the copy, a notification
  ("Both versions of report.docx were kept"), and a Conflicts list in the
  tray menu with "Show in folder", "Keep this one" (moves the other to the
  IronDrive trash) and "Keep both".

### 5.6 Remote changes (#98)

- The engine follows `GET /api/v1/changes?cursor=` for the library and every
  space. It polls every 30 seconds, every 5 seconds while the app window is
  open, at once after network changes and wake from sleep, and holds a
  long-poll instead if #98 offers one.
- Changes apply by entry ID, in feed order, to the database first, then to
  the OS layer:
  - new entry: placeholder (Windows: only if its folder was listed)
  - new version: the cached copy is marked stale. Pinned files download the
    new version at once, others when next opened (Windows:
    `CfUpdatePlaceholder` with the dehydrate flag, macOS: signal the item,
    Linux: invalidate the inode and drop the copy). A stale copy with local
    edits is §5.5.
  - rename or move: move the placeholder, keep its cache
  - delete: remove the placeholder (the server's trash still has it), unless
    it has local edits (§5.5)
  - space added or access removed: a top-level folder appears or goes. If
    access is removed while edits are waiting, they're kept and offered as
    "Save to a folder…"
- Large remote deletes pause first (§5.9).
- "Cursor too old" makes the engine re-list the space by ID and compare it
  with the database. Re-listing never removes local edits.
- E2EE key changes in the feed (epochs, node keys, envelopes) update the key
  cache (e2ee.md §7.4).

### 5.7 Offline queue and replay

- Every local change is a row in `ops` before it's acknowledged to the OS.
  The queue is the journal: the same table drives normal uploads, offline
  work and recovery after a crash.
- **Order.** Operations replay in order per space, with dependencies (a
  folder before its files, a create before a rename of it). Spaces replay in
  parallel.
- **Coalescing.** Several saves of the same file become one upload of the
  newest content. A file created and deleted while offline does nothing.
  Rename chains collapse to the final name.
- **Retries.** Network errors and `5xx` retry with exponential backoff and
  jitter, up to 10 minutes apart, forever. Errors that can't fix themselves
  park the operation and show it in the tray: no permission any more, no
  quota left (`507`), file too large. Parked operations keep their local
  data and retry when something changes (quota freed, access granted) or the
  user says "Retry".
- **Nothing is dropped.** The only way an operation leaves the queue
  without reaching the server is the user choosing "Discard" for it, after a
  confirmation.

### 5.8 Renames and moves (#97)

- A local rename or move is `POST /api/v1/files/<id>/rename` with `name` and
  `parent_id` and `If-Match`. Never a delete plus an upload, so history,
  share links and IDs stay with the file.
- **Between spaces** there's no server-side move (the spaces may have
  different keys or permissions). The engine copies, then moves the source to
  the IronDrive trash only after the copy has committed. Content that isn't
  cached is downloaded for the copy, with progress in the tray. Moving more
  than 1,000 files or 5 GB between spaces asks first.
- **Out of an E2EE space** into a server-encrypted one asks first: "The
  server will be able to read the copies in Team."
- Names that can't exist locally are §5.12.

### 5.9 Deletes and mass-delete protection

- A local delete moves the item to the IronDrive trash on the server
  (`DELETE` without `permanent`, with `If-Match`). The drive never deletes
  anything permanently.
- **Large deletes pause.** Deleting more than 500 items, or more than 20% of
  a space when that's at least 50 items, within one minute, holds the server
  deletes and asks: "You deleted 1,240 files in Projects. Delete them on the
  server too?" with [Move to IronDrive trash] and [Put them back]. "Put them
  back" restores the placeholders from the server. Local edits that weren't
  uploaded before the delete stay in the OS trash, where the OS put them.
- **The same in the other direction.** When the change feed brings that many
  deletes, the engine holds them and asks before removing local copies.
  Pinned offline copies stay until the user confirms.
- **Missing is not deleted** (storage-safety rule 4). A missing sync root
  (Windows), a mount point that's gone (Linux), a missing domain (macOS), an
  empty or missing database, or a cache folder that disappears pauses the
  engine and asks. It never sends deletes because something isn't there.

### 5.10 Crash safety

- **Journal first.** Operations are durable in `ops` before the OS callback
  is acknowledged (Windows rename/delete callbacks, macOS completion
  handlers). The data itself is already on disk, written by the user's app.
- **Atomic cache writes** (§5.2), and uploads that resume (§5.4).
- **Idempotent replay.** After a crash, operations that were in flight are
  checked against the server before they're retried. E2EE uploads use
  client-chosen version IDs, so a repeated commit is recognised. For
  server-encrypted uploads, the etag and content hash show whether the
  commit landed. A rename that already happened gets a `412` and an entry
  that's already in the target state, which counts as done.
- **Startup check per OS.** Windows: walk the listed folders and read each
  placeholder's state from the directory data
  (`CfGetPlaceholderStateFromFindData`), queuing anything not in sync.
  macOS: the system re-delivers calls we didn't complete. Linux: everything
  in `dirty/` must match a row in `ops`, and an orphan becomes an upload, or
  a conflict copy if the entry moved on.
- **Database lost or damaged.** Rebuild from the server. Then every local
  file is compared with the server's content hash. A file that differs
  becomes a conflict copy upload. Nothing local is discarded.

### 5.11 Disk full and quota

- **Reserve.** The drive keeps at least 2 GB or 5% of the disk free,
  whichever is smaller. A download that would go below the reserve first
  evicts (§5.2). If that's not enough, the open fails with "Not enough disk
  space to download holiday.mp4 (needs 4.2 GB)".
- **Local writes failing** (`ENOSPC`, SQLite full) pause downloads and
  prefetch, keep uploads going (they don't need new space beyond staging,
  which is checked before each copy), and show "Disk full" in the tray. The
  engine resumes when space is back.
- **Server quota** (`507`) parks uploads (§5.7), keeps the files local and
  pinned against eviction, and says "Not uploaded: your IronDrive storage is
  full".

### 5.12 Local names and files that never upload

- **Names that can't exist locally** get a local name, and a notice says so:
  names differing only in case on case-insensitive volumes (Windows, macOS
  by default), characters or names Windows refuses (`<>:"\|?*`, `CON`,
  `NUL`, trailing dots or spaces), and over-long names or paths. Refused
  characters become `_`, and a ` (2)` suffix keeps names unique. The server
  name doesn't change (e2ee.md §12.3.4). Renaming the item locally renames
  it on the server to the new name.
- **Never uploaded:** OS metadata (`.DS_Store`, `Thumbs.db`, `desktop.ini`,
  `._*` AppleDouble files), office lock files (`~$*`, `.~lock.*#`) and our
  own temp files. They stay local and show no state. The list can be
  extended in Settings → Advanced.
- **Symlinks** aren't created on the server. A symlink made inside the drive
  is skipped with a notice.

### 5.13 Network

- Upload and download limits for the whole app (KB/s, off by default), as
  token buckets in `drive-api` shared by all accounts. A blocked app's read gets the bandwidth first,
  within the limit.
- Metered connections (Windows connection cost, macOS `isExpensive`, Linux
  NetworkManager's metered flag): only files that are opened download, and
  uploads continue. Pinned prefetch waits. A setting pauses everything on
  metered networks.
- TLS through rustls with the system's roots. A self-signed server
  certificate can be trusted once at setup, pinned by its SHA-256, with a
  clear warning. Plain `http://` is allowed only for `localhost`.

## 6. Accounts, devices and tokens (#100)

- **Sign-in** happens in the app: server address (checked with `GET
  /api/v1/capabilities`), username, password, then two-factor if it's on.
  E2EE accounts sign in with the client-derived key (e2ee.md §11.3). Single
  sign-on (#54) will go through the system browser.
- **Each computer is a device** with its own #100 token, named "IronDrive
  Desktop on <computer name>" (editable). The token is stored in the OS key
  store, never in the database or a config file.
- **Revoked elsewhere.** When the server says the token was revoked, the
  engine stops, the drive shows as signed out, and the app says "This
  computer was signed out from another device". Local edits that weren't
  uploaded are kept, and the app offers "Save unsynced changes to a folder…".
  "Remove the drive from this computer" is a separate choice.
- **Sign-out** first offers to upload what's waiting (or save it to a
  folder), then unregisters the drive (sync root, domain or mount), deletes
  the database, cache and key-store entries, and revokes this device's token
  (which also removes its E2EE slot, e2ee.md §7.5).
- **Several accounts or servers** each get their own drive, database, cache,
  token and keys (§8.6).

## 7. End-to-end encryption

### 7.1 The crate

- `irondrive-crypto` (feature `client`) from the IronDrive repository, as a
  git dependency pinned to an IronDrive release tag. All formats, key tree
  resolution, the freshness rule and request building come from it
  (e2ee.md §3.4). `drive-e2ee` only adds streaming, caching and storage.
- The crate's test vectors run in this repository's CI on every change to the
  pin.
- The Svelte dialogs the app shares with the browser (members, safety codes,
  devices, recovery, contacts, links, conflicts, e2ee.md §12.1) are copied
  from the same IronDrive tag by `scripts/sync-irondrive-ui.sh <tag>`. CI
  checks that the copied files match that tag and that it's the same tag as
  the crate's.
- A server announcing a newer `e2ee.version` or a format this app doesn't
  know makes that space read-only, with "Update the app to edit here"
  (e2ee.md §12.1).

### 7.2 Keys on this computer

- **Device seeds** (X-Wing and Ed25519) and a random **device-local key** are
  in the OS key store: Windows Credential Manager (DPAPI, user scope); the
  macOS data-protection keychain (`WhenUnlockedThisDeviceOnly`) in an access
  group shared by the app and the extension; the Linux Secret Service. On
  Linux without a Secret Service, the choice from e2ee.md §12.3.3 applies: a
  0600 file after a warning, or the password at every start.
- The device-local key wraps the node keys in the database and the upload
  sessions' version keys (e2ee.md §7.1), and is the cache key for §7.3.
- **Unlocking.** At start, the device slot opens the account root key
  without a password. Optional: "Ask for my password when IronDrive starts",
  "Lock after N minutes idle", "Lock when the computer locks". Locking wipes
  keys from memory. E2EE spaces then show as locked, cached files stay as
  they are (unless §7.3's option is on), and opening an online-only file
  asks to unlock.
- Keys live only in the host (or the macOS extension), never in the UI
  process (e2ee.md §12.3.2).

### 7.3 Where plaintext can land

| | Windows | macOS | Linux |
|---|---|---|---|
| Decrypted names | Placeholder names on NTFS, database | File Provider's storage, database | Database, or memory only with "Encrypt the cache" |
| Decrypted content | Hydrated placeholders | Materialized items | With "Encrypt the cache" (the default for E2EE spaces): none for clean files, and working copies encrypted. Without it: plaintext cache files |
| Keys | Memory; device seeds in Credential Manager | Memory; keychain | Memory; Secret Service |

- With the OS drive APIs on Windows and macOS, the OS stores the files, so
  decrypted content and names are on the disk like any other file there. The
  protection for that is disk encryption. The app checks for BitLocker or
  FileVault and recommends turning it on if it's off.
- **"Free up encrypted files when IronDrive locks"** evicts every unpinned
  cached file of E2EE spaces on lock and on sign-out. It's off by default.
- **"Encrypt the cache"** (Linux only, where the core owns the cache; on by
  default for E2EE spaces): clean E2EE files are cached as the `IDE1` ciphertext from
  the server and decrypted chunk by chunk on read. Working copies are
  encrypted with the device-local key. Names for E2EE spaces are kept in the
  database encrypted, and decrypted into memory at unlock (well under a
  second for 100,000 names). Server-encrypted spaces can turn it on too.
- **Sign-out** removes all of it (§6).

### 7.4 Names

- Names are decrypted on this computer from `enc_name` (e2ee.md §6.1) and
  shown like any other. Uniqueness checks use `name_mac` (§6.2) before a
  create or rename is sent.
- Local name fixes (§5.12) work on the decrypted name.

### 7.5 Pairing and recovery

Exactly as e2ee.md §11.2 and §12.3.9:

1. Sign in. The app gets a pending device token.
2. If the account's password slot is on, the password opens the account root
   key, and the app creates its own device slot and certificate.
3. Otherwise "Approve this computer" shows 6 digits and a QR code. Another
   device or an unlocked browser session approves (a phone can scan the
   code). "Use recovery key instead" and "Recover with a trusted contact" are
   below.
4. If the account has no recovery path yet, the app asks for one before it
   continues (e2ee.md §18): the recovery key is preselected, shown once, and
   two groups are typed back.

The app can also approve other devices (a notification with the digits),
show the safety code and QR code, check the recovery key, and turn E2EE on
for an account (e2ee.md §18), in the same steps as the browser. The app has
no camera support, so it doesn't scan QR codes (e2ee.md §12.4).

### 7.6 Mixed spaces in one drive

- Each top-level folder knows its mode. Server-encrypted spaces use the
  normal API, and nothing is decrypted locally. E2EE spaces use the ID-only
  routes and the crate (e2ee.md §7). The user doesn't have to care which is
  which. A lock decoration on E2EE spaces shows it.
- E2EE writes follow the freshness rule (e2ee.md §4.4) through the crate. A
  `409 stale_key` refreshes keys from the feed and retries once.
- Version signatures are checked (e2ee.md §7.6). "Edited by" shows as
  verified or unverified in the item's details. A version older than the
  newest one this computer saw, offered as current without a signed restore,
  makes the app warn and stop writing to that file.
- New E2EE uploads include client-made thumbnails once IronDrive's slice 9
  is in (e2ee.md §16.1).

## 8. User experience

### 8.1 First run

1. **Server.** Address, checked against `/api/v1/capabilities` (server name
   and version shown). A self-signed certificate gets the §5.13 warning.
2. **Sign in.** Username, password, two-factor. Then "Name this computer".
3. **E2EE accounts:** unlock or pair (§7.5). With no recovery path yet, set
   one up now. E2EE can be turned on later from Settings (beta while
   IronDrive marks it so).
4. **Where the drive appears.** Windows: the folder (default
   `%USERPROFILE%\IronDrive`, NTFS checked) and an optional drive letter.
   macOS: the drive's name. Linux: the mount point (default `~/IronDrive`)
   and "Add to the file manager sidebar".
5. **Cache size** (the default from §5.2, with the free space shown) and
   "Start IronDrive when I sign in" (on).
6. **Done.** The drive opens in the file manager. Disk encryption is
   checked, and a hint appears if it's off.

### 8.2 Status icons

| State | Meaning | Windows | macOS | Linux |
|---|---|---|---|---|
| Online only | Not on this computer | Cloud | Cloud | `online` |
| Downloading | Being fetched | Sync arrows, progress | Progress | `partial`, tray |
| Available | Cached, can be freed | Green outline tick | No badge | `local` |
| Always available | Pinned | Solid green tick | Keep Downloaded, or decoration | `pinned` |
| Syncing | Local change not on the server yet | Sync arrows | Uploading | `syncing` |
| Conflict | A conflict copy | Custom state | Decoration | `conflict` |
| Error | Can't upload (quota, permission, name) | Custom state | Decoration | `error` |
| Locked | E2EE space locked | Custom state on the folder | Decoration | folder not readable |

On Linux the right column is `user.irondrive.state`. File manager emblems
come with the optional extensions (§4.4).

### 8.3 Tray and menu bar

- The icon shows: up to date, syncing, offline, paused, needs attention
  (conflict, parked operation, held delete), locked.
- The menu has:
  - a status line ("Up to date", "Uploading 3 files, 12 MB left", "Offline:
    4 changes waiting")
  - Open IronDrive, and recent activity (the last 10 items)
  - Conflicts, held deletes and failed uploads, each with its action
  - Pending device approvals
  - Pause for 1 hour, until tomorrow, or until resumed
  - Settings, Open in browser, Quit
- With several accounts, a submenu per account and a combined icon.

### 8.4 Notifications

Grouped and rate-limited. They cover: a conflict copy was made; a file isn't
available offline; an upload is parked (quota, permission); deletes are held;
this computer was signed out; a new sign-in to approve; security notices
(new device, contact request, removed device, e2ee.md §12.3.10); low disk
space; an update is ready. Each one opens the matching place in the app.

### 8.5 Settings

- **Accounts:** add, remove, sign out, this computer's name, open the device
  list.
- **Drive:** location, drive letter or mount point, cache size with current
  use and "Free up space now", pinned items (list, unpin), files that never
  upload.
- **Network:** upload and download limits, metered networks, parallel
  transfers.
- **Security:** E2EE status, lock options, "Encrypt the cache" (Linux),
  "Free up encrypted files when IronDrive locks", recovery key check, safety
  code, disk encryption status.
- **General:** start at sign-in, notifications.
- **Updates:** automatic updates, "Get pre-release versions".
- **Advanced:** open the log folder, save diagnostics (names and paths are
  replaced by IDs unless the user ticks "Include file names"), rebuild the
  local index.

### 8.6 Several accounts and servers

- Each account is its own drive: its own sync root on Windows ("IronDrive –
  Work"), its own domain on macOS, its own mount point on Linux
  (`~/IronDrive-Work`). Each has its own database, cache limit, token and
  keys.
- The host runs one engine per account, and they share the bandwidth limits.

## 9. Updates, signing and packaging

### 9.1 Updates

The same setup as our other Tauri desktop client:

- `tauri-plugin-updater` with minisign-signed bundles. The signing key lives
  only in CI secrets, and the public key is in `tauri.conf.json`.
- Stable updates come from `releases/latest/download/latest.json`.
  "Get pre-release versions" switches to the `update-channel-prerelease`
  release, whose `latest.json` every release replaces, stable or not.
  `latest.json` has one entry per kind of install (`linux-x86_64-deb`,
  `-rpm`, `-appimage`, Windows, macOS), so each install only updates to its
  own kind of file.
- The update manifest never comes from the IronDrive server, so a server
  can't push desktop code (e2ee.md §12.3.8). The updater only accepts newer
  versions.
- **Applying an update with a drive in use.** Windows and macOS replace the
  app and restart the host when no transfer is running and the queue is
  empty or parked. The restart takes a few seconds, during which online-only
  files can't open. Linux has to unmount, which fails while apps have files
  open in the drive, so the update waits for that and the tray offers
  "Restart to update". `.deb` and `.rpm` installs go through `pkexec` after
  the user chooses to, as with our other client.

### 9.2 Packages

| OS | Packages | Notes |
|---|---|---|
| Windows | NSIS installer, per user (no admin needed); `.msi` for stable releases | WiX rejects `-rc` versions, so pre-releases are NSIS only. The uninstaller unregisters the sync root |
| macOS | Notarized `.dmg` with a universal app, extension included | Needs §9.3 |
| Linux | `.deb`, `.rpm` (both depend on `fuse3`), AppImage, built on Ubuntu 22.04 | Arch PKGBUILD in `packaging/arch/`. A systemd user unit ships with the packages |

Releases carry `SHA256SUMS`. GitHub-hosted runners are free for public
repositories, macOS included, so macOS builds don't cost Actions minutes
here.

### 9.3 Code signing

- **Windows.** Cloud Files works without signing, but an unsigned installer
  gets SmartScreen's "Windows protected your PC" warning, and unsigned
  drive-like programs draw more antivirus false positives. Options:
  SignPath's free signing for open-source projects (application and review
  needed), Azure Artifact Signing (a monthly fee, with rules on who can sign
  up), or a classic OV certificate (yearly fee, key on a hardware token or
  cloud HSM). Unsigned until one is in place, with the same install note
  as today.
- **macOS.** A Developer ID (Apple Developer Program, yearly fee) is required
  for the File Provider drive to work at all: the extension's entitlements,
  signing and notarization depend on it. Without it, macOS can only get the
  fallback folder mode (§4.5), and Gatekeeper warns on first launch.
- **Linux.** Packages and the AppImage are minisign-signed for the updater,
  and `SHA256SUMS` is listed in the release.

## 10. Testing

### 10.1 Core, headless

- The core's tests run against the fake `Platform` (§4.1). Unit tests cover
  the queue, coalescing, eviction rules, local names and conflict naming.
- **Against a real server.** A CI job starts the IronDrive container image of
  the pinned release, creates users and spaces through the API, and runs
  `irondrive-drive` headless with the fake platform and, on Linux, a real
  FUSE mount. Scenarios cover: browse 100,000 entries, open, range read,
  save, rename, move between spaces, delete, pin, evict, two devices, offline
  and back.
- **Model tests.** Random sequences of operations on two clients and the
  server (edits, renames, deletes, going offline, crashes), then both
  clients converge, and we check:
  - every local edit exists on the server, as a version or a conflict copy
  - no file was ever served with content that doesn't match its version
  - nothing was deleted on the server that wasn't deleted by a user
  - pinned and changed files were never evicted

### 10.2 Fault injection

- **Network.** A small proxy in the test harness drops connections after N
  bytes, stalls, resets mid-upload and mid-download, and returns `5xx` and
  `507`. Uploads must resume, and downloads must never leave a complete-looking
  file with wrong bytes.
- **Crashes.** `fail` points at every step that matters: after the journal
  write, between upload and commit, mid cache write, mid rename, between
  commit and the database update. A loop kills the host (`SIGKILL`) at random
  points and restarts it, then checks the invariants above.
- **Disk full.** The cache and data folders on a small tmpfs, and SQLite
  under a size limit.
- **Conflicts.** Concurrent edits on two clients; offline edits on both;
  remote delete against a local edit; rename against an edit; mass deletes
  on each side; the clock jumping.
- **Missing things.** Unmount the mount point, delete the cache folder, move
  the database away. The engine must pause and never send a delete.

### 10.3 Per OS

- **Linux:** FUSE tests on the Ubuntu runner with `/dev/fuse`: `cp`, `mv`,
  `rsync`, editor save patterns (temp file and rename, lock files), `mmap`
  reads, concurrent readers, read-only spaces.
- **Windows:** Cloud Files tests on the Windows runner: register a sync root
  in a temp folder, list, hydrate, pin and unpin through the attributes,
  save, the USN race, rename and delete callbacks. Whether the runner image
  allows sync root registration is checked first in slice 4. If not, these
  run on a self-hosted Windows VM before each release.
- **macOS:** the core and the Swift shim's translation are tested in CI.
  Finder itself can't be driven reliably in CI, so a manual checklist runs
  before each release: open, save from a few common apps, pin, evict,
  conflict, offline.
- **Manual matrix per release:** Windows 10 and 11, the supported macOS
  versions, GNOME and KDE. Office and LibreOffice saves, an image editor's
  safe save, seeking in a large video, a 50 GB file.

### 10.4 E2EE across clients

- The crate's vectors run in this repository's CI, in the native build.
- **Cross-client job** (e2ee.md §12.4): a server of the pinned release with
  E2EE enabled. The desktop host uploads, renames, makes a conflict, shares
  and creates a link in an E2EE space. The browser app (IronDrive's `web/`,
  in headless Chromium through Playwright) checks every result. Then the
  same the other way round. Random files around chunk boundaries (0, 1,
  2^s−1, 2^s, 2^s+1 bytes).
- Range reads: random plaintext ranges of E2EE files must equal the
  plaintext, and every corrupted chunk must fail the read instead of
  returning bytes.
- The updater refuses an unsigned or older bundle.

## 11. What the drive needs from the server

| Issue | Needed for | Details we rely on |
|---|---|---|
| #97 stable IDs | Everything | ID routes for spaces as well as the personal library (the library's are in) |
| #99 fingerprints, `If-Match` | Conflicts, verification | Etag and content hash in every listing and info response, and in change-feed items. `If-Match` on chunked upload completion, rename, move and delete. On `412` at completion, the staged upload kept for a while (as E2EE does for `name_taken`, e2ee.md §7.1) so a conflict copy doesn't upload twice |
| #98 change feed | Remote changes | Items with etag, size, mtime and hash, so no extra request per change. Spaces added and removed in the feed. A distinct "cursor too old" error. A long-poll option would cut polling |
| #100 device tokens | Sign-in, revocation | A login flow for apps that returns a token (pending for E2EE pairing), a distinct error code when a token was revoked, last-used time |
| `GET /api/v1/capabilities` (e2ee.md §17) | Feature checks | Announces the feed, fingerprints, devices and `e2ee` |
| E2EE slices 1, 2, 4 (e2ee.md §19) | E2EE in the drive | The crate in a tagged release, accounts and devices, the file format and E2EE uploads and downloads. Slice 3 (browser) for the cross-client job, 5–7 for sharing features |

We'll raise these points on the issues as each one is designed.

## 12. Implementation slices

Each slice is one or a few reviewable PRs into `dev`, each with its own
tests and green CI. The repository starts at 0.x. Merges with
`semver-minor` cut a pre-release, and `dev` → `main` cuts the stable 0.y.0.

| # | Slice | Contents | Needs first | Label |
|---|---|---|---|---|
| 0 | Design and release conventions | This document, `.github/RELEASING.md`, PR template, labels | — | none |
| 1 | App skeleton and releases | Tauri 2 app with tray and an About window. Workflows from our other desktop client (CI, auto-tag, release, release notes, security-only Dependabot). Signed updater with both channels. Linux packages and the Windows NSIS installer | — | `semver-minor` (0.1.0) |
| 2 | Core engine, headless | `drive-core`, `drive-api`, `drive-host`: database, change feed, hydration into the fake platform, write-back with `If-Match`, conflict copies, queue and replay, mass-delete hold, journal and crash recovery. CI job against a real server, fault injection | #97, #99, #98, #100 merged and in an IronDrive release | none (not user-visible yet) |
| 3 | Linux drive | (a) FUSE mount, browsing, range reads, cache and eviction, pinning by xattr and CLI. (b) Saves, conflicts, offline queue, mass-delete prompt in the UI. (c) First run, sign-in with a device token, tray, notifications, settings (cache, pins, bandwidth, start at sign-in) | Slice 2 | `semver-minor` per PR (0.2.0) |
| 4 | Windows drive | Cloud Files: sync root, placeholders, progressive hydration, Explorer pin states, close detection, USN-safe in-sync state, custom states, read-only spaces, uninstall cleanup, optional drive letter | Slice 3 | `semver-minor` |
| 5 | E2EE in the drive | Key store, device-local key, pairing (digits and QR), recovery setup, lock and unlock, E2EE spaces (ID-only routes, `IDE1` streams with ranges, names, freshness, conflict versions, signatures), "Encrypt the cache" on Linux, the cross-client job | IronDrive E2EE slices 1, 2 and 4 in a tagged release (3 for the browser side of the job) | `semver-minor` |
| 6 | macOS drive | Xcode extension project, `drive-ffi`, a domain per account, enumerators, partial fetches, saves, decorations, Finder actions, signing and notarization in the release workflow, `.dmg` | Slice 3, and an Apple developer account | `semver-minor` |
| 7 | Sharing and account features | Members and groups, safety codes, share links, trusted contacts, device approvals, "Check my backup", conversion and "Re-encrypt everything" in the background | IronDrive E2EE slices 5–7 (10 for conversion) | `semver-minor` per PR |
| 8 | More accounts and polish | Several accounts and servers, Linux file manager emblems, metered networks, thumbnails on upload, the Windows 11 status flyout | Thumbnails: IronDrive E2EE slice 9 | `semver-minor` per PR |
| 9 | Fallback folder mode | §4.5, only if one of its cases matters | — | `semver-minor` |
| 10 | 1.0 | After the outside security review (with the desktop app included, e2ee.md §19.1) and some weeks on all three systems without a data-loss bug | IronDrive E2EE slice 12 | `semver-major` (0.x → 1.0.0) |

Bug fixes between slices are `semver-patch`. Refactors are separate PRs
with no behaviour change and no release label.

## 13. Open questions

1. **Code signing.** Windows signing and the Apple developer account both
   cost money. The macOS drive can't ship without the Apple account.
   Windows works unsigned with a SmartScreen warning. Suggested: apply for
   free open-source signing for Windows, and get the Apple account when the
   macOS slice starts.
2. **Which OS first.** Suggested: Linux (free CI, no signing, the whole
   stack is ours to test), then Windows, then macOS.
3. **Plaintext on disk for E2EE on Windows and macOS.** The OS drive APIs
   store files on the normal disk, so decrypted E2EE files that are cached
   or pinned sit there like any other file. Suggested: accept it, rely on
   disk encryption with a check and a hint, and offer "Free up encrypted
   files when IronDrive locks". The alternative, a FUSE-style driver on
   Windows and macOS, loses Explorer and Finder integration and needs extra
   installs.
4. **Windows: folder or drive letter.** Suggested: a folder in Explorer's
   sidebar by default, like other cloud drives, with an optional letter if
   it tests well.
5. **Default cache size.** Suggested: 10 GB or 10% of the disk, whichever is
   smaller.
6. **Quit stops the drive** on Windows and Linux (with a warning if changes
   are waiting). Suggested: yes. macOS keeps the drive running, as the
   system expects.
7. **Minimum versions.** Suggested: Windows 10 1809, macOS 13, Linux with
   fuse3. Arm64 for Windows and Linux after the first stable release.
8. **The fallback folder mode.** Suggested: don't build it until a real case
   needs it.
