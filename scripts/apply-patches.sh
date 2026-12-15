#!/usr/bin/env bash
# Applies patches/*.patch to the OpenNOW submodule; those already applied are left alone.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root/vendor/OpenNOW"
for patch in "$root"/patches/*.patch; do
    if git apply --reverse --check "$patch" 2>/dev/null; then
        continue
    fi
    git apply "$patch"
    echo "applied $(basename "$patch")"
done
