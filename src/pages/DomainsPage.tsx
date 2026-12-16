import React from "react";
import type { ColumnDef } from "@tanstack/react-table";
import {
  CheckCircle2,
  Copy,
  ExternalLink,
  Globe,
  KeyRound,
  Lock,
  Plus,
  RefreshCw,
  ShieldCheck,
  Terminal,
  Trash2,
  XCircle,
} from "lucide-react";
import { Button, Card, StatusDot, cn } from "@/components/ui/primitives";
import { DataTable } from "@/components/ui/data-table";
import { Switch } from "@/components/ui/switch";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import { api, formatApiError, isTauriRuntime } from "@/lib/tauri";
import type {
  CloudflareDnsRecord,
  CloudflareTunnelRecord,
  CloudflareZoneInfo,
  DnsProviderStatus,
  DomainRecord,
  DomainVerificationResult,
  ExternalTunnelRecord,
  ManualDnsGuide,
  ProviderDnsRecord,
  TlsCertResult,
} from "@/types/cloudlab";

type AccessMode =
  | "cloudflare_tunnel"
  | "ngrok"
  | "pinggy"
  | "tailscale_funnel"
  | "custom_relay"
  | "public_ip"
  | "local_domain";

const REGISTRARS = [
  { id: "cloudflare", label: "Cloudflare (Automated API + Free Tunnel)" },
  { id: "namecheap", label: "Namecheap" },
  { id: "godaddy", label: "GoDaddy" },
  { id: "porkbun", label: "Porkbun (Full Free DNS API)" },
  { id: "hostinger", label: "Hostinger" },
  { id: "digitalocean", label: "DigitalOcean DNS (Full DNS API)" },
  { id: "route53", label: "AWS Route 53" },
  { id: "squarespace", label: "Squarespace Domains" },
  { id: "other", label: "Other Registrar / Local Only" },
];

