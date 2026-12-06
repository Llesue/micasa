#!/usr/bin/env bash
# 构建 Micasa 便携版 ZIP。需要先构建 dist/micasa.exe。
#
#   ./scripts/build-portable.sh
#
# 产物：dist/Micasa-<version>-portable-x64.zip
set -euo pipefail

cd "$(dirname "$0")/.."

version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)"
if [ -z "${version}" ]; then
    echo "error: cannot read version from Cargo.toml" >&2
    exit 1
fi

app="${APP_EXE:-$PWD/dist/micasa.exe}"
if [ ! -f "${app}" ]; then
    echo "error: ${app} not found; build the app first" >&2
    exit 1
fi

for f in README.md README.en.md LICENSE THIRD_PARTY_NOTICES.md RELEASE_NOTES.md assets/screenshot.jpg assets/micasa-logo.svg; do
    if [ ! -f "$f" ]; then
        echo "error: $f not found" >&2
        exit 1
    fi
done

name="Micasa-${version}-portable-x64"
out="$PWD/dist/${name}.zip"
stage="$(mktemp -d)"
trap 'rm -rf "${stage}"' EXIT

mkdir -p "${stage}/${name}"
cp "${app}" "${stage}/${name}/micasa.exe"
# 空 ini 触发便携模式：配置写在 exe 旁边。
: > "${stage}/${name}/micasa.ini"
mkdir -p "${stage}/${name}/assets"
cp README.md README.en.md LICENSE THIRD_PARTY_NOTICES.md RELEASE_NOTES.md "${stage}/${name}/"
cp assets/screenshot.jpg assets/micasa-logo.svg "${stage}/${name}/assets/"

rm -f "${out}"
python3 - "${stage}/${name}" "${out}" <<'PY'
import os
import sys
import zipfile

src, out = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    for root, dirs, files in os.walk(src):
        dirs.sort()
        for f in sorted(files):
            path = os.path.join(root, f)
            arc = os.path.relpath(path, os.path.dirname(src))
            info = zipfile.ZipInfo.from_file(path, arc)
            info.compress_type = zipfile.ZIP_DEFLATED
            with open(path, "rb") as fh:
                z.writestr(info, fh.read(), compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)
PY

ls -l "${out}"
sha256sum "${out}"
