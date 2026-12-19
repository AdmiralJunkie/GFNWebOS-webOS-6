#!/usr/bin/env python3
"""Build the webOS Homebrew Channel repository for a released .ipk.

Writes a static site that the Homebrew Channel can use as an extra repository
(Settings > Extra repositories > the site's apps.json URL):

    apps.json                    the repository index: one package
    <id>.manifest.json           that package's manifest: version, ipk URL and sha256
    icon.png                     the listing icon
    description.html             the detail page text
    index.html                   a short page for people who open the site in a browser

The formats are the ones the official repository (repo.webosbrew.org) serves and the Homebrew
Channel reads: `packages[]` with id, title, iconUri, manifestUrl and shortDescription, and a
manifest with id, version, type, title, iconUri, ipkUrl and ipkHash.sha256 (webosbrew/apps-repo,
content/schemas/api/PackageManifest.schema). The channel resolves relative URLs against the repository
URL, but binds iconUri straight to an <img>, so every URL here is absolute.

The ipk itself stays on the GitHub release. The channel downloads it from ipkUrl, follows the
redirect, and refuses to install it if its sha256 differs from the manifest's, so the manifest must
be rebuilt whenever a release's ipk changes. CI does that after every release.
"""

import argparse
import hashlib
import html
import io
import json
import shutil
import tarfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

SHORT_DESCRIPTION = "Unofficial native GeForce NOW client for LG webOS TVs, tuned for 2021+ models"

DESCRIPTION = """\
<p>An unofficial, native GeForce NOW client for LG webOS TVs, built on OpenNOW. It hands the stream
to the TV's own hardware decoder instead of running in a browser.</p>
<p>This is a fork of <a href="https://github.com/Maurxp/GFNwebOS">GFNwebOS</a> that adds support for
webOS 5 and newer (2020 and later TVs). It is in testing: please report what works on your TV.</p>
<p>You need your own GeForce NOW account. 4K and HDR need a membership that includes them.</p>
<p>Not affiliated with, endorsed by or sponsored by NVIDIA or LG Electronics.</p>
"""


def ar_members(data: bytes):
    """The members of an `ar` archive, the container an ipk is."""
    if not data.startswith(b"!<arch>\n"):
        raise SystemExit("not an ipk: missing the ar header")
    pos = 8
    while pos + 60 <= len(data):
        header = data[pos:pos + 60]
        name = header[:16].decode().strip().rstrip("/")
        size = int(header[48:58].decode().strip())
        pos += 60
        yield name, data[pos:pos + size]
        pos += size + (size & 1)


def read_appinfo(ipk: bytes) -> dict:
    for name, body in ar_members(ipk):
        if name.startswith("data.tar"):
            with tarfile.open(fileobj=io.BytesIO(body)) as tar:
                for member in tar.getmembers():
                    path = member.name.lstrip("./")
                    if path.startswith("usr/palm/applications/") and path.endswith("/appinfo.json"):
                        return json.load(tar.extractfile(member))
    raise SystemExit("the ipk has no usr/palm/applications/<id>/appinfo.json")


def build(ipk_path: Path, base_url: str, repo: str, tag: str, out: Path) -> dict:
    ipk = ipk_path.read_bytes()
    app = read_appinfo(ipk)
    app_id, version = app["id"], app["version"]
    if tag.lstrip("v") != version:
        raise SystemExit(f"release {tag} holds version {version}: refusing to publish a mismatched manifest")

    base = base_url.rstrip("/") + "/"
    source = f"https://github.com/{repo}"
    manifest_name = f"{app_id}.manifest.json"

    manifest = {
        "id": app_id,
        "version": version,
        "type": app.get("type", "native"),
        "title": app["title"],
        "appDescription": app.get("appDescription", ""),
        "iconUri": base + "icon.png",
        "sourceUrl": source,
        "rootRequired": False,
        "ipkUrl": f"{source}/releases/download/{tag}/{ipk_path.name}",
        "ipkHash": {"sha256": hashlib.sha256(ipk).hexdigest()},
        "ipkSize": len(ipk),
    }
    index = {
        "paging": {"page": 1, "count": 1, "maxPage": 1, "itemsTotal": 1},
        "packages": [{
            "id": app_id,
            "title": app["title"],
            "iconUri": base + "icon.png",
            "manifestUrl": base + manifest_name,
            "fullDescriptionUrl": base + "description.html",
            "shortDescription": SHORT_DESCRIPTION,
            "category": "game",
            "pool": "main",
            "sourceUrl": source,
            "manifest": manifest,
        }],
    }

    out.mkdir(parents=True, exist_ok=True)
    (out / "apps.json").write_text(json.dumps(index, indent=2) + "\n")
    (out / manifest_name).write_text(json.dumps(manifest, indent=2) + "\n")
    (out / "description.html").write_text(DESCRIPTION)
    shutil.copyfile(ROOT / "pkg" / "largeIcon.png", out / "icon.png")
    (out / ".nojekyll").write_text("")
    repo_url = html.escape(base + "apps.json")
    (out / "index.html").write_text(f"""<!doctype html>
<meta charset="utf-8">
<title>{html.escape(app["title"])} - Homebrew Channel repository</title>
<h1>{html.escape(app["title"])} {html.escape(version)}</h1>
{DESCRIPTION}
<h2>Install with the webOS Homebrew Channel</h2>
<ol>
<li>Open the Homebrew Channel on your TV and go to <b>Settings</b>.</li>
<li>Under <b>Extra repositories</b>, add <code>{repo_url}</code>.</li>
<li>Go back: <b>{html.escape(app["title"])}</b> is now in the app list. Open it and choose <b>Install</b>.</li>
</ol>
<p>Updates appear in the Homebrew Channel when a new release is published.
<a href="{html.escape(source)}">Source code and releases</a>.</p>
""")
    return manifest


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--ipk", type=Path, required=True)
    parser.add_argument("--base-url", required=True, help="where the site is served, e.g. https://owner.github.io/repo/")
    parser.add_argument("--repo", required=True, help="OWNER/REPO that holds the release")
    parser.add_argument("--tag", required=True, help="the release tag, e.g. v1.4.1")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    manifest = build(args.ipk, args.base_url, args.repo, args.tag, args.out)
    print(json.dumps(manifest, indent=2))


if __name__ == "__main__":
    main()
