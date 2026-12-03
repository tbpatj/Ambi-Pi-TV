#!/usr/bin/env bash
# Copy the Pi build to a Raspberry Pi and install it as a service.
#
#   scripts/deploy-pi.sh pi@10.0.0.10
#   TARGET=armv7-unknown-linux-gnueabihf scripts/deploy-pi.sh pi@raspberrypi.local
#
# Build first with scripts/build-pi.sh. Asks for the Pi's sudo password.
set -euo pipefail

host="${1:?usage: scripts/deploy-pi.sh user@pi-host}"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
target="${TARGET:-aarch64-unknown-linux-gnu}"
bin="$root/target/$target/release/ambi-pi-backend"

[ -f "$bin" ] || { echo "no build at $bin; run scripts/build-pi.sh first" >&2; exit 1; }

remote_dir="ambi-pi-install"
ssh "$host" "mkdir -p $remote_dir"
scp "$bin" "$root/scripts/install-pi.sh" "$root/scripts/setup-usb-gadget.sh" "$host:$remote_dir/"
ssh -t "$host" "cd $remote_dir && sudo bash ./install-pi.sh ./ambi-pi-backend"
