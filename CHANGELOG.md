# Changelog

Every release of GFNwebOS, newest first. The section of a version is also its release notes on
GitHub and in the app's "New version" window on the TV, so keep each line short.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and versions follow
[Semantic Versioning](https://semver.org/). How a release is made: [docs/RELEASING.md](docs/RELEASING.md).

## [Unreleased]

## [1.0.0] - 2026-12-14

The first release of GFNwebOS.

### Added
- Spanish (Latin America) interface, with a language choice in Settings that follows the TV's until it is set.
- Game genres and descriptions in the interface's language; games are started in Spanish when they offer it.
- "Who's playing?" account picker: every saved account with its e-mail and provider, and a + to add one.
- The app starts with the account that was used last; choosing another loads its library.
- Sign-in through Digevo and the other regional GeForce NOW operators, besides NVIDIA.
- A server region setting, remembered for each provider, and Steam in Big Picture or desktop mode.
- HDR is requested only for games that have it.
- A mouse driven by the controller or the remote's arrows, for launchers that need a pointer.
- Support for 2019 LG TVs with a Realtek board (k5lp, k3lp), whose app sandbox is repaired at start.
- New app icon and the person button in the library header.

### Fixed
- The picture no longer freezes when a game switches between HDR and SDR (Cyberpunk 2077 does while it starts).
- The picture no longer stops after frames whose header looked like video data.
- No picture at all on the k5lp's decoder: the server is asked for at most 4 reference frames.
- The stream keeps the resolution you chose instead of dropping to 540p.
- Stutter every half second over Wi-Fi: Wi-Fi Direct listening is paused during a stream.
- Even frame timing for the TV's decoder when frames arrive unevenly over Wi-Fi.

[Unreleased]: https://github.com/Maurxp/GFNwebOS/compare/v1.0.0...HEAD
[1.0.0]: https://github.com/Maurxp/GFNwebOS/releases/tag/v1.0.0
