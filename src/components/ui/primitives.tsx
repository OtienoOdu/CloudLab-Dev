import React from "react";
import { AlertTriangle, CheckCircle2, Info, Loader2, X, XCircle } from "lucide-react";
import type { DropletStatus } from "@/types/cloudlab";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import { cn } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";

export { cn, Button, Card };

export function BrandLogo({ compact = false }: { compact?: boolean }) {
  return (
    <div className="flex items-center gap-2.5 select-none">
      <div className="relative flex h-7 w-7 items-center justify-center rounded-md border border-brand/40 bg-brand/15 text-brand-text">
        <svg viewBox="0 0 24 24" className="h-4 w-4" fill="none" stroke="currentColor" strokeWidth="2.1">
          <path d="M4 15.5A4.5 4.5 0 0 1 8.5 11h.35A5.5 5.5 0 0 1 19.5 12a3.5 3.5 0 0 1-.5 6.95H8a4 4 0 0 1-4-3.45Z" />
          <path d="M9 15h6" strokeLinecap="round" />
          <path d="M12 12.5v5" strokeLinecap="round" />
        </svg>
      </div>
      {!compact && (
        <div className="flex flex-col leading-none">
          <span className="text-[14px] font-semibold tracking-tight text-ink">CloudLab</span>
          <span className="mt-0.5 text-[10px] font-medium uppercase tracking-wider text-ink-muted">
            Local Cloud Platform
          </span>
        </div>
      )}
    </div>
  );
}

/**
 * Quiet monochrome scope indicator for simulated cloud features.
 */
export function ScopeBadge({ mode }: { mode: "real" | "simulated" | "hybrid" }) {
  if (mode !== "simulated") {
    return null;
  }
  return (
    <span className="font-mono text-[11px] font-normal text-ink-muted">
      (Simulated)
    </span>
  );
}

const STATUS_META: Record<
  DropletStatus,
  { label: string; dot: string; text: string; spinning?: boolean }
> = {
  creating: { label: "Creating", dot: "bg-amber-400", text: "text-status-warn", spinning: true },
  downloading_image: { label: "Downloading", dot: "bg-amber-400", text: "text-status-warn", spinning: true },
  provisioning: { label: "Provisioning", dot: "bg-amber-400", text: "text-status-warn", spinning: true },
  booting: { label: "Booting", dot: "bg-amber-400", text: "text-status-warn", spinning: true },
  waiting_for_ssh: { label: "Waiting SSH", dot: "bg-amber-400", text: "text-status-warn", spinning: true },
  installing_dependencies: { label: "Configuring", dot: "bg-amber-400", text: "text-status-warn", spinning: true },
  running: { label: "Online", dot: "bg-emerald-500", text: "text-status-ok" },
  stopped: { label: "Stopped", dot: "bg-zinc-500", text: "text-ink-muted" },
  rebooting: { label: "Rebooting", dot: "bg-amber-400", text: "text-status-warn", spinning: true },
  error: { label: "Error", dot: "bg-red-500", text: "text-status-danger" },
  destroying: { label: "Destroying", dot: "bg-red-500", text: "text-status-danger", spinning: true },
};

export function DropletStatusBadge({ status }: { status: DropletStatus }) {
  const m = STATUS_META[status] ?? STATUS_META.error;
  return (
    <span className={cn("inline-flex items-center gap-1.5 text-xs font-medium", m.text)}>
      {m.spinning ? (
        <Loader2 className="h-3 w-3 animate-spin text-status-warn" />
      ) : (
        <span className={cn("h-2 w-2 rounded-full shrink-0", m.dot)} />
      )}
      {m.label}
    </span>
  );
}

export function StatusDot({
  status,
  label,
}: {
  status: "ok" | "warn" | "error" | "idle";
  label: string;
}) {
  const map = {
    ok: { dot: "bg-emerald-500", text: "text-status-ok" },
    warn: { dot: "bg-amber-400", text: "text-status-warn" },
    error: { dot: "bg-red-500", text: "text-status-danger" },
    idle: { dot: "bg-zinc-500", text: "text-ink-muted" },
  };
  return (
    <span className={cn("inline-flex items-center gap-1.5 text-xs font-medium", map[status].text)}>
      <span className={cn("h-2 w-2 rounded-full shrink-0", map[status].dot)} />
      {label}
    </span>
  );
}

