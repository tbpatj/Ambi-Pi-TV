#!/usr/bin/env bash
# Create the minisign key pair that signs release binaries (one time).
#
# Writes the public key to ambi-pi-server/keys/update.pub (commit it) and the
# secret key to ~/.ambi-pi/update.key. The secret key has no password so the
# release workflow can use it; protect it like a password:
#   - add it as the MINISIGN_SECRET_KEY repository secret:
#       gh secret set MINISIGN_SECRET_KEY < ~/.ambi-pi/update.key
#   - keep a backup somewhere safe (password manager). Losing it means
#     installed devices can't verify future updates; leaking it means someone
#     else could sign updates your devices would accept.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
pub="$root/ambi-pi-server/keys/update.pub"
secret="$HOME/.ambi-pi/update.key"

command -v minisign >/dev/null || { echo "install minisign first: brew install minisign" >&2; exit 1; }
if [ -e "$pub" ] || [ -e "$secret" ]; then
	echo "a key already exists ($pub or $secret); not overwriting" >&2
	exit 1
fi

mkdir -p "$(dirname "$secret")"
chmod 700 "$(dirname "$secret")"
minisign -G -W -p "$pub" -s "$secret"
chmod 600 "$secret"
echo
echo "Public key:  $pub  (commit this)"
echo "Secret key:  $secret"
echo "Next: gh secret set MINISIGN_SECRET_KEY < $secret"
