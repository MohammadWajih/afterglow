# Releasing AfterGlow

No paid licences: Windows is unsigned, macOS is self-signed (or ad hoc) and not notarized.

## Each release

1. Bump `version` in `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json` (the same number in all three; `src-tauri/Cargo.lock` follows), and rewrite "What's new" at the top of `.github/release-notes.md`.
2. Run `bun run test:logic` and `bun run test:reactions` on your own computer: they test every wallpaper, CI only a short list. Then commit and push it to main (the tests run on every push to main; a branch gets them through its pull request, or Actions → tests → Run workflow), and wait for the tests workflow (`.github/workflows/tests.yml`) to pass on that commit. Then tag and push:
   ```sh
   git tag v0.1.0
   git push origin v0.1.0
   ```
3. `.github/workflows/release.yml` first checks that the tests passed on the tagged commit (its `tested` job waits for a run still going; with no passing run it stops before building anything). Then it creates a **draft** release and uploads:
   - `AfterGlow_<version>_x64-setup.exe` (Windows)
   - `AfterGlow_<version>_universal.dmg` (macOS, Apple Silicon + Intel)
4. Download both, try them, then press **Publish** on the draft. The release text comes from `.github/release-notes.md`.
   Check that start at login points at the installed app, not a build in the repo: on Windows `Get-ItemProperty HKCU:SoftwareMicrosoftWindowsCurrentVersionRun` shows `AfterGlow` as `...AppDataLocalAfterGlowafterglow.exe`; on macOS `~/Library/LaunchAgents/AfterGlow.plist` names `/Applications/AfterGlow.app`. (The installed app re-points it each time it starts; development builds and test copies don't touch it.)

`install.sh` (macOS) and `install.ps1` (Windows), the one-liners, always take the latest **published** release, so drafts never reach anyone. Publishing also runs `.github/workflows/winget.yml`, which sends the new version to winget (once the first version is in, see below).

## In-app updates and Windows' warnings

Only the first install, downloaded by hand in a browser, gets Windows' "Windows protected your PC" warning (SmartScreen). An update from inside AfterGlow doesn't: the updater downloads the installer itself, so the file carries no Mark of the Web (the `Zone.Identifier` a browser adds), and Windows doesn't check it. Checked with two test builds over a local update feed: no warning, settings kept. The same installer with the mark added by hand did stop at "Open File - Security Warning", so the mark is what makes the difference.

## Update key (once, required)

In-app updates are signed with their own key; installed copies refuse anything else. **If it's lost, they can never update themselves again** (everyone would have to run the install line once more), so keep it and its password in your password manager.

1. Make the key (choose a password; on Windows in the repo folder):
   ```sh
   bun run tauri signer generate -w afterglow-update.key
   ```
   `*.key` is git-ignored. Move the file to your password manager and delete it here afterwards.
2. Put the contents of `afterglow-update.key.pub` (it isn't secret) into `plugins.updater.pubkey` in `src-tauri/tauri.conf.json`.
3. Repo → Settings → Secrets and variables → Actions, two secrets:
   - `TAURI_SIGNING_PRIVATE_KEY`: the contents of `afterglow-update.key`
   - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: its password

The release workflow stops at once if either half is missing. Its last job writes `latest.json` (`scripts/latest-json.js`). Publishing a release makes it reach everyone within a day, so try both builds from the draft first.

## winget

The first version goes in by hand, once:

1. Publish the release, then write its manifests:
   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts\windows\winget-manifests.ps1 -Version 0.2.1
   ```
2. Optional check (as admin once: `winget settings --enable LocalManifestFiles`):
   ```powershell
   winget validate winget\manifests\w\wajenaqv\AfterGlow\0.2.1
   winget install --manifest winget\manifests\w\wajenaqv\AfterGlow\0.2.1
   ```
3. Fork https://github.com/microsoft/winget-pkgs, add the folder `manifests/w/wajenaqv/AfterGlow/0.2.1/` with the three files, and open a pull request. A bot tests it (installs it in a VM, virus scan); a reviewer merges it, usually within a few days. Then `winget install wajenaqv.AfterGlow` works.

For later versions, automatically: make a classic GitHub token (Settings → Developer settings → Personal access tokens → Tokens (classic), scope `public_repo`) and add it as the repo secret `WINGET_TOKEN`. Keep the winget-pkgs fork. Each published release then opens the winget pull request by itself.

## macOS certificate (once, optional)

Without it, Mac builds are signed ad hoc: they run, but macOS asks for the Accessibility permission (Dock badges) again after every update. With one self-signed certificate used for every release, the permission sticks.

On the Mac:

1. Keychain Access → menu **Keychain Access → Certificate Assistant → Create a Certificate…**
   - Name: `AfterGlow Self-Signed`
   - Identity Type: **Self Signed Root**
   - Certificate Type: **Code Signing**
2. In the **login** keychain, find the certificate, right-click → **Export…** → `.p12`, and set a password.
3. Copy it as one line of base64:
   ```sh
   base64 -i AfterGlow.p12 | tr -d '\n' | pbcopy
   ```
4. On GitHub: the repo → **Settings → Secrets and variables → Actions → New repository secret**, three secrets:
   - `APPLE_CERTIFICATE`: the base64 you copied
   - `APPLE_CERTIFICATE_PASSWORD`: the export password
   - `APPLE_SIGNING_IDENTITY`: `AfterGlow Self-Signed`

Keep the `.p12` somewhere safe (a password manager). A new certificate means users grant Accessibility once more. Never commit it.
