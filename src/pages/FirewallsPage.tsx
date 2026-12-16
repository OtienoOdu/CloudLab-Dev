import React from "react";
import { ArrowRight, Plus, RefreshCw, Shield, Trash2 } from "lucide-react";
import { Button, Card, ScopeBadge } from "@/components/ui/primitives";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import { api, formatApiError, isTauriRuntime } from "@/lib/tauri";
import type { CloudFirewallRule, UfwStatus } from "@/types/cloudlab";

export function FirewallsPage() {
  const { droplets, pushToast } = useCloudLabStore();
  const runningDroplets = droplets.filter((d) => d.status === "running");

  const [dropletId, setDropletId] = React.useState("");
  const [ufw, setUfw] = React.useState<UfwStatus | null>(null);
  const [ufwTarget, setUfwTarget] = React.useState("80/tcp");
  const [loadingUfw, setLoadingUfw] = React.useState(false);

  // Simulated Cloud Firewall
  const [cloudRules, setCloudRules] = React.useState<CloudFirewallRule[]>([]);
  const [ruleName, setRuleName] = React.useState("Allow HTTP");
  const [direction, setDirection] = React.useState("inbound");
  const [protocol, setProtocol] = React.useState("tcp");
  const [portRange, setPortRange] = React.useState("80");
  const [sourceCidr, setSourceCidr] = React.useState("0.0.0.0/0");
  const [action, setAction] = React.useState("allow");

  React.useEffect(() => {
    if (!dropletId && runningDroplets.length > 0) {
      setDropletId(runningDroplets[0].id);
    }
  }, [dropletId, runningDroplets]);

  const loadUfw = React.useCallback(async () => {
    if (!dropletId || !isTauriRuntime()) return;
    setLoadingUfw(true);
    try {
      setUfw(await api.getUfwStatus(dropletId));
    } catch (err) {
      pushToast({ title: "UFW inspection failed", description: formatApiError(err), tone: "error" });
    } finally {
      setLoadingUfw(false);
    }
  }, [dropletId, pushToast]);

  const loadCloudRules = React.useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      setCloudRules(await api.listCloudFirewallRules());
    } catch {
      // ignore
    }
  }, []);

  React.useEffect(() => {
    void loadCloudRules();
  }, [loadCloudRules]);

  React.useEffect(() => {
    if (dropletId) void loadUfw();
  }, [dropletId, loadUfw]);

  const runUfwAction = async (act: string, target: string) => {
    if (!dropletId) return;
    setLoadingUfw(true);
    try {
      setUfw(await api.manageUfwRule(dropletId, act, target));
      pushToast({ title: `Ubuntu UFW updated (${act} ${target})`, tone: "success" });
    } catch (err) {
      pushToast({ title: "UFW command failed", description: formatApiError(err), tone: "error" });
    } finally {
      setLoadingUfw(false);
    }
  };

  const handleAddCloudRule = async (e: React.FormEvent) => {
    e.preventDefault();
    try {
      await api.addCloudFirewallRule({
        dropletId: dropletId || null,
        name: ruleName,
        direction,
        protocol,
        portRange,
        sourceCidr,
        action,
      });
      await loadCloudRules();
      pushToast({ title: "Added simulated Cloud Firewall rule", tone: "info" });
    } catch (err) {
      pushToast({ title: "Failed to add rule", description: formatApiError(err), tone: "error" });
    }
  };

  return (
    <div className="mx-auto max-w-7xl space-y-6">
      <div>
        <div className="flex items-center gap-2.5">
          <h1 className="text-xl font-semibold tracking-tight text-ink">Dual-Layer Firewalls</h1>
          <ScopeBadge mode="hybrid" />
        </div>
        <p className="mt-1 text-xs text-ink-secondary">
          Configure Ubuntu&apos;s real host firewall (UFW) inside your running VM alongside a clearly marked Simulated Cloud Firewall—with one-click rule synchronization to UFW.
        </p>
      </div>

      <div className="grid grid-cols-1 gap-5 xl:grid-cols-2">
        {/* Layer 1: Actual Ubuntu UFW */}
        <Card className="p-5 space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <Shield className="h-4 w-4 text-ink-secondary" />
              <h2 className="text-xs font-semibold uppercase tracking-wider text-ink">
                Layer 1: Ubuntu UFW Firewall
              </h2>
            </div>
            <div className="flex items-center gap-2">
              <select
                value={dropletId}
                onChange={(e) => setDropletId(e.target.value)}
                className="h-7 rounded border border-border bg-canvas px-2 font-mono text-[11px]"
              >
                {runningDroplets.length === 0 ? (
                  <option value="">No running Droplet</option>
                ) : (
                  runningDroplets.map((d) => (
                    <option key={d.id} value={d.id}>
                      {d.name}
                    </option>
                  ))
                )}
              </select>
              <Button variant="secondary" size="xs" loading={loadingUfw} onClick={() => void loadUfw()}>
                <RefreshCw className="h-3 w-3" />
              </Button>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <input
              value={ufwTarget}
              onChange={(e) => setUfwTarget(e.target.value)}
              placeholder="80/tcp, 443/tcp, Nginx Full"
              className="flex-1 rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs"
            />
            <Button
              variant="primary"
              size="xs"
              disabled={!dropletId}
              onClick={() => void runUfwAction("allow", ufwTarget)}
            >
              Allow
            </Button>
            <Button
              variant="danger"
              size="xs"
              disabled={!dropletId}
              onClick={() => void runUfwAction("deny", ufwTarget)}
            >
              Deny
            </Button>
            {ufw?.active ? (
              <Button variant="outline" size="xs" onClick={() => void runUfwAction("disable", "")}>
                Disable
              </Button>
            ) : (
              <Button
                variant="secondary"
                size="xs"
                disabled={!dropletId}
                onClick={() => void runUfwAction("enable", "22/tcp")}
              >
                Enable (Keep SSH 22)
              </Button>
            )}
          </div>

          {ufw && ufw.rules.length > 0 ? (
            <table className="w-full text-left font-mono text-xs">
              <thead>
                <tr className="border-b border-border text-[11px] text-ink-muted">
                  <th className="py-1.5">#</th>
                  <th className="py-1.5">To</th>
                  <th className="py-1.5">Action</th>
                  <th className="py-1.5">From</th>
                  <th className="py-1.5 text-right">Del</th>
                </tr>
              </thead>
              <tbody className="divide-y divide-border">
                {ufw.rules.map((r) => (
                  <tr key={r.number}>
                    <td className="py-1.5 text-ink-muted">{r.number}</td>
                    <td className="py-1.5 text-ink">{r.to}</td>
                    <td className="py-1.5 text-status-ok">{r.action}</td>
                    <td className="py-1.5 text-ink-secondary">{r.from}</td>
                    <td className="py-1.5 text-right">
                      <Button
                        variant="ghost"
                        size="xs"
                        onClick={() => void runUfwAction("delete", String(r.number))}
                      >
                        <Trash2 className="h-3 w-3 text-status-danger" />
                      </Button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          ) : (
            <pre className="rounded-md border border-border bg-[#0c0c11] p-3 font-mono text-[11px] text-[#e4e4ee] overflow-x-auto">
              {ufw?.raw || "Start a Droplet to inspect real UFW firewall rules inside Ubuntu."}
            </pre>
          )}
        </Card>

        {/* Layer 2: Simulated Cloud Firewall */}
        <Card className="p-5 space-y-4">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2">
              <Shield className="h-4 w-4 text-ink-secondary" />
              <h2 className="text-xs font-semibold uppercase tracking-wider text-ink">
                Layer 2: Simulated Cloud Firewall
              </h2>
              <ScopeBadge mode="simulated" />
            </div>
          </div>
          <p className="text-[11px] text-ink-secondary">
            Models cloud edge firewall rules (protocol, port range, source CIDR, direction). Use <strong>Apply to UFW</strong> to enforce compatible rules inside your real Ubuntu VM.
          </p>

          <form onSubmit={handleAddCloudRule} className="grid grid-cols-12 gap-2 text-xs">
            <input
              value={ruleName}
              onChange={(e) => setRuleName(e.target.value)}
              placeholder="Rule label"
              className="col-span-4 rounded border border-border bg-canvas px-2.5 py-1.5 text-xs"
            />
            <select
              value={direction}
              onChange={(e) => setDirection(e.target.value)}
              className="col-span-3 rounded border border-border bg-canvas px-2 py-1.5 text-xs"
            >
              <option value="inbound">Inbound</option>
              <option value="outbound">Outbound</option>
            </select>
            <select
              value={protocol}
              onChange={(e) => setProtocol(e.target.value)}
              className="col-span-2 rounded border border-border bg-canvas px-2 py-1.5 font-mono text-xs"
            >
              <option value="tcp">TCP</option>
              <option value="udp">UDP</option>
            </select>
            <input
              value={portRange}
              onChange={(e) => setPortRange(e.target.value)}
              placeholder="Port"
              className="col-span-3 rounded border border-border bg-canvas px-2.5 py-1.5 font-mono text-xs"
            />
            <input
              value={sourceCidr}
              onChange={(e) => setSourceCidr(e.target.value)}
              placeholder="0.0.0.0/0"
              className="col-span-5 rounded border border-border bg-canvas px-2.5 py-1.5 font-mono text-xs"
            />
            <select
              value={action}
              onChange={(e) => setAction(e.target.value)}
              className="col-span-3 rounded border border-border bg-canvas px-2 py-1.5 text-xs"
            >
              <option value="allow">Allow</option>
              <option value="deny">Deny</option>
            </select>
            <Button variant="secondary" size="sm" type="submit" className="col-span-4">
              <Plus className="h-3.5 w-3.5" />
              Add Cloud Rule
            </Button>
          </form>

          <div className="divide-y divide-border">
            {cloudRules.length === 0 ? (
              <p className="py-3 text-xs text-ink-muted">No simulated cloud firewall rules yet.</p>
            ) : (
              cloudRules.map((r) => (
                <div key={r.id} className="flex items-center justify-between py-2.5 text-xs">
                  <div>
                    <div className="font-medium text-ink">
                      {r.name}{" "}
                      <span className="ml-1 font-mono text-[10px] uppercase text-brand-text">
                        {r.direction} · {r.action}
                      </span>
                    </div>
                    <div className="font-mono text-[11px] text-ink-muted">
                      {r.protocol.toUpperCase()} :{r.portRange} from {r.sourceCidr}
                      {r.appliedToUfw && (
                        <span className="ml-2 text-status-ok">· Synced to UFW</span>
                      )}
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5">
                    <Button
                      variant="outline"
                      size="xs"
                      disabled={!dropletId}
                      onClick={() =>
                        void api
                          .applyCloudRuleToUfw(r.id, dropletId)
                          .then((st) => {
                            setUfw(st);
                            pushToast({ title: `Applied '${r.name}' to Ubuntu UFW`, tone: "success" });
                            return loadCloudRules();
                          })
                          .catch((e) =>
                            pushToast({ title: "Sync failed", description: formatApiError(e), tone: "error" })
                          )
                      }
                    >
                      Apply to UFW
                      <ArrowRight className="h-3 w-3" />
                    </Button>
                    <Button
                      variant="ghost"
                      size="xs"
                      onClick={() =>
                        void api.deleteCloudFirewallRule(r.id).then(() => loadCloudRules())
                      }
                    >
                      <Trash2 className="h-3.5 w-3.5 text-status-danger" />
                    </Button>
                  </div>
                </div>
              ))
            )}
          </div>
        </Card>
      </div>
    </div>
  );
}
