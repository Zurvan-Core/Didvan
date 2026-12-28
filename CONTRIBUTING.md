# Contributing to Didvan

Thank you for contributing to **Didvan**. Every bug report, documentation fix, protocol integration, and pull request helps make the control plane faster, safer, and cleaner.

---

## Development Setup

### Prerequisites

- **Rust `1.90+`** (Edition 2024; see `rust-toolchain.toml`)
- **Node.js `22+`** and **`pnpm` `10+`** (build-time only for the embedded web UI)
- **[Zurvan Core](https://github.com/Zurvan-Core/Zurvan)** (`zurvan` binary on `PATH` or configured via `DIDVAN_ZURVAN_BIN`)

### Running Locally

```bash
git clone https://github.com/Zurvan-Core/Didvan.git
cd Didvan

pnpm --dir web install
pnpm --dir web build

cargo run -p didvan-server
```

For active frontend iteration with hot module replacement:

```bash
pnpm --dir web dev
```

---

## Code & Design Standards

### Rust Backend (`crates/*`)

- Workspace enforces **Rust Edition 2024** with strict safety lints:
  - `deny(unsafe_code)`
  - `deny(unwrap_used)`
  - `deny(expect_used)`
  - `deny(panic)`
- Handle every error explicitly via `Result` and structured `ApiError` / `DbError` types.
- Keep `didvan-shared` DTOs in sync with TypeScript bindings (`ts-rs` exports run during `cargo test --workspace`).

### Frontend (`web/`)

- Built with **Vite 8**, **React 19**, **TypeScript 7**, and **Tailwind CSS v4**, embedded into `didvan-server` via `rust-embed`.
- Follow the design tokens, approved component libraries, and motion physics documented in `DESIGN.md` and `AGENTS.md`:
  - Exact 5-color palette (`#1D1D1D`, `#242424`, `#161616`, `#007BB5`, `#6E6E6E`, `#F08700`, `#FDFDFD`).
  - `Geist` (UI) + `Geist Mono` (`tabular-nums` for numbers, IPs, ports, keys, and logs).
  - Use approved primitives (`@radix-ui/*`, `@base-ui/react`, Apache ECharts, Motion, NumberFlow, Vaul, Sonner) instead of hand-rolled raw widgets.
  - Keep source files self-explanatory with clear naming and structure (no inline/block comments in source code).

---

## Required Checks Before Opening a PR

Run all three checks locally and ensure zero errors and zero warnings:

```bash
pnpm --dir web build
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

---

## Pull Request & Commit Guidelines

1. Fork the repository and create a focused branch from `master`.
2. Use **Conventional Commits** (`feat(scope): ...`, `fix(scope): ...`, `refactor(scope): ...`, `docs: ...`, `chore: ...`).
3. Keep PRs scoped to a single feature, bug fix, or improvement.
4. Include unit or integration tests (`crates/didvan-server/tests/api_flow.rs`) for new endpoints, auth/RBAC rules, or protocol URI synthesis.
5. For UI changes, verify both desktop and mobile viewports with zero horizontal scroll.

---

## Reporting Bugs

Open a GitHub issue with:

- Didvan version (`didvan status` or `GET /api/v1/system/version`) and Zurvan Core version
- OS, architecture, and deployment method (`install.sh`, Docker, or source build)
- Minimal steps to reproduce and relevant logs (`didvan logs`) with secrets redacted

---

## Security Disclosures

Do **not** open public GitHub issues for security vulnerabilities. Send private reports directly to `ZethRise@proton.me`.

---

## License

By contributing to Didvan, you agree that your contributions will be licensed under the **GNU Affero General Public License v3.0 (AGPL-3.0)** (see `LICENSE`).
