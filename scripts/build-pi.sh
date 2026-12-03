#!/usr/bin/env bash
# Build the Raspberry Pi binary with the frontend embedded in it.
#
#   scripts/build-pi.sh                 # 64-bit Raspberry Pi OS
#   TARGET=armv7-unknown-linux-gnueabihf scripts/build-pi.sh   # 32-bit OS, Pi 2 and later
#   TARGET=arm-unknown-linux-gnueabihf scripts/build-pi.sh     # Pi Zero / Zero W / Pi 1
#
# The Pi Zero build (ARMv6) leaves out camera support: it only takes samples
# from the desktop companion over USB.
#
# Output: target/$TARGET/release/ambi-pi-backend
# Needs pnpm, Docker and cross (cargo install cross --git https://github.com/cross-rs/cross).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
target="${TARGET:-aarch64-unknown-linux-gnu}"
case "$target" in
	arm-unknown-linux-gnueabihf) features=(--no-default-features --features rpi) ;;
	*) features=(--features rpi) ;;
esac

echo "==> Building frontend"
(
	cd "$root/ambi-pi-frontend"
	pnpm install --frozen-lockfile
	pnpm build
)

echo "==> Copying frontend into ambi-pi-server/web"
rm -rf "$root/ambi-pi-server/web"
cp -R "$root/ambi-pi-frontend/build" "$root/ambi-pi-server/web"

echo "==> Building server for $target"
# From the workspace root, where Cross.toml is.
(
	cd "$root"
	cross build --release -p ambi-pi-backend "${features[@]}" --target "$target"
)

echo "==> Done: target/$target/release/ambi-pi-backend"
