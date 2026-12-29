# Getting Started

**Didvan** (`دیدوان`) is a self-hosted, single-binary Rust proxy control plane with an embedded **React 19 + TypeScript + Vite** web interface, built natively for **[Zurvan](https://github.com/Zurvan-Core/Zurvan)**.

## Managed build

Use the paired [Didvan build instructions](../RELEASE.md) and [Zurvan build instructions](https://github.com/Zurvan-Core/Zurvan/blob/master/RELEASE.md). The managed Linux installation needs the matching zurvan and zurvan-reality executables. Use a test database and persistent per-node ledgers. See [environment variables](configuration-env.md) and [RustOps deployment](../RUSTOPS.md).

## Choose a deployment

- [Signed native installer](installer.md) for a new Linux x86_64 host with systemd. Run `sudo ./install.sh` in a trusted checkout. Verify the release public key independently. The initial login is in /etc/didvan-stack/service.env. Change the password on first login.
- [RustOps](../RUSTOPS.md) for container deployments. Keep the same project volumes and master key when upgrading.
- [Offline migration](../RELEASE.md) for legacy or independently developed databases. Never replace binaries in place from an unverified branch.

## First Login

1. Open your panel URL (e.g., `http://127.0.0.1:8443` or `https://<domain>:<port>/<secret-path>`).
2. Create the initial `SuperAdmin` account on the onboarding screen (or sign in with `DIDVAN_INIT_USERNAME` / `DIDVAN_INIT_PASSWORD`).
3. Navigate to **Inbounds** to configure your first listener, **Routing &amp; Outbounds** to review node-scoped rules, and **Clients** to provision accounts and share `/sub/{token}` or `/portal/{token}` links.
