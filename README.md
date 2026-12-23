<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/banner-dark.png">
  <img src="assets/brand/banner-light.png" alt="GFNwebOS" width="720">
</picture>

**A native GeForce NOW client for LG webOS TVs.**<br>
No browser, no Chromium: the stream goes straight to the TV's hardware video decoder, with a
couch-friendly UI made for the remote and game controllers.

[![CI](https://github.com/Maurxp/GFNwebOS/actions/workflows/ci.yml/badge.svg)](https://github.com/Maurxp/GFNwebOS/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/Maurxp/GFNwebOS?label=release)](https://github.com/Maurxp/GFNwebOS/releases/latest)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)
![Platform: LG webOS 4 and newer](https://img.shields.io/badge/platform-LG%20webOS%204%2B-a50034)
![Written in Rust](https://img.shields.io/badge/written%20in-Rust-b7410e)

**English** · [Español](docs/README.es.md)

</div>

> [!IMPORTANT]
> GFNwebOS is an **unofficial**, community project. It is not affiliated with, endorsed by or
> sponsored by NVIDIA, LG Electronics, any GeForce NOW partner or any game publisher. You need your
> own GeForce NOW membership. See the [disclaimer](#disclaimer-and-trademarks).

![The library on an LG TV](docs/screenshots/en/library.jpg)

## Contents

- [Why GFNwebOS](#why-gfnwebos)
- [Screenshots](#screenshots)
- [Features](#features)
- [Supported TVs](#supported-tvs)
- [Installing](#installing)
- [Updating](#updating)
- [Building from source](#building-from-source)
- [Documentation](#documentation)
- [Roadmap and known gaps](#roadmap-and-known-gaps)
- [Credits](#credits)
- [Disclaimer and trademarks](#disclaimer-and-trademarks)
- [License](#license)

## Why GFNwebOS

LG's TVs can open GeForce NOW in their web browser, but a browser on a TV's small ARM processor
adds latency, drops frames and doesn't understand a game controller well. GFNwebOS is a native app
written in Rust:

- **Hardware decoding** through the TV's own media pipeline (Starfish), with H.264, H.265, AV1 and
  HDR10, tuned for low latency.
- **A UI drawn for a TV**: big tiles, focus that follows the remote's arrows, the Magic Remote as a
  pointer, and colour-key shortcuts.
- **Controllers first**: Bluetooth controllers pair from inside the app, and a controller can act as
  a mouse for launchers that need one.
- **Latin America ready**: Spanish interface, Spanish game descriptions, and sign-in through regional
  GeForce NOW operators such as Digevo.

## Screenshots

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/en/detail.jpg" alt="A game's details"><br><sub><b>Game details</b>: description, badges, store version and screenshots</sub></td>
    <td width="50%"><img src="docs/screenshots/en/accounts.jpg" alt="Who's playing? account picker"><br><sub><b>Who's playing?</b>: every saved account, with its provider</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/en/genres.jpg" alt="Genre filter"><br><sub><b>Search, genre filter and sort</b></sub></td>
    <td><img src="docs/screenshots/en/viewer.jpg" alt="Screenshot viewer"><br><sub><b>Full-screen screenshot viewer</b></sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/en/provider.jpg" alt="Choosing a sign-in provider"><br><sub><b>Sign in with NVIDIA or a regional operator</b></sub></td>
    <td><img src="docs/screenshots/en/signin.jpg" alt="Signing in with a code"><br><sub><b>Sign in from your phone</b> with a code or QR code</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/en/settings.jpg" alt="Settings"><br><sub><b>Settings</b>: picture, play, general and My account, in sections</sub></td>
    <td><img src="docs/screenshots/en/controllers.jpg" alt="Pairing a controller"><br><sub><b>Pair Bluetooth controllers</b> from the app</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/en/queue.jpg" alt="Waiting in the queue"><br><sub><b>Queue position</b> while a cloud PC is found</sub></td>
    <td><img src="docs/screenshots/en/conflict.jpg" alt="A session is already running"><br><sub><b>Resume or replace</b> a session that is still running</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/en/stats.jpg" alt="Stream statistics"><br><sub><b>Stats overlay</b>: frames arriving and shown, bitrate, ping, controller delay, display lag</sub></td>
    <td><img src="docs/screenshots/en/menu.jpg" alt="In-game menu"><br><sub><b>In-game menu</b>: mouse mode, keyboard, stats, end session</sub></td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/en/account.jpg" alt="My account"><br><sub><b>My account</b>: membership, play time left and the best picture it includes</sub></td>
    <td><img src="docs/screenshots/en/diagnostics.jpg" alt="Diagnostics"><br><sub><b>Diagnostics</b>: a report your phone downloads with a QR code</sub></td>
  </tr>
  <tr>
    <td colspan="2"><img src="docs/screenshots/en/update.jpg" alt="A new version is available"><br><sub><b>Updates from the TV</b>: what is new, in your language, and "Update now" or "Later"</sub></td>
  </tr>
</table>

<sub>The pictures come from the desktop simulator, which draws what the TV does, with sample data.
Game names and artwork belong to their owners, see the
[disclaimer](#disclaimer-and-trademarks).</sub>

## Features

### Accounts and sign-in
- Sign in on your phone with a code or a QR code; the session is kept between runs.
- Sign in with **NVIDIA** or a **regional GeForce NOW operator** (Digevo, ABYA, bro.game, Cloud.GG,
  GAME+ and others), each with its own server regions.
- **"Who's playing?"** picker: several accounts saved at once, each shown with a coloured picture, its
  e-mail address and its provider, plus a **+** to add another. Choosing one loads its library, and the
  app starts with the last one used next time.

### Library
- Your GeForce NOW library with box art, **HDR** tags, search, genre filter and sort (recently played
  or A–Z, remembered).
- A **detail screen** per game: description, age rating, release date, last played, publisher and
  developer, **RTX / Reflex / HDR** badges, the store version to launch (Steam, Epic, GOG…) and a
  full-screen screenshot viewer.
- **Green** on the remote, or X/□ on a controller, starts the selected game straight from the grid.
  LB/RB (L1/R1) move a page at a time, and a held direction keeps moving.

### Streaming
- Hardware decoding through **Starfish**: H.264, H.265, AV1 (on TVs that list it) and **HDR10**.
  On webOS 5 and later the **NDL** player plays all of them with less delay, with optional frame
  smoothing; on older TVs it plays H.264. It falls back to Starfish.
- Low-latency tuning: `WEBRTC` contents, arrival-time timestamps on an even frame grid, a small
  source buffer, Wi-Fi Direct scanning paused during a stream, the video decrypted by the TV
  processor's own AES instructions, NVIDIA Reflex at every frame rate, and the TV's **Game** picture
  mode during a stream, in SDR and HDR, given back afterwards.
- **4K at 60 fps** and **1080p at 120 fps**, where the membership and the game offer them: at 120 fps
  the picture reaches the screen about 20 ms sooner, even on a 60 Hz TV. On webOS 6 and newer, **1440p at
  120 fps** too, with H.265. 4K needs H.265 or AV1; H.264 goes up to 1440p.
- Settings in sections: **Picture** (resolution from 720p to 4K, 30/60/120 fps, bitrate from 10 to 75
  Mbps, or 100 where the TV lists it, 50 by default, codec, HDR, video player), **Play** (server
  region per provider, with each region's ping and, on Automatic, which one has the lowest ping now,
  Steam in Big Picture or desktop mode, the TV's Game mode, controller vibration and its test),
  **General** (language, buttons shown, diagnostics) and **My account**. Only what your TV's decoder
  can play and your membership includes is offered.
- **My account**: the membership, the play time left, when the period ends and the best picture it
  includes.
- HDR is requested only for games that have it, and the stream keeps the resolution you chose.
- Queue position, and **resume or replace** when a session is already running.
- A stats overlay (Red key): resolution, server, frames arriving and frames the TV shows, late
  frames, bitrate, ping, controller delay, jitter, packet loss and display lag.
- Robust playback: the decoder is reopened after another app took the screen, when a game changes
  resolution or from HDR to SDR, and when frames stop arriving. Short packet losses are repaired
  without a pause.
- If the internet drops for a moment, the app goes back to the same game by itself when it can. Quit
  the game from its own menu, and the app goes back to your library.
- **Home pauses the game**: off screen the game's sound stops and the controllers work the TV's
  menus. Back within a minute, you go on playing; later, the app takes your seat up again without a
  queue. After 10 minutes away the session closes so it doesn't spend your playtime.

### Input
- **Bluetooth controllers** paired from the app's Controllers screen (some LG TVs, such as the C9,
  won't pair a game controller from their own menu). Pair one once, and it connects again when you
  switch it on with the app open. Tested with a DualSense and an Xbox One controller.
- **Your buttons on screen**: the foot of each screen names the buttons of what you used last, an
  Xbox controller, a PlayStation one or the remote. Settings can fix one of them.
- **In-game menu**: Back on the remote, or the PS/Xbox button on the controller.
- **Mouse mode**: pick "Use as a mouse" in the in-game menu. The stick or the remote's arrows
  move the pointer, A clicks, B right-clicks, the right stick scrolls.
- The **Magic Remote** as a mouse, scaled to the stream's resolution; the pointer hides when idle.
- **Colour keys**: Red for stats, Green for the on-screen keyboard (or Play in the library), Blue for
  right-click. Letters, numbers and symbols from the on-screen keyboard reach the game as key
  presses, so code boxes that only read keys take them too; accents and ñ go as text. A remote
  without colour keys finds stats and the keyboard in the in-game menu.
- **Vibration** for Xbox-type controllers plugged in by USB cable, and on webOS 26 also for
  PlayStation-type ones over Bluetooth, with a switch and a test in Settings.
- The TV stays awake while a controller is in use.

### Language
- English and **Spanish (Latin America)**, following the TV's language until one is chosen.
- Genres and game descriptions in the chosen language; games are requested in Spanish (Latin America,
  Mexico, then Spain) when the service offers it.

### Help
- **Diagnostics** in Settings makes a report of the app's last three runs, the TV, its network and
  your settings, without e-mail addresses, passwords or the Wi-Fi name. A phone on the same Wi-Fi
  downloads it by scanning a QR code, to send to the developer when something goes wrong.

### Updates
- The version, commit and date at the bottom of Settings.
- A check for new [releases](https://github.com/Maurxp/GFNwebOS/releases) at start and twice a day.
  When one is out, the app shows what is new in the interface's language and offers **Update now** or
  **Later**. Nothing is installed until you choose it.
- The app downloads, checks and installs the update and opens again by itself, with no root and no
  other app. If a TV doesn't allow it, a QR code leads to the download.

## Supported TVs

GFNwebOS runs on **LG TVs with webOS 4 and newer**, installed in Developer Mode or on a rooted TV. It
is tested on two TVs, with webOS 4.10 (2019) and webOS 26; the upstream project played on webOS 4.5
and a user plays on webOS 23. Since 1.4.1 the app reads the video pipeline's messages the way webOS 5
and newer number them ([technical notes](docs/TECHNICAL-NOTES.md#webos-5-and-newer)).

The versions in between (webOS 5, 6, 22, 24 and 25) haven't been tried by this project yet and should
work, but a model may still not open or not play. If you try one, a
[report](https://github.com/Maurxp/GFNwebOS/issues) with your TV's model and webOS version, and the
report from Settings → General → Diagnostics, helps.

| TV | Board | webOS | Status |
| --- | --- | --- | --- |
| LG 65UM7400PDA (2019) | k5lp (Realtek) | 4.10.2 | ✅ Main test TV: sign-in, library, streaming in SDR and HDR, 4K60 and 1080p120, controllers, Wi-Fi |
| LG OLED55C9PLA (2019) | O18 | 4.5 | ✅ Tested by the upstream project, see [technical notes](docs/TECHNICAL-NOTES.md#tested-hardware) |
| Other models | | 4.x | ❔ Should work; reports are welcome |
| LG 75NU855BPSA | RTD2875Q (Realtek) | webOS 26 (11.0.1) | ✅ Second test TV: streaming in SDR and HDR, 4K60, 1440p120 and 1080p120, Bluetooth controllers, PlayStation-type ones with vibration |
| Challenger LED43HWSMARTBT (not LG) | | webOS 23 (8.4.9) | ⚠️ Reported by a user, last with 1.4.2: plays 1080p60 in H.265 and AV1, with a wired Xbox-type controller |
| Other models | | 5 or newer | ❔ Should work; reports are welcome |

> [!NOTE]
> 2019 TVs with a **Realtek board (k5lp, k3lp)**, such as the UM7400 series, need a **rooted TV** with
> the [Homebrew Channel](https://github.com/webosbrew/webos-homebrew-channel): their app sandbox lacks
> a device the decoder needs, and the app repairs it at start through the Homebrew Channel's service.
> Details in [technical notes](docs/TECHNICAL-NOTES.md#2019-tvs-with-a-realtek-board-k5lp-k3lp).

## Installing

### With the Homebrew Channel (rooted TVs)

If your TV has the [Homebrew Channel](https://github.com/webosbrew/webos-homebrew-channel), add this
fork's repository once and install and update the app from there:

1. In the Homebrew Channel, open **Settings**.
2. Under **Extra repositories**, add
   `https://admiraljunkie.github.io/GFNWebOS-webOS-6/apps.json`.
3. Go back: **GFN webOS** is in the list. Open it and choose **Install**.

The repository always offers the latest release, and the channel checks the package's SHA-256 before
installing it.

### By hand

1. **Download** `io.github.gfnwebos_<version>_arm.ipk` from the
   [latest release](https://github.com/AdmiralJunkie/GFNWebOS-webOS-6/releases/latest). The release also lists
   its SHA-256 in `SHA256SUMS`.
2. **Put the TV in Developer Mode**, or use a rooted TV. webosbrew's
   [Developer Mode guide](https://www.webosbrew.org/devmode/) explains it step by step.
3. **Install the `.ipk`**, with any of these:
   - [webOS Dev Manager](https://github.com/webosbrew/dev-manager-desktop), for PC and Android;
   - LG's webOS CLI: `ares-install io.github.gfnwebos_<version>_arm.ipk`;
   - or this repository's script, over the TV's developer ssh:

     ```sh
     GFN_TV=<tv-ip> scripts/tv-install.sh --launch
     ```

     It installs the `.ipk` in `build/` whose version matches `pkg/appinfo.json`.
     [docs/BUILDING.md](docs/BUILDING.md#installing-on-a-tv) shows how to get the TV's ssh key.

The app appears in the launcher as **GFN webOS**.

> [!IMPORTANT]
> **`-5: ipk verified failed`** while installing: use version **1.2.1 or newer**. TVs with webOS 5 refuse
> the packages of earlier versions. If it still happens, check that the TV's date and time are right.

> [!TIP]
> In Developer Mode the session expires unless you extend it in LG's Developer Mode app, and apps
> installed that way are removed when it runs out. A rooted TV doesn't have that limit.

## Updating

When a new version is out, its notes are the first thing the app shows as it opens. Choose **Update
now**: the app downloads the package from GitHub, checks its SHA-256, installs it and opens again, in
under a minute. With **Later** it doesn't ask again about that version, only when a newer one is out;
the green arrow in the library header opens the window at any time. It always installs the latest
version, whichever ones you skipped. Your accounts and settings are kept.

It works the same in Developer Mode and on a rooted TV. If yours doesn't allow it, the window shows a
QR code instead: scan it, download the new `.ipk` and [install it](#installing) as you did the first
time, **over the app you have**. Don't remove that one first.

> [!NOTE]
> Version 1.0.0 can't update itself: install the latest version by hand once, over it.

Every version and what changed in it is in the [changelog](CHANGELOG.md).

## Building from source

The TV build runs on Linux or macOS (on Windows, through WSL 2) with Rust nightly and the webosbrew
NDK; a Docker image with everything ready is included, and the same UI runs as a **desktop simulator**.

```sh
git clone https://github.com/Maurxp/GFNwebOS.git
cd GFNwebOS
scripts/build-ipk.sh        # → build/io.github.gfnwebos_<version>_arm.ipk
```

Requirements, Docker, the simulator and tests: **[docs/BUILDING.md](docs/BUILDING.md)** (in English).

## Documentation

The technical documentation is in English:

| Document | What's in it |
| --- | --- |
| [docs/BUILDING.md](docs/BUILDING.md) | Toolchain, building the `.ipk`, Docker, desktop simulator, tests, installing over ssh |
| [docs/RELEASING.md](docs/RELEASING.md) | Versioning and how a release (and its `.ipk`) is published |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | How the crates fit together and what comes from OpenNOW |
| [docs/TECHNICAL-NOTES.md](docs/TECHNICAL-NOTES.md) | What was learnt on real TVs: decoder quirks, freezes, latency, Wi-Fi |
| [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md) | Reporting problems, trying other TVs, sending changes |
| [docs/SECURITY.md](docs/SECURITY.md) | Reporting a vulnerability, and what the app does with your account |
| [CHANGELOG.md](CHANGELOG.md) | Every release |

## Roadmap and known gaps

The OpenNOW core can do these, but GFNwebOS doesn't offer them yet:

- Browsing the store catalog, favourites and collections (only your own library is shown).
- Connecting and syncing Steam, Epic or Ubisoft accounts.
- The parental PIN.
- Microphone and voice chat; screenshots and recording.

Free-tier accounts play, as a user reported with Digevo and NVIDIA accounts; most TV models are not
tried yet. 4K and 120 fps were tried on two TVs only
([technical notes](docs/TECHNICAL-NOTES.md#4k-and-120-fps)).
Issues and pull requests are welcome: see [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md).

## Credits

GFNwebOS is developed by **Mauricio Perdomo** ([@Maurxp](https://github.com/Maurxp)). It stands on the
work of these projects and people, whose licences are honoured in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md):

- **[duffpl/gfn-webos](https://github.com/duffpl/gfn-webos)** by **Błażej Pachut** (GPL-3.0-or-later):
  the native webOS client this project is based on, its UI, input, Starfish and NDL playback, the
  desktop simulator and the build and CI setup.
- **[OpenNOW](https://github.com/OpenCloudGaming/OpenNOW)** by Zortos and contributors (MIT): the
  GeForce NOW core (sign-in, library, sessions, queue) and the streaming engine, used through
  [duffpl/OpenNOW](https://github.com/duffpl/OpenNOW)'s webOS branch.
- **[PlxNative](https://github.com/GLinnik21/plx-native)** by Gleb Linnik and contributors
  (GPL-3.0-or-later): the C bridge to the TV's Starfish player, the `getauxval` shim, and much of what
  is known about LG's media firmware and remote keys.
- **[moonlight-tv](https://github.com/mariotaku/moonlight-tv)** and **[ss4s](https://github.com/mariotaku/ss4s)**
  by Mariotaku: the low-latency Starfish settings and the NDL video path.
- **[mik3rogerz/gfn-webos](https://github.com/mik3rogerz/gfn-webos)**: sign-in through GeForce NOW
  partners.
- **[BelkaDev](https://github.com/BelkaDev/gfn-webos)**: HDR only for games that have it, and keeping
  the stream's resolution.
- **[webosbrew](https://www.webosbrew.org/)**: the Homebrew Channel, the NDK and the documentation that
  make homebrew on LG TVs possible, and the sandbox repair for Realtek TVs.
- **[Inter](https://rsms.me/inter/)** by Rasmus Andersson (SIL OFL 1.1) and icons from
  **[Streamline](https://streamlinehq.com)** (CC BY 4.0) and **[Ionicons](https://ionic.io/ionicons)** (MIT).

## Disclaimer and trademarks

GFNwebOS is an independent, unofficial project made for personal and educational use. It is **not
affiliated with, endorsed by, sponsored by or connected to** NVIDIA Corporation, LG Electronics,
Digevo or any other GeForce NOW partner, Valve, Epic Games, or any game developer or publisher.

- **NVIDIA**, **GeForce NOW**, **RTX** and **Reflex** are trademarks of NVIDIA Corporation. **LG** and
  **webOS** are trademarks of LG Electronics. **Steam**, **Epic Games Store** and the other store names
  are trademarks of their owners.
- Game titles, box art, screenshots and logos shown in the app and in this repository's pictures are
  the property of their respective publishers and developers. They are loaded from the GeForce NOW
  service and appear here only to show how the app works. **All other trademarks, logos and
  copyrights belong to their respective owners.**
- The app talks to the same services as the official clients and needs your own GeForce NOW account
  and membership. It does not bypass any subscription, queue or regional restriction. Using it may be
  subject to the terms of service of GeForce NOW and of your provider; you use it at your own risk.
- Installing apps in Developer Mode or on a rooted TV is your choice and responsibility. The software
  is provided **"as is", without any warranty**, as stated in the licence.

If you are a rights holder and want something removed from this repository, please
[open an issue](https://github.com/Maurxp/GFNwebOS/issues).

## License

GFNwebOS is free software under the **GNU General Public License v3.0 or later**; see [LICENSE](LICENSE).
Parts come from other projects under their own licences (OpenNOW: MIT; PlxNative's C files:
GPL-3.0-or-later; Inter: OFL 1.1; Streamline icons: CC BY 4.0), listed in
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
