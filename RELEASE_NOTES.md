## What's New in CloudLab v1.3.0

### Next-Generation Native Tool-Calling AI Assistant (34 Full-App Tools)
- **Complete Platform Control from Chat**: Ask AI now natively operates every CloudLab feature — Droplet provisioning & lifecycle, Domain registration, Cloudflare Zones/DNS/Tunnels, Porkbun/DigitalOcean/GoDaddy DNS APIs, registrar-tailored Manual DNS guides, Nginx + Let's Encrypt Certbot SSL, Zero-Cloudflare tunnels (Tailscale Funnel, ngrok, Pinggy, SSH Relay, local `.nip.io` domains), Full-Stack Project imports/deployments, UFW & Cloud Firewalls, VirtualBox Snapshots, VDI Volumes, SSH Keys, Learning Lab validation, and safe read-only Ubuntu diagnostics.
- **Multi-Step Agentic Loop & Live Streaming**: Real-time SSE/NDJSON token streaming with a **Stop** button, collapsible live tool execution traces with **Open** deep-links, automatic post-action verification, persistent SQLite chat threads, and automatic live UI refresh across pages.
- **Rich Formatted Markdown Responses**: Powered by `react-markdown` + `remark-gfm` with clear heading hierarchy, scrollable styled tables, language-tagged code blocks with 1-click **Copy** buttons, callout quotes, expandable wide reading mode (`440px` / `660px`), and safe external links.

### Hardened BYOK Security Architecture
- **DPAPI + `Zeroizing` Memory Protection**: Bring-Your-Own-Key API keys for **Google Gemini, OpenAI, Anthropic Claude, OpenRouter, Groq, Ollama (Local), and OpenAI-Compatible** endpoints are encrypted at rest via Windows DPAPI and wiped from RAM immediately after each request, with **Test Connection** and **Revoke Key** controls.
- **Host Pinning, Zero Redirects & Outbound Secret Firewall**: Official cloud providers use canonical pinned HTTPS hosts with HTTP redirects disabled (`Policy::none()`), strict model ID validation, mandatory outbound secret/pattern redaction before leaving your PC, and `<untrusted_observation>` prompt-injection isolation.
- **Anti-Spoofing Approvals & Secret-Blind Vault Cards**: Every mutating or destructive action displays server-computed descriptions and exact verified parameters; Destructive actions and Ubuntu shell execution always require confirmation. Provider credentials (Cloudflare, Porkbun, DigitalOcean, GoDaddy, ngrok) are captured via an encrypted inline **DPAPI Vault Card** that never enters the LLM chat.
- **Local-Only Privacy Lock & Step Guardrails**: Toggle Local-Only Mode to block all cloud LLM requests (Ollama/localhost only) and configure per-turn max agent steps to protect BYOK spend.

### Windows Taskbar & Installer Logo Fix
- **Crisp Cloud Logo Everywhere**: Fixed the NSIS installer & uninstaller icons (`{{installer_icon}}`), added explicit high-DPI `WM_SETICON` runtime taskbar icon binding on startup, and added automatic Windows Explorer icon-cache refresh (`SHChangeNotify`) on install and OTA upgrades.
