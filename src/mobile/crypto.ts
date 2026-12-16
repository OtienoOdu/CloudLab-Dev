/**
 * CloudLab Mobile Companion — Cryptographic Identity & Signed Request Engine
 *
 * - On Secure Contexts (`https://`, Tailscale HTTPS, Cloudflare Tunnel, `localhost`):
 *   Uses non-extractable WebCrypto ECDSA P-256 keys stored in IndexedDB (`extractable: false`).
 * - On Plain LAN HTTP (`http://192.168.x.x` on home Wi-Fi where Safari/Chrome disables `crypto.subtle`):
 *   Automatically falls back to Cure53-audited `@noble/curves/nist.js` (P-256) + `@noble/hashes/sha2.js`
 *   producing identical 91-byte SPKI DER public keys and 64-byte IEEE P1363 `(r || s)` signatures.
 */
import { p256 } from "@noble/curves/nist.js";
import { sha256 } from "@noble/hashes/sha2.js";

const IDB_NAME = "cloudlab_mobile_vault_v1";
const IDB_STORE = "keys";
const PAIR_STORAGE_KEY = "cloudlab_mobile_pairing_v1";
const FALLBACK_SK_KEY = "cloudlab_mobile_lan_p256_sk_v1";

let cachedIdentity: MobileIdentity | null = null;

// Standard ASN.1 DER SPKI header for an uncompressed 65-byte NIST P-256 public key (total 91 bytes)
const P256_SPKI_PREFIX = new Uint8Array([
  0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01,
  0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
]);

export interface StoredPairing {
  deviceId: string;
  desktopId: string;
  desktopName: string;
  desktopPubSpki: string;
  baseUrl: string;
  scope: "monitor" | "operator" | "admin" | string;
  allowSsh: boolean;
  allowDestructive: boolean;
  keyMode: "webcrypto" | "lan_p256";
  pairedAt: string;
}

export interface QrPairingPayload {
  s: string; // sessionId
  t: string; // one-time 256-bit token
  d: string; // desktopId
  n: string; // desktopName
  k: string; // desktopPubSpki
  sc: string; // scope
  r?: string | null; // optional relayUrl
}

function bytesToBase64(bytes: Uint8Array): string {
  let bin = "";
  for (let i = 0; i < bytes.length; i++) {
    bin += String.fromCharCode(bytes[i]);
  }
  return btoa(bin);
}

function base64ToBytes(b64: string): Uint8Array {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) {
    out[i] = bin.charCodeAt(i);
  }
  return out;
}

function bytesToHex(bytes: Uint8Array): string {
  return Array.from(bytes)
    .map((b) => b.toString(16).padStart(2, "0"))
    .join("");
}

export function decodeBase64UrlJson<T>(raw: string): T | null {
  try {
    const pad = raw.length % 4 === 0 ? "" : "=".repeat(4 - (raw.length % 4));
    const std = raw.replace(/-/g, "+").replace(/_/g, "/") + pad;
    const bytes = base64ToBytes(std);
    const text = new TextDecoder().decode(bytes);
    return JSON.parse(text) as T;
  } catch {
    return null;
  }
}

export function isWebCryptoAvailable(): boolean {
  return typeof window !== "undefined" && Boolean(window.crypto?.subtle);
}

function randomHex(byteLen = 16): string {
  const buf = new Uint8Array(byteLen);
  if (typeof window !== "undefined" && window.crypto?.getRandomValues) {
    window.crypto.getRandomValues(buf);
  } else {
    for (let i = 0; i < byteLen; i++) buf[i] = Math.floor(Math.random() * 256);
  }
  return bytesToHex(buf);
}

// --- IndexedDB Storage for Non-Extractable WebCrypto KeyPair ---

