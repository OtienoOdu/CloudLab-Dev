# CloudLab Zero-Knowledge Mobile Relay

Self-hostable **Cloudflare Workers + Durable Objects** WebSocket router that connects your **CloudLab Desktop** workstation to your **CloudLab Mobile Companion** over 4G/5G without opening any inbound ports on your home router or Windows Firewall.

## Security Model

- **Zero-Knowledge Routing**: Rooms are keyed by the 256-bit SHA-256 hash of your Desktop's anonymous identity UUID (`?room=<sha256>&role=desktop|mobile`). The Worker never sees CloudLab API keys, DPAPI vault secrets, SSH keys, or VM credentials.
- **Cryptographic Request Verification on Desktop**: Every RPC message arriving through the relay is still verified inside CloudLab Desktop using the paired phone's **ECDSA P-256** public key, `±45s` timestamp window, 90-second anti-replay nonce cache, and device permission scope (`monitor` / `operator` / `admin`).
- **Hibernatable WebSockets**: Built on Cloudflare Durable Objects WebSocket Hibernation (`ctx.acceptWebSocket`), so idle connections consume near-zero compute.
- **Abuse Controls**: Enforces strict 64-character hex room IDs, a 256 KiB per-frame cap, single active Desktop ownership per room, and at most 8 concurrent mobile clients per room.

## 1-Command Self-Hosting on Cloudflare

```bash
cd relay
npm install
npx wrangler login
npm run deploy
```

Wrangler outputs your Worker URL, for example:

```text
https://cloudlab-mobile-relay.<your-subdomain>.workers.dev
```

## Connecting CloudLab Desktop

1. Open **CloudLab Desktop → Settings → Mobile Companion (Remote Access)**.
2. Enable **Remote Companion Bridge**.
3. Paste your Worker WebSocket URL into **Optional Zero-Knowledge Relay (WSS)**:
   ```text
   wss://cloudlab-mobile-relay.<your-subdomain>.workers.dev
   ```
4. Click **Save Bridge Settings**. Desktop opens a single outbound TLS WebSocket to your Worker and shows **Relay connected**.
5. Pair your phone via QR code (LAN Wi-Fi, Tailscale, or Custom Cloudflare Tunnel HTTPS).
