# Install and release

After the first public release, on Linux or macOS (Intel or arm64):

```sh
curl -qfsSL --proto '=https' https://github.com/charlespers/bloodline/releases/latest/download/install.sh | sh
```

This needs curl, tar, gzip, awk and sha256sum or shasum. No sudo. It puts
bloodline in ~/.local/bin. Put that first on PATH. Run `bloodline doctor`
to check the browsers. Install blood-browser separately. For the panel on Linux,
run `bloodline setup --plan`, then `bloodline setup`. Only that step needs sudo.

The sum checks for damage, not a compromised release. To check the builder too,
download install.sh, SHA256SUMS and your tar.gz into an empty folder. There, run
`gh attestation verify FILE -R charlespers/bloodline` on **each** file. Check the tag
and release workflow. Then run `sh install.sh .` without the network.

On Arch, save bloodline-bin.PKGBUILD (or bloodline.PKGBUILD for a source build)
as PKGBUILD in an empty folder. Read it and run `makepkg -si`. For Homebrew on macOS,
put bloodline.rb in Formula in your tap and run `brew install OWNER/TAP/bloodline`.

## Prepare a release

Run the tests. Match the three version numbers in Cargo.toml, ext/manifest.json
and install.sh, and update Cargo.lock. Use a fresh protected vX.Y.Z tag.
The [workflow](../../.github/workflows/release.yml) builds on four
[hosted runners](https://docs.github.com/en/actions/reference/runners/github-hosted-runners).
It checks Linux installs, [attests](https://github.com/actions/attest) the files and
makes a draft. Inspect the assets before choosing Publish. No store, tap or AUR uploads.
Use the rendered recipes from the draft, not the templates. For each AUR package
also run `makepkg --printsrcinfo > .SRCINFO` beside PKGBUILD.

See [Chrome packaging and review](../../packaging/store.md) for both channels.

## Update or go back (NAT-08)

Run the same install line again, or update with the package manager you used.
The script replaces the file in one move. An identical install does nothing.
On Linux the old daemon finishes active work and questions before it leaves.
The next call starts the new one. The panel reconnects, watches and reloads
tasks and drafts. With 0.2, let jobs finish first and restart old MCP clients.

For a policy panel, run `bloodline setup` again, **not** --remove.
It signs with the same key and raises the Chrome version even for a rollback.
Close the side panel and switch away from task tabs so Chrome can update.
Reopen with Alt+B. A store install follows the store's own update schedule.

For install.sh, use `bloodline rollback` once. It puts back the previous
program when idle. For packages reinstall the earlier package. Run setup
again if it has a panel. Never force a stop for an update.

Version 0.2 has no workspace, guards or panel. Don't use it for signed-in work.
Rollback refuses it with protected sessions. The workspace stays on disk.
If an older program cannot open the database, reinstall the newer program.
Restoring an earlier backup instead would hide work done since the backup.
