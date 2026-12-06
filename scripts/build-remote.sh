#!/usr/bin/env bash
# 在远程 Linux 构建机上编译（本机只编辑文件）。
#
#   BUILD_HOST=my-build-host ./scripts/build-remote.sh check
#   BUILD_HOST=my-build-host ./scripts/build-remote.sh build --release
#
# 环境变量：
#   BUILD_HOST  必填，ssh 可达的主机名
#   REMOTE_DIR  远程目录，默认 micasa
set -euo pipefail

HOST="${BUILD_HOST:?请先设置 BUILD_HOST 环境变量}"
REMOTE_DIR="${REMOTE_DIR:-micasa}"
TARGET="${TARGET:-x86_64-pc-windows-msvc}"

ACTION="${1:-check}"
shift || true

echo "==> rsync -> ${HOST}:${REMOTE_DIR}"
rsync -az --delete \
  --exclude target \
  --exclude .git \
  ./ "${HOST}:${REMOTE_DIR}/"

EXTRA=""
if [ "$#" -gt 0 ]; then
  EXTRA="$(printf '%q ' "$@")"
fi

# check/clippy 用本机 linker 即可；出 exe 必须走 xwin 提供的 MSVC 链接器
if [ "${ACTION}" = "build" ] || [ "${ACTION}" = "package" ]; then
  CARGO="~/.cargo/bin/cargo xwin build"
else
  CARGO="~/.cargo/bin/cargo ${ACTION}"
fi

echo "==> ${CARGO} --target ${TARGET} ${EXTRA}"
ssh "${HOST}" "cd ~/${REMOTE_DIR} && exec ${CARGO} --target ${TARGET} ${EXTRA}"
