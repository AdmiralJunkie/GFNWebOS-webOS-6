# Versioning and releases

[← Back to the README](../README.md)

## Versions

GFNwebOS follows [Semantic Versioning](https://semver.org/): `MAJOR.MINOR.PATCH`.

- **PATCH** (1.0.**1**): fixes only.
- **MINOR** (1.**1**.0): new features that keep everything working as before.
- **MAJOR** (**2**.0.0): changes that break something users rely on, such as saved settings or
  accounts that have to be redone.

webOS takes exactly three numbers as a package version, so there are no `-beta` suffixes.

The version is written in three places, which `scripts/bump-version.sh` keeps together:

- `pkg/appinfo.json`: the package's version, and the one the app shows in Settings and compares with
  GitHub's releases;
- `Cargo.toml` (`[workspace.package]`): the crates' version;
- `Cargo.lock`: the same, for each crate.

## Branches

All work lands on `main`. Every push to `main` runs the tests in CI.

## Making a release

1. **Write the notes.** In [CHANGELOG.md](../CHANGELOG.md), move what is under `## [Unreleased]`
   into a new section `## [X.Y.Z] - YYYY-MM-DD`, written twice: under `### English` (`#### Added`,
   `#### Changed`, `#### Fixed`) and under `### Español` (`#### Novedades`, `#### Cambios`,
   `#### Correcciones`). That section becomes the release notes on GitHub **and in the app's "New
   version" window on the TV**, so keep the lines short. Add the comparison link at the bottom.
2. **Set the version:**

   ```sh
   scripts/bump-version.sh X.Y.Z
   ```

3. **Commit and push** to `main`, or to a branch named `release-X.Y.Z` if `main` has moved on to a
   later version:

   ```sh
   git commit -am "Release X.Y.Z"
   git push origin main
   ```

   **Then press the button:** Actions → **Release** → **Run workflow**, on `main`, with the version. It
   checks the version, the notes in both languages and that the number is newer than the last tag, makes
   the tag `vX.Y.Z` and starts CI on it ([`release.yml`](../.github/workflows/release.yml)). Nothing is
   released if a check fails. A run that stopped after making the tag can be started again.

   Or tag it by hand, which starts CI the same way:

   ```sh
   git tag -a vX.Y.Z -m "GFNwebOS X.Y.Z"
   git push origin vX.Y.Z
   ```

4. **CI does the rest** ([`.github/workflows/ci.yml`](../.github/workflows/ci.yml)):
   - checks that the tag matches `pkg/appinfo.json` and that CHANGELOG.md has its section;
   - runs the tests;
   - builds `io.github.gfnwebos_X.Y.Z_arm.ipk` in the toolchain image;
   - publishes the GitHub release `vX.Y.Z` with the `.ipk`, `SHA256SUMS` and the notes, marked as
     the latest;
   - starts [`homebrew.yml`](../.github/workflows/homebrew.yml), which rebuilds the Homebrew Channel
     repository on GitHub Pages for that release (see below).

   It takes about 15 to 30 minutes the first time (the toolchain image is built once) and less
   afterwards. Follow it in the repository's **Actions** tab.

5. **Check it.** Within half a day, or at the next start, the app on the TV shows an arrow in the
   library header, and offers to install it from its window, with the notes in the app's language. To
   try that window before a release, build the app with a lower version than the latest one and
   install it: it will offer the real release.

## The Homebrew Channel repository

The Homebrew Channel can install from extra repositories besides webosbrew's. This one is served on
GitHub Pages at `https://admiraljunkie.github.io/GFNWebOS-webOS-6/apps.json` and holds a single
package. [`scripts/homebrew-repo.py`](../scripts/homebrew-repo.py) writes it from the latest release's
`.ipk`: `apps.json` (the index, with the manifest inline), `io.github.gfnwebos.manifest.json`, the
icon and a description page. The `.ipk` itself stays on the GitHub release; the manifest names its
URL and SHA-256, and the channel refuses a download whose hash differs.

The JSON is served from Pages and not attached to the release because the channel's interface
fetches it from the page, and GitHub's release downloads send no CORS header while Pages does.

- **One-time setup:** Settings → Pages → Build and deployment → Source: **GitHub Actions**. Actions must
  be enabled on the fork.
- **After each release** CI starts the workflow on `main` (the `github-pages` environment deploys from
  the default branch only). It can also be run by hand: Actions → **Homebrew Channel repository** →
  **Run workflow**.
- **Never replace a release's `.ipk` without running the workflow again**: the manifest would keep the
  old hash and every install from the channel would fail.

## Why CI builds the .ipk

The package is built from the tagged commit in a clean, pinned environment (the same NDK and Rust
nightly every time), with the tests passed, and the release lists its SHA-256. A package built by hand on a workstation could carry local changes or a different toolchain,
and nobody could tell which commit it came from.

## If something goes wrong

- **The tag doesn't match `pkg/appinfo.json`**: CI stops before building. Delete the tag
  (`git tag -d vX.Y.Z && git push origin :refs/tags/vX.Y.Z`), run `scripts/bump-version.sh`, commit and
  tag again.
- **A build or test failed**: fix it on `main`, move the tag to the new commit the same way, and push
  it again.
- **A bad release is out**: don't reuse its number, since TVs may have installed it. Fix it and
  release the next PATCH version.
