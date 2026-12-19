# Contributing

[← Back to the README](../README.md)

Reports, fixes and tests on other TVs are welcome, in English or Spanish.

*Los reportes, correcciones y pruebas en otros televisores son bienvenidos, en inglés o en español.*

## Reporting a problem

Open an [issue](https://github.com/Maurxp/GFNwebOS/issues) and say:

- the TV's model and webOS version, and whether it is rooted or in Developer Mode;
- the app's version, from the bottom of Settings;
- what you did, what you expected and what happened;
- for a picture or lag problem: the game, Wi-Fi or Ethernet, and a photo of the stats overlay (Red key).

The app's log is `/tmp/io.github.gfnwebos.log` on the TV. It points to
`/media/developer/io.github.gfnwebos-data/logs/run-0.log`, which outlives a restart of the TV: the
same folder keeps the last three runs (`run-1.log` is the one before), up to 3 MB each, and the
stream's ping, losses and display lag every 10 seconds. Look through it before posting: leave out
your e-mail address and anything else that is yours.

Found a security problem? Follow [SECURITY.md](SECURITY.md) instead.

## Trying it on another TV

The most useful help is a report from a model that isn't in the
[list](../README.md#supported-tvs): whether the app opens, signs in, plays in SDR and HDR, and what the
stats overlay shows. A report that all is well counts too.

## Changing the code

1. Read [BUILDING.md](BUILDING.md) to build it, and [ARCHITECTURE.md](ARCHITECTURE.md) to find your way.
   Most of the UI can be worked on in the desktop simulator, without a TV.
2. For anything big, open an issue first, so the work isn't done twice or in a direction that won't
   be merged.
3. Keep a pull request to one subject, against `main`, and say how you tested it and on which TV.

Before sending it:

- `cargo test --workspace --features gfn-app/sim` passes.
- Every text on screen is in **English and Spanish**, with `tr!` or `trf!`.
- A change to `vendor/OpenNOW` is listed in [ARCHITECTURE.md](ARCHITECTURE.md#opennow).
- If users will notice the change, it has a short line under `[Unreleased]` in
  [CHANGELOG.md](../CHANGELOG.md), in both languages.
- It works with the remote alone: every control can be reached with the arrows.
- Nothing personal is in it: accounts, tokens, addresses of your network, or pictures showing them.

The app runs on a small ARM processor beside a live stream, so performance counts as correctness:
measure before and after anything that runs on every frame.

## Licence of contributions

GFNwebOS is licensed under the GPL-3.0-or-later, and contributions are accepted under the same licence.
Code taken from another project needs a compatible licence and its line in
[THIRD-PARTY-NOTICES.md](../THIRD-PARTY-NOTICES.md).
