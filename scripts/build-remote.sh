#!/usr/bin/env bash
# 所有编译工作都在 parasite 上执行，本机只做文件同步与编辑。
#
#   ./scripts/build-remote.sh check
#   ./scripts/build-remote.sh build --release
#   ./scripts/build-remote.sh clippy -- -D warnings
#
# 可用环境变量覆盖：
#   BUILD_HOST  (默认 parasite)
#   REMOTE_DIR  (默认 micasa)
set -euo pipefail

HOST="${BUILD_HOST:-parasite}"
REMOTE_DIR="${REMOTE_DIR:-micasa}"
TARGET="${TARGET:-x86_64-pc-windows-msvc}"

ACTION="${1:-check}"
shift || true

echo "==> rsync -> ${HOST}:${REMOTE_DIR}"
rsync -az --delete \
  --exclude target \
  --exclude .git \
  --exclude '*.md.bak' \
  ./ "${HOST}:${REMOTE_DIR}/"

EXTRA=""
if [ "$#" -gt 0 ]; then
  EXTRA="$(printf '%q ' "$@")"
fi

# check/clippy 用本机 linker 就行；真正出 exe 必须走 xwin 提供的 MSVC 链接器
if [ "${ACTION}" = "build" ] || [ "${ACTION}" = "package" ]; then
  CARGO="~/.cargo/bin/cargo xwin build"
else
  CARGO="~/.cargo/bin/cargo ${ACTION}"
fi

echo "==> ${CARGO} --target ${TARGET} ${EXTRA}"
ssh "${HOST}" "cd ~/${REMOTE_DIR} && exec ${CARGO} --target ${TARGET} ${EXTRA}"
