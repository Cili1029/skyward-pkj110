#!/usr/bin/env bash
set -euo pipefail

trap 'printf "Stopped at line %s: %s\n" "$LINENO" "$BASH_COMMAND" >&2' ERR

if [[ $# -gt 1 ]]; then
    printf 'Usage: bash ports/pkj110/build-wsl.sh [output.img]\n' >&2
    exit 2
fi

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
stock="$root/../官方相关文件/recovery.img"
output="$root/target/PKJ110-622-Skyward-source-ui.img"
if [[ $# -eq 1 ]]; then
    output="$(realpath -m -- "$1")"
fi
tools="$HOME/.local/share/skyward-pkj110"

if [[ "$(uname -s)" != Linux || "$(uname -m)" != x86_64 ]]; then
    printf 'Run this script in x86_64 Ubuntu under WSL.\n' >&2
    exit 2
fi
if [[ -e "$output" ]]; then
    printf 'Output already exists; no new image was built: %s\n' "$output" >&2
    sha256sum -- "$output"
    exit 2
fi
printf '%s  %s\n' '0e7a70cc6c1c0c8ef63763a2b9efd818cb4b4258ba329503bd7d7d212ee69108' "$stock" |
    sha256sum --check

if ! command -v cc >/dev/null || ! command -v make >/dev/null ||
   ! command -v curl >/dev/null || ! command -v unzip >/dev/null ||
   ! command -v lz4 >/dev/null || ! command -v pkg-config >/dev/null; then
    apt=(apt-get)
    if [[ $EUID != 0 ]]; then
        apt=(sudo apt-get)
    fi
    "${apt[@]}" -o APT::Update::Error-Mode=any update
    "${apt[@]}" install -y build-essential ca-certificates curl unzip lz4 pkg-config
fi

mkdir -p -- "$tools"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
if ! command -v rustup >/dev/null; then
    curl --fail --show-error --location --connect-timeout 20 --retry 2 \
        https://sh.rustup.rs --output "$tools/rustup-init.sh"
    sh "$tools/rustup-init.sh" -y --default-toolchain none --no-modify-path
fi

cd -- "$root"
rustup toolchain install 1.100.0 --profile minimal --component clippy --target aarch64-linux-android
cargo install cargo-ndk --version '=4.1.2' --locked

export ANDROID_NDK_HOME="$tools/android-ndk-r29"
ndk_clang="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android30-clang"
if [[ ! -f "$tools/ndk-r29-installed" || ! -x "$ndk_clang" ]]; then
    ndk_zip="$tools/android-ndk-r29-linux.zip"
    ndk_sha1='87e2bb7e9be5d6a1c6cdf5ec40dd4e0c6d07c30b'
    if ! printf '%s  %s\n' "$ndk_sha1" "$ndk_zip" | sha1sum --check --status; then
        curl --fail --show-error --location --connect-timeout 20 --retry 2 \
            https://dl.google.com/android/repository/android-ndk-r29-linux.zip --output "$ndk_zip"
    fi
    printf '%s  %s\n' "$ndk_sha1" "$ndk_zip" | sha1sum --check
    unzip -oq "$ndk_zip" -d "$tools"
    touch "$tools/ndk-r29-installed"
fi
test -x "$ndk_clang"

export SKYWARD_BUILD_DIR="$tools/build"
bash "$root/ports/pkj110/build.sh" "$stock" "$output"
