# Security

Piron runs coding agents that can read and change files and run commands on your computer. It can also link your computer to a relay, so you can reach those agents from your phone. Please report anything that could let someone else control your agents or read your chats.

## Report a vulnerability

Report it privately through [GitHub's vulnerability reporting](https://github.com/iyazerski/piron/security/advisories/new). Please don't open a public issue.

Include what you found, how to reproduce it, and the Piron version (shown in Settings → About). You'll get an answer within a week.

## Supported versions

Only the latest release gets fixes. On Mac and Windows, Piron updates itself from Settings unless installed through the Microsoft Store, which manages its own updates.

## Phone and relay

Everything sent between your phone and your computer over the relay is end-to-end encrypted with AES-256-GCM using a per-phone 256-bit secret the relay never sees. Messages are bound to their call and stream position, and the engine rejects replayed or stale (>5 min) calls. The relay does serve the phone web app's code, so host it yourself or trust whoever runs it. See [docs/relay.md](docs/relay.md) for the full trust model.

## How releases are protected

- Every release is built by [GitHub Actions](.github/workflows/release.yml) from the public source. The workflow attests each GitHub release download, so anyone can check which commit and workflow run built it.
- Mac builds verify the [Quill Speech](https://github.com/iyazerski/quill-speech/releases) archive against the SHA-256 [pinned by Piron](scripts/quill.sh) before extracting and signing the helper.
- Every macOS release is signed with Apple Developer ID (`78AKVJ55P3`) and notarized by Apple. Piron's updater refuses downloads that don't match it.
- Each direct Windows update publishes a signed manifest (`windows-update.json` + `windows-update.sig`) verified against the RSA public key built into Piron (`assets/update-public-key.der`).
- GitHub lists a SHA-256 digest for every release asset (shown on the release page and in the Releases API).
- The Windows installer on GitHub isn't Authenticode-signed. Store installations rely on Microsoft's package signature instead.

## Check a download

With the [GitHub CLI](https://cli.github.com), check that a file came from this repository's release workflow:

```sh
gh attestation verify Piron.dmg --repo iyazerski/piron
```

This works for `Piron.dmg`, `Piron.zip`, `Piron-Setup.exe`, `piron-linux-x86_64.tar.gz`, and `piron-linux-aarch64.tar.gz` on attested releases and prints the commit and workflow run that built the file.

Without the GitHub CLI, compare the file's SHA-256 against the digest shown next to the asset on the GitHub release page:

```sh
# macOS
shasum -a 256 Piron.dmg

# Linux
sha256sum piron-linux-x86_64.tar.gz
```

On Windows, run `Get-FileHash Piron-Setup.exe` in PowerShell.

You can also check that an installed `Piron.app` on macOS is signed by Piron's Apple Developer ID and notarized:

```sh
codesign --verify --strict -R '=identifier "dev.iyazerski.piron" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] and certificate leaf[field.1.2.840.113635.100.6.1.13] and certificate leaf[subject.OU] = "78AKVJ55P3"' /Applications/Piron.app
spctl --assess --type execute -vv /Applications/Piron.app
```
