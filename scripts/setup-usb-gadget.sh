#!/usr/bin/env bash
# Make the Pi show up as a USB serial port when plugged into a computer, for
# the "USB link" input (the desktop companion, ambi-desk, sends screen colours
# over it). Run on the Pi, then reboot:
#
#   sudo ./setup-usb-gadget.sh
#   sudo reboot
#
# Plug the computer into the Pi's USB *data* port (on a Pi Zero / Zero W the
# one marked "USB", not "PWR"). The Pi appears as "Ambi-Pi": a COM port on
# Windows 10+, /dev/cu.usbmodem* on macOS. No drivers needed on either.
#
# Only Pis with USB OTG can do this: Zero, Zero W, Zero 2 W, 4 and 5 (on the
# 4 and 5 through the USB-C power port). Safe to run more than once.
set -euo pipefail

if [ "$(id -u)" -ne 0 ]; then
	echo "run with sudo" >&2
	exit 1
fi

# Bookworm moved the boot partition.
config=/boot/firmware/config.txt
[ -f "$config" ] || config=/boot/config.txt
[ -f "$config" ] || { echo "can't find config.txt in /boot/firmware or /boot" >&2; exit 1; }

changed=0

# 1. USB controller in device (peripheral) mode. Appended at the end so it
#    lands in the [all] section whatever filters come before it. Look for
#    our exact line: stock config.txt already has `dtoverlay=dwc2,dr_mode=host`
#    under [cm5], which doesn't apply to this Pi.
if ! grep -qxE 'dtoverlay=dwc2,dr_mode=peripheral' "$config"; then
	printf '\n[all]\n# ambi-pi: USB gadget mode for the USB link input\ndtoverlay=dwc2,dr_mode=peripheral\n' >>"$config"
	echo "added dtoverlay=dwc2 to $config"
	changed=1
fi

# 2. Load the controller and the serial gadget at boot.
modules=/etc/modules-load.d/ambi-pi-gadget.conf
want_modules=$'dwc2\ng_serial'
if [ "$(cat "$modules" 2>/dev/null)" != "$want_modules" ]; then
	printf '%s\n' "$want_modules" >"$modules"
	echo "wrote $modules"
	changed=1
fi

# 3. CDC-ACM serial (driverless on Windows and macOS) with a product name
#    the companion looks for (USB_PRODUCT in ambi-core/src/link.rs).
options=/etc/modprobe.d/ambi-pi-gadget.conf
want_options='options g_serial use_acm=1 iManufacturer=ambi-pi iProduct=Ambi-Pi'
if [ "$(cat "$options" 2>/dev/null)" != "$want_options" ]; then
	printf '%s\n' "$want_options" >"$options"
	echo "wrote $options"
	changed=1
fi

# 4. A login console on the gadget port would fight ambi-pi for it.
if systemctl is-enabled --quiet serial-getty@ttyGS0.service 2>/dev/null; then
	systemctl disable --now serial-getty@ttyGS0.service
	echo "disabled the login console on ttyGS0"
fi

if [ "$changed" -eq 1 ]; then
	echo
	echo "Done. Reboot, then in the web UI set the input to \"USB link\" (port /dev/ttyGS0)."
else
	echo "USB gadget mode is already set up."
	if [ -e /dev/ttyGS0 ]; then
		echo "/dev/ttyGS0 is present."
	else
		echo "/dev/ttyGS0 isn't there yet; reboot if you haven't since setting this up."
	fi
fi
