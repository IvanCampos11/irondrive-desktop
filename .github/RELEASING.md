# Releasing IronDrive Desktop

Releases are automatic. You pick the version bump with a PR label and write
the release notes in the PR description, and CI does the rest.

## The flow

```
feature PR ──merge──▶ dev ──▶ v0.2.0-rc.1   pre-release
feature PR ──merge──▶ dev ──▶ v0.2.0-rc.2
dev ──────── merge ─▶ main ─▶ v0.2.0        stable release
```

The first `semver-minor` merge into `dev` cuts `v0.1.0-rc.1`.

1. **Branch from `dev` and open a PR into `dev`** with one version label:
   `semver-major`, `semver-minor` or `semver-patch`. No label means merging
   won't cut a release (fine for chores, CI and docs).
2. **Fill in "Release notes"** in the PR description. The *PR release notes*
   check previews how the entry will look.
3. **Merge.** A pre-release tag `vX.Y.Z-rc.N` is created, and the Release
   workflow builds the installers and a GitHub pre-release.
4. **When dev is ready, open a PR from `dev` into `main`** (no label needed)
   and merge it. The pending version is released as stable `vX.Y.Z`. That
   PR's "Release notes" become the release's introduction.

Hotfix: a PR straight into `main` with `semver-patch` releases `vX.Y.(Z+1)`.
Merge `main` back into `dev` afterwards.

The app stays on 0.x until the drive has run on all three systems without a
data-loss bug and the security review covers it. 1.0.0 is then a
`semver-major` PR.

## Labels that shape the notes

| Label | Effect |
| --- | --- |
| `highlight` | Shown in full under **Highlights** at the top. |
| `breaking` / major | **Breaking changes** |
| `feature`, `enhancement` / minor | **New** |
| `bug`, `fix` / patch | **Fixes** |
| `security`, `performance`, `documentation` | Their own sections |
| `chore`, `dependencies`, `refactor`, `test`, `ci`, `build` | Folded into **Maintenance** |
| `skip-changelog` | Left out |

Anything in a PR's **Upgrade notes** section is collected under
**Before you upgrade** at the top of the release.

## What each release publishes

A GitHub release with generated notes, `SHA256SUMS` and:

- **Linux** (built on Ubuntu 22.04 for wide glibc compatibility): `.deb` and
  `.rpm` (both depend on `fuse3`) and an `.AppImage`, all signed for the
  updater.
- **Windows:** an NSIS installer (`*-setup.exe`). A failed Windows build
  doesn't block the release. No `.msi` for now: WiX rejects pre-release
  versions like `-rc.1`.
- **macOS:** a notarized `.dmg`, once the File Provider drive is in and
  the app can be signed (`docs/design.md` §9.3).

`latest.json` lists one entry per kind of install, so each install only
updates to its own kind of file. Stable installs read
`releases/latest/download/latest.json`. Installs that opted into
pre-releases read the `update-channel-prerelease` release, whose
`latest.json` every release replaces.

The app's version comes from the tag: release builds stamp it into
`package.json`, `src-tauri/tauri.conf.json` and the Cargo manifests first.
The committed versions are only used for local builds.

## How it's wired

- `auto-tag-release.yml` runs on every push to `dev`/`main`, finds the merged
  PR, works out the next tag, pushes it and starts `release.yml`.
- CI builds the packages on every PR (unsigned), installs the `.deb` and
  starts it; the screenshot is in the `smoke-test` artifact.
- The updater signing key and its password are the repository secrets
  `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`; the
  public key is in `src-tauri/tauri.conf.json`. Keep an offline copy of the
  private key: installed copies only accept updates signed with it.
- Dependabot only opens **security** PRs (Rust and npm), labelled `security`
  and `semver-patch`.
- The `irondrive-crypto` pin and the copied IronDrive UI files move together,
  in one PR per IronDrive release (`docs/design.md` §7.1).
