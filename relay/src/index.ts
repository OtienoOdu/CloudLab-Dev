import { DurableObject } from "cloudflare:workers";

export interface Env {
  RELAY_ROOM: DurableObjectNamespace<RelayRoom>;
}

const ROOM_ID_RE = /^[a-f0-9]{64}$/;
const MAX_FRAME_BYTES = 262_144; // 256 KiB per opaque frame
const MAX_MOBILE_CLIENTS_PER_ROOM = 8;

type PeerRole = "desktop" | "mobile";

/**
 * Zero-Knowledge Hibernatable WebSocket Room.
 *
 * Security invariants:
 * - Room IDs are 256-bit SHA-256 hashes of the Desktop's anonymous UUID.
 * - Relay never stores, logs, or inspects application secrets — it only forwards
 *   cryptographically signed / end-to-end encrypted frames between Desktop and paired phones.
 * - At most 1 active `desktop` socket and up to 8 `mobile` sockets per room.
 * - Uses Cloudflare's Hibernatable WebSocket API so idle rooms consume near-zero compute.
 */
export class RelayRoom extends DurableObject<Env> {
  async fetch(request: Request): Promise<Response> {
    const upgradeHeader = request.headers.get("Upgrade");
    if (!upgradeHeader || upgradeHeader.toLowerCase() !== "websocket") {
      return new Response("Expected WebSocket upgrade", { status: 426 });
    }

    const url = new URL(request.url);
    const roleParam = url.searchParams.get("role");
    if (roleParam !== "desktop" && roleParam !== "mobile") {
      return new Response("Invalid role (must be desktop or mobile)", { status: 400 });
    }
    const role: PeerRole = roleParam;

    if (role === "desktop") {
      // Replace any stale desktop socket cleanly so reconnects recover immediately
      for (const existing of this.ctx.getWebSockets("desktop")) {
        try {
          existing.close(1000, "Replaced by newer desktop connection");
        } catch {
          // Ignore already-closed sockets
        }
      }
    } else {
      const mobileSockets = this.ctx.getWebSockets("mobile");
      if (mobileSockets.length >= MAX_MOBILE_CLIENTS_PER_ROOM) {
        return new Response("Too many concurrent mobile sessions in this room", { status: 429 });
      }
    }

    const pair = new WebSocketPair();
    const [client, server] = Object.values(pair);

    // Tag socket with its role for zero-memory hibernation lookup
    this.ctx.acceptWebSocket(server, [role]);

    return new Response(null, { status: 101, webSocket: client });
  }

  async webSocketMessage(ws: WebSocket, message: string | ArrayBuffer): Promise<void> {
    const byteLength =
      typeof message === "string" ? new TextEncoder().encode(message).byteLength : message.byteLength;
    if (byteLength > MAX_FRAME_BYTES) {
      ws.close(1009, "Frame exceeds 256 KiB limit");
      return;
    }

    const tags = this.ctx.getTags(ws);
    const senderRole = tags[0] as PeerRole | undefined;

    if (senderRole === "mobile") {
      const desktops = this.ctx.getWebSockets("desktop");
      if (desktops.length === 0) {
        try {
          ws.send(JSON.stringify({ error: "Desktop workstation is offline", status: 503 }));
        } catch {
          // Ignore send failure
        }
        return;
      }
      for (const desktop of desktops) {
        try {
          desktop.send(message);
        } catch {
          // Socket closed mid-flight
        }
      }
    } else if (senderRole === "desktop") {
      const mobiles = this.ctx.getWebSockets("mobile");
      for (const mobile of mobiles) {
        try {
          mobile.send(message);
        } catch {
          // Ignore stale mobile socket
        }
      }
    }
  }

  async webSocketClose(ws: WebSocket, code: number, reason: string): Promise<void> {
    try {
      ws.close(code, reason);
    } catch {
      // Already closed
    }
  }

  async webSocketError(ws: WebSocket): Promise<void> {
    try {
      ws.close(1011, "WebSocket transport error");
    } catch {
      // Ignore
    }
  }
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);

    if (url.pathname === "/health" || url.pathname === "/") {
      return Response.json(
        {
          ok: true,
          service: "cloudlab-mobile-relay",
          mode: "zero-knowledge-websocket-router",
        },
        {
          headers: {
            "Cache-Control": "no-store",
            "X-Content-Type-Options": "nosniff",
          },
        }
      );
    }

    if (url.pathname === "/ws") {
      const room = url.searchParams.get("room") ?? "";
      if (!ROOM_ID_RE.test(room)) {
        return new Response("Invalid room identifier (expected 64-char lowercase hex SHA-256)", {
          status: 400,
        });
      }

      const stub = env.RELAY_ROOM.getByName(room);
      return stub.fetch(request);
    }

    return new Response("Not Found", { status: 404 });
  },
};
