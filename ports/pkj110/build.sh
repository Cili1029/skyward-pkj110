#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 1 || $# -gt 2 ]]; then
    printf 'Usage: bash ports/pkj110/build.sh <stock-recovery.img> [output.img]\n' >&2
    exit 2
fi

stock="$(realpath -e -- "$1")"
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd)"
if [[ $# -eq 2 ]]; then
    output="$(realpath -m -- "$2")"
else
    output="$root/target/PKJ110-622-Skyward-source-ui.img"
fi
if [[ -e "$output" ]]; then
    printf 'Output already exists: %s\n' "$output" >&2
    exit 2
fi

cd -- "$root"
command -v lz4 >/dev/null || { printf 'Install lz4 on the build host.\n' >&2; exit 1; }
cargo ndk --version

build_dir="${SKYWARD_BUILD_DIR:-$root/target/pkj110}"
port_version="$(bash ports/pkj110/port-version.sh "$output")"
printf 'PKJ110 port version: %s\n' "$port_version"
SKYWARD_PKJ110_VERSION="$port_version" cargo ndk -t arm64-v8a --platform 30 build --locked --release -p skyward --target-dir "$build_dir/recovery"
RUSTFLAGS="-C target-feature=+crt-static" \
    cargo ndk -t arm64-v8a --platform 30 build --locked --release -p skyward-system-init --target-dir "$build_dir/system-init"
cargo build --locked --release -p skyward-pack --target-dir "$build_dir/host"

mkdir -p -- "$(dirname -- "$output")"
packer="$build_dir/host/release/skyward-pack"
staged="$(mktemp -- "$(dirname -- "$output")/.pkj110-622-XXXXXX")"
trap 'rm -f -- "$staged"' EXIT
"$packer" recovery --pkj110-ui \
    --stock "$stock" \
    --binary "$build_dir/recovery/aarch64-linux-android/release/skyward" \
    --system-init "$build_dir/system-init/aarch64-linux-android/release/system-init" \
    --config ports/pkj110/device.toml \
    --font resources/fonts/MiSansVF.ttf \
    --mono resources/fonts/KirkMono-Regular.ttf \
    --mono-license resources/fonts/KirkMono-OFL.txt \
    --out "$staged"
test "$(stat -c %s -- "$staged")" -eq 104857600
mv -T -- "$staged" "$output"
sha256sum -- "$output"
