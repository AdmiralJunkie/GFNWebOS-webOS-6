# Technical notes

[← Back to the README](../README.md)

What was learnt by running GFNwebOS on real LG TVs: the quirks of their firmware, what broke and how
it was fixed. Measurements were taken with `gfn-probe` ([BUILDING.md](BUILDING.md#developer-tools-on-the-tv))
and by comparing screen captures.

- [Tested hardware](#tested-hardware)
- [2019 TVs with a Realtek board (k5lp, k3lp)](#2019-tvs-with-a-realtek-board-k5lp-k3lp)
- [Picture freezes](#picture-freezes)
- [A still picture that turns blocky](#a-still-picture-that-turns-blocky)
- [No sound](#no-sound)
- [Latency](#latency)
- [4K and 120 fps](#4k-and-120-fps)
- [Wi-Fi](#wi-fi)
- [Lost packets](#lost-packets)
- [NDL on webOS 5 and later](#ndl-on-webos-5-and-later)
- [A game that was quit](#a-game-that-was-quit)
- [Losing the connection](#losing-the-connection)
- [Xbox controllers over Bluetooth](#xbox-controllers-over-bluetooth)
- [Controller vibration](#controller-vibration)
- [Reference frames](#reference-frames)
- [Storage and updates](#storage-and-updates)
- [Memberships](#memberships)
- [Diagnostics report](#diagnostics-report)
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
- 4K60 and 1080p120 H.265 HDR ([4K and 120 fps](#4k-and-120-fps));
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
for the change and never lets it go, while it goes on reporting frames as shown. The app leaves
`adaptiveStreaming` out up to 1080p: HDR stays, and the latency is the same (50 to 67 ms with
`gfn-probe`). Without it, a new picture size shows as noise, so the app reopens the decoder when the
size changes, which takes about 0.3 s plus the wait for a keyframe.

Above 1080p or 60 fps the decoder needs `adaptiveStreaming` (see [4K and 120 fps](#4k-and-120-fps)).
There the app listens for the pipeline's HDR callback (type 42: 1 for HDR, 0 for SDR, sent once
after the load and again at every change) and reopens the decoder when it changes, before the freeze
can hold. `LIVE` contents also avoid the freeze, but they added about 1.5 s of display lag.

As a safety net, the app asks for a keyframe after 0.4 s without a shown frame and reopens the
decoder after 1.5 s.

## A still picture that turns blocky

On the UM7400, H.265 slowly fell apart into big blocks while the picture stood still, in any game.
Its hardware decoder doesn't reproduce each picture exactly. The next one builds on it, so the errors
add up, and GFN sends almost no keyframes: 2 in 9,094 recorded frames. The same recording decodes
clean in FFmpeg and falls apart in `gfn-probe` with every load option, in 8 and 10 bits; H.264 stays
clean. The server ignores requests for gradual refresh.

The app now asks for a keyframe when none has come for 10 s (`crates/gfn-sink/src/refresh.rs`, H.265
only). It is as big as the frames around it, about 55 KB, and leaves no pause or added lag, only one
slightly softer frame.

## No sound

Some sessions on the UM7400 had no sound at all, in the launcher or the game, while the app kept
sending it. The TV mutes an app's sound when its window goes out of sight, as it does for a moment
when the app is opened right after it was closed. The app used to open its sound as it started, just
before that, and nothing unmuted it. The sound chip's log (`/tmp/var/log/rtd_acpu1.log`) shows it:
`MIXER.4 mute=1` half a second after `mute=0`. The sound is now opened with each game's stream, when
the window has been in sight for long.

## Latency

On the UM7400 the decoder shows an H.265 frame about **50 ms** after it arrives (median 50, p95 67)
and an H.264 one about **133 ms** after, with 1080p60 test clips. H.265 is therefore the faster
choice there. None of the load payload's options brings H.265 below 50 ms: turning off audio sync,
a larger buffer, unpaced feeding, pausing at decode and turning off low delay were all tried, and
`LIVE` contents add about 1.2 s.

An OLED48A16LA (webOS 6.6, MStar decoder) shows the same split over 5 GHz Wi-Fi: about 50–60 ms for
H.265 once settled, about 100–150 ms for H.264 and about 120–130 ms for AV1, with a 6–10 ms ping, so
the difference is the decoder's, not the network's. A decoder may hold frames back when the stream's
sequence header doesn't promise that pictures never need reordering (H.264's VUI
`bitstream_restriction`, H.265's `sps_max_dec_pic_buffering` and `sps_max_num_reorder_pics`), and
Moonlight rewrites the H.264 header for some decoders for that reason. To see what NVIDIA's streams
carry, the app logs the header at the first keyframe and whenever it changes (`video: H.264 SPS …`,
`crates/gfn-sink/src/headers.rs`).

What the OLED48A16LA logged (1.4.2): NVIDIA's H.264 at 1080p and 4K already says no reordering
(`poc-type=2 max-num-reorder-frames=0`), with `max-dec-frame-buffering=4` and 4 reference frames;
H.265 at 4K says `max-dec-pic-buffering=5 max-num-reorder-pics=0`. So reordering isn't what H.264
waits for. It may be the decoder holding as many frames as `max_dec_frame_buffering` allows (4 at 60
fps is about 67 ms, near the gap to H.265), which a rewrite can't take below the 4 reference frames
without breaking the standard. At 120 fps the same TV showed H.265 1080p frames about 30 ms after they
arrived (25–42 ms), against about 50–60 ms at 60 fps.

4K H.264 (level 5.2) never showed a picture on that TV: the pipeline loaded, took every frame and
reported none shown, though the TV lists H.264 up to 4096x2304. H.264 is no longer offered at 4K
on TVs, and a decoder that shows no picture in its first 5 s is reopened and, after three tries,
ends the stream with a message.

Before that, every video packet has to be decrypted (AES-256-GCM), and in software that took 259 µs
each on the UM7400: 76% of a core, and about 10 ms for a frame of 40 packets. The processor has
instructions for it (`aes pmull` in `/proc/cpuinfo`), but the Rust libraries only use them in 64-bit
programs and the TV's are 32-bit. `gcm_armv8.c` does it in 5.7 µs. In Cyberpunk 2077, from a frame's
last packet to the decoder went from 9.5 to 1.3 ms (p95 15 to 2.5), and the app's processor use from
122% to 64% of a core. The routine is compared with the software for each session's key; if they
differ, or the processor lacks the instructions, the software goes on doing it. The log says which:
`NVST video decryption: hardware`.

On an OLED48A16LA (webOS 6.6) the switch takes effect although the TV's menu says otherwise.
During a stream the menu shows Standard, and Game Optimizer says it works on HDMI inputs only. The
settings service, though, reports `game` (SDR) and `hdrGame` (HDR) for the default input, and the
processing settings it reads for the current picture belong to `hdrGame`: TruMotion judder 0, OLED
Motion off, noise reduction, MPEG noise reduction, smooth gradation, super resolution, dynamic
contrast and dynamic colour all off. So the menu only can't offer Game for an app's picture; the
processing that adds lag is already off. Game Optimizer's input-lag options are for HDMI sources.

The TV's own picture processing comes on top, after the point where the app measures display lag. Its
picture mode for HDR is separate from the one for SDR, and the app puts both on **Game** during a
stream (`crates/gfn-luna/src/picture.rs`, the "TV Game mode while playing" setting):

- The SDR mode changes as the stream starts and goes back as it ends.
- The HDR mode cannot be changed like that. The setting's description lists every mode with a
  `visible` flag, and the HDR ones (`hdrStandard`, `hdrGame`…) are visible only while HDR video
  plays. The settings service refuses a hidden value ("There is No matched extended item:
  pictureMode"), from root as well as from the app. So the app changes the HDR mode when the decoder
  reports an HDR picture (Starfish callback 42), and gives it back as the stream ends, before the
  decoder closes. A game that ends on an SDR picture, a lost network or a killed app leaves HDR Game
  on until a later stream ends on an HDR picture (or shows one with the setting off), which gives
  the old mode back.

Before a change the old mode is written to a file (`picture-modes.json`, `picture-mode-hdr.json` in
the app's data folder), so a crash still gets it back.

NVIDIA Reflex, which trims the queue of frames waiting to be rendered in the cloud PC, is asked for
at every frame rate (the OpenNOW core asked for it only at 120 fps). Its gain is in the cloud PC and
cannot be seen from the TV; the stream was the same with it, at 60 fps (Hitman 2, 1080p H.265 HDR:
60 fps, ping 22 ms, no losses).

Every 10 seconds of a stream the log gets a line with the ping, jitter, losses, bitrate, frame rate
and display lag (`stats:`). The frame rate the core reports counts frames as they arrive, not as the
TV shows them, so the stats overlay on the TV shows both: frames arriving, and frames shown as the
video pipeline counts them (callbacks 47 and 46, shown and dropped), plus frames that reached the
decoder more than half a frame late, which the screen covers by showing the previous picture again.
The pipeline reports shown frames in batches, about five a second (24 at a time at 120 fps), so their
rate is worked out between the first batch of a second and the last; counting whole batches into
fixed seconds swung by a batch and could show more frames than arrived. The core's decode time only
times handing the frame to the pipeline on the TV, so the overlay leaves it out there; the decoding
is part of the display lag.

**Controller delay.** A controller press goes from the kernel (evdev) to a reader thread, to the
main loop, and from there to the engine, which sends it. The TV's SDL is 2.0.4, whose
`SDL_WaitEventTimeout` sleeps in steps of 10 ms whatever wakes it, so the main loop held each press
5 to 7 ms on average and up to 10. The main loop now waits on the controllers' own queue, which wakes
it at once, and looks at SDL every 10 ms. Each event keeps the time the kernel took it in
(`EVIOCSCLOCKID` set to the monotonic clock), which the stream carries to the server as the input's
timestamp and the engine measures from: the stats overlay's "Controller delay" and `input=` in the
log, over the presses that changed something (keepalives left out). On the UM7400 with an Xbox
controller over Bluetooth it went from 5–7 ms to 0.3–0.5 ms, 2 to 6 ms at most. The TV reached the router in 3.4 ms (8 at most) over 2.4 GHz Wi-Fi;
the server, about 22 ms away, does not answer a plain ping.

The frame rate the TV works out from the timestamps matters too. With each frame stamped as it came
off the Wi-Fi, the TV kept changing its mind (60, 59.94, 55, 29.97 fps) about once a second, and even
2 µs per frame off is taken for 59.94 fps. The app stamps frames on an even grid that stands still
and jumps only when it has to (`crates/gfn-starfish/src/pacing.rs`).

## 4K and 120 fps

The UM7400 lists what its decoders take in `/etc/umediaserver/device_codec_capability_config.json`:
H.265 up to 4096x2160 at 60 fps and 50 Mbps, H.264 up to 4096x2160 at 30 fps. Its panel runs at
60 Hz.

A 4K H.265 stream still failed at once ("pipeline error 100: Playing error", and the decoder failed
again at every reopen). The firmware log (`/tmp/var/log/rtd_vcpu1.log`) said why: "This size is
large than resource max_width*max_height(3840*2176, 1920*1088)". Without `adaptiveStreaming` in the
load payload, webOS 4 sets aside a decoder for Full HD only. With it, the firmware logs "max width =
3840, max height = 2176" and plays the stream. The app declares it only for pictures larger than
1920x1088 or faster than 60 fps (`needs_envelope` in `crates/gfn-starfish/src/payload.rs`), which
keeps 1080p60 exactly as it was, and reopens the decoder at a change between HDR and SDR
([Picture freezes](#picture-freezes)).

4K60 H.265 HDR at 50 Mbps in Hitman 2, 23 minutes of play: no decoder errors or freezes, the decoder
reopened three times as the game started (HDR changes), no frame dropped by the TV, one packet gap,
45 to 48 Mbps, no sound cuts, about 0.8 of a core and 114 MB of memory. The display lag is higher
than at 1080p: 76 ms median and 92 ms p95 over 10-second windows (66 to 103 ms), against about 50 ms
at 1080p. 4K suits slow games; 1080p stays the choice for fast ones. The TV's decoder takes at most
50 Mbps, so a higher bitrate setting is no use at 4K.

1080p at 120 fps is more than the decoder lists, and without `adaptiveStreaming` the picture was
coloured noise, with no error anywhere and every frame reported as shown. With it the picture is
right, and the display lag fell to about **30 ms** (24 to 44 ms over 10-second windows), against
about 50 ms at 60 fps: the panel still shows 60 frames a second, but each one is newer. Hitman 2 in
HDR, H.265 at 40 Mbps: 120 fps arriving, no losses, about 47% of a core, sound as at 60 fps. It
needs a membership and a game that offer 120 fps; the panel itself stays at 60 Hz.

Every size and frame rate was played through the decoder with 4-second H.265 test clips at 20 Mbps
(`gfn-probe play-file --size WxH`), and the screen captured: 720p and 1080p play at 30, 60 and 120
fps, 1440p and 4K at 30 and 60. 1440p and 4K at 120 fps are refused when the stream loads ("Resource
Allocation Error", callback 18 with 601), with or without `adaptiveStreaming`. So Settings offers
only what the TV's decoder lists for the chosen codec and size, plus higher frame rates up to
1920x1088 while they fit in the pixel rate the decoder lists (`frame_rates_in` and `bitrates_in` in
`crates/gfn-app/src/settings.rs`). A saved choice beyond that is lowered when Settings load. A TV
without the file is offered everything, as before.

The pipeline allocates the decoder against the declared `adaptiveStreaming` envelope, not the stream
(PlxNative `docs/webos10-resource-allocation.md`). An OLED48A16LA (webOS 6.6) also refused 1440p120
declared as it is, but plays it declared as `3840x2160@60`, the 4K resource it has, which has the
pixel rate: 120 fps arriving, about 30 ms display lag (22–40 ms over 5-second windows), H.265 HDR,
through the decoder restarts at HDR/SDR changes, at up to 79 Mbps with no packet lost. So frame rates
above 60 are offered up to 2560x1440 while they fit the pixel rate, and the app declares a 4K60
envelope for any picture bigger than Full HD at more than 60 fps (`crates/gfn-sink/src/starfish.rs`).
A TV that refuses it ends the stream with a message.

Bitrates: the same TV lists 50 Mbps for H.265 and AV1, and with 50 allowed the server sent at most
about 41. With 100 allowed it sent up to 81 Mbps (1440p120 and 4K60 HDR) over 5 GHz Wi-Fi, with no
packet lost, no gap and at most two packets repaired by error correction per session, and 4K60 HDR's
display lag was about 61–64 ms against 65–90 at 50. So every bitrate up to GeForce NOW's 100 Mbps is
offered; the default stays 50 for the 512 KiB receive buffer ([Wi-Fi](#wi-fi)), about 40 ms of
video at 100 Mbps.

## Wi-Fi

Over Wi-Fi the stream stuttered about every half second: the network paused (gaps of about 480 ms
between packets on the UM7400, 235 ms on the C9, measured at the socket), while over Ethernet it was
smooth. On the UM7400 the cause is the TV listening for Wi-Fi Direct peers (phones that want to share
their screen), which takes the radio off the network's channel again and again. With listening off
the longest ping fell from 463 ms to 7 ms. The app switches only listening off during a stream and
back on afterwards, so phones can't find the TV to share their screen until the stream ends.

Other limits:
- The TV limits an app's UDP receive buffer to 512 KiB, about 80 ms of video at 50 Mbps. The core's
  own receive thread keeps up with that: at 40 to 50 Mbps over 5 GHz Wi-Fi no packet was dropped for
  a full buffer, so the default bitrate is 50 Mbps (it was 20). The server streams below it when the
  game or the network asks for less.
- Pauses that are not the TV's: on 5 GHz (channel 149, −58 dBm, 526 Mbit/s link), with power saving
  off, Wi-Fi Direct not listening and no scan in hours, the network still went quiet for 100 to 350
  ms now and then, with a few packets lost and repaired. That points at the router or the rest of
  the network. Taking a screenshot of the TV or reading its state during a game also makes it
  stutter, so tests don't do that while playing.
- Receiving and decrypting video takes about 0.3 ms of one core per packet on the UM7400. In It Takes
  Two at 1080p60 that was three quarters of a core for 24 Mbps of video, with no frame dropped. All of
  it runs on one thread, so a much higher bitrate may not fit.
- The UM7400's Wi-Fi handles 5 GHz (802.11ac), but only channels 36 to 48 and 149 to 165: it doesn't
  see a router on channels 52 to 144.

## Lost packets

The server adds error-correction packets to each frame, on its own about two, with which one or two
lost packets are repaired. A longer burst isn't, and the picture stands still until a new keyframe arrives:
about 130 ms in Assassin's Creed III, 132 times in 13 minutes of a bad evening and once in 7 minutes of
a good one. The TV's kernel dropped nothing, so those packets were lost on the way to it.

OpenNOW's engine asks for the missing packets again and waited 52 ms for them before asking for the
keyframe. In eight recorded sessions not one came back, nor did any packet arrive out of order that
late. So after two gaps without an answer the wait is 12 ms, and one gap in 16 still waits in full in
case the server starts answering. The gap is also noticed at the frame's own last packet instead of at
the next frame, 16 ms earlier at 60 fps. Each gap leaves an `NVST packet gap` line in the log. Dropping packets on
purpose in Cyberpunk 2077, the picture stands still for about 69 ms instead of 115.

Better still is to repair the burst. The server ignores the amount asked for in `vqos[0].fec`, but
takes it from `vqos[0].bllFec.minRequiredFecPackets` and `repairMinPercent`, even with `bllFec` off.
The app asks for 15%, and for at least 6 packets with each frame from about 26 Mbps at 60 fps, fewer
below that. Of 99 recorded losses, 47 were of up to 6 packets and 21 of up to 2. With 6 packets
dropped on purpose every 2.5 s, 14 of 15 bursts went by without a pause. It costs about 10% more data.

## NDL on webOS 5 and later

NDL DirectMedia has two interfaces. The first (`NDL_DirectVideo*`) plays H.264 only, and an OLED48A16LA
(webOS 6.6) no longer has it. The second (`NDL_DirectMediaLoad`, webOS 5 and later) takes H.264, H.265 and
AV1. `crates/gfn-sink/src/ndl.rs` looks for both, prefers the second and falls back to Starfish.

- **Delay.** NDL shows a frame when the decoder has it, without the pipeline Starfish keeps in between. At
  4K60 the player holds 0 or 1 frames. It has no callback per frame shown, so the display lag in the log is
  an estimate from that (frames held, times a frame's length), not to be compared with Starfish's.
- **HDR** is told apart by the stream's header (H.265 Main 10) and announced with
  `NDL_DirectVideoSetHDRInfo`. NVIDIA's keyframes carried no mastering metadata in any session logged, so
  the app states BT.2020 and 1000 nits.
- **Smoothing.** With nothing held back, a frame that Wi-Fi delivers late shows as a stutter. The pacer plays
  each frame one or two frame lengths after the earliest arrival its sender timestamp allows. With one, 0.6
  to 1.3% of frames still came too late at 4K60, most of them in busy scenes.
- **In the app.** From a frame's last packet to the player took 3 to 5 ms in busy 4K scenes (26 at most) and
  0.4 ms in calm ones, out of the 17 ms that one frame of smoothing allows. The receive loop read each whole
  frame twice, a byte at a time, to find a closing delimiter and to tell a keyframe. One pass that looks at
  every third byte finds the same in about an eighth of the time (165 KB frames, on a PC and as ARM code
  under emulation; not yet measured on a TV). `by-2/4/8/+ms=` in the log counts late frames by how many
  milliseconds they missed the margin.
- **Choppy in one game only** was the game's own frame generation, twice: the server sent 60 frames a second
  and none was lost. `repeats=` in the log estimates the frames that only repeat the one before.
- **4K at 120 fps** is refused by nothing but too much for the decoder: with a 60 Hz panel it logged
  about 1,700 errors in 75 s and looked far worse. It isn't offered.

## A game that was quit

When the player quits a game, the server sends control message `0x0109` with the reason `0x80030023`
(Moonlight's `NVST_DISCONN_SERVER_TERMINATED_CLOSED`) and the pictures stop. The app ends the stream on that
message. Should it not come, two seconds without a picture make the app ask the service whether the session
is over. Before this it took the silence for a lost connection.

## Losing the connection

In Resident Evil 4, 74 minutes into a session, the server stopped sending: not one packet more, while
the TV's network and NVIDIA's session service still answered. Why isn't known. The engine waited 8 s,
asked for a keyframe on the same connection, waited 8 s more and gave up, and the app then released the
seat, which closed the game.

The game goes on in the cloud for a while after its stream is lost, some five minutes by NVIDIA's user
guide. So once the engine has given up, the app takes the same seat up again (`session.claim`, then a new
stream) instead of releasing it. It never asks for a new one.

It asks little on purpose, so as not to look like a client that hammers the service. The engine first
gives a silent connection its 16 s, with no request at all; one that closed is replaced at once. Then the
seat is asked for at most three times, after 2, 4 and 8 s (OpenNOW's own app allows eight), and the count
starts again only once a stream has lasted a minute. Attempts that never left the TV because it has no
network don't count; those go on for 2 minutes. It stops at once if the service says the session is over
or the user presses Back.

A first version asked at 8 s of silence and then every 2 s. In a 12 s cut the seat was granted but the new
stream got no picture, and every later request was answered with a 500.

Tried on the TV with Resident Evil 4:

| Cut | What happened |
|---|---|
| Game server unreachable for 12 s | The old connection closed when the network came back; the same game went on |
| No internet for 25 s, right after the one above | Lost: the service answered `410 Gone`, `SESSION_TERMINATED_BY_ANOTHER_CLIENT` |
| No internet for 25 s, in a new session | The same game went on, 10 s or less after the internet came back |
| No internet for 25 s, again in that session | The same |

Each return took one request that reached the service. The one that failed isn't explained; by its name, the
answer is for a session ended from another device. The app takes it for final the first time.

Cutting the route to the server on purpose showed a second way to lose a game: one send that failed
ended the stream at once. While the network is away a failed send now counts as a lost packet.

## Xbox controllers over Bluetooth

A paired Xbox One controller (model 1708) didn't connect when it was switched on, only after forgetting
it and pairing it again: "Failed to connect with remote device".

- **The app's part.** It calls paired controllers every 15 s, for those that wait to be called. An Xbox
  controller calls the TV itself, and while it is off each call keeps the TV's side "connecting" for about
  22 s of every 31. The app no longer calls Xbox controllers on its own.
- **The TV's part.** After the TV has been switched off, a paired controller calls it, is recognised and
  encrypts the link, and then nothing happens until it gives up 14 s later.
  [xPads](https://github.com/notpixxl/xpads-webos) reports the same. The TV's own Bluetooth trace
  (`adapter/internal/setTrace`) shows why: the controller announces three pages of features, the stack
  (Bluedroid) knows of two, drops the answer (`btm_read_remote_ext_features_complete page=3 unknown`) and
  holds the connection until it has the features. Pairing teaches it what it needs by another way, but only
  in memory, so it lasts until the TV is switched off.
- **The way round.** The stack does go on when the TV's chip turns the question down (status `0x0c`), and
  the chip does that while the link closes. So every 4 s the app closes the link and asks, through
  `adapter/internal/sendHciCommand`: HCI Disconnect, then Read Remote Extended Features. The controller
  calls again by itself half a second later and is let in, 1.3 s in all when measured. The TV then
  remembers it until it is switched off, and the app stops once the controller has connected.
- **The page asked for matters.** It has to be one no controller has (255). The chip answers the real ones
  from memory in 0.5 ms, even while the link closes: 98 such questions over two closing links were all
  answered. For page 255 it has to ask the controller, 4 to 9 ms.
- **What it assumes.** The service doesn't tell whether there is a link, so the app acts without knowing;
  without one nothing goes on the air. The link number is the one the UM7400's chip gives: 50, plus one for
  each other classic Bluetooth device connected, and only 50 has been seen. If another device is lost right
  after, the app stops doing it.
- **Never ask in bulk.** Forty questions at once made the TV restart its Bluetooth service.
- **What didn't help.** Calling the controller, making the TV visible, and `device/setState` with `trusted`,
  which is refused: "not supported by the stack or device".
- **Another computer.** An Xbox One controller remembers one Bluetooth host. Paired with a PC it forgets the
  TV, and has to be forgotten and paired there again.

## Controller vibration

The game sends `controller-rumble` (strength of each motor and how long). The app passes it on to
controllers whose kernel driver offers force feedback (`FF_RUMBLE` on the evdev node), as xpad does for
Xbox controllers on USB, at most once every 40 ms per controller (`crates/gfn-input/src/rumble.rs`).
Settings has a switch for it.

Controllers over Bluetooth don't vibrate on the UM7400, and no way round was found:

- The TV's Bluetooth stack (MediaTek's Bluedroid, in `webos-bluetooth-service`) runs in user space and
  makes each controller through `/dev/uhid`, with the hid-generic driver: no force feedback.
- The Xbox rumble report (id 3, motors 0 to 100, as Linux's hid-microsoft sends it) written to the
  controller's `hidraw` node is taken without error, and the controller doesn't move.
- The service's own `hid/internal/sendData` and `hid/internal/setReport` (type `output`) answer
  `returnValue: true` with the same report, with and without its id: nothing either.

A generic USB receiver (Zikway `3537:1041`, GameSir T4n Lite) shows up as a HID gamepad without force
feedback. The same controller on a USB-C cable presents itself as an Xbox 360 controller (xpad).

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
- **`-5: ipk verified failed`.** Two people got this error from webOS Dev Manager on a phone, one of them
  with 1.0.0.
  The TV unpacks a package with GNU tar 1.17 before it installs it, and webOS 5 takes tar's warnings
  for errors. Every file in ours was dated 1970, for the same inputs to always give the same bytes, and tar
  warned of an "implausibly old time stamp". webOS 4.10 prints the same warning and installs it anyway.
  [Other](https://github.com/Simon34545/lginputhook/issues/38)
  [projects](https://github.com/danielthejoker18/FreeMyTvWebOS/issues/8) had the same error on webOS 5.3
  and 5.6. Files are now dated 2010, which is also before the 2020 a TV goes back to when it loses its
  clock: a date past the TV's gives the error too. It hasn't been tried on a webOS 5 TV of our own.
- **Opening again.** The TV closes an app while it replaces it, so something else has to open the new
  one: a shell in a session of its own, which the TV leaves running. On the UM7400 the whole update
  takes about 11 seconds.
- **Not tried yet.** This was tested on a rooted TV, as the app's unprivileged user inside its sandbox.
  A TV in Developer Mode without root gives the app the same tool and user, but none was at hand.
  Before offering **Update now** the app asks for the list of installed apps, which takes the same
  permission; if that is refused it shows the QR code.

## Memberships

The core's `account.subscription.get` asks the service for the account's membership, and alliance
partners answer it too (Digevo: `ULTIMATE` and `PERFORMANCE`). Besides the tier and the play time it
lists every size and frame rate the membership includes: 71 for Ultimate, up to 5120×2880 at 60 fps
and 3840×2160 at 120; Performance stops at 2560×1600 at 60 fps. Settings offer a resolution only
when one of those sizes covers it, and frame rates up to the most they give it, on top of what the
decoder takes. My account shows the tier, the hours left of the period's total (Ultimate: 100, the
Performance account tried: 25), when the period ends and the best picture: at each size people know
(4K, 1440p, 1080p, 720p), the most frames a second, leaving out a size that gives no more than a
bigger one.

Each account keeps its own settings in `stream-settings-<user id>.json`, beside the TV's
`stream-settings.json`, which a new account starts from and which keeps the language. A value a
membership lowered is shown lowered but saved as chosen, so it comes back on an account that
includes it.

## Diagnostics report

Settings → General → Diagnostics makes a text report: the app's version, provider, membership and
settings; the TV's model, firmware, kernel, memory and load; its address and Wi-Fi signal (not the
network's name); the names and USB ids of its input devices (not their addresses); the decoder's
list; and the last three runs' logs, oldest first. Each line is scrubbed: e-mail addresses, six-pair
device addresses and long runs of mixed letters and digits (keys, tokens) are replaced, and lines
that mention an SSID, a password or an authorization are left out. The core's own log, which holds
account details, is not included. On the UM7400 it was about 2 MB.

A phone downloads it from the TV: a web server on port 8080 (or any free one) answers only at
`/<key>`, where the key is 8 characters from 31 that can't be mistaken for one another (about 40
bits), new each time. A wrong address waits half a second before its 404, the server stops when the
window closes or after 15 minutes, and it never runs during a game. The window shows the address
and a QR code of it. Downloaded from a computer on the same Wi-Fi, the report arrived whole; a wrong
key got a 404, and once the window closed the port refused connections.

## Verifying a fix

The TV's own frame counters keep counting while the picture is frozen, so they can't show a freeze.
Fixes were checked by taking screen captures during playback and comparing them:

```sh
luna-send -n 1 luna://com.webos.service.tv.capture/executeOneShot \
  '{"path":"/tmp/shot.jpg","method":"DISPLAY","width":1920,"height":1080,"format":"JPEG"}'
```

To record the frames around a stop in a real game, create `/tmp/io.github.gfnwebos.record` on the TV
before starting the game; they are kept in `/tmp/io.github.gfnwebos.stopped`.
