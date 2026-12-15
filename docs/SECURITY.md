# Security

[← Back to the README](../README.md)

## Supported versions

Fixes go into the [latest release](https://github.com/Maurxp/GFNwebOS/releases/latest) only.

## Reporting a vulnerability

Please don't describe it in a public issue. If the repository's
[Security tab](https://github.com/Maurxp/GFNwebOS/security) shows **Report a vulnerability**, use it:
only the maintainer sees the report. Otherwise open an issue that says only that you have found a
security problem, and you will be given a private way to send the details.

Say which version it is in, how to reproduce it and what someone could do with it. This is a
project made in spare time: expect an answer within a couple of weeks, and credit in the release
notes if you want it.

Problems in GeForce NOW, webOS or the Homebrew Channel belong to their own makers.

## What to know about the app

**Your account.** You sign in on NVIDIA's or your operator's own page, from your phone; the app never
sees your password. It keeps the resulting session on the TV, in
`/media/developer/io.github.gfnwebos-data`, in files that only the app and root can read. They are
**not encrypted**, so anyone with root on the TV can use them. Sign out in the app before giving the
TV away; uninstalling the app leaves that folder behind.

**Connections.** The app talks to GeForce NOW, to your provider's sign-in and, to look for new versions,
to GitHub. It has no analytics of its own and sends nothing to this project.

**Updates.** The app installs a new version only when you choose **Update now**. The package comes from
this repository's GitHub releases over HTTPS, and is installed only if its SHA-256 matches the one
GitHub reports for it. LG's own installer does the rest, with the app's ordinary permissions.

**Root.** The app uses it for one thing: on 2019 Realtek TVs it asks the Homebrew Channel's service to
repair the app's own sandbox. Everywhere else it runs as any other app.
