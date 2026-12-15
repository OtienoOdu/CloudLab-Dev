# CloudLab — Development Source Repository (`CloudLab-Dev`)

> **Looking for the official Windows installer & user documentation?**  
> Download the latest official release from **[OtienoOdu/CloudLab](https://github.com/OtienoOdu/CloudLab)**.

This repository (`https://github.com/OtienoOdu/CloudLab-Dev`) hosts the full source code for **CloudLab**, a native Windows desktop cloud infrastructure simulator and local full-stack deployment platform built with **Tauri 2**, **Rust**, **React 18**, **TypeScript**, **Tailwind CSS**, **xterm.js**, and **Oracle VirtualBox**.

> **Independence & Non-Affiliation Disclaimer:** CloudLab is an independent open-source developer tool and is **not** affiliated with, endorsed by, or an official product of DigitalOcean, Oracle Corporation, Canonical Ltd., or Cloudflare, Inc.

---

## Architecture Overview

| Layer | Location | Responsibilities |
|---|---|---|
| **Desktop Frontend** | `src/` | React 18 + TypeScript + Vite (code-split lazy routes, `AppErrorBoundary`, Zustand store, Recharts, `xterm.js`), talking strictly over typed Tauri IPC (`src/lib/tauri.ts`). |
| **Rust Core Engine** | `src-tauri/src/` | VirtualBox lifecycle (`vbox.rs`), Ubuntu image cache & SHA-256 verification (`images.rs`), pure-Rust NoCloud ISO builder (`cloud_init.rs`), VM state-machine provisioner (`provisioner.rs`), SSH2 + TOFU host-key verification + streaming SFTP/exec (`ssh.rs`), Windows DPAPI secret vault (`secrets.rs`), full-stack Compose/Native/Nginx deployer (`fullstack_deploy.rs`, `nginx.rs`, `transfer.rs`), Cloudflare API & pinned `cloudflared` tunnel automation (`cloudflare.rs`), guest telemetry (`monitor.rs`), SQLite persistence (`db.rs`). |
| **Bundled MCP Server** | `src-tauri/src/bin/cloudlab_mcp.rs` | Standard stdio Model Context Protocol server (`cloudlab-mcp.exe`, 24 tools) sharing the live SQLite state with the desktop UI. |
| **Bundled Headless CLI** | `src-tauri/src/bin/cloudlab_cli.rs` | Deterministic JSON CLI (`cloudlab-cli.exe`) for PowerShell scripts, CI/CD, and terminal agents. |
| **Custom NSIS Installer** | `src-tauri/nsis/cloudlab-installer.nsi` | Portable Tauri 2 Handlebars NSIS script featuring a **Choose Components** wizard page (Desktop App, MCP Server, Headless CLI, User PATH). |
| **Signing & Release CI** | `scripts/sign-release.ps1`, `.github/workflows/release.yml` | Windows Authenticode signing (Azure Trusted Signing, PFX, Certificate Store, or local dev dry-run) + `SHA256SUMS.txt` generation and automated release publishing to `OtienoOdu/CloudLab`. |

---

## Development Prerequisites (Windows 10/11 x64)

1. **Oracle VirtualBox 7.x** — [Download VirtualBox](https://www.virtualbox.org/wiki/Downloads) (with VT-x / AMD-V enabled in BIOS/UEFI).
2. **Node.js 20+** — For building the React/Vite frontend.
3. **Rust Toolchain (`rustup`)** — `stable-x86_64-pc-windows-msvc` or `stable-x86_64-pc-windows-gnu` (note `src-tauri/.cargo/config.toml` sets `link-self-contained=yes` for GNU builds).
4. **Windows SDK (`signtool.exe`)** or **Azure Trusted Signing** *(optional — required only for signing public releases)*.

---

## Local Development Commands

```powershell
# 1. Install frontend dependencies & audit
npm ci
npm audit --audit-level=high

# 2. Type-check and build code-split frontend bundle
npm run build

# 3. Run CloudLab Desktop in development mode
npm run tauri dev
```

---

## Building the Official Windows Installer

Always build `cloudlab-cli.exe` and `cloudlab-mcp.exe` **before** running `tauri build`, because the NSIS installer bundles them from `src-tauri\target\release\`.

```powershell
# 1. Build bundled MCP Server & Headless CLI in release mode
Push-Location src-tauri
cargo build --release --bin cloudlab-cli --bin cloudlab-mcp
Pop-Location

# 2. Build Desktop App + NSIS Installer (CloudLab_<version>_x64-setup.exe)
npx tauri build --bundles nsis
```

The installer is output to:
```
src-tauri\target\release\bundle\nsis\CloudLab_1.0.0_x64-setup.exe
```

---

## Code Signing & Checksums

Use [`scripts/sign-release.ps1`](./scripts/sign-release.ps1) to sign all release executables and generate `SHA256SUMS.txt`:

```powershell
# Option A: Microsoft Azure Trusted Signing (recommended for public Windows releases)
.\scripts\sign-release.ps1 -Version 1.0.0 -Mode azure `
  -AzureEndpoint "https://eus.codesigning.azure.net/" `
  -AzureAccountName "cloudlab-signing" `
  -AzureCertProfile "cloudlab-public-trust"

# Option B: CA-issued OV/EV .pfx certificate (via Windows SDK signtool.exe)
.\scripts\sign-release.ps1 -Version 1.0.0 -Mode pfx `
  -PfxPath "C:\path\to\codesign.pfx" -PfxPassword $env:SIGN_PASS

# Option C: Windows Certificate Store / Hardware EV USB Token
.\scripts\sign-release.ps1 -Version 1.0.0 -Mode store -CertThumbprint "<SHA1_THUMBPRINT>"

# Option D: Generate SHA256SUMS.txt without signing
.\scripts\sign-release.ps1 -Version 1.0.0 -Mode checksums-only
```

### Automated GitHub Actions Release Pipeline

Pushing a version tag (e.g. `git tag v1.0.0 && git push origin v1.0.0`) runs [`.github/workflows/release.yml`](./.github/workflows/release.yml), which builds, audits, signs (when Azure Trusted Signing or PFX repository secrets are set), smoke-tests `cloudlab-cli.exe` and `cloudlab-mcp.exe`, generates `SHA256SUMS.txt`, and publishes the release assets to **`OtienoOdu/CloudLab`** (using the `PUBLIC_RELEASE_TOKEN` secret).

---

## Security Highlights

- **Zero host code execution**: All user builds, Docker containers, scripts, and terminal sessions run strictly inside Ubuntu VirtualBox VMs over SSH.
- **Windows DPAPI secret vault**: Project `.env` secrets and Cloudflare API tokens are encrypted at rest via `CryptProtectData` (`dpapi:v1:`) bound to the current Windows user profile.
- **SSH Host Key Pinning (TOFU)**: Enforced globally across all SSH sessions, file transfers, and interactive PTY terminals via an in-memory + SQLite fingerprint registry.
- **VM-to-Host Egress Isolation**: Persistent `cloudlab-egress-isolation.service` installs `iptables` rules (including `DOCKER-USER`) blocking VirtualBox NAT gateway (`10.0.2.2`) and host LAN traversal.
- **Supply-Chain Integrity**: Official Ubuntu cloud images verified by `SHA256SUMS`; `cloudflared` pinned to exact release `2026.12.0` with SHA-256 verification before install; NodeSource installed via GPG-signed APT keyring instead of `curl | bash`.
- **Secret Redaction**: Activity logs, deployment errors, and agent responses automatically redact tokens, passwords, and private keys.

---

## License

MIT License — see [LICENSE](./LICENSE).
