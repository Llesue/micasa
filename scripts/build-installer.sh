#!/usr/bin/env bash
# 构建 Micasa 安装包。需要先构建 dist/micasa.exe。
#
#   ./scripts/build-installer.sh
#
# 依赖：makensis（Debian/Ubuntu: apt-get install nsis）
set -euo pipefail

cd "$(dirname "$0")/.."

version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)"
if [ -z "${version}" ]; then
    echo "error: cannot read version from Cargo.toml" >&2
    exit 1
fi

app="$PWD/dist/micasa.exe"
if [ ! -f "${app}" ]; then
    echo "error: ${app} not found; build the app first" >&2
    exit 1
fi

if ! command -v makensis >/dev/null 2>&1; then
    echo "error: makensis not found (apt-get install nsis)" >&2
    exit 1
fi

out="$PWD/dist/MicasaSetup-${version}.exe"
rm -f "${out}"

makensis -V2 -INPUTCHARSET UTF8 \
    -DAPP_EXE="${app}" \
    -DAPP_VERSION="${version}" \
    -DOUT_FILE="${out}" \
    installer/micasa.nsi

ls -l "${out}"
