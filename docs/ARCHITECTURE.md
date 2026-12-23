# Architecture

[← Back to the README](../README.md)

GFNwebOS is a Rust workspace plus a few C files that talk to LG's firmware. The GeForce NOW protocol
itself comes from [OpenNOW](https://github.com/OpenCloudGaming/OpenNOW).

```
            ┌──────────────────────────── gfn-app (the app) ───────────────────────────┐
            │  UI (ui/)  ·  accounts  ·  settings  ·  language  ·  release check       │
            └──────┬──────────────────┬──────────────────┬──────────────────┬──────────┘
                   │ JSON over stdio  │ NVST engine      │ SDL2             │ luna bus
                   ▼                  ▼                  ▼                  ▼
          opennow-core (child)   opennow-streamer   gfn-sdl · gfn-input   gfn-luna
          sign-in, library,      transport, audio,  window, remote,       Bluetooth, Wi-Fi,
          sessions, queue        input              pads, mouse mode      screensaver, keyboard
                                      │
                                      ▼ access units, Opus packets
                                  gfn-sink ──► gfn-starfish ──► native/starfish.c ──► TV decoder
                                      └──────► NDL (all codecs on webOS 5+, H.264 before)
```

## Crates

| Crate | What it does |
| --- | --- |
| `gfn-app` | The app: the UI and its screens (`ui/`), accounts, settings, the interface language (`lang.rs`), the release check and the updates (`release.rs`, `install.rs`), Bluetooth pairing, the sandbox repair for Realtek TVs, and wiring the streaming engine to the TV |
| `gfn-core-client` | Talks to `opennow-core`, the child process that owns NVIDIA sign-in, sessions and the catalog, over newline-delimited JSON |
| `gfn-sink` | The streaming engine's media backend: queues video access units and Opus audio, and feeds Starfish, NDL or the simulator's software decoder |
| `gfn-starfish` | Live video through LG's Starfish media pipeline: the load payload, the even frame timing (`pacing.rs`) and decoder recovery |
| `gfn-input` | Turns SDL input (remote, Magic Remote, keyboard, controllers) into the engine's input; mouse mode (`mouse.rs`) |
| `gfn-sdl` | The part of SDL2 the app uses, declared by hand for LG's SDL 2.0 fork |
| `gfn-luna` | The luna bus to webOS system services, which the app uses for Bluetooth, the screensaver and the on-screen keyboard; keeps the Wi-Fi on its channel during a stream (`wifi.rs`) |
| `gfn-probe` | A developer tool that plays clips through Starfish without GeForce NOW and measures it |

`native/` holds the C side: `starfish.c`/`starfish.h` and `compat/getauxval.c` from
[PlxNative](https://github.com/GLinnik21/plx-native), plus `luna.c` (the luna bus) and `elog.c`.

## OpenNOW

`vendor/OpenNOW` holds the parts of [OpenNOW](https://github.com/OpenCloudGaming/OpenNOW) the app is
built on. They are ordinary files of this repository, so a build needs no other project's:

- `opennow-core`: account sign-in, the library, sessions, the queue and settings, spoken to over
  OpenNOW's JSON protocol;
- the NVST streaming engine (`opennow-streamer`): transport, audio and input.

They come from [duffpl/OpenNOW](https://github.com/duffpl/OpenNOW), branch `webos`, which added a webOS
build of the core and an embeddable media platform for the streaming engine. The desktop platforms
were left out. [vendor/OpenNOW/README.md](../vendor/OpenNOW/README.md) says which commit it was and how
to take a later change from OpenNOW.

GFNwebOS's own changes to them:

| Change | Where |
| --- | --- |
| Covers and screenshots kept on the TV stop at 64 MB, instead of 512 MB | `opennow-core/src/artwork_cache.rs` |
| The catalog is asked for genres and descriptions in the interface's language (`es_419` for Spanish) | `opennow-core/src/gfn/catalog.rs`, `language.rs` |
| The services only a desktop app uses are gone: push notifications, the updater, Discord, telemetry and feedback, recordings, queue statistics, the supporters list and the release tools | `opennow-core/src/main.rs` |
| A network failure while looking up the provider's servers is not remembered for 30 seconds, so trying again works as soon as the network is back | `opennow-core/src/server_vpc_cache.rs` |
| The picture is found after GFN's frame header by the header's length, not by the first start code | `opennow-streamer-transport/src/nvst.rs` |
| The server is told not to lower the resolution on its own (from BelkaDev) | `opennow-streamer-core/src/nvst_rtsp.rs` |
| At most 4 reference frames are asked for, which the k5lp decoder needs | `opennow-streamer-core/src/nvst_rtsp.rs` |
| A loss the error correction can't repair is noticed at the frame's last packet, and waits 12 ms instead of 52 for a retransmission once the server has shown it sends none | `opennow-streamer-transport/src/nvst.rs` |
| A send that fails because the network is away for a moment counts as a lost packet, and no longer ends the stream | `opennow-streamer-transport/src/nvst.rs` |
| More error correction is asked for: 15% of a frame, at least 2 to 6 packets depending on the bitrate | `opennow-streamer-core/src/nvst_rtsp.rs` |
| The two motors of a PlayStation controller are read in their right order | `opennow-streamer-hid/src/session.rs` |
| Video packets are decrypted with the ARMv8 AES and PMULL instructions, if the processor has them and they agree with the software | `opennow-streamer-transport/src/gcm.rs`, `gcm_armv8.c` |

[TECHNICAL-NOTES.md](TECHNICAL-NOTES.md) explains the problems behind them.

## Package

`pkg/appinfo.json` describes the webOS app (id `io.github.gfnwebos`, version, icon). `scripts/mkipk.py`
packs it with `gfn-app`, `opennow-core`, the icons and the licence files into the `.ipk`, with every
file dated 2010: the same inputs always give the same package, and webOS 5
[refuses one dated 1970](TECHNICAL-NOTES.md#storage-and-updates). Fonts and
interface icons (`assets/`) are built into `gfn-app`. The logo is in `assets/brand/`: `pkg/icon.png`
(80 pixels) and `pkg/largeIcon.png` (256) are scaled down from `icon.png`, and the READMEs show
`banner-dark.png` or `banner-light.png`, whichever suits GitHub's theme.

## Version and updates

`crates/gfn-app/build.rs` bakes the version from `pkg/appinfo.json`, the commit and its date into the
app, and the GitHub repository from the workspace's `repository` in `Cargo.toml`. The app asks that
repository's GitHub releases for newer versions (`release.rs`) and shows, from their notes, the
section in the interface's language (`### English` or `### Español`). The window (`ui/update.rs`) opens
over the app's first screen. **Later** stores the version in `update-later.json`, and the window stays
closed until there is a newer one.

**Update now** (`install.rs`) downloads the package, checks its SHA-256 and hands it to the TV's own
installer through `luna-send-pub`, the Luna tool LG leaves in an app's sandbox for Developer Mode. The
TV closes an app it replaces, so just before installing the app leaves a shell behind that waits for
the new version and opens it. All of it runs as the app's own user. Where the TV refuses the call, the
window shows a QR code to the release and how to install it by hand. Releasing: [RELEASING.md](RELEASING.md).
