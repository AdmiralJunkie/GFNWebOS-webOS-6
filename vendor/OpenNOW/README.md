# OpenNOW, as used by GFNwebOS

This folder holds the parts of [OpenNOW](https://github.com/OpenCloudGaming/OpenNOW) that GFNwebOS is
built on, by Zortos and contributors, under the MIT licence in [LICENSE](LICENSE):

- `native/opennow-core`: sign-in, the library, sessions and the queue, without the services only a
  desktop app uses;
- `native/opennow-streamer`: the streaming engine (transport, audio and input), without the desktop
  platforms, and the Opus sources it ships in `vendor/audiopus-sys`.

They were taken from commit `055ee58e` of Błażej Pachut's webOS branch
([duffpl/OpenNOW](https://github.com/duffpl/OpenNOW), 17 October 2026), which is OpenNOW 1.0.2
(`bee18c11`) plus its webOS support. Nothing is downloaded from either project to build GFNwebOS.

GFNwebOS's own changes are made here directly; [docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md#opennow)
lists them, and `git log -- vendor/OpenNOW` shows each one.

## Taking a change from upstream

Paths are the same as in OpenNOW, so a commit of theirs applies from this folder:

```sh
curl -L https://github.com/OpenCloudGaming/OpenNOW/commit/<commit>.patch | git apply --3way --directory=vendor/OpenNOW --include='vendor/OpenNOW/native/opennow-core/*' --include='vendor/OpenNOW/native/opennow-streamer/*'
```

Then run the tests in [docs/BUILDING.md](../../docs/BUILDING.md#tests).