export function DomainsPage() {
  const { droplets, pushToast, aiMutationTick } = useCloudLabStore();
  const runningDroplets = droplets.filter((d) => d.status === "running");

  const [tab, setTab] = React.useState<"domains" | "dns" | "tunnels" | "wizard">("domains");
  const [domains, setDomains] = React.useState<DomainRecord[]>([]);
  const [tunnels, setTunnels] = React.useState<CloudflareTunnelRecord[]>([]);
  const [extTunnels, setExtTunnels] = React.useState<ExternalTunnelRecord[]>([]);
  const [dnsStatuses, setDnsStatuses] = React.useState<DnsProviderStatus[]>([]);

  // Cloudflare API State
  const [hasCfToken, setHasCfToken] = React.useState(false);
  const [cfTokenInput, setCfTokenInput] = React.useState("");
  const [zones, setZones] = React.useState<CloudflareZoneInfo[]>([]);
  const [selectedZoneId, setSelectedZoneId] = React.useState("");
  const [dnsRecords, setDnsRecords] = React.useState<CloudflareDnsRecord[]>([]);
  const [loadingCf, setLoadingCf] = React.useState(false);

  // Multi-Registrar DNS Manager State
  const [dnsTabProvider, setDnsTabProvider] = React.useState<"cloudflare" | "porkbun" | "digitalocean" | "godaddy">("cloudflare");
  const [provApiKey, setProvApiKey] = React.useState("");
  const [provApiSecret, setProvApiSecret] = React.useState("");
  const [provDomain, setProvDomain] = React.useState("");
  const [provRecords, setProvRecords] = React.useState<ProviderDnsRecord[]>([]);
  const [loadingProv, setLoadingProv] = React.useState(false);

  // DNS Record Form (shared between Cloudflare and Porkbun/DO/GoDaddy)
  const [recType, setRecType] = React.useState("CNAME");
  const [recName, setRecName] = React.useState("");
  const [recContent, setRecContent] = React.useState("");
  const [recProxied] = React.useState(true);

  // Guided Domain & Exposure Wizard
  const [wizDomain, setWizDomain] = React.useState("example.com");
  const [wizProvider, setWizProvider] = React.useState("namecheap");
  const [wizAccessMode, setWizAccessMode] = React.useState<AccessMode>("cloudflare_tunnel");
  const [wizDropletId, setWizDropletId] = React.useState("");
  const [wizTunnelName, setWizTunnelName] = React.useState("cloudlab-ubuntu-tunnel");
  const [wizTargetValue, setWizTargetValue] = React.useState("");
  const [wizAuthToken, setWizAuthToken] = React.useState("");
  const [wizRelayHost, setWizRelayHost] = React.useState("");
  const [wizRelayUser, setWizRelayUser] = React.useState("root");
  const [wizRelayPort, setWizRelayPort] = React.useState(8080);
  const [wizCertbotEmail, setWizCertbotEmail] = React.useState("");
  const [wizEnableSsl, setWizEnableSsl] = React.useState(true);
  const [wizHostnames, setWizHostnames] = React.useState<{ host: string; port: number }[]>([
    { host: "staging.example.com", port: 80 },
    { host: "api.example.com", port: 8000 },
  ]);
  const [manualGuide, setManualGuide] = React.useState<ManualDnsGuide | null>(null);
  const [tlsResult, setTlsResult] = React.useState<TlsCertResult | null>(null);

  const [optimizingCsp, setOptimizingCsp] = React.useState(false);
  const [cspNote, setCspNote] = React.useState<string | null>(null);
  const [togglingTunnelId, setTogglingTunnelId] = React.useState<string | null>(null);
  const [settingUp, setSettingUp] = React.useState(false);
  const [tunnelLogs, setTunnelLogs] = React.useState("");
  const [verifyResult, setVerifyResult] = React.useState<DomainVerificationResult | null>(null);
  const [verifying, setVerifying] = React.useState(false);

  const loadAll = React.useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const [doms, tuns, ext, hasTok, statuses] = await Promise.all([
        api.listDomains(),
        api.listCloudflareTunnels(),
        api.listExternalTunnels().catch(() => []),
        api.hasCloudflareToken(),
        api.listDnsProviderStatuses().catch(() => []),
      ]);
      setDomains(doms);
      setTunnels(tuns);
      setExtTunnels(ext);
      setHasCfToken(hasTok);
      setDnsStatuses(statuses);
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
  }, [loadAll, aiMutationTick.domains]);

  React.useEffect(() => {
    if (!wizDropletId && runningDroplets.length > 0) {
      setWizDropletId(runningDroplets[0].id);
    }
  }, [runningDroplets, wizDropletId]);

  // Refresh registrar-tailored DNS guide whenever wizard parameters change
  React.useEffect(() => {
    if (tab !== "wizard" || !isTauriRuntime() || !wizDomain.trim()) return;
    const t = window.setTimeout(() => {
      void api
        .buildManualDnsGuide(
          wizProvider,
          wizDomain.trim(),
          wizAccessMode,
          wizHostnames.map((h) => [h.host.trim(), h.port]),
          wizTargetValue.trim()
        )
        .then(setManualGuide)
        .catch(() => setManualGuide(null));
    }, 250);
    return () => window.clearTimeout(t);
  }, [tab, wizProvider, wizDomain, wizAccessMode, wizHostnames, wizTargetValue]);

  const loadCfDns = React.useCallback(
    async (zoneId: string) => {
      if (!zoneId || !isTauriRuntime()) return;
      setLoadingCf(true);
      try {
        setDnsRecords(await api.listCloudflareDns(zoneId));
      } catch (err) {
        pushToast({ title: "DNS fetch failed", description: formatApiError(err), tone: "error" });
      } finally {
        setLoadingCf(false);
      }
    },
    [pushToast]
  );

  React.useEffect(() => {
    if (tab === "dns" && dnsTabProvider === "cloudflare" && selectedZoneId) {
      void loadCfDns(selectedZoneId);
    }
  }, [tab, dnsTabProvider, selectedZoneId, loadCfDns]);

  const handleSaveCfToken = async (e: React.FormEvent) => {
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

  const handleSaveProviderCreds = async (e: React.FormEvent) => {
    e.preventDefault();
    if (dnsTabProvider === "cloudflare") return;
    setLoadingProv(true);
    try {
      const msg = await api.saveDnsProviderCredentials(
        dnsTabProvider,
        provApiKey.trim(),
        provApiSecret.trim() || null
      );
      setProvApiKey("");
      setProvApiSecret("");
      pushToast({ title: msg, tone: "success" });
      await loadAll();
    } catch (err) {
      pushToast({ title: "Provider authentication failed", description: formatApiError(err), tone: "error" });
    } finally {
      setLoadingProv(false);
    }
  };

  const loadOtherProviderDns = async () => {
    if (dnsTabProvider === "cloudflare" || !provDomain.trim()) return;
    setLoadingProv(true);
    try {
      const recs = await api.listProviderDnsRecords(dnsTabProvider, provDomain.trim());
      setProvRecords(recs);
    } catch (err) {
      pushToast({ title: "DNS fetch failed", description: formatApiError(err), tone: "error" });
    } finally {
      setLoadingProv(false);
    }
  };

  const handleSetupCloudflareTunnel = async () => {
    const zone = zones.find((z) => z.id === selectedZoneId);
    if (!zone || !wizDropletId) {
      pushToast({
        title: "Select a Cloudflare zone and a running Ubuntu Droplet first",
        tone: "warning",
      });
      return;
    }
    setSettingUp(true);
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
        provider: wizProvider,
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
      setTab("tunnels");
    } catch (err) {
      pushToast({ title: "Tunnel setup failed", description: formatApiError(err), tone: "error" });
    } finally {
      setSettingUp(false);
    }
  };

  const handleSetupNonCloudflareTunnel = async () => {
    if (!wizDropletId) {
      pushToast({ title: "Start and select a running Ubuntu Droplet first", tone: "warning" });
      return;
    }
    setSettingUp(true);
    try {
      const primaryHost = wizHostnames[0]?.host.trim() || wizDomain.trim();
      const primaryPort = wizHostnames[0]?.port || 80;
      const rec = await api.setupExternalTunnel({
        dropletId: wizDropletId,
        provider: wizAccessMode,
        name: wizTunnelName.trim() || primaryHost.replace(/\./g, "-"),
        targetPort: primaryPort,
        customDomain: wizDomain.trim() ? primaryHost : null,
        authToken: wizAuthToken.trim() || null,
        relayHost: wizRelayHost.trim() || null,
        relayUser: wizRelayUser.trim() || "root",
        relayRemotePort: wizRelayPort,
      });
      if (wizDomain.trim()) {
        await api.saveDomain({
          id: "",
          domain: primaryHost,
          provider: wizAccessMode === "local_domain" ? "local" : wizProvider,
          accessMode: wizAccessMode,
          projectId: null,
          dropletId: wizDropletId,
          zoneId: null,
          tunnelId: rec.id,
          targetPort: primaryPort,
          sslStatus:
            wizAccessMode === "local_domain"
              ? "local_http"
              : rec.status === "connected"
              ? "active"
              : "pending",
          dnsStatus: wizAccessMode === "local_domain" ? "verified" : "pending",
          routesJson: JSON.stringify(wizHostnames),
          createdAt: "",
        });
      }
      setWizAuthToken("");
      pushToast({
        title: `Configured ${wizAccessMode.replace("_", " ")} inside Ubuntu`,
        description: rec.publicUrl,
        tone: "success",
      });
      await loadAll();
      setTab("tunnels");
    } catch (err) {
      pushToast({ title: "Setup failed", description: formatApiError(err), tone: "error" });
    } finally {
      setSettingUp(false);
    }
  };

  const handleProvisionNginxSsl = async () => {
    if (!wizDropletId || !wizDomain.trim()) {
      pushToast({ title: "Select a running Droplet and enter a root domain first", tone: "warning" });
      return;
    }
    setSettingUp(true);
    setTlsResult(null);
    try {
      const res = await api.provisionDomainNginxAndSsl(
        wizDropletId,
        wizDomain.trim(),
        wizHostnames.map((h) => [h.host.trim(), h.port]),
        wizEnableSsl,
        wizCertbotEmail.trim() || null
      );
      setTlsResult(res);
      await api.saveDomain({
        id: "",
        domain: wizDomain.trim(),
        provider: wizProvider,
        accessMode: "public_ip",
        projectId: null,
        dropletId: wizDropletId,
        zoneId: null,
        tunnelId: null,
        targetPort: 80,
        sslStatus: res.issued ? "active" : "pending",
        dnsStatus: res.issued ? "verified" : "pending",
        routesJson: JSON.stringify(wizHostnames),
        createdAt: "",
      });
      pushToast({
        title: res.issued
          ? `Nginx & Let's Encrypt HTTPS active for ${res.domain}`
          : `Nginx configured for ${res.domain}`,
        description: res.detail,
        tone: res.issued ? "success" : "warning",
      });
      await loadAll();
    } catch (err) {
      pushToast({ title: "Nginx/SSL provisioning failed", description: formatApiError(err), tone: "error" });
    } finally {
      setSettingUp(false);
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

  const isNonCfTunnelMode =
    wizAccessMode === "ngrok" ||
    wizAccessMode === "pinggy" ||
    wizAccessMode === "tailscale_funnel" ||
    wizAccessMode === "custom_relay" ||
    wizAccessMode === "local_domain";

  const domainColumns = React.useMemo<ColumnDef<DomainRecord>[]>(
    () => [
      {
        accessorKey: "domain",
        header: "Domain",
        cell: ({ row }) => (
          <span className="font-mono font-semibold text-ink">{row.original.domain}</span>
        ),
      },
      {
        accessorKey: "provider",
        header: "Registrar / Provider",
        cell: ({ row }) => (
          <span className="capitalize text-ink-secondary">{row.original.provider}</span>
        ),
      },
      {
        accessorKey: "accessMode",
        header: "Access Architecture",
        cell: ({ row }) => (
          <span className="font-mono text-[11px] text-ink-secondary">{row.original.accessMode}</span>
        ),
      },
      {
        accessorKey: "sslStatus",
        header: "SSL / TLS",
        cell: ({ row }) => {
          const d = row.original;
          return (
            <StatusDot
              status={
                d.sslStatus === "cloudflare_edge" ||
                d.sslStatus === "active" ||
                d.sslStatus === "local_http"
                  ? "ok"
                  : "warn"
              }
              label={d.sslStatus}
            />
          );
        },
      },
      {
        id: "actions",
        header: () => <div className="text-right">Actions</div>,
        enableSorting: false,
        cell: ({ row }) => {
          const d = row.original;
          return (
            <div className="flex items-center justify-end gap-1.5">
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
                <Trash2 className="h-3.5 w-3.5 text-status-danger" />
              </Button>
            </div>
          );
        },
      },
    ],
    [loadAll, verifying]
  );

  const provConnected = (id: string) =>
    dnsStatuses.find((s) => s.provider === id)?.connected ?? false;

  return (
    <div className="mx-auto max-w-7xl space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-semibold tracking-tight text-ink">
            Domains, Multi-Registrar DNS, SSL & Tunnels
          </h1>
          <p className="mt-1 text-xs text-ink-secondary">
            Attach domains from <strong>any registrar</strong> (Cloudflare, Namecheap, GoDaddy, Porkbun, Hostinger, Route 53, DigitalOcean) to your local Ubuntu Droplets via Cloudflare Tunnel, zero-Cloudflare tunnels (Tailscale Funnel, ngrok, Pinggy, SSH Relay), Public IP + Let&apos;s Encrypt, or Local Custom Domains.
          </p>
        </div>
        <Button variant="primary" size="sm" onClick={() => setTab("wizard")}>
          <Plus className="h-3.5 w-3.5" />
          Connect Domain / Tunnel
        </Button>
      </div>

      {/* Sub-navigation */}
      <div className="flex gap-1 border-b border-border">
        {(
          [
            { id: "domains", label: `Domains (${domains.length})` },
            { id: "dns", label: "DNS Manager (Multi-Registrar)" },
            { id: "tunnels", label: `Tunnels (${tunnels.length + extTunnels.length})` },
            { id: "wizard", label: "Domain & Tunnel Wizard" },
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

      {/* TAB 1: DOMAINS (TanStack Table) */}
      {tab === "domains" && (
        <div className="space-y-4">
          <DataTable
            columns={domainColumns}
            data={domains}
            searchPlaceholder="Filter domains by hostname, registrar, or access mode..."
            emptyMessage="No domains attached yet. Open the Domain & Tunnel Wizard to connect a Namecheap, GoDaddy, Porkbun, Cloudflare, or local custom domain."
            emptyAction={
              <Button variant="primary" size="xs" onClick={() => setTab("wizard")}>
                <Plus className="h-3 w-3" />
                Connect Domain / Tunnel
              </Button>
            }
          />

          {verifyResult && <VerificationCard result={verifyResult} />}
        </div>
      )}

      {/* TAB 2: MULTI-REGISTRAR DNS MANAGER */}
      {tab === "dns" && (
        <div className="space-y-4">
          {/* Provider Switcher */}
          <div className="flex flex-wrap gap-2">
            {(
              [
                { id: "cloudflare", label: "Cloudflare", connected: hasCfToken },
                { id: "porkbun", label: "Porkbun API", connected: provConnected("porkbun") },
                { id: "digitalocean", label: "DigitalOcean DNS", connected: provConnected("digitalocean") },
                { id: "godaddy", label: "GoDaddy API", connected: provConnected("godaddy") },
              ] as const
            ).map((p) => (
              <button
                key={p.id}
                type="button"
                onClick={() => {
                  setDnsTabProvider(p.id);
                  setProvRecords([]);
                }}
                className={cn(
                  "flex items-center gap-2 rounded-md border px-3 py-1.5 text-xs font-medium",
                  dnsTabProvider === p.id
                    ? "border-brand bg-surface-elevated text-ink"
                    : "border-border bg-surface text-ink-secondary hover:text-ink"
                )}
              >
                <span
                  className={cn(
                    "h-1.5 w-1.5 rounded-full",
                    p.connected ? "bg-emerald-500" : "bg-zinc-500"
                  )}
                />
                {p.label}
              </button>
            ))}
          </div>

          {dnsTabProvider === "cloudflare" ? (
            <div className="space-y-4">
              <Card className="p-4">
                <form onSubmit={handleSaveCfToken} className="flex flex-wrap items-center justify-between gap-3 text-xs">
                  <div className="flex items-center gap-2">
                    <KeyRound className="h-4 w-4 text-ink-secondary" />
                    <div>
                      <div className="font-semibold text-ink">
                        Cloudflare API Token{" "}
                        <span className="font-mono font-normal text-ink-muted">
                          {hasCfToken ? "(Connected — DPAPI Encrypted)" : "(Not connected)"}
                        </span>
                      </div>
                      <div className="text-[11px] text-ink-muted">
                        Scopes: <code className="font-mono">Zone:Read</code>, <code className="font-mono">DNS:Edit</code>,{" "}
                        <code className="font-mono">Account:Cloudflare Tunnel:Edit</code>. Works with domains from any registrar delegated to free Cloudflare NS.
                      </div>
                    </div>
                  </div>
                  <div className="flex items-center gap-2">
                    <input
                      type="password"
                      value={cfTokenInput}
                      onChange={(e) => setCfTokenInput(e.target.value)}
                      placeholder={hasCfToken ? "Replace Cloudflare API token..." : "Paste scoped Cloudflare API token..."}
                      className="w-64 rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                    />
                    <Button variant="secondary" size="sm" type="submit" loading={loadingCf} disabled={!cfTokenInput.trim()}>
                      Verify &amp; Save
                    </Button>
                  </div>
                </form>
              </Card>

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
                    >
                      <ShieldCheck className="h-3 w-3" />
                      Optimize Zone for Strict CSP
                    </Button>
                    <Button
                      variant="secondary"
                      size="xs"
                      loading={loadingCf}
                      disabled={!selectedZoneId}
                      onClick={() => void loadCfDns(selectedZoneId)}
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
                          return loadCfDns(selectedZoneId);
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
                              void api.deleteCloudflareDns(selectedZoneId, r.id).then(() => loadCfDns(selectedZoneId))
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
            </div>
          ) : (
            <div className="space-y-4">
              <Card className="p-4">
                <form onSubmit={handleSaveProviderCreds} className="space-y-3 text-xs">
                  <div className="flex items-center gap-2">
                    <KeyRound className="h-4 w-4 text-ink-secondary" />
                    <div className="font-semibold text-ink capitalize">
                      {dnsTabProvider} DNS API Credentials{" "}
                      <span className="font-mono font-normal text-ink-muted">
                        ({provConnected(dnsTabProvider) ? "Connected — DPAPI Encrypted" : "Not connected"})
                      </span>
                    </div>
                  </div>
                  <div className="grid grid-cols-1 gap-2 sm:grid-cols-3">
                    <input
                      type="password"
                      value={provApiKey}
                      onChange={(e) => setProvApiKey(e.target.value)}
                      placeholder={
                        dnsTabProvider === "digitalocean"
                          ? "DigitalOcean Personal Access Token..."
                          : `${dnsTabProvider} API Key...`
                      }
                      className="rounded border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                    />
                    {dnsTabProvider !== "digitalocean" && (
                      <input
                        type="password"
                        value={provApiSecret}
                        onChange={(e) => setProvApiSecret(e.target.value)}
                        placeholder={
                          dnsTabProvider === "porkbun" ? "Porkbun Secret API Key..." : "GoDaddy API Secret..."
                        }
                        className="rounded border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                      />
                    )}
                    <Button
                      variant="secondary"
                      size="sm"
                      type="submit"
                      loading={loadingProv}
                      disabled={!provApiKey.trim()}
                    >
                      Verify &amp; Save Credentials
                    </Button>
                  </div>
                </form>
              </Card>

              <Card className="p-5 space-y-4 text-xs">
                <div className="flex flex-wrap items-center gap-2">
                  <input
                    value={provDomain}
                    onChange={(e) => setProvDomain(e.target.value)}
                    placeholder="yourdomain.com"
                    className="w-64 rounded border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                  />
                  <Button
                    variant="secondary"
                    size="xs"
                    loading={loadingProv}
                    disabled={!provDomain.trim()}
                    onClick={() => void loadOtherProviderDns()}
                  >
                    <RefreshCw className="h-3 w-3" />
                    Load DNS Records
                  </Button>
                </div>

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
                    placeholder="staging (or @ for root)"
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
                    disabled={!provDomain.trim() || !recName.trim() || !recContent.trim()}
                    onClick={() =>
                      void api
                        .upsertProviderDnsRecord(
                          dnsTabProvider,
                          provDomain.trim(),
                          recType,
                          recName.trim(),
                          recContent.trim(),
                          600
                        )
                        .then(() => {
                          setRecName("");
                          setRecContent("");
                          pushToast({ title: `Saved DNS record in ${dnsTabProvider}`, tone: "success" });
                          return loadOtherProviderDns();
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
                      <th className="py-2">TTL</th>
                      <th className="py-2 text-right">Del</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-border">
                    {provRecords.length === 0 ? (
                      <tr>
                        <td colSpan={5} className="py-6 text-center font-sans text-ink-muted">
                          Enter a domain name above and click <strong>Load DNS Records</strong>.
                        </td>
                      </tr>
                    ) : (
                      provRecords.map((r) => (
                        <tr key={r.id}>
                          <td className="py-2 text-ink">{r.recordType}</td>
                          <td className="py-2 text-ink">{r.name}</td>
                          <td className="py-2 text-ink-secondary truncate max-w-xs">{r.content}</td>
                          <td className="py-2 text-ink-muted">{r.ttl}s</td>
                          <td className="py-2 text-right">
                            <Button
                              variant="ghost"
                              size="xs"
                              onClick={() =>
                                void api
                                  .deleteProviderDnsRecord(dnsTabProvider, provDomain.trim(), r.id)
                                  .then(() => loadOtherProviderDns())
                                  .catch((e) =>
                                    pushToast({ title: "Delete failed", description: formatApiError(e), tone: "error" })
                                  )
                              }
                            >
                              <Trash2 className="h-3.5 w-3.5 text-red-500" />
                            </Button>
                          </td>
                        </tr>
                      ))
                    )}
                  </tbody>
                </table>
              </Card>
            </div>
          )}
        </div>
      )}

      {/* TAB 3: TUNNELS (CLOUDFLARE + ZERO-CLOUDFLARE & LOCAL DOMAINS) */}
      {tab === "tunnels" && (
        <div className="space-y-4">
          <Card className="divide-y divide-border">
            <div className="px-4 py-2.5 text-[11px] font-semibold uppercase tracking-wider text-ink-muted bg-surface-elevated">
              Cloudflare Tunnels ({tunnels.length})
            </div>
            {tunnels.length === 0 ? (
              <div className="p-5 text-xs text-ink-muted">
                No Cloudflare Tunnels configured yet.
              </div>
            ) : (
              tunnels.map((t) => (
                <div key={t.id} className="flex flex-wrap items-center justify-between gap-2 p-4 text-xs">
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
                      {t.status === "connected" ? "Pause Public" : "Resume"}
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
                      Logs
                    </Button>
                  </div>
                </div>
              ))
            )}
          </Card>

          <Card className="divide-y divide-border">
            <div className="px-4 py-2.5 text-[11px] font-semibold uppercase tracking-wider text-ink-muted bg-surface-elevated">
              Zero-Cloudflare Tunnels &amp; Local Custom Domains ({extTunnels.length})
            </div>
            {extTunnels.length === 0 ? (
              <div className="p-5 text-xs text-ink-muted">
                No non-Cloudflare tunnels configured yet. Use the <strong>Domain &amp; Tunnel Wizard</strong> to launch Tailscale Funnel, ngrok, Pinggy, a Self-Hosted SSH Relay, or a Local Custom Domain.
              </div>
            ) : (
              extTunnels.map((t) => (
                <div key={t.id} className="p-4 space-y-2 text-xs">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div>
                      <div className="font-mono font-semibold text-ink">
                        {t.name}{" "}
                        <span className="font-normal text-ink-muted">
                          ({t.provider.replace("_", " ")} → :{t.targetPort})
                        </span>
                      </div>
                      <div className="mt-0.5 flex flex-wrap items-center gap-2 font-mono text-[11px] text-ink-secondary">
                        <span>{t.publicUrl}</span>
                        {t.publicUrl.startsWith("http") && (
                          <button
                            type="button"
                            onClick={() => void api.openExternalUrl(t.publicUrl)}
                            className="inline-flex items-center gap-1 underline hover:text-ink"
                          >
                            Open <ExternalLink className="h-3 w-3" />
                          </button>
                        )}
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
                            .setExternalTunnelEnabled(t.id, nextEnabled)
                            .then((updated) => {
                              setExtTunnels((prev) => prev.map((x) => (x.id === updated.id ? updated : x)));
                              pushToast({
                                title: nextEnabled ? "Tunnel resumed" : "Tunnel paused",
                                tone: "info",
                              });
                            })
                            .catch((e) =>
                              pushToast({ title: "Toggle failed", description: formatApiError(e), tone: "error" })
                            )
                            .finally(() => setTogglingTunnelId(null));
                        }}
                      >
                        {t.status === "connected" ? "Pause" : "Resume"}
                      </Button>
                      <Button
                        variant="outline"
                        size="xs"
                        onClick={() =>
                          void api
                            .getExternalTunnelLogs(t.id)
                            .then(setTunnelLogs)
                            .catch((e) =>
                              pushToast({ title: "Logs failed", description: formatApiError(e), tone: "error" })
                            )
                        }
                      >
                        <Terminal className="h-3 w-3" />
                        Logs
                      </Button>
                      <Button
                        variant="ghost"
                        size="xs"
                        onClick={() =>
                          void api
                            .deleteExternalTunnel(t.id)
                            .then(() => {
                              pushToast({ title: "Removed tunnel", tone: "info" });
                              return loadAll();
                            })
                            .catch((e) =>
                              pushToast({ title: "Delete failed", description: formatApiError(e), tone: "error" })
                            )
                        }
                      >
                        <Trash2 className="h-3.5 w-3.5 text-red-500" />
                      </Button>
                    </div>
                  </div>
                  {t.notes && (
                    <div className="rounded border border-border bg-canvas px-3 py-2 text-[11px] text-ink-secondary break-all">
                      {t.notes}
                    </div>
                  )}
                </div>
              ))
            )}
          </Card>

          {tunnelLogs && (
            <Card className="p-4">
              <div className="mb-2 text-xs font-semibold text-ink">In-VM Tunnel Service Logs</div>
              <pre className="max-h-64 overflow-auto rounded bg-[#0c0c11] p-3 font-mono text-[11px] text-[#e4e4ee] border border-border">
                {tunnelLogs}
              </pre>
            </Card>
          )}
        </div>
      )}

      {/* TAB 4: MULTI-REGISTRAR DOMAIN & TUNNEL SETUP WIZARD */}
      {tab === "wizard" && (
        <Card className="p-5 space-y-5 text-xs">
          <div>
            <h2 className="text-sm font-semibold text-ink">
              Connect Any Domain (Cloudflare or Non-Cloudflare Registrar) to a Droplet
            </h2>
            <p className="mt-0.5 text-ink-secondary">
              Domains bought from <strong>Namecheap, GoDaddy, Porkbun, Hostinger, Route 53, or anywhere else</strong> work with CloudLab via four paths: free Cloudflare NS delegation + Tunnel, zero-Cloudflare tunnels (ngrok / Pinggy / Tailscale Funnel / Self-Hosted Relay), Public IP + Let&apos;s Encrypt SSL, or offline Local Custom Domains.
            </p>
          </div>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
            <div>
              <label className="block text-ink-secondary">1. Root Domain</label>
              <input
                value={wizDomain}
                onChange={(e) => {
                  const d = e.target.value;
                  setWizDomain(d);
                  if (d.trim()) {
                    setWizHostnames([
                      { host: `staging.${d.trim()}`, port: 80 },
                      { host: `api.${d.trim()}`, port: 8000 },
                    ]);
                  }
                }}
                placeholder="yourdomain.com"
                className="mt-1 w-full rounded border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
              />
            </div>
            <div>
              <label className="block text-ink-secondary">2. Where You Bought the Domain</label>
              <select
                value={wizProvider}
                onChange={(e) => setWizProvider(e.target.value)}
                className="mt-1 w-full rounded border border-border bg-canvas px-3 py-1.5 text-xs"
              >
                {REGISTRARS.map((r) => (
                  <option key={r.id} value={r.id}>
                    {r.label}
                  </option>
                ))}
              </select>
            </div>
            <div>
              <label className="block text-ink-secondary">3. Access &amp; Tunnel Architecture</label>
              <select
                value={wizAccessMode}
                onChange={(e) => setWizAccessMode(e.target.value as AccessMode)}
                className="mt-1 w-full rounded border border-border bg-canvas px-3 py-1.5 text-xs"
              >
                <option value="cloudflare_tunnel">Cloudflare Tunnel — Free HTTPS (Works w/ Any Registrar via NS)</option>
                <option value="ngrok">Zero-Cloudflare — ngrok Tunnel (Custom CNAME or Free URL)</option>
                <option value="pinggy">Zero-Cloudflare — Pinggy SSH Tunnel (Zero Install)</option>
                <option value="tailscale_funnel">Zero-Cloudflare — Tailscale Funnel (Free *.ts.net HTTPS)</option>
                <option value="custom_relay">Zero-Cloudflare — Self-Hosted SSH Relay VPS</option>
                <option value="public_ip">Public IP / Remote Server — Nginx + Let&apos;s Encrypt (Certbot)</option>
                <option value="local_domain">Local PC Only — Custom Domain (.nip.io / Hosts + Nginx)</option>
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
                      {d.name} (HTTP :{d.httpPort})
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
                      <option value="">Connect Cloudflare Token in DNS Manager tab first</option>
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

            {(wizAccessMode === "ngrok" ||
              wizAccessMode === "pinggy" ||
              wizAccessMode === "tailscale_funnel") && (
              <>
                <div>
                  <label className="block text-ink-secondary">Tunnel Name</label>
                  <input
                    value={wizTunnelName}
                    onChange={(e) => setWizTunnelName(e.target.value)}
                    className="mt-1 w-full rounded border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                  />
                </div>
                <div>
                  <label className="block text-ink-secondary">
                    {wizAccessMode === "ngrok"
                      ? "ngrok Authtoken (Required once)"
                      : wizAccessMode === "tailscale_funnel"
                      ? "Tailscale Auth Key (Optional tskey-auth-...)"
                      : "Pinggy Token (Optional for custom domain)"}
                  </label>
                  <input
                    type="password"
                    value={wizAuthToken}
                    onChange={(e) => setWizAuthToken(e.target.value)}
                    placeholder="Saved encrypted in Windows DPAPI vault..."
                    className="mt-1 w-full rounded border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                  />
                </div>
              </>
            )}

            {wizAccessMode === "custom_relay" && (
              <>
                <div>
                  <label className="block text-ink-secondary">Relay VPS Host / IP</label>
                  <input
                    value={wizRelayHost}
                    onChange={(e) => setWizRelayHost(e.target.value)}
                    placeholder="relay.yourdomain.com or IP"
                    className="mt-1 w-full rounded border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                  />
                </div>
                <div className="grid grid-cols-2 gap-2">
                  <div>
                    <label className="block text-ink-secondary">Relay SSH User</label>
                    <input
                      value={wizRelayUser}
                      onChange={(e) => setWizRelayUser(e.target.value)}
                      className="mt-1 w-full rounded border border-border bg-canvas px-2.5 py-1.5 font-mono text-xs"
                    />
                  </div>
                  <div>
                    <label className="block text-ink-secondary">Relay Port</label>
                    <input
                      type="number"
                      value={wizRelayPort}
                      onChange={(e) => setWizRelayPort(Number(e.target.value))}
                      className="mt-1 w-full rounded border border-border bg-canvas px-2.5 py-1.5 font-mono text-xs"
                    />
                  </div>
                </div>
              </>
            )}

            {wizAccessMode === "public_ip" && (
              <>
                <div>
                  <label className="block text-ink-secondary">Public Server IPv4 / IPv6</label>
                  <input
                    value={wizTargetValue}
                    onChange={(e) => setWizTargetValue(e.target.value)}
                    placeholder="203.0.113.10"
                    className="mt-1 w-full rounded border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                  />
                </div>
                <div>
                  <label className="block text-ink-secondary">Let&apos;s Encrypt Email (Optional)</label>
                  <input
                    value={wizCertbotEmail}
                    onChange={(e) => setWizCertbotEmail(e.target.value)}
                    placeholder="admin@yourdomain.com"
                    className="mt-1 w-full rounded border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                  />
                </div>
              </>
            )}

            {wizAccessMode === "local_domain" && (
              <div className="sm:col-span-2">
                <label className="block text-ink-secondary">Local Site Name</label>
                <input
                  value={wizTunnelName}
                  onChange={(e) => setWizTunnelName(e.target.value)}
                  placeholder="my-local-app"
                  className="mt-1 w-full rounded border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
                />
              </div>
            )}
          </div>

          {/* Hostname Ingress Table */}
          <div className="space-y-2">
            <div className="flex items-center justify-between">
              <span className="font-semibold text-ink">Hostname → Ubuntu Origin Port Routing</span>
              <Button
                variant="outline"
                size="xs"
                onClick={() =>
                  setWizHostnames((h) => [...h, { host: `app.${wizDomain.trim() || "example.com"}`, port: 80 }])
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
                    setWizHostnames((p) =>
                      p.map((x, i) => (i === idx ? { ...x, port: Number(e.target.value) } : x))
                    )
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

          {wizAccessMode === "public_ip" && (
            <div className="flex items-center justify-between gap-3 rounded-md border border-border bg-surface-elevated/40 px-3.5 py-2.5 text-ink">
              <span>Automatically install Certbot and issue free Let&apos;s Encrypt HTTPS certificate inside Ubuntu</span>
              <Switch checked={wizEnableSsl} onCheckedChange={setWizEnableSsl} />
            </div>
          )}

          {/* Registrar-Specific DNS / NS Switch Guide */}
          {manualGuide && (wizProvider !== "cloudflare" || wizAccessMode !== "cloudflare_tunnel") && (
            <div className="rounded border border-border-strong bg-canvas p-4 space-y-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="font-semibold text-ink">
                  {manualGuide.providerLabel} Setup Guide ({manualGuide.accessMode.replace("_", " ")})
                </div>
                <button
                  type="button"
                  onClick={() => void api.openExternalUrl(manualGuide.dashboardUrl)}
                  className="inline-flex items-center gap-1 text-[11px] text-ink-secondary hover:text-ink underline"
                >
                  Open {manualGuide.providerLabel} DNS
                  <ExternalLink className="h-3 w-3" />
                </button>
              </div>
              <p className="text-ink-secondary">{manualGuide.summary}</p>
              <ol className="list-decimal space-y-1 pl-4 text-[11px] text-ink-secondary">
                {manualGuide.steps.map((s, i) => (
                  <li key={i}>{s}</li>
                ))}
              </ol>

              {manualGuide.records.length > 0 && (
                <div className="overflow-x-auto rounded border border-border">
                  <table className="w-full text-left font-mono text-[11px]">
                    <thead>
                      <tr className="border-b border-border bg-surface-elevated text-ink-muted">
                        <th className="px-2.5 py-1.5">Type</th>
                        <th className="px-2.5 py-1.5">Host</th>
                        <th className="px-2.5 py-1.5">Value</th>
                        <th className="px-2.5 py-1.5">Purpose</th>
                        <th className="px-2.5 py-1.5 text-right">Copy</th>
                      </tr>
                    </thead>
                    <tbody className="divide-y divide-border">
                      {manualGuide.records.map((r, i) => (
                        <tr key={i}>
                          <td className="px-2.5 py-1.5 text-ink">{r.recordType}</td>
                          <td className="px-2.5 py-1.5 text-ink">{r.host}</td>
                          <td className="px-2.5 py-1.5 text-ink-secondary">{r.value}</td>
                          <td className="px-2.5 py-1.5 font-sans text-ink-muted">{r.purpose}</td>
                          <td className="px-2.5 py-1.5 text-right">
                            <button
                              type="button"
                              onClick={() => {
                                void navigator.clipboard.writeText(`${r.recordType} ${r.host} ${r.value}`);
                                pushToast({ title: `Copied ${r.recordType} record`, tone: "info" });
                              }}
                              className="text-ink-muted hover:text-ink"
                            >
                              <Copy className="h-3.5 w-3.5" />
                            </button>
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}

              <div className="text-[11px] text-ink-muted">{manualGuide.nsSwitchTip}</div>
            </div>
          )}

          {tlsResult && (
            <div className="rounded border border-border-strong bg-canvas p-3.5 text-xs space-y-1">
              <div className="flex items-center gap-2 font-semibold text-ink">
                <Lock className="h-3.5 w-3.5 text-status-ok" />
                Nginx &amp; TLS Result for {tlsResult.domain}
              </div>
              <div className="text-ink-secondary">{tlsResult.detail}</div>
              {tlsResult.validUntil && (
                <div className="font-mono text-[11px] text-ink-muted">
                  Issuer: {tlsResult.issuer} · Valid until: {tlsResult.validUntil} · Auto-renew:{" "}
                  {tlsResult.autoRenewEnabled ? "Enabled" : "Off"}
                </div>
              )}
            </div>
          )}

          <div className="flex flex-wrap items-center justify-end gap-2 pt-2 border-t border-border">
            <Button
              variant="secondary"
              size="sm"
              loading={verifying}
              onClick={() =>
                void handleVerifyDomain(
                  wizHostnames[0]?.host.trim() || wizDomain.trim(),
                  wizDropletId || null,
                  wizAccessMode
                )
              }
            >
              <ShieldCheck className="h-3.5 w-3.5" />
              Verify Domain Live
            </Button>

            {wizAccessMode === "cloudflare_tunnel" && (
              <Button
                variant="primary"
                size="sm"
                loading={settingUp}
                onClick={() => void handleSetupCloudflareTunnel()}
              >
                Create Cloudflare Tunnel &amp; Install in Ubuntu
              </Button>
            )}

            {isNonCfTunnelMode && (
              <Button
                variant="primary"
                size="sm"
                loading={settingUp}
                onClick={() => void handleSetupNonCloudflareTunnel()}
              >
                {wizAccessMode === "local_domain"
                  ? "Configure Local Domain & Nginx"
                  : `Start ${wizAccessMode.replace("_", " ")} Inside Ubuntu`}
              </Button>
            )}

            {wizAccessMode === "public_ip" && (
              <Button
                variant="primary"
                size="sm"
                loading={settingUp}
                onClick={() => void handleProvisionNginxSsl()}
              >
                <Lock className="h-3.5 w-3.5" />
                {wizEnableSsl ? "Configure Nginx & Let's Encrypt SSL" : "Configure Nginx Virtual Host"}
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
            <CheckCircle2 className="mt-0.5 h-3.5 w-3.5 shrink-0 text-status-ok" />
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
