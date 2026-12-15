import React from "react";
import {
  CheckCircle2,
  Copy,
  Globe,
  KeyRound,
  Plus,
  RefreshCw,
  ShieldCheck,
  Terminal,
  Trash2,
  XCircle,
} from "lucide-react";
import { Button, Card, StatusDot, cn } from "@/components/ui/primitives";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import { api, formatApiError, isTauriRuntime } from "@/lib/tauri";
import type {
  CloudflareDnsRecord,
  CloudflareTunnelRecord,
  CloudflareZoneInfo,
  DomainRecord,
  DomainVerificationResult,
} from "@/types/cloudlab";

export function DomainsPage() {
  const { droplets, pushToast } = useCloudLabStore();
  const runningDroplets = droplets.filter((d) => d.status === "running");

  const [tab, setTab] = React.useState<"domains" | "dns" | "tunnels" | "wizard">("domains");
  const [domains, setDomains] = React.useState<DomainRecord[]>([]);
  const [tunnels, setTunnels] = React.useState<CloudflareTunnelRecord[]>([]);

  // Cloudflare API State
  const [hasCfToken, setHasCfToken] = React.useState(false);
  const [cfTokenInput, setCfTokenInput] = React.useState("");
  const [zones, setZones] = React.useState<CloudflareZoneInfo[]>([]);
  const [selectedZoneId, setSelectedZoneId] = React.useState("");
  const [dnsRecords, setDnsRecords] = React.useState<CloudflareDnsRecord[]>([]);
  const [loadingCf, setLoadingCf] = React.useState(false);

  // DNS Record Form
  const [recType, setRecType] = React.useState("CNAME");
  const [recName, setRecName] = React.useState("");
  const [recContent, setRecContent] = React.useState("");
  const [recProxied, setRecProxied] = React.useState(true);

  // Domain & Tunnel Setup Wizard
  const [wizDomain, setWizDomain] = React.useState("example.com");
  const [wizProvider, setWizProvider] = React.useState("cloudflare");
  const [wizAccessMode, setWizAccessMode] = React.useState<"cloudflare_tunnel" | "public_ip" | "manual_dns">(
    "cloudflare_tunnel"
  );
  const [wizDropletId, setWizDropletId] = React.useState("");
  const [wizTunnelName, setWizTunnelName] = React.useState("cloudlab-ubuntu-tunnel");
  const [wizHostnames, setWizHostnames] = React.useState<{ host: string; port: number }[]>([
    { host: "staging.example.com", port: 80 },
    { host: "www.example.com", port: 80 },
    { host: "api.example.com", port: 8000 },
  ]);
  const [optimizingCsp, setOptimizingCsp] = React.useState(false);
  const [cspNote, setCspNote] = React.useState<string | null>(null);
  const [togglingTunnelId, setTogglingTunnelId] = React.useState<string | null>(null);
  const [settingUpTunnel, setSettingUpTunnel] = React.useState(false);
  const [tunnelLogs, setTunnelLogs] = React.useState("");
  const [verifyResult, setVerifyResult] = React.useState<DomainVerificationResult | null>(null);
  const [verifying, setVerifying] = React.useState(false);

  const loadAll = React.useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const [doms, tuns, hasTok] = await Promise.all([
        api.listDomains(),
        api.listCloudflareTunnels(),
        api.hasCloudflareToken(),
      ]);
      setDomains(doms);
      setTunnels(tuns);
      setHasCfToken(hasTok);
      if (hasTok) {
        const z = await api.listCloudflareZones().catch(() => []);
        setZones(z);
        if (z.length > 0 && !selectedZoneId) setSelectedZoneId(z[0].id);
      }
    } catch {
      // ignore
    }
  }, [selectedZoneId]);

  React.useEffect(() => {
    void loadAll();
  }, [loadAll]);

  React.useEffect(() => {
    if (!wizDropletId && runningDroplets.length > 0) {
      setWizDropletId(runningDroplets[0].id);
    }
  }, [runningDroplets, wizDropletId]);

  const loadDns = React.useCallback(async (zoneId: string) => {
    if (!zoneId || !isTauriRuntime()) return;
    setLoadingCf(true);
    try {
      setDnsRecords(await api.listCloudflareDns(zoneId));
    } catch (err) {
      pushToast({ title: "DNS fetch failed", description: formatApiError(err), tone: "error" });
    } finally {
      setLoadingCf(false);
    }
  }, [pushToast]);

  React.useEffect(() => {
    if (tab === "dns" && selectedZoneId) {
      void loadDns(selectedZoneId);
    }
  }, [tab, selectedZoneId, loadDns]);

  const handleSaveToken = async (e: React.FormEvent) => {
    e.preventDefault();
    setLoadingCf(true);
    try {
      const status = await api.saveCloudflareToken(cfTokenInput.trim());
      setCfTokenInput("");
      setHasCfToken(true);
      pushToast({ title: `Cloudflare token verified (${status})`, tone: "success" });
      await loadAll();
    } catch (err) {
      pushToast({ title: "Cloudflare auth failed", description: formatApiError(err), tone: "error" });
    } finally {
      setLoadingCf(false);
    }
  };

  const handleSetupTunnel = async () => {
    const zone = zones.find((z) => z.id === selectedZoneId);
    if (!zone || !wizDropletId) {
      pushToast({
        title: "Select a Cloudflare zone and a running Ubuntu Droplet first",
        tone: "warning",
      });
      return;
    }
    setSettingUpTunnel(true);
    try {
      const tun = await api.setupCloudflareTunnel(
        wizDropletId,
        zone.accountId,
        zone.id,
        wizTunnelName.trim() || "cloudlab-tunnel",
        wizHostnames.map((h) => [h.host.trim(), h.port])
      );
      await api.saveDomain({
        id: "",
        domain: wizDomain.trim(),
        provider: "cloudflare",
        accessMode: "cloudflare_tunnel",
        projectId: null,
        dropletId: wizDropletId,
        zoneId: zone.id,
        tunnelId: tun.tunnelId,
        targetPort: 80,
        sslStatus: "cloudflare_edge",
        dnsStatus: "verified",
        routesJson: JSON.stringify(wizHostnames),
        createdAt: "",
      });
      pushToast({
        title: "Cloudflare Tunnel running inside Ubuntu!",
        description: `Configured ${wizHostnames.length} hostname(s) with Cloudflare Edge HTTPS.`,
        tone: "success",
      });
      await loadAll();
    } catch (err) {
      pushToast({ title: "Tunnel setup failed", description: formatApiError(err), tone: "error" });
    } finally {
      setSettingUpTunnel(false);
    }
  };

  const handleSaveManualDomain = async () => {
    try {
      await api.saveDomain({
        id: "",
        domain: wizDomain.trim(),
        provider: wizProvider,
        accessMode: wizAccessMode,
        projectId: null,
        dropletId: wizDropletId || null,
        zoneId: null,
        tunnelId: null,
        targetPort: 80,
        sslStatus: "pending",
        dnsStatus: "pending",
        routesJson: JSON.stringify(wizHostnames),
        createdAt: "",
      });
      pushToast({ title: `Saved domain '${wizDomain}'`, tone: "success" });
      await loadAll();
    } catch (err) {
      pushToast({ title: "Save failed", description: formatApiError(err), tone: "error" });
    }
  };

  const handleVerifyDomain = async (domainName: string, dropletId: string | null, mode: string) => {
    setVerifying(true);
    setVerifyResult(null);
    try {
      const res = await api.verifyDomain(domainName, dropletId, mode);
      setVerifyResult(res);
      pushToast({
        title: res.allPassed ? `${domainName} passed all live checks!` : `${domainName} has incomplete checks`,
        tone: res.allPassed ? "success" : "warning",
      });
    } catch (err) {
      pushToast({ title: "Verification failed", description: formatApiError(err), tone: "error" });
    } finally {
      setVerifying(false);
    }
  };

  return (
    <div className="mx-auto max-w-7xl space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-ink">
            Domains, DNS, HTTPS & Cloudflare Tunnel
          </h1>
          <p className="mt-1 text-xs text-ink-secondary">
            Connect real domains to your local Ubuntu VMs using in-VM Cloudflare Tunnel (<code className="font-mono">cloudflared</code>) without opening router ports or exposing SSH.
          </p>
        </div>
        <Button variant="primary" size="sm" onClick={() => setTab("wizard")}>
          <Plus className="h-3.5 w-3.5" />
          Domain Setup Wizard
        </Button>
      </div>

      {/* Cloudflare Scoped Token Bar */}
      <Card className="p-4">
        <form onSubmit={handleSaveToken} className="flex flex-wrap items-center justify-between gap-3 text-xs">
          <div className="flex items-center gap-2">
            <KeyRound className="h-4 w-4 text-ink-secondary" />
            <div>
              <div className="font-semibold text-ink">
                Cloudflare API Token{" "}
                <span className="font-mono font-normal text-ink-muted">
                  {hasCfToken ? "(Connected)" : "(Not connected)"}
                </span>
              </div>
              <div className="text-[11px] text-ink-muted">
                Least-privilege scopes required: <code className="font-mono">Zone:Read</code>,{" "}
                <code className="font-mono">DNS:Edit</code>,{" "}
                <code className="font-mono">Account:Cloudflare Tunnel:Edit</code>. Stored securely, never logged.
              </div>
            </div>
          </div>
          <div className="flex items-center gap-2">
            <input
              type="password"
              value={cfTokenInput}
              onChange={(e) => setCfTokenInput(e.target.value)}
              placeholder={hasCfToken ? "Enter new token to replace..." : "Paste scoped Cloudflare API token..."}
              className="w-64 rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
            />
            <Button variant="secondary" size="sm" type="submit" loading={loadingCf} disabled={!cfTokenInput.trim()}>
              Verify & Save
            </Button>
          </div>
        </form>
      </Card>

      {/* Sub-navigation */}
      <div className="flex gap-1 border-b border-border">
        {(
          [
            { id: "domains", label: `Domains (${domains.length})` },
            { id: "dns", label: "Cloudflare DNS" },
            { id: "tunnels", label: `Cloudflare Tunnels (${tunnels.length})` },
            { id: "wizard", label: "Domain Setup Wizard" },
          ] as const
        ).map((t) => (
          <button
            key={t.id}
            onClick={() => setTab(t.id)}
            className={cn(
              "border-b-2 px-3.5 py-2 text-xs font-medium",
              tab === t.id ? "border-brand text-ink" : "border-transparent text-ink-secondary hover:text-ink"
            )}
          >
            {t.label}
          </button>
        ))}
      </div>

      {tab === "domains" && (
        <div className="space-y-4">
          <Card className="overflow-hidden">
            {domains.length === 0 ? (
              <div className="p-8 text-center text-xs text-ink-muted">
                No domains connected yet. Open the <strong>Domain Setup Wizard</strong> to connect a domain via Cloudflare Tunnel, Public IP, or Manual DNS.
              </div>
            ) : (
              <table className="w-full text-left text-xs">
                <thead>
                  <tr className="border-b border-border bg-surface-elevated text-[11px] text-ink-muted">
                    <th className="px-4 py-2.5">Domain</th>
                    <th className="px-3 py-2.5">Provider</th>
                    <th className="px-3 py-2.5">Access Mode</th>
                    <th className="px-3 py-2.5">SSL / TLS</th>
                    <th className="px-4 py-2.5 text-right">Actions</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-border">
                  {domains.map((d) => (
                    <tr key={d.id}>
                      <td className="px-4 py-3 font-mono font-semibold text-ink">{d.domain}</td>
                      <td className="px-3 py-3 capitalize text-ink-secondary">{d.provider}</td>
                      <td className="px-3 py-3 font-mono text-[11px] text-ink-secondary">{d.accessMode}</td>
                      <td className="px-3 py-3">
                        <StatusDot
                          status={d.sslStatus === "cloudflare_edge" || d.sslStatus === "active" ? "ok" : "warn"}
                          label={d.sslStatus}
                        />
                      </td>
                      <td className="px-4 py-3 text-right space-x-1.5">
                        <Button
                          variant="secondary"
                          size="xs"
                          loading={verifying}
                          onClick={() => void handleVerifyDomain(d.domain, d.dropletId, d.accessMode)}
                        >
                          <ShieldCheck className="h-3 w-3" />
                          Verify Live
                        </Button>
                        <Button
                          variant="ghost"
                          size="xs"
                          onClick={() => void api.deleteDomain(d.id).then(() => loadAll())}
                        >
                          <Trash2 className="h-3.5 w-3.5 text-red-500" />
                        </Button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </Card>

          {verifyResult && <VerificationCard result={verifyResult} />}
        </div>
      )}

      {tab === "dns" && (
        <Card className="p-5 space-y-4 text-xs">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <Globe className="h-4 w-4 text-ink-secondary" />
              <select
                value={selectedZoneId}
                onChange={(e) => setSelectedZoneId(e.target.value)}
                className="h-8 rounded border border-border bg-canvas px-2.5 font-mono text-xs"
              >
                {zones.length === 0 ? (
                  <option value="">Connect Cloudflare API Token to discover zones</option>
                ) : (
                  zones.map((z) => (
                    <option key={z.id} value={z.id}>
                      {z.name} ({z.status})
                    </option>
                  ))
                )}
              </select>
            </div>
            <div className="flex items-center gap-2">
              <Button
                variant="outline"
                size="xs"
                loading={optimizingCsp}
                disabled={!selectedZoneId}
                onClick={() => {
                  setOptimizingCsp(true);
                  void api
                    .optimizeCloudflareZoneForCsp(selectedZoneId)
                    .then((res) => {
                      setCspNote(
                        `${res.applied.length ? `Applied: ${res.applied.join(", ")}. ` : ""}${res.rumNote}`
                      );
                      pushToast({ title: "Cloudflare CSP compatibility check completed", tone: "success" });
                    })
                    .catch((e) =>
                      pushToast({ title: "Zone CSP optimization failed", description: formatApiError(e), tone: "error" })
                    )
                    .finally(() => setOptimizingCsp(false));
                }}
                title="Disable Rocket Loader & Email Obfuscation to prevent Cloudflare script injections from colliding with strict app CSP headers"
              >
                <ShieldCheck className="h-3 w-3" />
                Optimize Zone for Strict CSP
              </Button>
              <Button
                variant="secondary"
                size="xs"
                loading={loadingCf}
                disabled={!selectedZoneId}
                onClick={() => void loadDns(selectedZoneId)}
              >
                <RefreshCw className="h-3 w-3" />
                Refresh DNS
              </Button>
            </div>
          </div>

          {cspNote && (
            <div className="rounded border border-border-strong bg-canvas p-3 text-[11px] text-ink-secondary">
              <strong className="text-ink">Cloudflare Edge / Strict CSP Compatibility:</strong> {cspNote}
            </div>
          )}

          <div className="grid grid-cols-12 gap-2">
            <select
              value={recType}
              onChange={(e) => setRecType(e.target.value)}
              className="col-span-2 rounded border border-border bg-canvas px-2 py-1.5 font-mono text-xs"
            >
              <option value="CNAME">CNAME</option>
              <option value="A">A</option>
              <option value="AAAA">AAAA</option>
              <option value="TXT">TXT</option>
            </select>
            <input
              value={recName}
              onChange={(e) => setRecName(e.target.value)}
              placeholder="staging.example.com"
              className="col-span-4 rounded border border-border bg-canvas px-2.5 py-1.5 font-mono text-xs"
            />
            <input
              value={recContent}
              onChange={(e) => setRecContent(e.target.value)}
              placeholder="target IP or tunnel CNAME"
              className="col-span-4 rounded border border-border bg-canvas px-2.5 py-1.5 font-mono text-xs"
            />
            <Button
              variant="primary"
              size="xs"
              className="col-span-2"
              disabled={!selectedZoneId || !recName.trim() || !recContent.trim()}
              onClick={() =>
                void api
                  .upsertCloudflareDns(selectedZoneId, recType, recName.trim(), recContent.trim(), recProxied)
                  .then(() => {
                    setRecName("");
                    setRecContent("");
                    pushToast({ title: "DNS record saved in Cloudflare", tone: "success" });
                    return loadDns(selectedZoneId);
                  })
                  .catch((e) => pushToast({ title: "DNS error", description: formatApiError(e), tone: "error" }))
              }
            >
              Save Record
            </Button>
          </div>

          <table className="w-full text-left font-mono text-xs">
            <thead>
              <tr className="border-b border-border text-[11px] text-ink-muted">
                <th className="py-2">Type</th>
                <th className="py-2">Name</th>
                <th className="py-2">Content</th>
                <th className="py-2">Proxy</th>
                <th className="py-2 text-right">Del</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-border">
              {dnsRecords.map((r) => (
                <tr key={r.id}>
                  <td className="py-2 text-ink">{r.recordType}</td>
                  <td className="py-2 text-ink">{r.name}</td>
                  <td className="py-2 text-ink-secondary truncate max-w-xs">{r.content}</td>
                  <td className="py-2 text-ink-muted">{r.proxied ? "Proxied" : "DNS Only"}</td>
                  <td className="py-2 text-right">
                    <Button
                      variant="ghost"
                      size="xs"
                      onClick={() =>
                        void api
                          .deleteCloudflareDns(selectedZoneId, r.id)
                          .then(() => loadDns(selectedZoneId))
                      }
                    >
                      <Trash2 className="h-3.5 w-3.5 text-red-500" />
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </Card>
      )}

      {tab === "tunnels" && (
        <div className="space-y-4">
          <Card className="divide-y divide-border">
            {tunnels.length === 0 ? (
              <div className="p-6 text-xs text-ink-muted">
                No Cloudflare Tunnels configured yet. Use the Domain Setup Wizard to deploy `cloudflared` inside your Ubuntu VM.
              </div>
            ) : (
              tunnels.map((t) => (
                <div key={t.id} className="flex items-center justify-between p-4 text-xs">
                  <div>
                    <div className="font-mono font-semibold text-ink">{t.tunnelName}</div>
                    <div className="font-mono text-[11px] text-ink-muted">
                      ID: {t.tunnelId} · Hostnames: {t.hostnamesJson}
                    </div>
                  </div>
                  <div className="flex items-center gap-2">
                    <StatusDot
                      status={t.status === "connected" ? "ok" : t.status === "paused" ? "idle" : "warn"}
                      label={t.status}
                    />
                    <Button
                      variant={t.status === "connected" ? "danger" : "primary"}
                      size="xs"
                      loading={togglingTunnelId === t.id}
                      onClick={() => {
                        setTogglingTunnelId(t.id);
                        const nextEnabled = t.status !== "connected";
                        void api
                          .setCloudflareTunnelEnabled(t.id, nextEnabled)
                          .then((updated) => {
                            setTunnels((prev) => prev.map((x) => (x.id === updated.id ? updated : x)));
                            pushToast({
                              title: nextEnabled ? "Public tunnel resumed" : "Public tunnel paused",
                              tone: "info",
                            });
                          })
                          .catch((e) =>
                            pushToast({ title: "Tunnel toggle failed", description: formatApiError(e), tone: "error" })
                          )
                          .finally(() => setTogglingTunnelId(null));
                      }}
                    >
                      {t.status === "connected" ? "Pause Public Access" : "Resume Tunnel"}
                    </Button>
                    <Button
                      variant="outline"
                      size="xs"
                      onClick={() =>
                        void api
                          .getTunnelLogs(t.dropletId)
                          .then(setTunnelLogs)
                          .catch((e) =>
                            pushToast({ title: "Log fetch failed", description: formatApiError(e), tone: "error" })
                          )
                      }
                    >
                      <Terminal className="h-3 w-3" />
                      cloudflared Logs
                    </Button>
                  </div>
                </div>
              ))
            )}
          </Card>

          {tunnelLogs && (
            <Card className="p-4">
              <div className="mb-2 text-xs font-semibold text-ink">In-VM cloudflared Service Logs</div>
              <pre className="max-h-64 overflow-auto rounded bg-[#111111] p-3 font-mono text-[11px] text-zinc-300">
                {tunnelLogs}
              </pre>
            </Card>
          )}
        </div>
      )}

      {tab === "wizard" && (
        <Card className="p-5 space-y-5 text-xs">
          <div>
            <h2 className="text-sm font-semibold text-ink">Guided Domain & Public Exposure Setup</h2>
            <p className="mt-0.5 text-ink-secondary">
              Local VirtualBox VMs do not have a public IP address. <strong>Cloudflare Tunnel</strong> is the recommended secure method—it runs <code className="font-mono">cloudflared</code> inside Ubuntu with outbound-only encrypted connections, Cloudflare Edge HTTPS, and zero inbound router port forwarding.
            </p>
          </div>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
            <div>
              <label className="block text-ink-secondary">1. Root Domain</label>
              <input
                value={wizDomain}
                onChange={(e) => setWizDomain(e.target.value)}
                className="mt-1 w-full rounded border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
              />
            </div>
            <div>
              <label className="block text-ink-secondary">2. DNS Provider</label>
              <select
                value={wizProvider}
                onChange={(e) => setWizProvider(e.target.value)}
                className="mt-1 w-full rounded border border-border bg-canvas px-3 py-1.5 text-xs"
              >
                <option value="cloudflare">Cloudflare (Automated API + Tunnel)</option>
                <option value="namecheap">Namecheap (Manual DNS Guide)</option>
                <option value="godaddy">GoDaddy (Manual DNS Guide)</option>
                <option value="porkbun">Porkbun (Manual DNS Guide)</option>
                <option value="other">Other DNS Provider</option>
              </select>
            </div>
            <div>
              <label className="block text-ink-secondary">3. Access Architecture</label>
              <select
                value={wizAccessMode}
                onChange={(e) =>
                  setWizAccessMode(e.target.value as "cloudflare_tunnel" | "public_ip" | "manual_dns")
                }
                className="mt-1 w-full rounded border border-border bg-canvas px-3 py-1.5 text-xs"
              >
                <option value="cloudflare_tunnel">Local VM — Cloudflare Tunnel (Recommended)</option>
                <option value="public_ip">Public Cloud Server — Public IP + Let&apos;s Encrypt</option>
                <option value="manual_dns">Manual DNS Records</option>
              </select>
            </div>
          </div>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
            <div>
              <label className="block text-ink-secondary">Target Ubuntu Droplet</label>
              <select
                value={wizDropletId}
                onChange={(e) => setWizDropletId(e.target.value)}
                className="mt-1 w-full rounded border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
              >
                {runningDroplets.length === 0 ? (
                  <option value="">Start a Droplet first</option>
                ) : (
                  runningDroplets.map((d) => (
                    <option key={d.id} value={d.id}>
                      {d.name}
                    </option>
                  ))
                )}
              </select>
            </div>
            {wizAccessMode === "cloudflare_tunnel" && (
              <>
                <div>
                  <label className="block text-ink-secondary">Cloudflare Zone</label>
                  <select
                    value={selectedZoneId}
                    onChange={(e) => setSelectedZoneId(e.target.value)}
                    className="mt-1 w-full rounded border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                  >
                    {zones.length === 0 ? (
                      <option value="">Save Cloudflare Token above first</option>
                    ) : (
                      zones.map((z) => (
                        <option key={z.id} value={z.id}>
                          {z.name}
                        </option>
                      ))
                    )}
                  </select>
                </div>
                <div>
                  <label className="block text-ink-secondary">Tunnel Name</label>
                  <input
                    value={wizTunnelName}
                    onChange={(e) => setWizTunnelName(e.target.value)}
                    className="mt-1 w-full rounded border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                  />
                </div>
              </>
            )}
          </div>

          {/* Hostname Ingress Table */}
          <div className="space-y-2">
            <div className="flex items-center justify-between">
              <span className="font-semibold text-ink">Hostname → Ubuntu Origin Routing</span>
              <Button
                variant="outline"
                size="xs"
                onClick={() =>
                  setWizHostnames((h) => [...h, { host: `app.${wizDomain}`, port: 80 }])
                }
              >
                <Plus className="h-3 w-3" />
                Add Hostname
              </Button>
            </div>
            {wizHostnames.map((row, idx) => (
              <div key={idx} className="grid grid-cols-12 items-center gap-2">
                <input
                  value={row.host}
                  onChange={(e) =>
                    setWizHostnames((p) => p.map((x, i) => (i === idx ? { ...x, host: e.target.value } : x)))
                  }
                  className="col-span-7 rounded border border-border bg-canvas px-2.5 py-1.5 font-mono text-xs"
                />
                <input
                  type="number"
                  value={row.port}
                  onChange={(e) =>
                    setWizHostnames((p) => p.map((x, i) => (i === idx ? { ...x, port: Number(e.target.value) } : x)))
                  }
                  className="col-span-4 rounded border border-border bg-canvas px-2.5 py-1.5 font-mono text-xs"
                  placeholder="Ubuntu port (80 for Nginx)"
                />
                <button
                  type="button"
                  onClick={() => setWizHostnames((p) => p.filter((_, i) => i !== idx))}
                  className="col-span-1 flex justify-center text-ink-muted hover:text-red-500"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                </button>
              </div>
            ))}
          </div>

          {wizAccessMode !== "cloudflare_tunnel" && (
            <div className="rounded border border-border bg-canvas p-3.5 space-y-2">
              <div className="font-semibold text-ink">Manual DNS Records to Create at {wizProvider}</div>
              <p className="text-ink-secondary">
                Create these exact records in your DNS registrar dashboard, then click <strong>Verify Domain Live</strong>:
              </p>
              <div className="flex items-center justify-between rounded bg-[#111111] px-3 py-2 font-mono text-[11px] text-zinc-300">
                <span>A · {wizDomain} → &lt;YOUR_PUBLIC_SERVER_IP&gt; (TTL Auto)</span>
                <button
                  onClick={() => {
                    void navigator.clipboard.writeText(`A ${wizDomain}`);
                    pushToast({ title: "Copied DNS record", tone: "info" });
                  }}
                >
                  <Copy className="h-3.5 w-3.5" />
                </button>
              </div>
            </div>
          )}

          <div className="flex flex-wrap items-center justify-end gap-2 pt-2 border-t border-border">
            <Button
              variant="secondary"
              size="sm"
              loading={verifying}
              onClick={() => void handleVerifyDomain(wizDomain, wizDropletId || null, wizAccessMode)}
            >
              <ShieldCheck className="h-3.5 w-3.5" />
              Verify Domain Live
            </Button>
            {wizAccessMode === "cloudflare_tunnel" ? (
              <Button
                variant="primary"
                size="sm"
                loading={settingUpTunnel}
                onClick={() => void handleSetupTunnel()}
              >
                Create Cloudflare Tunnel & Install in Ubuntu
              </Button>
            ) : (
              <Button variant="primary" size="sm" onClick={() => void handleSaveManualDomain()}>
                Save Domain Configuration
              </Button>
            )}
          </div>

          {verifyResult && <VerificationCard result={verifyResult} />}
        </Card>
      )}
    </div>
  );
}

function VerificationCard({ result }: { result: DomainVerificationResult }) {
  return (
    <Card className="p-4 space-y-2.5 text-xs">
      <div className="font-semibold text-ink">
        Live Verification Results for <span className="font-mono">{result.domain}</span>
      </div>
      {result.checks.map((c, idx) => (
        <div key={idx} className="flex items-start gap-2">
          {c.passed ? (
            <CheckCircle2 className="mt-0.5 h-3.5 w-3.5 shrink-0 text-emerald-500" />
          ) : (
            <XCircle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-red-500" />
          )}
          <div>
            <div className="font-medium text-ink">{c.label}</div>
            <div className="font-mono text-[11px] text-ink-secondary">{c.detail}</div>
          </div>
        </div>
      ))}
    </Card>
  );
}