export function EmptyState({
  icon,
  title,
  description,
  action,
}: {
  icon: React.ReactNode;
  title: string;
  description: string;
  action?: React.ReactNode;
}) {
  return (
    <div className="flex flex-col items-center justify-center rounded-lg border border-dashed border-border-strong bg-surface/60 px-8 py-14 text-center">
      <div className="mb-3 flex h-11 w-11 items-center justify-center rounded-lg border border-border-strong bg-surface-elevated text-ink-secondary">
        {icon}
      </div>
      <h3 className="text-sm font-semibold text-ink">{title}</h3>
      <p className="mt-1.5 max-w-md text-xs leading-relaxed text-ink-secondary">
        {description}
      </p>
      {action && <div className="mt-5">{action}</div>}
    </div>
  );
}

export function ConfirmDialog({
  open,
  title,
  description,
  confirmLabel = "Confirm",
  confirmWord,
  confirmTextToMatch,
  destructive = true,
  loading = false,
  onConfirm,
  onCancel,
}: {
  open: boolean;
  title: string;
  description: string;
  confirmLabel?: string;
  confirmWord?: string;
  confirmTextToMatch?: string;
  destructive?: boolean;
  loading?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  const [typed, setTyped] = React.useState("");
  React.useEffect(() => {
    if (!open) setTyped("");
  }, [open]);

  const matchWord = confirmTextToMatch ?? confirmWord;
  const canConfirm = !matchWord || typed.trim() === matchWord;

  return (
    <Dialog open={open} onOpenChange={(next) => { if (!next && !loading) onCancel(); }}>
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription>{description}</DialogDescription>
        </DialogHeader>

        {matchWord && (
          <div className="space-y-1.5">
            <label className="block text-xs text-ink-secondary">
              Type <code className="rounded bg-surface-elevated px-1.5 py-0.5 font-mono text-ink">{matchWord}</code> to confirm:
            </label>
            <Input
              value={typed}
              onChange={(e) => setTyped(e.target.value)}
              placeholder={matchWord}
              className="font-mono"
              autoFocus
            />
          </div>
        )}

        <DialogFooter className="pt-2">
          <Button variant="outline" size="sm" onClick={onCancel} disabled={loading}>
            Cancel
          </Button>
          <Button
            variant={destructive ? "danger" : "primary"}
            size="sm"
            disabled={!canConfirm}
            loading={loading}
            onClick={onConfirm}
          >
            {confirmLabel}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export function ToastViewport() {
  const toasts = useCloudLabStore((s) => s.toasts);
  const dismissToast = useCloudLabStore((s) => s.dismissToast);

  if (toasts.length === 0) return null;

  return (
    <div className="fixed bottom-4 right-4 z-50 flex w-[360px] flex-col gap-2">
      {toasts.map((t) => {
        const icon =
          t.tone === "success" ? (
            <CheckCircle2 className="h-4 w-4 text-status-ok shrink-0 mt-0.5" />
          ) : t.tone === "error" ? (
            <XCircle className="h-4 w-4 text-status-danger shrink-0 mt-0.5" />
          ) : t.tone === "warning" ? (
            <AlertTriangle className="h-4 w-4 text-status-warn shrink-0 mt-0.5" />
          ) : (
            <Info className="h-4 w-4 text-brand-text shrink-0 mt-0.5" />
          );
        return (
          <div
            key={t.id}
            className="flex items-start gap-2.5 rounded-lg border border-border-strong bg-popover px-3.5 py-3 shadow-2xl"
          >
            {icon}
            <div className="min-w-0 flex-1">
              <div className="text-xs font-semibold text-ink">{t.title}</div>
              {t.description && (
                <div className="mt-0.5 text-[11px] leading-snug text-ink-secondary break-words">
                  {t.description}
                </div>
              )}
            </div>
            <button
              onClick={() => dismissToast(t.id)}
              className="rounded p-0.5 text-ink-muted hover:bg-surface-subtle hover:text-ink"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        );
      })}
    </div>
  );
}

export { ToastViewport as ToastContainer };

export function formatBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let val = bytes;
  let i = 0;
  while (val >= 1024 && i < units.length - 1) {
    val /= 1024;
    i++;
  }
  return `${val.toFixed(i >= 2 ? 1 : 0)} ${units[i]}`;
}

export function formatUptime(secs: number | null | undefined): string {
  if (!secs || secs <= 0) return "—";
  const d = Math.floor(secs / 86400);
  const h = Math.floor((secs % 86400) / 3600);
  const m = Math.floor((secs % 3600) / 60);
  if (d > 0) return `${d}d ${h}h ${m}m`;
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}
