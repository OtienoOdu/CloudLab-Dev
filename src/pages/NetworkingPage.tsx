import React from "react";
import { Globe, Layers, Network, Plus, Server, Trash2 } from "lucide-react";
import { Button, Card, ScopeBadge, cn } from "@/components/ui/primitives";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import { api, formatApiError, isTauriRuntime } from "@/lib/tauri";
import { SIMULATED_REGIONS } from "@/data/catalog";
import type { SimulatedResource } from "@/types/cloudlab";

const SIM_KINDS = [
  { id: "dns_record", label: "DNS Records", cost: 0 },
  { id: "load_balancer", label: "Load Balancers", cost: 12 },
  { id: "floating_ip", label: "Floating IPs", cost: 5 },
  { id: "managed_db", label: "Managed Databases", cost: 15 },
  { id: "object_storage", label: "Object Storage", cost: 5 },
  { id: "k8s_cluster", label: "Kubernetes (Sim)", cost: 36 },
] as const;

export function NetworkingPage() {
  const { droplets, diagnostics, pushToast } = useCloudLabStore();
  const [simResources, setSimResources] = React.useState<SimulatedResource[]>([]);
  const [activeKind, setActiveKind] = React.useState<string>("dns_record");
  const [resName, setResName] = React.useState("");
  const [resRegion, setResRegion] = React.useState("nyc1");
  const [targetDropletId, setTargetDropletId] = React.useState("");
  const [extraConfig, setExtraConfig] = React.useState("A -> 198.51.104.12");

  const loadSim = React.useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      setSimResources(await api.listSimulatedResources());
    } catch {
      // ignore
    }
  }, []);

  React.useEffect(() => {
    void loadSim();
  }, [loadSim]);

  const handleAddSim = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!resName.trim()) return;
    const meta = SIM_KINDS.find((k) => k.id === activeKind);
    try {
      await api.createSimulatedResource({
        kind: activeKind,
        name: resName.trim(),
        region: resRegion,
        targetDropletId: targetDropletId || null,
        configJson: JSON.stringify({ note: extraConfig }),
        monthlyCost: meta?.cost ?? 0,
      });
      setResName("");
      await loadSim();
      pushToast({
        title: "Simulated cloud resource recorded",
        description: "Educational simulation only — no real cloud billing or external resource provisioned.",
        tone: "info",
      });
    } catch (err) {
      pushToast({ title: "Could not create resource", description: formatApiError(err), tone: "error" });
    }
  };

  const filteredSim = simResources.filter((r) => r.kind === activeKind);
  const simCloudTotal =
    droplets.reduce((a, d) => a + d.monthlySimulatedCost, 0) +
    simResources.reduce((a, r) => a + r.monthlyCost, 0);

  return (
    <div className="mx-auto max-w-7xl space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <div className="flex items-center gap-2.5">
            <h1 className="text-xl font-semibold tracking-tight text-ink">
              Networking & Cloud Services
            </h1>
            <ScopeBadge mode="hybrid" />
          </div>
          <p className="mt-1 text-xs text-ink-secondary">
            Real VirtualBox NAT port forwarding & local network topology paired with clearly marked simulated cloud services.
          </p>
        </div>
        <div className="rounded-md border border-border-strong bg-surface-elevated px-3 py-1.5 text-xs">
          <span className="text-ink-secondary">Simulated Monthly Bill: </span>
          <span className="font-mono font-semibold text-brand-text">
            ${simCloudTotal.toFixed(2)}/mo
          </span>
          <span className="ml-2 text-[10px] text-ink-muted">(Actual Cost: $0.00)</span>
        </div>
      </div>

      {/* Visual Local Network Topology */}
      <Card className="p-5">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <Network className="h-4 w-4 text-brand" />
            <h2 className="text-xs font-semibold uppercase tracking-wider text-ink">
              Local VirtualBox Network Topology
            </h2>
            <ScopeBadge mode="real" />
          </div>
          <span className="font-mono text-[11px] text-ink-muted">
            Host-Only Adapters: {diagnostics?.vbox.hostOnlyAdapters.length ?? 0}
          </span>
        </div>

        <div className="mt-4 grid grid-cols-1 items-center gap-4 lg:grid-cols-11">
          <div className="rounded-md border border-brand/40 bg-brand-subtle p-4 text-xs lg:col-span-3">
            <div className="font-semibold text-ink">Windows Host (Localhost)</div>
            <div className="mt-1 font-mono text-[11px] text-brand">127.0.0.1</div>
            <div className="mt-2 text-[11px] text-ink-secondary">
              Your browser and CloudLab SSH client connect to forwarded ports bound strictly to loopback.
            </div>
          </div>

          <div className="flex flex-col items-center justify-center text-center text-[10px] font-mono text-ink-muted lg:col-span-2">
            <div className="h-px w-full bg-border-strong" />
            <span className="mt-1">VirtualBox NAT Engine</span>
            <span>(Port Forwarding)</span>
          </div>

          <div className="space-y-2 lg:col-span-6">
            {droplets.length === 0 ? (
              <div className="rounded-md border border-dashed border-border p-4 text-xs text-ink-muted">
                No Ubuntu VMs attached yet. Create a Droplet to visualize live NAT mappings.
              </div>
            ) : (
              droplets.map((d) => (
                <div
                  key={d.id}
                  className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-border bg-surface-elevated/40 px-3.5 py-2.5 text-xs"
                >
                  <div className="flex items-center gap-2">
                    <Server className="h-3.5 w-3.5 text-brand" />
                    <span className="font-mono font-semibold text-ink">{d.name}</span>
                    {d.hostOnlyEnabled && (
                      <span className="rounded border border-border bg-surface-elevated px-1.5 py-0.5 text-[10px] text-status-ok">
                        Host-Only
                      </span>
                    )}
                    {d.internalNetwork && (
                      <span className="rounded border border-border bg-surface-elevated px-1.5 py-0.5 font-mono text-[10px] text-brand-text">
                        intnet:{d.internalNetwork}
                      </span>
                    )}
                  </div>
                  <div className="flex flex-wrap gap-1.5 font-mono text-[10px]">
                    {d.portForwards.map((pf) => (
                      <span
                        key={pf.id}
                        className="rounded border border-border bg-canvas px-1.5 py-0.5 text-ink-secondary"
                      >
                        :{pf.hostPort}→{pf.guestPort}
                      </span>
                    ))}
                  </div>
                </div>
              ))
            )}
          </div>
        </div>
      </Card>

      {/* Simulated Cloud Services (Educational Simulation) */}
      <Card className="p-5 space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <Globe className="h-4 w-4 text-brand-text" />
            <h2 className="text-xs font-semibold uppercase tracking-wider text-ink">
              Simulated Cloud Infrastructure & Pricing Lab
            </h2>
            <ScopeBadge mode="simulated" />
          </div>
          <span className="text-[11px] text-ink-muted">
            Educational simulation only — no public cloud resources are provisioned.
          </span>
        </div>

        <div className="flex flex-wrap gap-1.5 border-b border-border pb-3">
          {SIM_KINDS.map((k) => (
            <button
              key={k.id}
              onClick={() => setActiveKind(k.id)}
              className={cn(
                "rounded-md border px-3 py-1.5 text-xs font-medium transition-colors",
                activeKind === k.id
                  ? "border-brand bg-brand-subtle text-ink"
                  : "border-border text-ink-secondary hover:text-ink"
              )}
            >
              {k.label}
            </button>
          ))}
        </div>

        <form onSubmit={handleAddSim} className="grid grid-cols-12 gap-2 text-xs">
          <input
            value={resName}
            onChange={(e) => setResName(e.target.value)}
            placeholder={
              activeKind === "dns_record"
                ? "app.example.lab"
                : activeKind === "load_balancer"
                ? "prod-lb-nyc1"
                : "resource-name"
            }
            className="col-span-3 rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
          />
          <select
            value={resRegion}
            onChange={(e) => setResRegion(e.target.value)}
            className="col-span-2 rounded-md border border-border bg-canvas px-2.5 py-1.5 font-mono text-xs"
          >
            {SIMULATED_REGIONS.map((r) => (
              <option key={r.id} value={r.id}>
                {r.id.toUpperCase()} ({r.name})
              </option>
            ))}
          </select>
          <select
            value={targetDropletId}
            onChange={(e) => setTargetDropletId(e.target.value)}
            className="col-span-2 rounded-md border border-border bg-canvas px-2.5 py-1.5 font-mono text-xs"
          >
            <option value="">Target Droplet (optional)</option>
            {droplets.map((d) => (
              <option key={d.id} value={d.id}>
                {d.name}
              </option>
            ))}
          </select>
          <input
            value={extraConfig}
            onChange={(e) => setExtraConfig(e.target.value)}
            placeholder="Config detail (e.g. Round Robin HTTP:80)"
            className="col-span-3 rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
          />
          <Button variant="secondary" size="sm" type="submit" className="col-span-2">
            <Plus className="h-3.5 w-3.5" />
            Simulate
          </Button>
        </form>

        {filteredSim.length === 0 ? (
          <div className="flex items-center gap-2 rounded-md border border-dashed border-border p-4 text-xs text-ink-muted">
            <Layers className="h-4 w-4" />
            No simulated {SIM_KINDS.find((k) => k.id === activeKind)?.label.toLowerCase()} configured yet.
          </div>
        ) : (
          <div className="divide-y divide-border">
            {filteredSim.map((item) => (
              <div key={item.id} className="flex items-center justify-between py-2.5 text-xs">
                <div>
                  <span className="font-mono font-semibold text-ink">{item.name}</span>
                  <span className="ml-2 rounded border border-border bg-surface-elevated px-1.5 py-0.5 font-mono text-[10px] uppercase text-ink-secondary">
                    {item.region} · SIMULATED
                  </span>
                  <div className="mt-0.5 font-mono text-[11px] text-ink-muted">
                    {item.configJson} · Est. ${item.monthlyCost.toFixed(2)}/mo (simulated)
                  </div>
                </div>
                <Button
                  variant="ghost"
                  size="xs"
                  onClick={() =>
                    void api.deleteSimulatedResource(item.id).then(() => loadSim())
                  }
                >
                  <Trash2 className="h-3.5 w-3.5 text-status-danger" />
                </Button>
              </div>
            ))}
          </div>
        )}
      </Card>
    </div>
  );
}
