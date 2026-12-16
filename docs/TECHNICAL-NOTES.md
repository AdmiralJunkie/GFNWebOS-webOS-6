# Technical notes

[← Back to the README](../README.md)

What was learnt by running GFNwebOS on real LG TVs: the quirks of their firmware, what broke and how
it was fixed. Measurements were taken with `gfn-probe` ([BUILDING.md](BUILDING.md#developer-tools-on-the-tv))
and by comparing screen captures.

- [Tested hardware](#tested-hardware)
- [2019 TVs with a Realtek board (k5lp, k3lp)](#2019-tvs-with-a-realtek-board-k5lp-k3lp)
- [Picture freezes](#picture-freezes)
- [Latency](#latency)
- [Wi-Fi](#wi-fi)
- [Reference frames](#reference-frames)
- [Storage and updates](#storage-and-updates)
- [Verifying a fix](#verifying-a-fix)

## Tested hardware

### LG 65UM7400PDA — main test TV

| | |
| --- | --- |
| Model | LG 65UM7400PDA (2019) |
| Board | `k5lp` (Realtek) |
| webOS | 4.10.2 |
| Install | Rooted, Homebrew Channel |
| Account | Digevo (Latin America) |

Works on it:
- starting the app, including the [sandbox repair](#2019-tvs-with-a-realtek-board-k5lp-k3lp);
- signing in through Digevo, several accounts and the "Who's playing?" picker;
- the library, details, search and filters, in English and Spanish;
- streaming H.265 at 1080p60 over 2.4 GHz Wi-Fi, with every frame shown, no packet gaps and about
  55 ms display lag;
- HDR games, including Cyberpunk 2077 switching between HDR and SDR as it starts;
- Steam in Big Picture, mouse mode with a controller, BeamNG.drive and Call of Duty;
- updating itself with the app's own user, without root, accounts and settings kept.

### LG OLED55C9PLA — tested by the upstream project

Results reported by [duffpl/gfn-webos](https://github.com/duffpl/gfn-webos), on which GFNwebOS is
based:

| | |
| --- | --- |
| Model | LG OLED55C9PLA (2019, European DVB board `O18_DVB_EU`) |
| webOS | 4.5 (SDK version 4.10.0), firmware 05.50.00 |
| Install | Developer Mode |

- Sign-in, the library and starting a game, including the queue.
- Streaming with sound over Ethernet: H.264 and H.265 up to 1440p at 75 Mbps, about 55–70 ms display
  lag with Starfish in SDR; HDR10 with H.265 at about 78 ms.
- The NDL video player with H.264. Its stats show about 11 ms display lag, but NDL reports a different
  point in the pipeline, so that isn't comparable with Starfish.
- Bluetooth pairing and play with a DualSense, from the app's Controllers screen (the TV's own
  Bluetooth menu doesn't offer game controllers).
- The Magic Remote as a mouse, the colour keys, LG's on-screen keyboard, and leaving with Home and
  coming back.

## 2019 TVs with a Realtek board (k5lp, k3lp)

LG's app sandbox on these TVs (UM7400 and similar) leaves out `/dev/rtkmem`, without which the TV's
graphics and video libraries crash as the app starts. Running LG's `jailer` once with the `native`
profile adds the device to the app's sandbox for good. That needs root, so the app asks the
[Homebrew Channel](https://github.com/webosbrew/webos-homebrew-channel)'s service to run it when the
device is missing. From a root shell the same repair is:

```sh
jailer -t native -p /media/developer/apps/usr/palm/applications/io.github.gfnwebos -i io.github.gfnwebos /bin/true
```

The problem and its repair were found by the Homebrew Channel
([webosbrew/webos-homebrew-channel#202](https://github.com/webosbrew/webos-homebrew-channel/issues/202))
and PlxNative ([GLinnik21/plx-native#74](https://github.com/GLinnik21/plx-native/issues/74)).

## Picture freezes

On the UM7400 the picture froze in games while the sound and the network went on. There were two
causes.

**A frame's size read as video.** GFN's 20-byte frame header ends with the frame's size, and sizes
such as 256 look like the start of a NAL unit. The decoder got five bytes of the header, emptied
itself and skipped everything up to the next keyframe ("Skip picture due to no IRAP decoded" in the
firmware log). The header is now cut off by its length (`opennow-streamer-transport/src/nvst.rs`).

**A game changing between HDR and SDR**, as Cyberpunk 2077 does while it starts. With
`adaptiveStreaming` in the Starfish load payload and `WEBRTC` contents, this TV freezes the picture
for the change and never lets it go, while it goes on reporting frames as shown. The app now leaves
`adaptiveStreaming` out: HDR stays, and the latency is the same (50 to 67 ms with `gfn-probe`).
Without it, a new picture size shows as noise, so the app reopens the decoder when the size changes,
which takes about 0.3 s plus the wait for a keyframe.

As a safety net, the app asks for a keyframe after 0.4 s without a shown frame and reopens the
decoder after 1.5 s.

## Latency

On the UM7400 the decoder shows an H.265 frame about **50 ms** after it arrives (median 50, p95 67)
and an H.264 one about **133 ms** after, with 1080p60 test clips. H.265 is therefore the faster
choice there. None of the load payload's options brings H.265 below 50 ms: turning off audio sync,
a larger buffer, unpaced feeding, pausing at decode and turning off low delay were all tried, and
`LIVE` contents add about 1.2 s.

The TV's own picture processing comes on top. Its picture mode for HDR is separate from the one for
SDR: choose **Game** for SDR and **HDR Game** for HDR in the TV's picture settings for the least
lag.

The frame rate the TV works out from the timestamps matters too. With each frame stamped as it came
off the Wi-Fi, the TV kept changing its mind (60, 59.94, 55, 29.97 fps) about once a second, and even
2 µs per frame off is taken for 59.94 fps. The app stamps frames on an even grid that stands still
and jumps only when it has to (`crates/gfn-starfish/src/pacing.rs`).

## Wi-Fi

Over Wi-Fi the stream stuttered about every half second: the network paused (gaps of about 480 ms
between packets on the UM7400, 235 ms on the C9, measured at the socket), while over Ethernet it was
smooth. On the UM7400 the cause is the TV listening for Wi-Fi Direct peers (phones that want to share
their screen), which takes the radio off the network's channel again and again. With listening off
the longest ping fell from 463 ms to 7 ms. The app switches only listening off during a stream and
back on afterwards, so phones can't find the TV to share their screen until the stream ends.

Other limits:
- The TV limits an app's UDP receive buffer to 512 KiB, so the default bitrate is 20 Mbps.
- Receiving and decrypting video takes about 0.3 ms of one core per packet on the UM7400. In It Takes
  Two at 1080p60 that was three quarters of a core for 24 Mbps of video, with no frame dropped. All of
  it runs on one thread, so a much higher bitrate may not fit.
- The UM7400's Wi-Fi handles 5 GHz (802.11ac), but only channels 36 to 48 and 149 to 165: it doesn't
  see a router on channels 52 to 144.

## Lost packets

The server adds about two error-correction packets to each frame, so one or two lost packets are
repaired. A burst of three or more isn't, and the picture stands still until a new keyframe arrives:
about 130 ms in Assassin's Creed III, 132 times in 13 minutes of a bad evening and once in 7 minutes of
a good one. The TV's kernel dropped nothing, so those packets were lost on the way to it.

OpenNOW's engine asks for the missing packets again and waited 52 ms for them before asking for the
keyframe. In eight recorded sessions not one came back, nor did any packet arrive out of order that
late. So after two gaps without an answer the wait is 12 ms, and one gap in 16 still waits in full in
case the server starts answering. The gap is also noticed at the frame's own last packet instead of at
the next frame, 16 ms earlier at 60 fps. Each gap leaves an `NVST packet gap` line in the log.

## Reference frames

The first try on the UM7400 showed no picture at all: the server's H.265 stream kept 15 reference
frames, with which this TV's decoder stops. The app asks for 4
(`opennow-streamer-core/src/nvst_rtsp.rs`).

## Storage and updates

Apps installed by hand, their data and the apps from LG's store share one partition, of 617 MB on
the UM7400. Installing a package of 10 MB takes about 25 MB free for a moment, so space runs out
sooner than it seems.

- **Covers.** The core asks for covers 900 pixels wide, about 290 KB each, and tiles are 240 wide.
  The app now asks for 300 pixels: about 50 KB each, so they also arrive sooner. The cache they are
  kept in stops at 64 MB on the TV.
- **Installing.** LG's installer (`com.webos.appInstallService/dev/install`) refuses an app that calls it
  directly, but answers `/usr/bin/luna-send-pub`. LG ships that tool for Developer Mode, where
  `ares-install` uses it, and an app's sandbox has it too. No root is involved. The package waits in
  `/tmp`, which is memory, and the app removes it.
- **Opening again.** The TV closes an app while it replaces it, so something else has to open the new
  one: a shell in a session of its own, which the TV leaves running. On the UM7400 the whole update
  takes about 11 seconds.
- **Not tried yet.** This was tested on a rooted TV, as the app's unprivileged user inside its sandbox.
  A TV in Developer Mode without root gives the app the same tool and user, but none was at hand.
  Before offering **Update now** the app asks for the list of installed apps, which takes the same
  permission; if that is refused it shows the QR code.

## Verifying a fix

The TV's own frame counters keep counting while the picture is frozen, so they can't show a freeze.
Fixes were checked by taking screen captures during playback and comparing them:

```sh
luna-send -n 1 luna://com.webos.service.tv.capture/executeOneShot \
  '{"path":"/tmp/shot.jpg","method":"DISPLAY","width":1920,"height":1080,"format":"JPEG"}'
```

To record the frames around a stop in a real game, create `/tmp/io.github.gfnwebos.record` on the TV
before starting the game; they are kept in `/tmp/io.github.gfnwebos.stopped`.
