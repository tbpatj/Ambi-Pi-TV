#!/usr/bin/env bash
# Install or upgrade ambi-pi on the Raspberry Pi as a systemd service.
# Run on the Pi:   sudo ./install-pi.sh ./ambi-pi-backend
# (scripts/deploy-pi.sh copies both files over and runs this for you.)
#
# Installs to /opt/ambi-pi (binary, config.json, update state) and enables
# ambi-pi.service, which starts at boot, restarts the server if it dies and
# stops it cleanly (LEDs off) on `systemctl stop ambi-pi`.
set -euo pipefail

bin="${1:-./ambi-pi-backend}"
dir=/opt/ambi-pi

if [ "$(id -u)" -ne 0 ]; then
	echo "run with sudo" >&2
	exit 1
fi
if [ ! -f "$bin" ]; then
	echo "binary not found: $bin" >&2
	exit 1
fi

chmod +x "$bin"
if ! out="$("$bin" --version 2>&1)"; then
	echo "$bin doesn't run on this Pi:" >&2
	echo "  $out" >&2
	echo "  file:    $(file -b "$bin" 2>/dev/null || echo '?') ($(stat -c %s "$bin") bytes)" >&2
	echo "  machine: $(uname -m), userland: $(getconf LONG_BIT)-bit, $(ldd --version 2>&1 | head -n1)" >&2
	exit 1
fi
echo "installing $out"

install -d "$dir"
systemctl stop ambi-pi 2>/dev/null || true
install -m 0755 "$bin" "$dir/ambi-pi-backend"

# First install: carry over a config from next to the binary, if any.
src_dir="$(cd "$(dirname "$bin")" && pwd)"
if [ ! -f "$dir/config.json" ] && [ -f "$src_dir/config.json" ]; then
	cp "$src_dir/config.json" "$dir/config.json"
	echo "copied existing config.json"
fi

cat > /etc/systemd/system/ambi-pi.service <<'UNIT'
[Unit]
Description=Ambi-Pi LED server
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
WorkingDirectory=/opt/ambi-pi
ExecStart=/opt/ambi-pi/ambi-pi-backend
# Root is needed for rpi_ws281x (PWM/DMA) and to replace the binary on update.
User=root
Restart=always
RestartSec=2
# SIGTERM lets the server turn the LEDs off and release the hardware.
KillSignal=SIGTERM
TimeoutStopSec=10

[Install]
WantedBy=multi-user.target
UNIT

systemctl daemon-reload
systemctl enable ambi-pi >/dev/null
systemctl restart ambi-pi
sleep 2
systemctl --no-pager --lines=5 status ambi-pi || true
echo
echo "Installed $("$dir/ambi-pi-backend" --version). Logs: journalctl -u ambi-pi -f"
