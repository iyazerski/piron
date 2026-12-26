<div align="center">

<img src="site/icon.png" width="96" alt="Piron app icon">

# Piron

A tiny, fast ADE for macOS, Linux, and Windows.

[![Latest release](https://img.shields.io/github/v/release/iyazerski/piron?color=2563eb)](https://github.com/iyazerski/piron/releases/latest)
[![Mac · Linux · Windows](https://img.shields.io/badge/Mac%20·%20Linux%20·%20Windows-black)](#install)
[![License: MIT](https://img.shields.io/badge/license-MIT-green)](LICENSE)
[![Buy me a coffee](https://img.shields.io/badge/buy%20me%20a%20coffee-FFDD00?logo=buymeacoffee&logoColor=black)](https://buymeacoffee.com/iyazerski)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="site/assets/app-dark.png">
  <img src="site/assets/app-light.png" width="840" alt="Piron desktop window alongside the end-to-end encrypted phone web app">
</picture>

</div>

Native Rust alternative to Electron coding-agent apps, built on [Rune](https://github.com/anomalyco/rune) and powered by [pi](https://pi.dev).

- **Ready right after install.** Guided first launch installs pi, connects your model provider (Anthropic, OpenAI, Google, and more), and lets you enable optional agent tools.
- **Tiny and native.** GPU-accelerated on Apple Metal on macOS and native on Linux and Windows. Under 30 MB background engine, ~0% idle CPU, and idle pi processes stop after 5 minutes.
- **Desktop, quick window, and phone.** Full window grouped by project, a floating quick window on <kbd>⌃</kbd><kbd>⌥</kbd><kbd>Space</kbd>, and an end-to-end encrypted phone web app with push notifications ([self-hostable relay](relay/README.md)).
- **Local sessions, no lock-in.** Reads pi's own JSONL session files directly (including sessions started in terminal pi) with no accounts, analytics, or duplication.
- **Optional agent tools.** Toggle **Codemode only**, **Background jobs**, **Second opinion**, **Browser use**, and **Computer use** in Settings.

## Resource usage

<div align="center">

<picture>
  <source media="(max-width: 640px) and (prefers-color-scheme: dark)" srcset="site/assets/resources-dark-mobile.png">
  <source media="(max-width: 640px)" srcset="site/assets/resources-light-mobile.png">
  <source media="(prefers-color-scheme: dark)" srcset="site/assets/resources-dark.png">
  <img src="site/assets/resources-light.png" width="840" alt="Approximate idle RAM and CPU: Piron 135 MB and nearly 0%, MonoCode 350 MB and 1.5%, Zeron 650 MB and 12%, T3 Code 800 MB and 3%, Paseo 850 MB and 4%, Claude Desktop 900 MB and 8%, Codex Desktop 1.2 GB and over 12%.">
</picture>

Approximate idle usage on Apple silicon (macOS) with each app open. Piron’s figures are for the desktop app and background engine after idle pi processes shut down.

</div>

## Install

Download from the [website](https://iyazerski.github.io/piron/) or install directly:

- **macOS (Apple silicon):** [Piron.dmg](https://github.com/iyazerski/piron/releases/latest/download/Piron.dmg) · `brew install --cask iyazerski/tap/piron`
- **Windows:** [Microsoft Store](https://apps.microsoft.com/detail/9NR0NNKBHHTC)
- **Linux (x64 & arm64):** `curl -fsSL https://iyazerski.github.io/piron/install.sh | sh` · `.deb` ([amd64](https://github.com/iyazerski/piron/releases/latest/download/piron-linux-amd64.deb), [arm64](https://github.com/iyazerski/piron/releases/latest/download/piron-linux-arm64.deb)) · `.rpm` ([x86_64](https://github.com/iyazerski/piron/releases/latest/download/piron-linux-x86_64.rpm), [aarch64](https://github.com/iyazerski/piron/releases/latest/download/piron-linux-aarch64.rpm))

Every release is built by GitHub Actions ([verify a download](SECURITY.md#check-a-download)).

## FAQ

<details>
<summary><b>How does the phone app work?</b></summary>

Choose **Link new phone** in Settings and scan the QR code to sign in with a passkey. Your computer dials out to a small relay (`piron.iyazerski.dev` by default, or [host your own](relay/README.md)) so no VPN or open ports are needed, and all chat traffic is end-to-end encrypted with AES-256-GCM. See [docs/relay.md](docs/relay.md).

</details>
<details>
<summary><b>How do I enable dictation?</b></summary>

Turn on **Settings → General → Dictation**. [Sten](https://github.com/iyazerski/sten) downloads [Ribbon 1 Clean](https://huggingface.co/OpenWhispr/ribbon-1) if needed. Your computer transcribes up to five minutes at a time, including audio from a linked phone. Turning dictation off stops the worker and keeps the model for other apps.

- **Mac:** Apple silicon, macOS 14 or newer (~556 MB).
- **Windows:** x64 Windows (~508 MB). No WSL required.
- **Linux and WSL:** x64 Linux with glibc 2.38 or newer, such as Ubuntu 24.04 (~508 MB).

</details>
<details>
<summary><b>What's different on Linux and Windows?</b></summary>

Computer use is available on macOS and native Windows, but not in WSL or on Linux. **Open at login** is available on macOS and in the Windows Store app. If you choose WSL, opening at login starts WSL too.
 On Windows, choose **Use Windows** to run pi natively. If pi isn't installed, follow the PowerShell prompts to install pi, Node.js and Git Bash. Choose **Use WSL** instead if your projects and tools live in Linux.

Existing WSL installs stay on WSL. To switch, go to **Settings → General → Run pi in**, quit with Ctrl+Q and reopen Piron. Each environment keeps its own chats, accounts and settings.

</details>
<details>
<summary><b>How do I update or uninstall?</b></summary>

- **Update:** Click **Update** in Settings on Mac. Windows updates through the Microsoft Store. On Linux, re-run the install script or install the new `.deb` / `.rpm` package.
- **Uninstall (Mac):** Run `/Applications/Piron.app/Contents/MacOS/piron uninstall`, then delete `Piron.app`. Piron's files live in `~/Library/Application Support/Piron`; your pi chats stay untouched.
- **Uninstall (Linux):** Run `sudo apt remove piron` or `sudo dnf remove piron` for package installs, or `curl -fsSL https://iyazerski.github.io/piron/install.sh | sh -s -- --uninstall` for script installs. Piron's files live in `~/.local/state/piron`; your pi chats stay untouched.

</details>

## Build from source

Requires [Rust](https://rustup.rs) and [Bun](https://bun.sh). Linux desktop builds also need ALSA development headers (`libasound2-dev` on Ubuntu). `make engine` downloads the [pinned Sten binary](scripts/sten.sh) on supported platforms, not the dictation model.

```sh
make test
make engine    # run a dev engine in target/dev
make app       # run windows against it, beside installed Piron
make install   # build and install Piron.app to /Applications
```

See [CONTRIBUTING.md](.github/CONTRIBUTING.md) for details and [Discussions](https://github.com/iyazerski/piron/discussions) for questions.

## License

[MIT](LICENSE) © Ihar Yazerski · [Privacy](PRIVACY.md) · [Security](SECURITY.md) · [Third-party licenses](THIRD_PARTY_LICENSES.md) · [Code of Conduct](.github/CODE_OF_CONDUCT.md)
