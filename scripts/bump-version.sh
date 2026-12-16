#!/usr/bin/env bash
# Sets the app's version everywhere it is written: pkg/appinfo.json (the package and what the app
# shows) and the workspace's Cargo.toml and Cargo.lock. See docs/RELEASING.md.
#   scripts/bump-version.sh 1.1.0
set -euo pipefail

version="${1:?usage: scripts/bump-version.sh X.Y.Z}"
version="${version#v}"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "$version is not X.Y.Z (webOS takes exactly three numbers)" >&2; exit 1; }
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

python3 - "$root" "$version" <<'EOF'
import json, pathlib, re, sys
root, version = pathlib.Path(sys.argv[1]), sys.argv[2]

appinfo = root / "pkg/appinfo.json"
info = json.loads(appinfo.read_text(encoding="utf-8"))
info["version"] = version
appinfo.write_text(json.dumps(info, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

cargo = root / "Cargo.toml"
text = cargo.read_text(encoding="utf-8")
text, n = re.subn(r'(?m)^(\[workspace\.package\][^\[]*?^version = )"[^"]*"', rf'\g<1>"{version}"', text)
if n != 1:
    sys.exit("Cargo.toml: no version under [workspace.package]")
cargo.write_text(text, encoding="utf-8")

lock = root / "Cargo.lock"
text = lock.read_text(encoding="utf-8")
text, n = re.subn(r'(?m)^(name = "gfn-[^"]*"\nversion = )"[^"]*"', rf'\g<1>"{version}"', text)
if n == 0:
    sys.exit("Cargo.lock: no gfn-* crates")
lock.write_text(text, encoding="utf-8")

changelog = (root / "CHANGELOG.md").read_text(encoding="utf-8")
if f"## [{version}]" not in changelog:
    print(f"note: CHANGELOG.md has no '## [{version}]' section yet; the release needs one", file=sys.stderr)
EOF
echo "version $version: pkg/appinfo.json, Cargo.toml and Cargo.lock"
