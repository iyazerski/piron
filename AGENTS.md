# Piron Rules

- Piron is an ADE that runs on top of pi's RPC mode.
- Piron is built on Rune framework. Rune is pre-release: keep it pinned to one tested revision.
- `piron-engine` owns orchestration. Keep pi protocol and session parsing in `piron-pi`, repository operations in `piron-git`, and phone links and transport in `piron-relay-client`. These three crates must not depend on the engine or each other.
- pi's session files are the only store of chat history. Keep Piron's own state to a small index.
- Aim keeping Piron's CPU and memory use low.
- `docs/` holds only what the code and merged PRs don't show. Read a doc only when your change touches its area. Update a doc only when an invariant, a pi assumption, the trust model, or a budget changes. Don't describe features, UI, or history there.
