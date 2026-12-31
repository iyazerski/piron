# Privacy policy

Piron has no accounts, analytics, ads, or crash reporting. It doesn't collect data about you.

## What leaves your devices

- **Model providers:** Piron drives [pi](https://pi.dev) locally. Prompts, code, and files you work on go directly from pi to the model providers you sign in to (or local models you configure).
- **Phone relay (optional):** If you link a phone, Piron connects to the relay you picked in Settings: the default public relay at `piron.iyazerski.dev`, or your own. Chats, tool calls, and push notification contents are end-to-end encrypted before leaving your computer, so the relay can't read them. The relay keeps passkeys, sessions, machine tokens, and Web Push subscriptions so linked phones can sign in and receive notifications, and like any server it sees IP addresses, connection times, which machines a phone links to, and encrypted payload sizes. See [docs/relay.md](docs/relay.md) for details.
- **Optional agent tools:** If you turn on **Second opinion** in Settings, the content sent for review goes to the provider of the reviewer model. The agent picks it from the providers you're signed in to, limited to the models you chose for chats if you chose any, unless you name one. **Web access**, **Browser use**, and **Computer use** install [pi-web-access](https://github.com/nicobailon/pi-web-access), [browse](https://opencode.ai/browse), or [Cua Driver](https://cua.ai) only after you confirm; **Web access** sends searches to your configured provider (your Codex account or Exa by default).
- **Voice dictation:** Desktop and phone download [TinyASR](https://github.com/dkaraush/tinyasr) files independently from GitHub when you opt in. Your computer transcribes locally (in WSL if selected) with spelling hints from the active project and chat. Your phone transcribes in the browser and puts the text in your draft. Piron doesn't save recordings or send audio through the relay or to a transcription provider. If you send the message, it goes to your chat model as usual.
- **Content reports:** The **Report AI content** link opens your email app with the maintainer's address and a subject. No chat data is attached. You choose what to send.
- **Update checks:** Microsoft Store installations rely on the Store for Piron updates. Other desktop installations check GitHub Releases once an hour (and when you click **Check for updates** in Settings). GitHub sees your IP address, as it does for any download. See [GitHub's privacy statement](https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement).

## What stays on your devices

- Your chats stay in pi's own session files; Piron keeps only a small index and settings in its app data folder (`~/Library/Application Support/Piron` on macOS, `~/.local/state/piron` and `~/.config/piron` on Linux/WSL and `%LOCALAPPDATA%\Piron\native` on native Windows).
- TinyASR models stay in the engine's `tinyasr` directory when you disable dictation. The phone caches the model and runtime in the browser’s site storage for your relay. Clearing that site’s data also removes your phone link.
- Linked phone encryption secrets stay in the macOS Keychain on macOS, or in a user-only (`0600`) file in the state folder on Linux/WSL. Native Windows protects the phone link with Windows DPAPI under your Windows account in local app data.

## The website

The website is hosted on GitHub Pages and asks GitHub for the latest release tag, so GitHub sees your IP address. It sets no cookies and has no analytics.

## Questions

Open an [issue](https://github.com/iyazerski/piron/issues), or report a privacy problem privately through [GitHub's vulnerability reporting](https://github.com/iyazerski/piron/security/advisories/new).
