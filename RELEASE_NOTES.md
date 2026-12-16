## What's New in CloudLab v1.1.0

### Over-the-Air (OTA) Automatic Updates & Changelog
- **Automatic GitHub Release Updates**: Checks `OtienoOdu/CloudLab` automatically on launch and every 6 hours via GitHub's zero-rate-limit CDN (`latest.json`).
- **Cryptographic Ed25519 Verification**: Every OTA package is verified against CloudLab's embedded Ed25519 public key before installation.
- **Background Auto-Download & Live Changelog**: Streams verified updates in the background with a non-intrusive header indicator, live progress bar, full rendered release changelog, active-task safety guard, and passive NSIS upgrade (`/P /UPDATE /R`) that preserves your CLI/MCP component selections while keeping running Ubuntu VMs & tunnels online.

### Multi-Registrar Domains & Zero-Cloudflare Tunnels
- **Works with Any Domain Registrar**: Connect domains bought from **Namecheap, GoDaddy, Porkbun, Hostinger, DigitalOcean DNS, AWS Route 53, Squarespace**, or any other registrar.
- **Native Multi-Registrar DNS APIs**: Full DNS record CRUD (`A`, `AAAA`, `CNAME`, `TXT`) for **Porkbun**, **DigitalOcean DNS**, and **GoDaddy** (with DPAPI-encrypted credentials) alongside Cloudflare.
- **Registrar-Specific Manual DNS & NS-Switch Wizard**: Generates exact copyable DNS rows for every mapped hostname (`@`, `staging`, `api`) plus a 2-minute Nameserver delegation guide for keeping billing at your registrar while using free Cloudflare Tunnel.
- **Zero-Cloudflare Public Tunnels**: Run **Tailscale Funnel**, **ngrok** (custom CNAME or free URL), **Pinggy** (zero-install SSH HTTPS), or a **Self-Hosted SSH Relay VPS** directly inside your Ubuntu Droplet as persistent systemd services.
- **Local Custom Domains & Automated Let's Encrypt SSL**: Instant offline `.nip.io` / local-hosts Nginx virtual hosts, plus one-click validated **Nginx + Certbot (`certbot --nginx`)** HTTPS certificates for public IP / remote servers.
- **28 MCP Tools & Upgraded CLI**: Added `cloudlab_dns_provider_records`, `cloudlab_manual_dns_guide`, `cloudlab_provision_nginx_ssl`, and `cloudlab_setup_external_tunnel` plus matching `cloudlab-cli` commands.
