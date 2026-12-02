# Update signing key

`update.pub` is the public half of the [minisign](https://jedisct1.github.io/minisign/)
key that signs release binaries. It's compiled into the server, which refuses
any update not signed by the matching secret key (see `src/update.rs`).

Create the key pair once with `scripts/gen-update-key.sh`. Commit `update.pub`;
the secret key goes in the `MINISIGN_SECRET_KEY` GitHub Actions secret and a
safe backup, never in the repo.

Builds without `update.pub` work normally but show updates as not configured.
