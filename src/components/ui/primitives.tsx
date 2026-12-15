import React from "react";
import { clsx, type ClassValue } from "clsx";
import { twMerge } from "tailwind-merge";
import { AlertTriangle, CheckCircle2, Info, Loader2, X, XCircle } from "lucide-react";
import type { DropletStatus } from "@/types/cloudlab";
import { useCloudLabStore } from "@/stores/useCloudLabStore";

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs));
}

export function BrandLogo({ compact = false }: { compact?: boolean }) {
  return (
    <div className="flex items-center gap-2.5 select-none">
      <div className="relative flex h-7 w-7 items-center justify-center rounded-md border border-border-strong bg-surface-elevated text-ink">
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

interface ButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: "primary" | "secondary" | "ghost" | "danger" | "outline";
  size?: "xs" | "sm" | "md";
  loading?: boolean;
}

export const Button = React.forwardRef<HTMLButtonElement, ButtonProps>(
  ({ className, variant = "secondary", size = "md", loading, disabled, children, ...props }, ref) => {
    const variants = {
      primary:
        "bg-brand text-white hover:bg-brand-hover border border-transparent",
      secondary:
        "bg-surface-elevated text-ink hover:bg-surface-subtle border border-border",
      outline:
        "bg-transparent text-ink hover:bg-surface-elevated border border-border-strong",
      ghost:
        "bg-transparent text-ink-secondary hover:text-ink hover:bg-surface-elevated border border-transparent",
      danger:
        "bg-red-600 text-white hover:bg-red-700 border border-transparent",
    };
    const sizes = {
      xs: "h-7 px-2.5 text-xs gap-1.5 rounded",
      sm: "h-8 px-3 text-xs gap-1.5 rounded-md",
      md: "h-9 px-3.5 text-[13px] gap-2 rounded-md",
    };
    return (
      <button
        ref={ref}
        disabled={disabled || loading}
        className={cn(
          "inline-flex items-center justify-center font-medium transition-colors focus:outline-none focus-visible:ring-1 focus-visible:ring-border-strong disabled:opacity-45 disabled:pointer-events-none whitespace-nowrap",
          variants[variant],
          sizes[size],
          className
        )}
        {...props}
      >
        {loading && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
        {children}
      </button>
    );
  }
);
Button.displayName = "Button";

export function Card({
  className,
  children,
}: {
  className?: string;
  children: React.ReactNode;
}) {
  return (
    <div
      className={cn(
        "rounded-lg border border-border bg-surface",
        className
      )}
    >
      {children}
    </div>
  );
}

/**
 * Quiet text scope indicator — avoids multi-colored pill badge clutter.
 * Only renders a subtle monochrome note for simulated cloud features.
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
  { label: string; dot: string; spinning?: boolean }
> = {
  creating: { label: "Creating", dot: "bg-amber-500", spinning: true },
  downloading_image: { label: "Downloading Image", dot: "bg-amber-500", spinning: true },
  provisioning: { label: "Provisioning", dot: "bg-amber-500", spinning: true },
  booting: { label: "Booting", dot: "bg-amber-500", spinning: true },
  waiting_for_ssh: { label: "Waiting for SSH", dot: "bg-amber-500", spinning: true },
  installing_dependencies: { label: "Finalizing Setup", dot: "bg-amber-500", spinning: true },
  running: { label: "Running", dot: "bg-emerald-500" },
  stopped: { label: "Stopped", dot: "bg-zinc-500" },
  rebooting: { label: "Rebooting", dot: "bg-amber-500", spinning: true },
  error: { label: "Error", dot: "bg-red-500" },
  destroying: { label: "Destroying", dot: "bg-red-500", spinning: true },
};

export function DropletStatusBadge({ status }: { status: DropletStatus }) {
  const meta = STATUS_META[status] ?? STATUS_META.error;
  return (
    <span className="inline-flex items-center gap-1.5 text-xs font-medium text-ink">
      {meta.spinning ? (
        <Loader2 className="h-3 w-3 animate-spin text-ink-secondary" />
      ) : (
        <span className={cn("h-2 w-2 rounded-full", meta.dot)} />
      )}
      {meta.label}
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
  const color =
    status === "ok"
      ? "bg-emerald-500"
      : status === "warn"
      ? "bg-amber-500"
      : status === "error"
      ? "bg-red-500"
      : "bg-zinc-500";
  return (
    <span className="inline-flex items-center gap-1.5 text-xs text-ink">
      <span className={cn("h-2 w-2 rounded-full", color)} />
      {label}
    </span>
  );
}

export function ConfirmDialog({
  open,
  title,
  description,
  confirmLabel = "Confirm",
  confirmVariant = "danger",
  confirmWord,
  onConfirm,
  onCancel,
  loading,
}: {
  open: boolean;
  title: string;
  description: string;
  confirmLabel?: string;
  confirmVariant?: "danger" | "primary";
  confirmWord?: string;
  onConfirm: () => void;
  onCancel: () => void;
  loading?: boolean;
}) {
  const [typed, setTyped] = React.useState("");

  React.useEffect(() => {
    if (!open) setTyped("");
  }, [open]);

  if (!open) return null;
  const blocked = confirmWord ? typed.trim() !== confirmWord : false;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4">
      <div className="w-full max-w-md rounded-lg border border-border-strong bg-surface p-5 shadow-2xl">
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-2.5">
            <AlertTriangle className="h-4 w-4 text-red-500 shrink-0" />
            <h3 className="text-sm font-semibold text-ink">{title}</h3>
          </div>
          <button
            onClick={onCancel}
            className="rounded p-1 text-ink-muted hover:bg-surface-elevated hover:text-ink"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
        <p className="mt-3 text-xs leading-relaxed text-ink-secondary">{description}</p>
        {confirmWord && (
          <div className="mt-4">
            <label className="block text-xs text-ink-secondary">
              Type <span className="font-mono font-semibold text-ink">{confirmWord}</span> to confirm:
            </label>
            <input
              value={typed}
              onChange={(e) => setTyped(e.target.value)}
              placeholder={confirmWord}
              className="mt-1.5 w-full rounded-md border border-border bg-canvas px-3 py-1.5 font-mono text-xs text-ink focus:border-border-strong focus:outline-none"
            />
          </div>
        )}
        <div className="mt-5 flex justify-end gap-2">
          <Button variant="secondary" size="sm" onClick={onCancel} disabled={loading}>
            Cancel
          </Button>
          <Button
            variant={confirmVariant}
            size="sm"
            onClick={onConfirm}
            disabled={blocked}
            loading={loading}
          >
            {confirmLabel}
          </Button>
        </div>
      </div>
    </div>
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
    <div className="flex flex-col items-center justify-center rounded-lg border border-dashed border-border-strong bg-surface px-6 py-12 text-center">
      <div className="flex h-10 w-10 items-center justify-center rounded-md border border-border bg-surface-elevated text-ink-secondary">
        {icon}
      </div>
      <h3 className="mt-4 text-sm font-semibold text-ink">{title}</h3>
      <p className="mt-1.5 max-w-md text-xs leading-relaxed text-ink-secondary">
        {description}
      </p>
      {action && <div className="mt-5 flex items-center gap-2.5">{action}</div>}
    </div>
  );
}

export function ToastContainer() {
  const { toasts, dismissToast } = useCloudLabStore();
  if (toasts.length === 0) return null;

  return (
    <div className="fixed bottom-4 right-4 z-50 flex w-80 flex-col gap-2">
      {toasts.map((t) => {
        const Icon =
          t.tone === "success"
            ? CheckCircle2
            : t.tone === "error"
            ? XCircle
            : t.tone === "warning"
            ? AlertTriangle
            : Info;
        const iconColor =
          t.tone === "success"
            ? "text-emerald-500"
            : t.tone === "error"
            ? "text-red-500"
            : t.tone === "warning"
            ? "text-amber-500"
            : "text-ink-secondary";

        return (
          <div
            key={t.id}
            className="flex items-start gap-2.5 rounded-lg border border-border-strong bg-surface p-3 shadow-xl"
          >
            <Icon className={cn("mt-0.5 h-4 w-4 shrink-0", iconColor)} />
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
              className="rounded p-0.5 text-ink-muted hover:text-ink"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
        );
      })}
    </div>
  );
}

export function formatBytes(bytes: number): string {
  if (bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const idx = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  return `${(bytes / Math.pow(1024, idx)).toFixed(idx >= 2 ? 1 : 0)} ${units[idx]}`;
}

export function formatUptime(secs: number | null): string {
  if (secs === null || secs === undefined) return "Unavailable";
  const d = Math.floor(secs / 86400);
  const h = Math.floor((secs % 86400) / 3600);
  const m = Math.floor((secs % 3600) / 60);
  if (d > 0) return `${d}d ${h}h ${m}m`;
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}
