# Releasing

GitHub builds the packages from a tag and makes a draft. A maintainer checks the files, signs the updates on their own computer, and publishes the draft.

**For now the releases are unsigned, and the app does not update itself.** The key for updates and the certificates of Apple and Windows are missing. The parts below that are marked "later" wait for them.

| System | Script | Result |
|---|---|---|
| macOS | `package/macos.sh` | `Tama-<version>.dmg` for users and `Tama-<version>.tar.gz` for updates, both for Apple and Intel chips |
| Windows | `package/windows.ps1` | `Tama-Setup-<version>.exe` for users and `Tama-<version>.exe` for updates, for x64. The installer needs no administrator |
| Debian, Ubuntu | `package/linux.sh` | `tama_<version>_<architecture>.deb`. It installs only where the C library is as new as the builder needs, so the workflow takes Ubuntu 22.04, the oldest that GitHub offers |

Each script also runs by itself on its own system and writes to `target/package/`. Once there is a key for updates, the app updates itself on macOS and Windows. On Linux users install the next `.deb`.

## Once

1. **Later: make the key for updates** on your own computer, with [minisign](https://jedisct1.github.io/minisign/) 2:

   ```sh
   minisign -G -p tama-updates.pub -s tama-updates.key
   ```

   Give it a password, and keep a copy of both offline. **The secret key never goes to GitHub or to a server.** Whoever has it and its password can run code on every
   user's computer. When it is lost, no installed app can be updated, and every user has to install the next one by hand.
2. **Write the public key**, the second line of `tama-updates.pub`, into `TAMA_UPDATES_KEY` in `.github/workflows/packages.yml` and into the README, and commit both. It stands in the
   repository and not in a setting of GitHub, so that everyone sees when it changes. Without it the workflow says `NO UPDATES`, and users of that release install the next one by hand. Change `package/release-notes.md` and "Check a download" in the README with it.
3. **Set up the repository** on GitHub, under Settings:
   - General, Releases: turn on release immutability. A published file can then never be changed.
   - Rules: only maintainers may make, move or delete tags `v*`, and nobody pushes to `main` by force.
   - Environments: make `release`, let only `main` and tags `v*` use it, and ask for a maintainer's approval.
   - Actions: allow only actions of GitHub, named by a full commit.
   - Advanced Security: turn on private vulnerability reporting. [SECURITY.md](../SECURITY.md) sends people there.
4. **Later: for macOS, save these secrets in the environment `release`**, not in the repository. Without the first two the script says `NOT SIGNED`, and without the other three `NOT CHECKED BY APPLE`.

   | Secret | What it holds |
   |---|---|
   | `TAMA_APPLE_CERTIFICATE` | The "Developer ID Application" certificate with its key, a `.p12` file in base64 |
   | `TAMA_APPLE_CERTIFICATE_PASSWORD` | The password of that file |
   | `TAMA_APPLE_KEY` | The text of an App Store Connect API key, a `.p8` file, for Apple's check |
   | `TAMA_APPLE_KEY_ID`, `TAMA_APPLE_KEY_ISSUER` | The key's id and its issuer |

5. **Later: decide how Windows files are signed.** The workflow does not do it. To sign a file afterwards changes it, and GitHub's attestation no longer fits, so it has to happen in the workflow, with a
   signing service. Until then Windows warns users who start the installer.

The packages carry `package/licences.txt`, because most libraries ask that their licence comes along, and `option-ext` (MPL 2.0) that users are told where its code is.

## Each release

1. Raise `version` in `Cargo.toml`, run `cargo update --workspace`, and commit both files. The app only takes a higher version.
   When a library changed, make the licences again with [cargo-about](https://github.com/EmbarkStudios/cargo-about), and commit them:

   ```sh
   cargo about generate --locked -c package/licences/about.toml package/licences/about.hbs -o package/licences.txt
   ```
2. **Read all that changed since the last tag**, also in `Cargo.lock`. Your signature says that you did.
3. Tag that commit and push the tag:

   ```sh
   git tag v<version> && git push origin v<version>
   ```

   The workflow `packages` builds all three systems and makes a draft with GitHub's attestation. The files for users lose the version in their names there (`Tama.dmg`, `Tama-Setup.exe`, `tama.deb`), because Tama's website leads straight to them. Look in its output for lines in capitals: `NOT SIGNED` and `NOT CHECKED BY APPLE` say what was left out.
4. Download the files and check that they come from that commit:

   ```sh
   gh release download v<version> --repo ternakkode/tama-app
   for file in Tama* tama*; do
     gh attestation verify "$file" --repo ternakkode/tama-app --signer-workflow ternakkode/tama-app/.github/workflows/packages.yml --source-ref refs/tags/v<version> --source-digest <commit>
   done
   ```
5. Install them on a real Mac, a real Windows PC and Linux, and look that they start and connect.
6. Later: sign the two files for updates. It asks for the key's password:

   ```sh
   export TAMA_UPDATES_KEY_FILE=<path>/tama-updates.key TAMA_UPDATES_KEY=<the public key>
   package/sign-update.sh Tama-<version>.tar.gz
   package/sign-update.sh Tama-<version>.exe
   ```

   This writes `macos.minisig` and `windows.minisig` beside them, with the system and the version inside the signature.
7. Publish the draft as the latest release. When there is a key for updates, add both `.minisig` files first:

   ```sh
   gh release upload v<version> macos.minisig windows.minisig --repo ternakkode/tama-app
   gh release edit v<version> --draft=false --latest --repo ternakkode/tama-app
   ```

   Installed apps look every hour. Once there is a key, every release that is marked as the latest needs both `.minisig` files, or the apps find no update.

Two cases need an order with the server:

- **The first version after 0.4.0 sends the approval of a computer in Protobuf.** Release it only when the live server and the one before it both read that: see
  [protocol.md](protocol.md#connecting-a-computer). With an older server nobody could connect a computer.
- **`PROTOCOL` in `link/` went up:** see [protocol.md](protocol.md#changing-a-message).

## A bad release

Mark the one before it as the latest. Apps that do not have the bad one yet then stay as they are:

```sh
gh release edit v<the version before> --latest --repo ternakkode/tama-app
```

An app that already has it never goes back by itself. Release a higher version.

## Settings

An empty one counts as not set.

| Setting | Read by | What it does |
|---|---|---|
| `TAMA_URL` | The app | Another server than `https://usetama.xyz`. It must be `https`, or this computer |
| `TAMA_UPDATES_KEY` | The build, `sign-update.sh` | The public key that every update must be signed with. It is built into the app. Without it the app never looks for updates |
| `TAMA_UPDATES_KEY_FILE` | `sign-update.sh` | The file with the secret key |
| `TAMA_APPLE_IDENTITY` | `macos.sh` | The name of the "Developer ID Application" certificate in the keychain |
| `TAMA_APPLE_PROFILE` | `macos.sh` | The keychain name under which `notarytool store-credentials` saved the sign-in for Apple's check |
| `TAMA_SIGNTOOL_ARGUMENTS` | `windows.ps1` | How `signtool sign` finds the certificate, such as `/sha1 <thumbprint> /tr <timestamp server> /td SHA256`. Never a password |