function openVaultDb(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(IDB_NAME, 1);
    req.onupgradeneeded = () => {
      if (!req.result.objectStoreNames.contains(IDB_STORE)) {
        req.result.createObjectStore(IDB_STORE);
      }
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

async function idbGet<T>(key: string): Promise<T | null> {
  const db = await openVaultDb();
  return new Promise((resolve, reject) => {
    const tx = db.transaction(IDB_STORE, "readonly");
    const req = tx.objectStore(IDB_STORE).get(key);
    req.onsuccess = () => resolve((req.result as T) ?? null);
    req.onerror = () => reject(req.error);
  });
}

async function idbSet<T>(key: string, value: T): Promise<void> {
  const db = await openVaultDb();
  return new Promise((resolve, reject) => {
    const tx = db.transaction(IDB_STORE, "readwrite");
    tx.objectStore(IDB_STORE).put(value, key);
    tx.oncomplete = () => resolve();
    tx.onerror = () => reject(tx.error);
  });
}

async function idbClear(): Promise<void> {
  try {
    const db = await openVaultDb();
    await new Promise<void>((resolve) => {
      const tx = db.transaction(IDB_STORE, "readwrite");
      tx.objectStore(IDB_STORE).clear();
      tx.oncomplete = () => resolve();
      tx.onerror = () => resolve();
    });
  } catch {
    // ignore
  }
}

export interface MobileIdentity {
  mode: "webcrypto" | "lan_p256";
  publicKeySpkiB64: string;
  signBytes: (data: Uint8Array) => Promise<string>;
}

/**
 * Load or generate this phone's persistent ECDSA P-256 identity key.
 */
export async function getOrCreateMobileIdentity(preferredMode?: "webcrypto" | "lan_p256"): Promise<MobileIdentity> {
  if (cachedIdentity && (!preferredMode || cachedIdentity.mode === preferredMode)) {
    return cachedIdentity;
  }

  if (preferredMode !== "lan_p256" && isWebCryptoAvailable()) {
    try {
      let kp = await idbGet<CryptoKeyPair>("p256_identity");
      if (!kp?.privateKey || !kp?.publicKey) {
        // If caller specifically expects an existing webcrypto pairing, retry IDB once before generating
        if (preferredMode === "webcrypto") {
          await new Promise((r) => setTimeout(r, 120));
          kp = await idbGet<CryptoKeyPair>("p256_identity");
        }
        if (!kp?.privateKey || !kp?.publicKey) {
          kp = await window.crypto.subtle.generateKey(
            { name: "ECDSA", namedCurve: "P-256" },
            false, // Non-extractable private key!
            ["sign", "verify"]
          );
          await idbSet("p256_identity", kp);
        }
      }
      const spki = new Uint8Array(await window.crypto.subtle.exportKey("spki", kp.publicKey));
      const publicKeySpkiB64 = bytesToBase64(spki);
      const priv = kp.privateKey;
      cachedIdentity = {
        mode: "webcrypto",
        publicKeySpkiB64,
        signBytes: async (data: Uint8Array) => {
          const copy = new Uint8Array(data.byteLength);
          copy.set(data);
          const sigBuf = await window.crypto.subtle.sign(
            { name: "ECDSA", hash: "SHA-256" },
            priv,
            copy.buffer
          );
          return bytesToBase64(new Uint8Array(sigBuf));
        },
      };
      return cachedIdentity;
    } catch {
      if (preferredMode === "webcrypto") {
        throw new Error("Secure key storage temporarily unavailable. Tap refresh to retry.");
      }
      // Fall through cleanly if IndexedDB or WebCrypto is unavailable in private browsing
    }
  }

  // Audited pure-TS P-256 fallback for plain LAN Wi-Fi HTTP contexts
  let skBytes: Uint8Array;
  const saved = localStorage.getItem(FALLBACK_SK_KEY);
  if (saved) {
    skBytes = base64ToBytes(saved);
  } else {
    const generated = p256.keygen();
    skBytes = generated.secretKey;
    localStorage.setItem(FALLBACK_SK_KEY, bytesToBase64(skBytes));
  }
  const uncompressedPub = p256.getPublicKey(skBytes, false); // 65 bytes (0x04 || X || Y)
  const spki = new Uint8Array(P256_SPKI_PREFIX.length + uncompressedPub.length);
  spki.set(P256_SPKI_PREFIX, 0);
  spki.set(uncompressedPub, P256_SPKI_PREFIX.length);
  const publicKeySpkiB64 = bytesToBase64(spki);

  cachedIdentity = {
    mode: "lan_p256",
    publicKeySpkiB64,
    signBytes: async (data: Uint8Array) => {
      const sigBytes = p256.sign(data, skBytes, { prehash: true });
      return bytesToBase64(sigBytes);
    },
  };
  return cachedIdentity;
}

/**
 * Independently compute the 6-digit Short Authentication String (SAS) matching Rust `compute_sas_code`.
 */
export function computeSasCode(
  desktopPubSpki: string,
  mobilePubSpki: string,
  token: string
): string {
  const input = new TextEncoder().encode(
    `cloudlab-sas-v1:${desktopPubSpki}:${mobilePubSpki}:${token}`
  );
  const digest = sha256(input);
  const view = new DataView(digest.buffer, digest.byteOffset, digest.byteLength);
  const num = view.getUint32(0, false) % 1_000_000;
  const hi = String(Math.floor(num / 1000)).padStart(3, "0");
  const lo = String(num % 1000).padStart(3, "0");
  return `${hi}-${lo}`;
}

export function loadStoredPairing(): StoredPairing | null {
  try {
    const raw = localStorage.getItem(PAIR_STORAGE_KEY);
    return raw ? (JSON.parse(raw) as StoredPairing) : null;
  } catch {
    return null;
  }
}

export async function restoreStoredPairingAsync(): Promise<StoredPairing | null> {
  const fromLs = loadStoredPairing();
  if (fromLs) return fromLs;
  try {
    const fromIdb = await idbGet<StoredPairing>("pairing_record");
    if (fromIdb?.deviceId) {
      try {
        localStorage.setItem(PAIR_STORAGE_KEY, JSON.stringify(fromIdb));
      } catch {
        // ignore storage quota errors
      }
      return fromIdb;
    }
  } catch {
    // ignore IDB errors
  }
  return null;
}

export function saveStoredPairing(p: StoredPairing): void {
  try {
    localStorage.setItem(PAIR_STORAGE_KEY, JSON.stringify(p));
  } catch {
    // ignore
  }
  void idbSet("pairing_record", p).catch(() => {});
}

export async function clearStoredPairing(): Promise<void> {
  cachedIdentity = null;
  localStorage.removeItem(PAIR_STORAGE_KEY);
  localStorage.removeItem(FALLBACK_SK_KEY);
  await idbClear();
}

export function isDeviceRevokedError(err: unknown): boolean {
  const e = err as (Error & { status?: number }) | null | undefined;
  if (!e || e.status !== 401) return false;
  const msg = (e.message || "").toLowerCase();
  return msg.includes("revoked") || msg.includes("not paired");
}

async function performSignedFetchOnce<T>(
  pairing: StoredPairing,
  method: "GET" | "POST",
  path: string,
  bodyObj?: unknown
): Promise<T> {
  const id = await getOrCreateMobileIdentity(pairing.keyMode);
  const ts = String(Date.now());
  const nonce = randomHex(16);
  const bodyStr = bodyObj !== undefined ? JSON.stringify(bodyObj) : "";
  const bodyBytes = new TextEncoder().encode(bodyStr);
  const bodyHashHex = bytesToHex(sha256(bodyBytes));
  const canonical = new TextEncoder().encode(
    `${method}\n${path}\n${ts}\n${nonce}\n${bodyHashHex}`
  );
  const signature = await id.signBytes(canonical);

  const base = pairing.baseUrl.replace(/\/$/, "");
  const resp = await fetch(`${base}${path}`, {
    method,
    headers: {
      ...(bodyObj !== undefined ? { "Content-Type": "application/json" } : {}),
      "X-CloudLab-Device": pairing.deviceId,
      "X-CloudLab-Timestamp": ts,
      "X-CloudLab-Nonce": nonce,
      "X-CloudLab-Signature": signature,
    },
    body: bodyObj !== undefined ? bodyStr : undefined,
  });

  const data = await resp.json().catch(() => ({}));
  if (!resp.ok) {
    const msg =
      (data && typeof data === "object" && "error" in data && String(data.error)) ||
      `Request failed (${resp.status})`;
    const err = new Error(msg) as Error & { status?: number };
    err.status = resp.status;
    throw err;
  }
  return data as T;
}

/**
 * Signed HTTP fetch against CloudLab Desktop's Remote Companion Bridge.
 * Signs `METHOD\nPATH\nTIMESTAMP_MS\nNONCE\nSHA256(BODY)` with this phone's P-256 key.
 * Automatically retries once with a fresh timestamp if a backgrounded/sleeping request expired.
 */
export async function signedFetch<T>(
  pairing: StoredPairing,
  method: "GET" | "POST",
  path: string,
  bodyObj?: unknown
): Promise<T> {
  try {
    return await performSignedFetchOnce<T>(pairing, method, path, bodyObj);
  } catch (e) {
    const err = e as Error & { status?: number };
    const msg = (err.message || "").toLowerCase();
    if (
      err.status === 401 &&
      (msg.includes("timestamp") || msg.includes("window") || msg.includes("replay"))
    ) {
      return await performSignedFetchOnce<T>(pairing, method, path, bodyObj);
    }
    throw e;
  }
}

export async function buildSignedWsUrl(pairing: StoredPairing): Promise<string> {
  const id = await getOrCreateMobileIdentity(pairing.keyMode);
  const ts = String(Date.now());
  const nonce = randomHex(16);
  const emptyHash = bytesToHex(sha256(new Uint8Array(0)));
  const canonical = new TextEncoder().encode(`GET\n/api/m/ws\n${ts}\n${nonce}\n${emptyHash}`);
  const sig = await id.signBytes(canonical);

  const wsBase = pairing.baseUrl
    .replace(/\/$/, "")
    .replace(/^https:/i, "wss:")
    .replace(/^http:/i, "ws:");
  const params = new URLSearchParams({
    device: pairing.deviceId,
    ts,
    nonce,
    sig,
  });
  return `${wsBase}/api/m/ws?${params.toString()}`;
}
