# Building GFNwebOS

[← Back to the README](../README.md)

- [What gets built](#what-gets-built)
- [Requirements](#requirements)
- [Building the .ipk](#building-the-ipk)
- [Building in Docker](#building-in-docker)
- [Desktop simulator](#desktop-simulator)
- [Tests](#tests)
- [Continuous integration](#continuous-integration)
- [Installing on a TV](#installing-on-a-tv)
- [Developer tools on the TV](#developer-tools-on-the-tv)

## What gets built

`scripts/build-ipk.sh` builds two programs for the TV's 32-bit ARM userland and packages them as
`build/io.github.gfnwebos_<version>_arm.ipk`:

| Program | What it is |
| --- | --- |
| `gfn-app` | The app: UI, input, playback |
| `opennow-core` | OpenNOW's GeForce NOW core, built from [`vendor/OpenNOW`](../vendor/OpenNOW/README.md) |

`GFN_WITH_PROBE=1 scripts/build-ipk.sh` adds a third, `gfn-probe`: a developer tool that tests the TV's
decoder without GeForce NOW. Published packages leave it out.

The build stops if any binary contains ARMv6 barrier instructions, which crash on the TV. The
compiler wrappers in `scripts/` keep them out, so this only trips when something bypasses them.

## Requirements

Linux (x86_64) and macOS both work as build hosts. On Windows, use WSL 2 with Ubuntu.

- **Rust** through rustup, with a nightly toolchain and its standard-library source. The TV build
  compiles std itself (`-Zbuild-std`):

  ```sh
  rustup toolchain install nightly --component rust-src
  ```

- **The webosbrew NDK**: the `arm-webos-linux-gnueabi_sdk-buildroot` toolchain from
  [openlgtv/buildroot-nc4 releases](https://github.com/openlgtv/buildroot-nc4/releases).
  - Use one with GCC 12. On Linux x86_64 that is
    [`webos-b17b4cc`](https://github.com/openlgtv/buildroot-nc4/releases/tag/webos-b17b4cc), the one
    CI uses. Releases from `webos-36b9236` on ship GCC 14 or newer, and the TLS library then fails to
    build.
  - Unpack it to `~/webos-ndk/arm-webos-linux-gnueabi_sdk-buildroot`, or set `WEBOS_SDK` to where
    you put it.
  - Run its `relocate-sdk.sh` once after unpacking.
- **Other tools:** CMake, Clang (for the TLS library's build) and Python 3.

## Building the .ipk

```sh
git clone https://github.com/Maurxp/GFNwebOS.git
cd GFNwebOS
scripts/build-ipk.sh
```

The package's version is the one in `pkg/appinfo.json`; the app also shows the commit and its date
in Settings.

## Building in Docker

`docker/Dockerfile` has everything above preinstalled: the NDK, the pinned nightly Rust and the
simulator's libraries. It is the environment CI uses. It is x86_64 only, because the GCC 12 NDK has
no aarch64 build.

```sh
docker build --platform linux/amd64 -t gfnwebos-build docker
docker run --rm -v "$PWD:/src" -w /src gfnwebos-build scripts/build-ipk.sh
docker run --rm -v "$PWD:/src" -w /src gfnwebos-build cargo test --workspace --features gfn-app/sim
```

On an Apple Silicon Mac this runs under x86_64 emulation and is slow, so the native tools are the
better choice there.

## Desktop simulator

The simulator runs the same UI on Linux or macOS. It signs in with your real account and can
stream:
- on macOS it decodes with VideoToolbox (H.264 and H.265);
- elsewhere it uses OpenH264 (H.264 only).

It needs SDL2, found through `sdl2-config` (`apt install libsdl2-dev`, or `brew install sdl2`).

```sh
cargo run -p gfn-app --features sim
```

`--preview <screen>` shows a screen with sample data, without signing in:

| Screen | Shows |
| --- | --- |
| `signin`, `provider` | Signing in, choosing a provider |
| `library`, `genres` | The library, with the genre menu open |
| `detail`, `viewer` | A game's details, the screenshot viewer |
| `accounts`, `signout` | "Who's playing?", signing out |
| `settings`, `controllers` | Settings, Bluetooth pairing |
| `launching`, `queue`, `conflict` | Starting a game, the queue, a session already running |
| `menu`, `mouse`, `keyboard`, `stats` | The in-game menu, mouse mode, keyboard, stats overlay |
| `update`, `notes` | The library with a new version out, its notes |
| `installing`, `failed-update` | An update downloading, and one that failed |
| `manual-update` | The notes on a TV that doesn't let the app install updates |
| `error`, `library-failed` | An error, a library that didn't load |

Options:

- `--language en|es` picks the interface's language.
- `--buttons xbox|playstation|remote` picks which buttons the hints at the foot of the screens show
  (`auto`, the default, follows what was used last).
- `--window WxH` sets the window size (1280x720 by default). The window draws at the display's full
  pixel density, so on a Retina screen it draws 2560x1440 pixels.
- `--screenshot FILE.png` saves a screenshot and quits; with it the window may be bigger than your
  screen. `1920x1080` is exactly what the TV draws. `--screenshot-after SECONDS` sets how long it
  waits first (10 s by default).

```sh
gfn-app --preview library --language es --window 1920x1080 --screenshot library.png
```

The library and detail previews show box art and screenshots when they are found in
`.preview-art/<game>/` (`game_box_art.jpg`, `marquee_hero_image.jpg`,
`screenshots_NN.jpg`), which is not committed; without them the tiles show the games' titles.

## Tests

```sh
python3 scripts/test_mkipk.py
cargo test --workspace --features gfn-app/sim
cargo test --manifest-path vendor/OpenNOW/native/opennow-core/Cargo.toml --target-dir target/opennow-core-host
cargo test --manifest-path vendor/OpenNOW/native/opennow-streamer/Cargo.toml --target-dir target/opennow-streamer-host
```

The first line checks the `.ipk`'s format, the second is the app's own tests, and the other two are the
core's and the streaming engine's.

## Continuous integration

[`.github/workflows/ci.yml`](../.github/workflows/ci.yml) runs in the Docker image above.

- **Every push to `main` and every pull request:** the tests of the package, the app, the core and the
  streaming engine.
- **A `vX.Y.Z` tag:** also builds the `.ipk` and publishes a GitHub release with it, its SHA-256
  and that version's notes from [CHANGELOG.md](../CHANGELOG.md). See [RELEASING.md](RELEASING.md).
- **The image** is published to the GitHub Container Registry, tagged by a hash of the Dockerfile.
  It is rebuilt only when the Dockerfile changes, for example to bump the NDK or the nightly.

## Installing on a TV

The app installs like any other Developer Mode app.

1. **Turn on Developer Mode.** webosbrew's [Developer Mode guide](https://www.webosbrew.org/devmode/)
   covers this in detail. In short:
   - Install LG's *Developer Mode* app from the LG Content Store.
   - Sign in with an LG developer account (free at [webostv.developer.lge.com](https://webostv.developer.lge.com)).
   - Turn on *Dev Mode Status* and restart the TV.
   - The Developer Mode session expires unless you extend it in the app, and apps installed this
     way are removed when it runs out.
2. **Get the TV's ssh key.**
   - In the Developer Mode app, turn on *Key Server*.
   - Download the key and save it as `~/.ssh/lgtv_webos`:

     ```sh
     curl -o ~/.ssh/lgtv_webos http://<tv-ip>:9991/webos_rsa
     chmod 600 ~/.ssh/lgtv_webos
     ```

   - The key is protected by the passphrase shown in the Developer Mode app. Add it to your ssh
     agent (`ssh-add ~/.ssh/lgtv_webos`), or you'll be asked for it on each connection.
3. **Install, and optionally launch:**

   ```sh
   GFN_TV=<tv-ip> scripts/tv-install.sh --launch
   ```

   For a downloaded release, put its `.ipk` in `build/` first; the script installs the one whose
   version matches `pkg/appinfo.json`. `GFN_TV_KEY` points it at a key stored somewhere else.

   The script copies the `.ipk` over the TV's developer ssh (port 9922, user `prisoner`), installs
   it through the TV's app installer and prints the result; with `--launch` it closes any running
   copy and starts the new one.

If you already use LG's webOS CLI, `ares-install build/io.github.gfnwebos_<version>_arm.ipk` works
too.

2019 TVs with a Realtek board (k5lp, k3lp) also need root; see
[TECHNICAL-NOTES.md](TECHNICAL-NOTES.md#2019-tvs-with-a-realtek-board-k5lp-k3lp).

## Developer tools on the TV

- `gfn-probe play-file <clip.h264|clip.h265>` (in a package built with `GFN_WITH_PROBE=1`) plays a
  file through the same Starfish path as the app, without GeForce NOW, and reports how long frames take
  to show (`--fps`, `--size`, `--loops`, `--adaptive`, `--header-at`; every option is described at the top of
  `crates/gfn-probe/src/main.rs`).
- Create `/tmp/io.github.gfnwebos.record` on the TV before starting a game to keep the frames around
  a picture stop in `/tmp/io.github.gfnwebos.stopped`.
