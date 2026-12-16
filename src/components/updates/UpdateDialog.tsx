import React from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Download,
  ExternalLink,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  X,
} from "lucide-react";
import { Button } from "@/components/ui/primitives";
import { api, formatApiError } from "@/lib/tauri";
import type { OtaUpdateState } from "@/types/cloudlab";

function formatBytes(bytes: number): string {
  if (bytes <= 0) return "0 B";
  const mb = bytes / (1024 * 1024);
  if (mb >= 1) return `${mb.toFixed(1)} MB`;
  return `${(bytes / 1024).toFixed(0)} KB`;
}

function renderInlineMarkdown(text: string): React.ReactNode[] {
  const parts = text.split(/(`[^`]+`|\*\*[^*]+\*\*)/g);
  return parts.map((part, idx) => {
    if (part.startsWith("`") && part.endsWith("`") && part.length > 2) {
      return (
        <code
          key={idx}
          className="rounded bg-surface-elevated px-1 py-0.5 font-mono text-[11px] text-ink"
        >
          {part.slice(1, -1)}
        </code>
      );
    }
    if (part.startsWith("**") && part.endsWith("**") && part.length > 4) {
      return (
        <strong key={idx} className="font-semibold text-ink">
          {part.slice(2, -2)}
        </strong>
      );
    }
    return <React.Fragment key={idx}>{part}</React.Fragment>;
  });
}

export function ChangelogRenderer({ markdown }: { markdown: string }) {
  const lines = (markdown || "").replace(/\r\n/g, "\n").split("\n");
  if (!markdown.trim()) {
    return (
      <p className="text-xs text-ink-muted">
        No release notes were published for this version. View the GitHub Release page for full details.
      </p>
    );
  }

  return (
    <div className="space-y-1.5 text-xs leading-relaxed text-ink-secondary">
      {lines.map((raw, idx) => {
        const line = raw.trimEnd();
        if (!line.trim()) {
          return <div key={idx} className="h-1" />;
        }
        if (line.startsWith("### ")) {
          return (
            <h4 key={idx} className="pt-2 text-xs font-semibold text-ink">
              {renderInlineMarkdown(line.slice(4))}
            </h4>
          );
        }
        if (line.startsWith("## ")) {
          return (
            <h3 key={idx} className="pt-2.5 text-[13px] font-semibold text-ink border-b border-border pb-1">
              {renderInlineMarkdown(line.slice(3))}
            </h3>
          );
        }
        if (line.startsWith("# ")) {
          return (
            <h2 key={idx} className="pt-2 text-sm font-semibold text-ink">
              {renderInlineMarkdown(line.slice(2))}
            </h2>
          );
        }
        if (line.startsWith("- ") || line.startsWith("* ")) {
          return (
            <div key={idx} className="flex items-start gap-2 pl-1">
              <span className="mt-1.5 h-1 w-1 shrink-0 rounded-full bg-ink-muted" />
              <span>{renderInlineMarkdown(line.slice(2))}</span>
            </div>
          );
        }
        return <p key={idx}>{renderInlineMarkdown(line)}</p>;
      })}
    </div>
  );
}

interface UpdateDialogProps {
  open: boolean;
  state: OtaUpdateState;
  onClose: () => void;
  onStateChange: (next: OtaUpdateState) => void;
  onNotify: (title: string, description?: string, tone?: "info" | "success" | "warning" | "error") => void;
}

export function UpdateDialog({
  open,
  state,
  onClose,
  onStateChange,
  onNotify,
}: UpdateDialogProps) {
  const [busy, setBusy] = React.useState(false);

  if (!open) return null;

  const isDownloading = state.status === "downloading";
  const isReady = state.status === "ready";
  const isInstalling = state.status === "installing";
  const isAvailable = state.status === "available";
  const hasNewer = isAvailable || isDownloading || isReady || isInstalling;

  const handleCheck = async () => {
    setBusy(true);
    try {
      const next = await api.checkForOtaUpdate();
      onStateChange(next);
    } catch (e) {
      onNotify("Update check failed", formatApiError(e), "error");
    } finally {
      setBusy(false);
    }
  };

  const handleDownload = async () => {
    setBusy(true);
    try {
      const next = await api.downloadOtaUpdate();
      onStateChange(next);
    } catch (e) {
      onNotify("Download failed", formatApiError(e), "error");
    } finally {
      setBusy(false);
    }
  };

  const handleInstall = async (force: boolean) => {
    setBusy(true);
    try {
      await api.installOtaUpdate(force);
    } catch (e) {
      onNotify("Install blocked or failed", formatApiError(e), "error");
      setBusy(false);
    }
  };

  const handleSkip = async () => {
    if (!state.latestVersion) return;
    try {
      const next = await api.skipOtaVersion(state.latestVersion);
      onStateChange(next);
      onNotify(`Skipped CloudLab v${state.latestVersion}`, "You can check again anytime from Settings.", "info");
      onClose();
    } catch (e) {
      onNotify("Skip failed", formatApiError(e), "error");
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4">
      <div className="flex max-h-[85vh] w-full max-w-xl flex-col rounded-lg border border-border-strong bg-surface shadow-2xl">
        {/* Header */}
        <div className="flex items-center justify-between border-b border-border px-5 py-4">
          <div>
            <h2 className="text-sm font-semibold text-ink">
              {hasNewer && state.latestVersion
                ? `CloudLab v${state.latestVersion} Available`
                : `CloudLab Software Updates`}
            </h2>
            <p className="mt-0.5 font-mono text-[11px] text-ink-muted">
              Installed: v{state.currentVersion}
              {state.latestVersion ? ` → Latest: v${state.latestVersion}` : ""}
              {state.pubDate ? ` · ${state.pubDate.slice(0, 10)}` : ""}
            </p>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="rounded p-1 text-ink-muted hover:bg-surface-elevated hover:text-ink"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Status & Verification Strip */}
        <div className="border-b border-border bg-surface-elevated/60 px-5 py-3 text-xs space-y-2">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-ink">
              {state.otaSigned ? (
                <>
                  <ShieldCheck className="h-4 w-4 text-emerald-500 shrink-0" />
                  <span>Ed25519 Cryptographically Signed OTA Package</span>
                </>
              ) : (
                <>
                  <AlertTriangle className="h-4 w-4 text-amber-500 shrink-0" />
                  <span>GitHub Release Metadata (Manual Installer Download)</span>
                </>
              )}
            </div>
            <button
              type="button"
              onClick={() => void api.openExternalUrl(state.releaseUrl)}
              className="inline-flex items-center gap-1 text-[11px] text-ink-secondary hover:text-ink underline"
            >
              GitHub Release
              <ExternalLink className="h-3 w-3" />
            </button>
          </div>

          {isDownloading && (
            <div className="space-y-1">
              <div className="flex items-center justify-between font-mono text-[11px] text-ink-secondary">
                <span>Downloading & verifying update...</span>
                <span>
                  {formatBytes(state.downloadedBytes)}
                  {state.totalBytes ? ` / ${formatBytes(state.totalBytes)}` : ""} ({state.percent.toFixed(0)}%)
                </span>
              </div>
              <div className="h-1.5 w-full overflow-hidden rounded bg-border">
                <div
                  className="h-full bg-brand transition-all duration-150"
                  style={{ width: `${Math.max(4, Math.min(100, state.percent))}%` }}
                />
              </div>
            </div>
          )}

          {isReady && (
            <div className="flex items-center gap-2 text-emerald-500">
              <CheckCircle2 className="h-4 w-4 shrink-0" />
              <span>
                Update verified and ready ({formatBytes(state.downloadedBytes)}). Running Ubuntu VMs and tunnels stay online while CloudLab restarts.
              </span>
            </div>
          )}

          {state.activeTasksWarning && hasNewer && (
            <div className="flex items-start gap-2 rounded border border-border-strong bg-canvas px-3 py-2 text-[11px] text-amber-500">
              <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" />
              <span>{state.activeTasksWarning}</span>
            </div>
          )}

          {state.error && (
            <div className="rounded border border-red-500/40 bg-canvas px-3 py-2 text-[11px] text-red-400">
              {state.error}
            </div>
          )}
        </div>

        {/* Rendered Changelog */}
        <div className="flex-1 overflow-y-auto px-5 py-4">
          <div className="mb-2 text-[11px] font-semibold uppercase tracking-wider text-ink-muted">
            Release Changelog
          </div>
          <ChangelogRenderer markdown={state.changelog} />
        </div>

        {/* Footer Actions */}
        <div className="flex flex-wrap items-center justify-between gap-2 border-t border-border px-5 py-3.5">
          <div className="flex items-center gap-2">
            {hasNewer && state.latestVersion && !isInstalling && (
              <Button variant="ghost" size="xs" onClick={() => void handleSkip()}>
                Skip v{state.latestVersion}
              </Button>
            )}
            <Button
              variant="ghost"
              size="xs"
              loading={busy || state.status === "checking"}
              disabled={isDownloading || isInstalling}
              onClick={() => void handleCheck()}
            >
              <RefreshCw className="h-3 w-3" />
              Re-check
            </Button>
          </div>

          <div className="flex items-center gap-2">
            <Button variant="outline" size="sm" onClick={onClose}>
              Later
            </Button>
            {isReady && (
              <Button
                variant="primary"
                size="sm"
                loading={busy || isInstalling}
                onClick={() => void handleInstall(Boolean(state.activeTasksWarning))}
              >
                <RotateCcw className="h-3.5 w-3.5" />
                {state.activeTasksWarning ? "Force Restart & Install" : "Install & Restart Now"}
              </Button>
            )}
            {isAvailable && state.otaSigned && (
              <Button
                variant="primary"
                size="sm"
                loading={busy || isDownloading}
                onClick={() => void handleDownload()}
              >
                <Download className="h-3.5 w-3.5" />
                Download Update
              </Button>
            )}
            {isAvailable && !state.otaSigned && (
              <Button
                variant="primary"
                size="sm"
                onClick={() => void api.openExternalUrl(state.releaseUrl)}
              >
                <ExternalLink className="h-3.5 w-3.5" />
                Open GitHub Release
              </Button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
