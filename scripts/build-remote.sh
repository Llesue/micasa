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

TARGET_ENV="${TARGET//-/_}"
# lcms2 是 C 源码，需要 clang-cl 以及 Windows SDK 的头文件路径
C_ENV="CC_${TARGET_ENV}=clang-cl CXX_${TARGET_ENV}=clang-cl AR_${TARGET_ENV}=llvm-lib"
CFLAGS_VAL="-imsvc \$HOME/.cache/cargo-xwin/xwin/crt/include -imsvc \$HOME/.cache/cargo-xwin/xwin/sdk/include/ucrt -imsvc \$HOME/.cache/cargo-xwin/xwin/sdk/include/um -imsvc \$HOME/.cache/cargo-xwin/xwin/sdk/include/shared"

echo "==> ${CARGO} --target ${TARGET} ${EXTRA}"
ssh "${HOST}" "cd ~/${REMOTE_DIR} && export ${C_ENV} && export CFLAGS_${TARGET_ENV}=\"${CFLAGS_VAL}\" && exec ${CARGO} --target ${TARGET} ${EXTRA}"
