import React from "react";
import { useNavigate } from "react-router-dom";
import {
  AlertTriangle,
  ArrowUpRight,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Copy,
  FileArchive,
  FileKey2,
  FolderOpen,
  History,
  KeyRound,
  Loader2,
  Lock,
  Maximize2,
  Minimize2,
  Play,
  Plus,
  Send,
  Settings2,
  ShieldAlert,
  ShieldCheck,
  Sparkles,
  Square,
  Trash2,
  Wrench,
  X,
  XCircle,
} from "lucide-react";
import { Button, cn } from "@/components/ui/primitives";
import { Switch } from "@/components/ui/switch";
import { AiMarkdown } from "@/components/ai/AiMarkdown";
import { api, events, formatApiError, isTauriRuntime } from "@/lib/tauri";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import type {
  AiActionDecision,
  AiConfig,
  AiConnectionTestResult,
  AiMessageRecord,
  AiPendingAction,
  AiStreamEvent,
  AiThreadRecord,
  AiToolTraceItem,
  AiVaultCredentialRequest,
} from "@/types/cloudlab";

const PROVIDER_META: Record<
  string,
  { label: string; models: string[]; defaultEndpoint: string; pinned?: string }
> = {
  gemini: {
    label: "Google Gemini",
    models: ["gemini-2.5-flash", "gemini-2.5-pro", "gemini-2.0-flash"],
    defaultEndpoint: "",
    pinned: "https://generativelanguage.googleapis.com/v1beta",
  },
  openai: {
    label: "OpenAI",
    models: ["gpt-4.1-mini", "gpt-4.1", "gpt-4o", "o4-mini"],
    defaultEndpoint: "",
    pinned: "https://api.openai.com/v1",
  },
  anthropic: {
    label: "Anthropic Claude",
    models: ["claude-sonnet-4-20250514", "claude-3-7-sonnet-latest", "claude-3-5-haiku-latest"],
    defaultEndpoint: "",
    pinned: "https://api.anthropic.com/v1",
  },
  subq: {
    label: "SubQ AI (Savant)",
    models: ["subq-savant-latest", "subq-savant-1.4"],
    defaultEndpoint: "",
    pinned: "https://api.subq.ai/v1",
  },
  openrouter: {
    label: "OpenRouter",
    models: ["anthropic/claude-sonnet-4", "openai/gpt-4.1-mini", "google/gemini-2.5-flash"],
    defaultEndpoint: "",
    pinned: "https://openrouter.ai/api/v1",
  },
  groq: {
    label: "Groq",
    models: ["llama-3.3-70b-versatile", "qwen-qwq-32b"],
    defaultEndpoint: "",
    pinned: "https://api.groq.com/openai/v1",
  },
  ollama: {
    label: "Ollama (Local / Private)",
    models: ["llama3.1", "qwen2.5:14b", "mistral-nemo"],
    defaultEndpoint: "http://127.0.0.1:11434",
  },
  openai_compatible: {
    label: "OpenAI-Compatible (Custom)",
    models: ["deepseek-chat", "gpt-4o-mini"],
    defaultEndpoint: "https://api.deepseek.com/v1",
  },
};

const QUICK_PROMPTS = [
  "Inspect my Droplets, Domains, and Host capacity and summarize everything in a table",
  "Create a new Ubuntu Droplet, import my attached project folder or ZIP, and deploy it",
  "Add staging.example.com to my running Droplet via Cloudflare Tunnel and verify HTTPS",
  "Check UFW firewall rules and run a DigitalOcean Pre-Flight audit on my running Droplet",
];

type AiProjectAttachment = {
  kind: "folder" | "zip" | "env";
  path: string;
  label: string;
  detail: string;
};

const DEFAULT_PREVIEW_EXCLUSIONS = [
  "node_modules",
  ".git",
  "dist",
  "build",
  ".next",
  ".venv",
  "venv",
  "__pycache__",
  "target",
  ".cache",
];

function formatParamValue(val: unknown): string {
  if (val === null || val === undefined) return "—";
  if (typeof val === "string") return val;
  if (typeof val === "number" || typeof val === "boolean") return String(val);
  try {
    return JSON.stringify(val);
  } catch {
    return String(val);
  }
}

function ToolTraceList({
  traces,
  onNavigate,
}: {
  traces: AiToolTraceItem[];
  onNavigate: (route: string) => void;
}) {
  const [expanded, setExpanded] = React.useState(false);
  if (!traces.length) return null;

  const running = traces.some((t) => t.status === "running");
  const failed = traces.filter((t) => t.status === "error").length;

  return (
    <div className="mb-2 rounded-md border border-border bg-canvas/80 text-[11.5px]">
      <button
        type="button"
        onClick={() => setExpanded((v) => !v)}
        className="flex w-full items-center justify-between gap-2 px-2.5 py-1.5 text-left transition-colors hover:bg-surface-elevated/70"
      >
        <div className="flex min-w-0 items-center gap-1.5">
          {running ? (
            <Loader2 className="h-3.5 w-3.5 shrink-0 animate-spin text-brand-text" />
          ) : failed > 0 ? (
            <AlertTriangle className="h-3.5 w-3.5 shrink-0 text-status-warn" />
          ) : (
            <Wrench className="h-3.5 w-3.5 shrink-0 text-status-ok" />
          )}
          <span className="truncate font-medium text-ink-secondary">
            {running
              ? traces[traces.length - 1]?.label || "Running CloudLab tool..."
              : `Executed ${traces.length} CloudLab tool step${traces.length === 1 ? "" : "s"}${
                  failed > 0 ? ` (${failed} failed)` : ""
                }`}
          </span>
        </div>
        {expanded ? (
          <ChevronDown className="h-3.5 w-3.5 shrink-0 text-ink-muted" />
        ) : (
          <ChevronRight className="h-3.5 w-3.5 shrink-0 text-ink-muted" />
        )}
      </button>

      {expanded && (
        <div className="divide-y divide-border/70 border-t border-border px-2.5 py-1">
          {traces.map((t) => (
            <div key={t.id} className="flex items-start justify-between gap-2 py-1.5">
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-1.5">
                  {t.status === "running" ? (
                    <Loader2 className="h-3 w-3 shrink-0 animate-spin text-brand-text" />
                  ) : t.status === "success" ? (
                    <CheckCircle2 className="h-3 w-3 shrink-0 text-status-ok" />
                  ) : t.status === "rejected" ? (
                    <XCircle className="h-3 w-3 shrink-0 text-ink-muted" />
                  ) : (
                    <XCircle className="h-3 w-3 shrink-0 text-danger" />
                  )}
                  <span className="font-mono text-[10.5px] font-medium text-ink">
                    {t.tool}
                  </span>
                  {t.durationMs > 0 && (
                    <span className="font-mono text-[10px] text-ink-muted">
                      {t.durationMs}ms
                    </span>
                  )}
                </div>
                <div className="mt-0.5 pl-4 text-[11px] text-ink-secondary break-words">
                  {t.summary}
                </div>
              </div>
              {t.navigateHint && t.status === "success" && (
                <button
                  type="button"
                  onClick={() => onNavigate(t.navigateHint!)}
                  className="inline-flex shrink-0 items-center gap-0.5 rounded border border-border bg-surface px-1.5 py-0.5 text-[10px] font-medium text-ink-secondary hover:border-border-strong hover:text-ink"
                >
                  Open
                  <ArrowUpRight className="h-2.5 w-2.5" />
                </button>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

function VaultCredentialCard({
  req,
  busy,
  onSubmit,
}: {
  req: AiVaultCredentialRequest;
  busy: boolean;
  onSubmit: (token: string, secret: string | null) => Promise<void>;
}) {
  const [token, setToken] = React.useState("");
  const [secret, setSecret] = React.useState("");

  if (req.resolved) {
    return (
      <div className="mt-2.5 flex items-center gap-2 rounded-md border border-border bg-canvas px-3 py-2 text-xs text-status-ok">
        <ShieldCheck className="h-4 w-4 shrink-0" />
        <span>
          <strong>{req.label}</strong> credentials encrypted and stored in Windows DPAPI vault.
        </span>
      </div>
    );
  }

  return (
    <form
      onSubmit={(e) => {
        e.preventDefault();
        if (!token.trim() || busy) return;
        void onSubmit(token.trim(), req.needsSecret ? secret.trim() : null).then(() => {
          setToken("");
          setSecret("");
        });
      }}
      className="mt-2.5 space-y-2.5 rounded-md border border-brand/50 bg-canvas p-3 text-xs"
    >
      <div className="flex items-start gap-2">
        <KeyRound className="mt-0.5 h-4 w-4 shrink-0 text-brand-text" />
        <div className="min-w-0 flex-1">
          <div className="font-semibold text-ink">Secure DPAPI Vault — {req.label}</div>
          <p className="mt-0.5 text-[11.5px] leading-relaxed text-ink-secondary">{req.reason}</p>
        </div>
      </div>

      <div className="flex items-center gap-1.5 rounded bg-surface-elevated px-2.5 py-1.5 text-[11px] text-ink-secondary">
        <Lock className="h-3.5 w-3.5 shrink-0 text-status-ok" />
        <span>
          Encrypted locally with <strong>Windows DPAPI</strong>. Never enters AI chat history or leaves your PC to the LLM.
        </span>
      </div>

      <div className="space-y-2">
        <div>
          <label className="block text-[11px] font-medium text-ink-secondary">
            {req.needsSecret ? "API Key" : "Scoped API Token"}
          </label>
          <input
            type="password"
            value={token}
            onChange={(e) => setToken(e.target.value)}
            placeholder={`Paste your ${req.label} token...`}
            autoComplete="off"
            className="mt-1 w-full rounded border border-border-strong bg-surface px-2.5 py-1.5 font-mono text-xs text-ink focus:border-brand focus:outline-none"
          />
        </div>
        {req.needsSecret && (
          <div>
            <label className="block text-[11px] font-medium text-ink-secondary">API Secret</label>
            <input
              type="password"
              value={secret}
              onChange={(e) => setSecret(e.target.value)}
              placeholder="Paste API secret..."
              autoComplete="off"
              className="mt-1 w-full rounded border border-border-strong bg-surface px-2.5 py-1.5 font-mono text-xs text-ink focus:border-brand focus:outline-none"
            />
          </div>
        )}
      </div>

      <p className="text-[11px] text-ink-muted">{req.docsHint}</p>

      <div className="flex justify-end">
        <Button
          variant="primary"
          size="xs"
          type="submit"
          loading={busy}
          disabled={!token.trim() || (req.needsSecret && !secret.trim())}
        >
          <ShieldCheck className="h-3.5 w-3.5" />
          Encrypt in Vault & Continue
        </Button>
      </div>
    </form>
  );
}

function ActionApprovalCards({
  actions,
  busy,
  onResolve,
  onNavigate,
}: {
  actions: AiPendingAction[];
  busy: boolean;
  onResolve: (decisions: AiActionDecision[]) => Promise<void>;
  onNavigate: (route: string) => void;
}) {
  if (!actions.length) return null;
  const pendingSafe = actions.filter((a) => a.status === "pending" && a.risk !== "destructive");

  return (
    <div className="mt-2.5 space-y-2">
      {pendingSafe.length > 1 && (
        <div className="flex items-center justify-between rounded-md border border-border bg-canvas px-3 py-2 text-xs">
          <span className="text-ink-secondary">
            {pendingSafe.length} non-destructive actions ready
          </span>
          <div className="flex items-center gap-1.5">
            <Button
              variant="ghost"
              size="xs"
              disabled={busy}
              onClick={() =>
                void onResolve(
                  actions
                    .filter((a) => a.status === "pending")
                    .map((a) => ({ actionId: a.id, approved: false }))
                )
              }
            >
              Decline All
            </Button>
            <Button
              variant="primary"
              size="xs"
              loading={busy}
              onClick={() =>
                void onResolve(
                  pendingSafe.map((a) => ({ actionId: a.id, approved: true }))
                )
              }
            >
              <Play className="h-3 w-3" />
              Approve All Safe ({pendingSafe.length})
            </Button>
          </div>
        </div>
      )}

      {actions.map((act) => {
        const isDestructive = act.risk === "destructive";
        const entries = Object.entries(act.params || {}).filter(
          ([, v]) => v !== undefined && v !== null && v !== ""
        );
        return (
          <div
            key={act.id}
            className={cn(
              "rounded-md border p-3 text-xs",
              isDestructive
                ? "border-danger/60 bg-danger/5"
                : "border-border-strong bg-canvas"
            )}
          >
            <div className="flex items-start justify-between gap-2">
              <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-1.5">
                  <span
                    className={cn(
                      "inline-flex items-center gap-1 rounded px-1.5 py-0.5 font-mono text-[10px] font-semibold uppercase",
                      isDestructive
                        ? "bg-danger/15 text-danger"
                        : "bg-brand-subtle text-brand-text"
                    )}
                  >
                    {isDestructive && <ShieldAlert className="h-3 w-3" />}
                    {isDestructive ? "Destructive · Confirm" : "Mutating"}
                  </span>
                  <span className="font-mono text-[10.5px] text-ink-muted">
                    {act.tool}
                  </span>
                </div>
                <div className="mt-1 font-semibold text-ink">{act.title}</div>
                <div className="mt-0.5 text-[11.5px] text-ink-secondary">{act.detail}</div>
              </div>
              {act.navigateHint && act.status === "executed" && (
                <button
                  type="button"
                  onClick={() => onNavigate(act.navigateHint!)}
                  className="inline-flex shrink-0 items-center gap-0.5 rounded border border-border bg-surface px-2 py-1 text-[11px] font-medium text-ink-secondary hover:text-ink"
                >
                  View
                  <ArrowUpRight className="h-3 w-3" />
                </button>
              )}
            </div>

            {/* Anti-spoofing: Always display exact verified parameters from Rust */}
            {entries.length > 0 && (
              <div className="mt-2 overflow-hidden rounded border border-border bg-surface">
                <table className="w-full text-[11px]">
                  <tbody className="divide-y divide-border/60">
                    {entries.map(([k, v]) => (
                      <tr key={k}>
                        <td className="w-28 whitespace-nowrap bg-surface-elevated/60 px-2 py-1 font-mono text-[10.5px] text-ink-muted">
                          {k}
                        </td>
                        <td className="break-all px-2 py-1 font-mono text-[10.5px] text-ink">
                          {formatParamValue(v)}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}

            <div className="mt-2.5 flex items-center justify-between gap-2">
              {act.status === "pending" ? (
                <>
                  <span className="text-[10.5px] text-ink-muted">
                    {isDestructive
                      ? "Explicit confirmation required"
                      : "Verified parameters shown above"}
                  </span>
                  <div className="flex items-center gap-1.5">
                    <Button
                      variant="ghost"
                      size="xs"
                      disabled={busy}
                      onClick={() =>
                        void onResolve([{ actionId: act.id, approved: false }])
                      }
                    >
                      Decline
                    </Button>
                    <Button
                      variant={isDestructive ? "danger" : "primary"}
                      size="xs"
                      loading={busy}
                      onClick={() =>
                        void onResolve([{ actionId: act.id, approved: true }])
                      }
                    >
                      <Play className="h-3 w-3" />
                      {isDestructive ? "Confirm & Execute" : "Approve & Run"}
                    </Button>
                  </div>
                </>
              ) : act.status === "executed" ? (
                <div className="flex items-center gap-1.5 text-[11.5px] text-status-ok">
                  <CheckCircle2 className="h-3.5 w-3.5 shrink-0" />
                  <span>{act.resultSummary || "Executed successfully"}</span>
                </div>
              ) : act.status === "rejected" ? (
                <div className="flex items-center gap-1.5 text-[11.5px] text-ink-muted">
                  <XCircle className="h-3.5 w-3.5 shrink-0" />
                  <span>Declined by user</span>
                </div>
              ) : (
                <div className="flex items-center gap-1.5 text-[11.5px] text-danger">
                  <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                  <span>{act.resultSummary || "Execution failed"}</span>
                </div>
              )}
            </div>
          </div>
        );
      })}
    </div>
  );
}

export function AiChatPanel({
  open,
  onClose,
}: {
  open: boolean;
  onClose: () => void;
}) {
  const navigate = useNavigate();
  const { notifyAiRefreshTargets, pushToast } = useCloudLabStore();

  const [wide, setWide] = React.useState(false);
  const [showConfig, setShowConfig] = React.useState(false);
  const [showThreads, setShowThreads] = React.useState(false);

  const [aiConfig, setAiConfig] = React.useState<AiConfig>({
    provider: "gemini",
    model: "gemini-2.5-flash",
    endpoint: "https://generativelanguage.googleapis.com/v1beta",
    hasApiKey: false,
    keyPreview: "",
    localOnly: false,
    autoApproveSafe: false,
    maxSteps: 10,
    configuredProviders: ["ollama"],
  });
  const [apiKeyInput, setApiKeyInput] = React.useState("");
  const [savingCfg, setSavingCfg] = React.useState(false);
  const [testingCfg, setTestingCfg] = React.useState(false);
  const [testResult, setTestResult] = React.useState<AiConnectionTestResult | null>(null);

  const [threads, setThreads] = React.useState<AiThreadRecord[]>([]);
  const [activeThreadId, setActiveThreadId] = React.useState<string | null>(null);
  const [messages, setMessages] = React.useState<AiMessageRecord[]>([]);

  const [input, setInput] = React.useState("");
  const [attachments, setAttachments] = React.useState<AiProjectAttachment[]>([]);
  const [attaching, setAttaching] = React.useState(false);
  const [running, setRunning] = React.useState(false);
  const [activeRunId, setActiveRunId] = React.useState<string | null>(null);
  const [streamingText, setStreamingText] = React.useState("");
  const [liveTraces, setLiveTraces] = React.useState<AiToolTraceItem[]>([]);
  const [copiedMsgId, setCopiedMsgId] = React.useState<string | null>(null);

  const bottomRef = React.useRef<HTMLDivElement | null>(null);
  const activeRunIdRef = React.useRef<string | null>(null);
  activeRunIdRef.current = activeRunId;
  const activeThreadIdRef = React.useRef<string | null>(null);
  activeThreadIdRef.current = activeThreadId;

  const loadThreads = React.useCallback(async () => {
    if (!isTauriRuntime()) return;
    try {
      const list = await api.listAiThreads();
      setThreads(list);
      return list;
    } catch {
      return [];
    }
  }, []);

  const loadMessages = React.useCallback(async (tid: string) => {
    if (!isTauriRuntime()) return;
    try {
      const list = await api.listAiMessages(tid);
      setMessages(list);
    } catch {
      setMessages([]);
    }
  }, []);

  // Load config, threads, and latest messages whenever opened (syncs Mobile AI prompts too!)
  React.useEffect(() => {
    if (!open || !isTauriRuntime()) return;
    void api.getAiConfig().then(setAiConfig).catch(() => {});
    void loadThreads().then((list) => {
      const currentTid = activeThreadIdRef.current;
      if (currentTid) {
        void loadMessages(currentTid);
      } else if (list && list.length > 0) {
        setActiveThreadId(list[0].id);
        void loadMessages(list[0].id);
      }
    });
  }, [open, loadThreads, loadMessages]);

  // Subscribe to live AI SSE & tool trace events (including runs triggered from Mobile Companion!)
  React.useEffect(() => {
    if (!isTauriRuntime()) return;
    let active = true;
    let unlisten: (() => void) | null = null;
    void events
      .onAiStreamEvent((ev: AiStreamEvent) => {
        if (!active) return;
        const isLocalRun = Boolean(activeRunIdRef.current && ev.runId === activeRunIdRef.current);

        if (isLocalRun) {
          if (ev.kind === "delta" && ev.text) {
            setStreamingText((prev) => prev + ev.text);
          } else if (ev.kind === "step_reset") {
            setStreamingText("");
          } else if (ev.kind === "tool_start" && ev.toolEvent) {
            setLiveTraces((prev) => [...prev, ev.toolEvent!]);
          } else if (ev.kind === "tool_done" && ev.toolEvent) {
            const doneEv = ev.toolEvent;
            setLiveTraces((prev) => {
              const idx = [...prev]
                .reverse()
                .findIndex((t) => t.tool === doneEv.tool && t.status === "running");
              if (idx === -1) return [...prev, doneEv];
              const realIdx = prev.length - 1 - idx;
              const copy = [...prev];
              copy[realIdx] = doneEv;
              return copy;
            });
            if (ev.refreshTargets?.length) {
              void notifyAiRefreshTargets(ev.refreshTargets);
            }
          }
          return;
        }

        // External run (e.g. Mobile Companion): sync threads, active messages, and fleet refresh live!
        if (ev.kind === "tool_done" && ev.refreshTargets?.length) {
          void notifyAiRefreshTargets(ev.refreshTargets);
        } else if (ev.kind === "done") {
          void loadThreads();
          if (ev.threadId && (!activeThreadIdRef.current || activeThreadIdRef.current === ev.threadId)) {
            setActiveThreadId(ev.threadId);
            void loadMessages(ev.threadId);
          }
          if (ev.refreshTargets?.length) {
            void notifyAiRefreshTargets(ev.refreshTargets);
          }
        }
      })
      .then((fn) => {
        if (active) unlisten = fn;
        else fn();
      });
    return () => {
      active = false;
      if (unlisten) unlisten();
    };
  }, [notifyAiRefreshTargets, loadThreads, loadMessages]);

  React.useEffect(() => {
    bottomRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [messages, streamingText, liveTraces, open]);

  if (!open) return null;

  const handleProviderChange = (provider: string) => {
    const meta = PROVIDER_META[provider] ?? PROVIDER_META.gemini;
    setTestResult(null);
    setAiConfig((prev) => ({
      ...prev,
      provider,
      model: meta.models[0],
      endpoint: meta.pinned ?? meta.defaultEndpoint,
    }));
  };

  const handleSaveConfig = async (e: React.FormEvent) => {
    e.preventDefault();
    setSavingCfg(true);
    setTestResult(null);
    try {
      const saved = await api.saveAiConfig(
        aiConfig.provider,
        aiConfig.model,
        aiConfig.endpoint,
        apiKeyInput.trim() ? apiKeyInput.trim() : null,
        {
          localOnly: aiConfig.localOnly,
          autoApproveSafe: aiConfig.autoApproveSafe,
          maxSteps: aiConfig.maxSteps,
        }
      );
      setAiConfig(saved);
      setApiKeyInput("");
      pushToast({
        title: "AI configuration saved",
        description: `${PROVIDER_META[saved.provider]?.label ?? saved.provider} · ${saved.model}`,
        tone: "success",
      });
    } catch (err) {
      pushToast({
        title: "Could not save AI config",
        description: formatApiError(err),
        tone: "error",
      });
    } finally {
      setSavingCfg(false);
    }
  };

  const handleDeleteKey = async () => {
    try {
      const updated = await api.deleteAiKey(aiConfig.provider);
      setAiConfig(updated);
      setTestResult(null);
      pushToast({
        title: "API key revoked",
        description: `Deleted stored DPAPI key for ${aiConfig.provider}.`,
        tone: "info",
      });
    } catch (err) {
      pushToast({ title: "Failed to revoke key", description: formatApiError(err), tone: "error" });
    }
  };

  const handleTestConnection = async () => {
    setTestingCfg(true);
    setTestResult(null);
    try {
      // Save any pending inputs first if user typed a key or switched model
      const saved = await api.saveAiConfig(
        aiConfig.provider,
        aiConfig.model,
        aiConfig.endpoint,
        apiKeyInput.trim() ? apiKeyInput.trim() : null,
        {
          localOnly: aiConfig.localOnly,
          autoApproveSafe: aiConfig.autoApproveSafe,
          maxSteps: aiConfig.maxSteps,
        }
      );
      setAiConfig(saved);
      setApiKeyInput("");
      const res = await api.testAiConnection();
      setTestResult(res);
    } catch (err) {
      setTestResult({
        ok: false,
        provider: aiConfig.provider,
        model: aiConfig.model,
        latencyMs: 0,
        message: formatApiError(err),
      });
    } finally {
      setTestingCfg(false);
    }
  };

  const handleNewThread = async () => {
    if (running) return;
    setActiveThreadId(null);
    setMessages([]);
    setShowThreads(false);
  };

  const handleSelectThread = async (tid: string) => {
    if (running) return;
    setActiveThreadId(tid);
    setShowThreads(false);
    await loadMessages(tid);
  };

  const handleDeleteThread = async (tid: string, e: React.MouseEvent) => {
    e.stopPropagation();
    try {
      await api.deleteAiThread(tid);
      if (activeThreadId === tid) {
        setActiveThreadId(null);
        setMessages([]);
      }
      await loadThreads();
    } catch {
      // ignore
    }
  };

  const handleAttachProject = async (kind: "folder" | "zip" | "env") => {
    if (attaching || running) return;
    if (!isTauriRuntime()) {
      pushToast({
        title: "Desktop runtime required",
        description: "Native folder and file pickers require the CloudLab desktop app.",
        tone: "info",
      });
      return;
    }
    setAttaching(true);
    try {
      const picked =
        kind === "folder"
          ? await api.pickProjectFolder()
          : kind === "zip"
          ? await api.pickZipFile()
          : await api.pickEnvFile();
      if (!picked) return;

      if (kind === "env") {
        const baseName = picked.split(/[\\/]/).pop() || ".env";
        if (!baseName.toLowerCase().startsWith(".env")) {
          pushToast({
            title: "Select a .env file",
            description: "For security, only .env* files (e.g. .env, .env.production) can be attached for direct DPAPI vault loading.",
            tone: "error",
          });
          return;
        }
        setAttachments((prev) => [
          ...prev.filter((a) => a.kind !== "env"),
          {
            kind: "env",
            path: picked,
            label: baseName,
            detail: "DPAPI vault load (values never sent to LLM)",
          },
        ]);
        return;
      }

      const preview =
        kind === "zip"
          ? await api.previewZipProject(picked, DEFAULT_PREVIEW_EXCLUSIONS, 500)
          : await api.previewFolderProject(picked, DEFAULT_PREVIEW_EXCLUSIONS);
      const frameworks = Array.from(
        new Set(preview.detectedServices.map((s) => s.framework).filter(Boolean))
      );
      const summaryParts = [
        `${preview.totalFiles} files`,
        preview.hasDockerCompose ? "Docker Compose" : null,
        frameworks.length > 0 ? frameworks.slice(0, 3).join(", ") : null,
      ].filter(Boolean);

      setAttachments((prev) => [
        ...prev.filter((a) => a.kind !== "folder" && a.kind !== "zip"),
        {
          kind,
          path: picked,
          label: preview.suggestedName || picked.split(/[\\/]/).pop() || "project",
          detail: summaryParts.join(" · ") || (kind === "zip" ? "ZIP archive" : "Local folder"),
        },
      ]);
    } catch (err) {
      pushToast({
        title: `Could not attach ${kind === "env" ? ".env file" : kind}`,
        description: formatApiError(err),
        tone: "error",
      });
    } finally {
      setAttaching(false);
    }
  };

  const handleSend = async (textOverride?: string) => {
    const rawText = (textOverride ?? input).trim();
    const activeAttachments = textOverride ? [] : attachments;
    if ((!rawText && activeAttachments.length === 0) || running) return;

    let prompt = rawText;
    if (activeAttachments.length > 0) {
      const attachmentLines = activeAttachments.map((a) => {
        if (a.kind === "folder") {
          return `- Attached Project Folder: \`${a.path}\` (name: \`${a.label}\`, ${a.detail})`;
        }
        if (a.kind === "zip") {
          return `- Attached Project ZIP: \`${a.path}\` (name: \`${a.label}\`, ${a.detail})`;
        }
        return `- Attached Environment File: \`${a.path}\` (load directly from disk into DPAPI vault via \`envFilePath\` / \`load_env_file\` — secret values never enter chat)`;
      });
      const userGoal =
        rawText ||
        "Inspect this attached project, create (or reuse) a suitable Ubuntu Droplet, import the project, and deploy it.";
      prompt = `${userGoal}\n\n### Attached Local Project Context\n${attachmentLines.join("\n")}`;
    }

    const runId = `run-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
    if (!textOverride) {
      setInput("");
      setAttachments([]);
    }
    setRunning(true);
    setActiveRunId(runId);
    setStreamingText("");
    setLiveTraces([]);

    // Optimistic user bubble
    const tempUser: AiMessageRecord = {
      id: `temp-u-${Date.now()}`,
      threadId: activeThreadId ?? "pending",
      role: "user",
      content: prompt,
      toolEvents: [],
      pendingActions: [],
      createdAt: new Date().toISOString(),
    };
    setMessages((prev) => [...prev, tempUser]);

    try {
      const res = await api.aiSendMessage(activeThreadId, prompt, runId);
      setActiveThreadId(res.threadId);
      await Promise.all([
        loadMessages(res.threadId),
        loadThreads(),
        res.refreshTargets.length ? notifyAiRefreshTargets(res.refreshTargets) : Promise.resolve(),
      ]);
    } catch (err) {
      const msg = formatApiError(err);
      setMessages((prev) => [
        ...prev,
        {
          id: `err-${Date.now()}`,
          threadId: activeThreadId ?? "pending",
          role: "assistant",
          content: `### Could not complete request\n\n> ${msg}`,
          toolEvents: [],
          pendingActions: [],
          createdAt: new Date().toISOString(),
        },
      ]);
      if (msg.toLowerCase().includes("api key") || msg.toLowerCase().includes("local-only")) {
        setShowConfig(true);
      }
    } finally {
      setRunning(false);
      setActiveRunId(null);
      setStreamingText("");
      setLiveTraces([]);
    }
  };

  const handleStopRun = async () => {
    if (!activeRunId) return;
    try {
      await api.aiCancelRun(activeRunId);
    } catch {
      // ignore
    }
  };

  const handleResolveActions = async (
    messageId: string,
    decisions: AiActionDecision[]
  ) => {
    if (!activeThreadId || running) return;
    const runId = `run-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
    setRunning(true);
    setActiveRunId(runId);
    setStreamingText("");
    setLiveTraces([]);

    try {
      const res = await api.aiResolveActions(activeThreadId, messageId, decisions, runId);
      await Promise.all([
        loadMessages(res.threadId),
        loadThreads(),
        res.refreshTargets.length ? notifyAiRefreshTargets(res.refreshTargets) : Promise.resolve(),
      ]);
    } catch (err) {
      pushToast({
        title: "Action execution error",
        description: formatApiError(err),
        tone: "error",
      });
      await loadMessages(activeThreadId);
    } finally {
      setRunning(false);
      setActiveRunId(null);
      setStreamingText("");
      setLiveTraces([]);
    }
  };

  const handleSaveVaultCredential = async (
    messageId: string,
    provider: string,
    token: string,
    secret: string | null
  ) => {
    if (!activeThreadId || running) return;
    const runId = `run-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
    setRunning(true);
    setActiveRunId(runId);
    setStreamingText("");
    setLiveTraces([]);
    try {
      const res = await api.aiSaveProviderCredential({
        provider,
        token,
        secret,
        threadId: activeThreadId,
        messageId,
        runId,
      });
      pushToast({
        title: `${provider} credential encrypted`,
        description: "Stored in Windows DPAPI vault. Resuming AI task...",
        tone: "success",
      });
      await Promise.all([
        loadMessages(res.threadId),
        loadThreads(),
        notifyAiRefreshTargets(["domains", ...res.refreshTargets]),
      ]);
    } catch (err) {
      pushToast({
        title: "Credential verification failed",
        description: formatApiError(err),
        tone: "error",
      });
    } finally {
      setRunning(false);
      setActiveRunId(null);
      setStreamingText("");
      setLiveTraces([]);
    }
  };

  const handleCopyMessage = async (id: string, content: string) => {
    try {
      await navigator.clipboard.writeText(content);
      setCopiedMsgId(id);
      window.setTimeout(() => setCopiedMsgId(null), 1600);
    } catch {
      // ignore
    }
  };

  const providerMeta = PROVIDER_META[aiConfig.provider] ?? PROVIDER_META.gemini;
  const isOfficialPinned = Boolean(providerMeta.pinned);

  return (
    <aside
      className={cn(
        "flex h-full shrink-0 flex-col border-l border-border bg-surface transition-[width] duration-200",
        wide ? "w-[660px]" : "w-[440px]"
      )}
    >
      {/* Header */}
      <div className="flex h-14 shrink-0 items-center justify-between border-b border-border px-3.5">
        <div className="flex min-w-0 items-center gap-2">
          <div className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md bg-brand-subtle text-brand-text">
            <Sparkles className="h-3.5 w-3.5" />
          </div>
          <div className="min-w-0">
            <div className="flex items-center gap-1.5">
              <span className="text-xs font-semibold text-ink">CloudLab AI</span>
              {aiConfig.localOnly && (
                <span className="inline-flex items-center gap-0.5 rounded bg-surface-elevated px-1.5 py-0.5 font-mono text-[9.5px] font-medium text-status-ok">
                  <Lock className="h-2.5 w-2.5" />
                  LOCAL
                </span>
              )}
            </div>
            <div className="truncate font-mono text-[10px] text-ink-muted">
              {aiConfig.provider} · {aiConfig.model}
            </div>
          </div>
        </div>

        <div className="flex items-center gap-0.5">
          <button
            type="button"
            onClick={() => void handleNewThread()}
            className="rounded p-1.5 text-ink-secondary hover:bg-surface-elevated hover:text-ink"
            title="New chat"
          >
            <Plus className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            onClick={() => {
              setShowThreads((s) => !s);
              setShowConfig(false);
            }}
            className={cn(
              "rounded p-1.5 text-ink-secondary hover:bg-surface-elevated hover:text-ink",
              showThreads && "bg-surface-elevated text-ink"
            )}
            title="Chat history"
          >
            <History className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            onClick={() => {
              setShowConfig((s) => !s);
              setShowThreads(false);
            }}
            className={cn(
              "rounded p-1.5 text-ink-secondary hover:bg-surface-elevated hover:text-ink",
              showConfig && "bg-surface-elevated text-ink"
            )}
            title="BYOK Provider & Security Settings"
          >
            <Settings2 className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            onClick={() => setWide((w) => !w)}
            className="rounded p-1.5 text-ink-secondary hover:bg-surface-elevated hover:text-ink"
            title={wide ? "Compact width" : "Expand reading width"}
          >
            {wide ? <Minimize2 className="h-3.5 w-3.5" /> : <Maximize2 className="h-3.5 w-3.5" />}
          </button>
          <button
            type="button"
            onClick={onClose}
            className="rounded p-1.5 text-ink-secondary hover:bg-surface-elevated hover:text-ink"
            title="Close CloudLab AI"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
      </div>

      {/* Thread History Drawer */}
      {showThreads && (
        <div className="max-h-60 overflow-y-auto border-b border-border bg-surface-elevated p-3 text-xs">
          <div className="mb-2 flex items-center justify-between">
            <span className="font-semibold text-ink">Saved Conversations</span>
            <Button variant="secondary" size="xs" onClick={() => void handleNewThread()}>
              <Plus className="h-3 w-3" /> New Thread
            </Button>
          </div>
          {threads.length === 0 ? (
            <div className="py-3 text-center text-[11px] text-ink-muted">
              No saved threads yet. Start chatting to create one.
            </div>
          ) : (
            <div className="space-y-1">
              {threads.map((t) => (
                <div
                  key={t.id}
                  onClick={() => void handleSelectThread(t.id)}
                  className={cn(
                    "group flex cursor-pointer items-center justify-between gap-2 rounded-md border px-2.5 py-2 transition-colors",
                    t.id === activeThreadId
                      ? "border-brand/50 bg-brand-subtle/40 text-ink"
                      : "border-transparent bg-canvas text-ink-secondary hover:border-border hover:text-ink"
                  )}
                >
                  <div className="min-w-0 flex-1">
                    <div className="truncate font-medium text-ink">{t.title}</div>
                    <div className="font-mono text-[10px] text-ink-muted">
                      {t.provider} · {t.messageCount} msgs
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={(e) => void handleDeleteThread(t.id, e)}
                    className="rounded p-1 text-ink-muted opacity-0 transition-opacity hover:text-danger group-hover:opacity-100"
                    title="Delete thread"
                  >
                    <Trash2 className="h-3 w-3" />
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {/* Hardened BYOK & Security Settings Drawer */}
      {showConfig && (
        <form
          onSubmit={handleSaveConfig}
          className="max-h-[430px] overflow-y-auto border-b border-border bg-surface-elevated p-3.5 space-y-3 text-xs"
        >
          <div className="flex items-center justify-between">
            <div className="font-semibold text-ink">BYOK Provider & Security Harness</div>
            <span className="inline-flex items-center gap-1 rounded bg-canvas px-1.5 py-0.5 font-mono text-[10px] text-status-ok">
              <ShieldCheck className="h-3 w-3" /> DPAPI + Zeroize
            </span>
          </div>

          <div className="grid grid-cols-2 gap-2">
            <div>
              <label className="block text-[11px] font-medium text-ink-secondary">Provider</label>
              <select
                value={aiConfig.provider}
                onChange={(e) => handleProviderChange(e.target.value)}
                className="mt-1 w-full rounded border border-border-strong bg-canvas px-2 py-1.5 text-xs text-ink"
              >
                {Object.entries(PROVIDER_META).map(([id, m]) => (
                  <option key={id} value={id}>
                    {m.label}
                  </option>
                ))}
              </select>
            </div>
            <div>
              <label className="block text-[11px] font-medium text-ink-secondary">Model</label>
              <input
                list="cloudlab-ai-models"
                value={aiConfig.model}
                onChange={(e) => setAiConfig({ ...aiConfig, model: e.target.value })}
                className="mt-1 w-full rounded border border-border-strong bg-canvas px-2 py-1.5 font-mono text-xs text-ink"
              />
              <datalist id="cloudlab-ai-models">
                {providerMeta.models.map((m) => (
                  <option key={m} value={m} />
                ))}
              </datalist>
            </div>
          </div>

          {/* Endpoint pinning display or editable URL for Ollama / Custom */}
          {isOfficialPinned ? (
            <div className="flex items-center gap-1.5 rounded border border-border bg-canvas px-2.5 py-1.5 font-mono text-[10.5px] text-ink-secondary">
              <Lock className="h-3 w-3 shrink-0 text-status-ok" />
              <span className="truncate">Host-pinned: {providerMeta.pinned}</span>
            </div>
          ) : (
            <div>
              <label className="block text-[11px] font-medium text-ink-secondary">
                {aiConfig.provider === "ollama" ? "Ollama Base URL" : "Custom HTTPS / Localhost Endpoint"}
              </label>
              <input
                value={aiConfig.endpoint}
                onChange={(e) => setAiConfig({ ...aiConfig, endpoint: e.target.value })}
                placeholder={providerMeta.defaultEndpoint}
                className="mt-1 w-full rounded border border-border-strong bg-canvas px-2.5 py-1.5 font-mono text-xs text-ink"
              />
            </div>
          )}

          {/* BYOK API Key Management */}
          {aiConfig.provider !== "ollama" && (
            <div>
              <div className="flex items-center justify-between">
                <label className="text-[11px] font-medium text-ink-secondary">
                  API Key{" "}
                  {aiConfig.hasApiKey ? (
                    <span className="font-mono text-[10.5px] text-status-ok">
                      ({aiConfig.keyPreview})
                    </span>
                  ) : (
                    <span className="text-ink-muted">(not set)</span>
                  )}
                </label>
                {aiConfig.hasApiKey && (
                  <button
                    type="button"
                    onClick={() => void handleDeleteKey()}
                    className="text-[10.5px] font-medium text-danger hover:underline"
                  >
                    Revoke key
                  </button>
                )}
              </div>
              <input
                type="password"
                value={apiKeyInput}
                onChange={(e) => setApiKeyInput(e.target.value)}
                autoComplete="off"
                placeholder={
                  aiConfig.hasApiKey
                    ? "Enter new key to rotate (leave blank to keep current)"
                    : "Paste your provider API key..."
                }
                className="mt-1 w-full rounded border border-border-strong bg-canvas px-2.5 py-1.5 font-mono text-xs text-ink"
              />
            </div>
          )}

          {/* Security & Spend Guardrails */}
          <div className="space-y-2 rounded-md border border-border bg-canvas p-2.5">
            <div className="flex items-center justify-between gap-2">
              <div>
                <div className="font-medium text-ink">Local-Only Privacy Lock</div>
                <div className="text-[10.5px] text-ink-muted">
                  Block all cloud LLM APIs; allow only local Ollama/localhost.
                </div>
              </div>
              <Switch
                checked={aiConfig.localOnly}
                onCheckedChange={(v) => setAiConfig((p) => ({ ...p, localOnly: v }))}
              />
            </div>

            <div className="flex items-center justify-between gap-2 border-t border-border/70 pt-2">
              <div>
                <div className="font-medium text-ink">Auto-Approve Safe Mutations</div>
                <div className="text-[10.5px] text-ink-muted">
                  Destructive actions &amp; VM shell ALWAYS require confirmation.
                </div>
              </div>
              <Switch
                checked={aiConfig.autoApproveSafe}
                onCheckedChange={(v) => setAiConfig((p) => ({ ...p, autoApproveSafe: v }))}
              />
            </div>

            <div className="flex items-center justify-between gap-2 border-t border-border/70 pt-2">
              <div>
                <div className="font-medium text-ink">Max Agent Steps / Turn</div>
                <div className="text-[10.5px] text-ink-muted">
                  Protects your BYOK bill from runaway tool loops.
                </div>
              </div>
              <select
                value={aiConfig.maxSteps}
                onChange={(e) =>
                  setAiConfig((p) => ({ ...p, maxSteps: Number(e.target.value) }))
                }
                className="rounded border border-border-strong bg-surface px-2 py-1 font-mono text-xs text-ink"
              >
                <option value={6}>6 steps</option>
                <option value={10}>10 steps</option>
                <option value={15}>15 steps</option>
                <option value={20}>20 steps</option>
              </select>
            </div>
          </div>

          {testResult && (
            <div
              className={cn(
                "rounded-md border px-2.5 py-2 text-[11.5px]",
                testResult.ok
                  ? "border-status-ok/40 bg-status-ok/10 text-status-ok"
                  : "border-danger/40 bg-danger/10 text-danger"
              )}
            >
              {testResult.message}
            </div>
          )}

          <div className="flex items-center justify-between gap-2 pt-1">
            <Button
              variant="secondary"
              size="xs"
              type="button"
              loading={testingCfg}
              onClick={() => void handleTestConnection()}
            >
              Test Connection
            </Button>
            <div className="flex gap-1.5">
              <Button variant="ghost" size="xs" type="button" onClick={() => setShowConfig(false)}>
                Close
              </Button>
              <Button variant="primary" size="xs" type="submit" loading={savingCfg}>
                Save Settings
              </Button>
            </div>
          </div>
        </form>
      )}

      {/* Message Stream */}
      <div className="flex-1 overflow-y-auto px-4 py-4 space-y-4">
        {messages.length === 0 && !running && (
          <div className="space-y-4 pt-2">
            <div className="rounded-lg border border-border bg-surface-elevated p-4">
              <div className="flex items-center gap-2 text-sm font-semibold text-ink">
                <Sparkles className="h-4 w-4 text-brand-text" />
                <span>CloudLab Infrastructure AI</span>
              </div>
              <p className="mt-1.5 text-[12.5px] leading-relaxed text-ink-secondary">
                Full native tool access across Droplets, Domains, Cloudflare &amp; multi-registrar DNS, Tunnels, Let&apos;s Encrypt SSL, Full-Stack Deployments, Firewalls, Snapshots, Volumes, and Ubuntu diagnostics.
              </p>
              <div className="mt-3 flex flex-wrap gap-1.5 text-[10.5px]">
                <span className="inline-flex items-center gap-1 rounded border border-border bg-canvas px-2 py-0.5 text-ink-secondary">
                  <ShieldCheck className="h-3 w-3 text-status-ok" /> Outbound secret redaction
                </span>
                <span className="inline-flex items-center gap-1 rounded border border-border bg-canvas px-2 py-0.5 text-ink-secondary">
                  <Lock className="h-3 w-3 text-status-ok" /> Host-pinned BYOK keys
                </span>
                <span className="inline-flex items-center gap-1 rounded border border-border bg-canvas px-2 py-0.5 text-ink-secondary">
                  <Wrench className="h-3 w-3 text-brand-text" /> 34 native tools
                </span>
              </div>
            </div>

            {!aiConfig.hasApiKey && aiConfig.provider !== "ollama" && (
              <div className="flex items-center justify-between gap-2 rounded-md border border-brand/40 bg-brand-subtle/30 px-3 py-2.5 text-xs">
                <span className="text-ink-secondary">
                  Add your own API key (Gemini, OpenAI, Anthropic, SubQ AI, OpenRouter, Groq) or switch to local Ollama.
                </span>
                <Button variant="primary" size="xs" onClick={() => setShowConfig(true)}>
                  Configure
                </Button>
              </div>
            )}

            <div className="space-y-1.5">
              <div className="text-[10.5px] font-semibold uppercase tracking-wider text-ink-muted">
                Try asking
              </div>
              {QUICK_PROMPTS.map((q) => (
                <button
                  key={q}
                  type="button"
                  onClick={() => void handleSend(q)}
                  className="block w-full rounded-md border border-border bg-canvas px-3 py-2.5 text-left text-[12px] leading-snug text-ink-secondary transition-colors hover:border-border-strong hover:bg-surface-elevated hover:text-ink"
                >
                  {q}
                </button>
              ))}
            </div>
          </div>
        )}

        {messages.map((msg) => {
          const isUser = msg.role === "user";
          return (
            <div
              key={msg.id}
              className={cn("flex flex-col", isUser ? "items-end" : "items-start")}
            >
              {isUser ? (
                <div className="max-w-[88%] rounded-lg bg-brand px-3.5 py-2.5 text-[13px] leading-relaxed text-white whitespace-pre-wrap">
                  {msg.content}
                </div>
              ) : (
                <div className="w-full rounded-lg border border-border bg-surface-elevated p-3.5">
                  <ToolTraceList traces={msg.toolEvents} onNavigate={(r) => navigate(r)} />

                  {msg.content && <AiMarkdown content={msg.content} />}

                  {msg.vaultRequest && (
                    <VaultCredentialCard
                      req={msg.vaultRequest}
                      busy={running}
                      onSubmit={(tok, sec) =>
                        handleSaveVaultCredential(msg.id, msg.vaultRequest!.provider, tok, sec)
                      }
                    />
                  )}

                  <ActionApprovalCards
                    actions={msg.pendingActions}
                    busy={running}
                    onResolve={(decisions) => handleResolveActions(msg.id, decisions)}
                    onNavigate={(r) => navigate(r)}
                  />

                  {/* Subtle response footer: token usage + copy markdown */}
                  <div className="mt-2.5 flex items-center justify-between border-t border-border/60 pt-2 text-[10.5px] text-ink-muted">
                    <span className="font-mono">
                      {msg.usage && msg.usage.totalTokens > 0
                        ? `${msg.usage.totalTokens.toLocaleString()} tok · ${msg.usage.steps} step${
                            msg.usage.steps === 1 ? "" : "s"
                          }`
                        : msg.usage
                        ? `${msg.usage.steps} step${msg.usage.steps === 1 ? "" : "s"}`
                        : "CloudLab AI"}
                    </span>
                    <button
                      type="button"
                      onClick={() => void handleCopyMessage(msg.id, msg.content)}
                      className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-ink-muted transition-colors hover:bg-canvas hover:text-ink"
                    >
                      {copiedMsgId === msg.id ? (
                        <>
                          <Check className="h-3 w-3 text-status-ok" />
                          <span className="text-status-ok">Copied</span>
                        </>
                      ) : (
                        <>
                          <Copy className="h-3 w-3" />
                          <span>Copy</span>
                        </>
                      )}
                    </button>
                  </div>
                </div>
              )}
            </div>
          );
        })}

        {/* Live Streaming & Tool Execution Preview */}
        {running && (
          <div className="w-full rounded-lg border border-brand/40 bg-surface-elevated p-3.5">
            <ToolTraceList traces={liveTraces} onNavigate={(r) => navigate(r)} />
            {streamingText ? (
              <AiMarkdown content={streamingText} />
            ) : (
              <div className="flex items-center gap-2 text-xs text-ink-secondary">
                <Loader2 className="h-3.5 w-3.5 animate-spin text-brand-text" />
                <span>
                  {liveTraces.some((t) => t.status === "running")
                    ? liveTraces[liveTraces.length - 1]?.label
                    : "Reasoning with live CloudLab state..."}
                </span>
              </div>
            )}
          </div>
        )}

        <div ref={bottomRef} />
      </div>

      {/* Multi-line Composer with Native Project Folder / ZIP / .env Attach */}
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void handleSend();
        }}
        className="shrink-0 border-t border-border bg-surface p-3"
      >
        {attachments.length > 0 && (
          <div className="mb-2 flex flex-wrap gap-1.5">
            {attachments.map((att) => (
              <div
                key={`${att.kind}-${att.path}`}
                title={att.path}
                className="flex max-w-full items-center gap-1.5 rounded-md border border-brand/40 bg-brand-subtle/30 px-2 py-1 text-[11px]"
              >
                {att.kind === "folder" ? (
                  <FolderOpen className="h-3.5 w-3.5 shrink-0 text-brand-text" />
                ) : att.kind === "zip" ? (
                  <FileArchive className="h-3.5 w-3.5 shrink-0 text-brand-text" />
                ) : (
                  <FileKey2 className="h-3.5 w-3.5 shrink-0 text-status-ok" />
                )}
                <div className="min-w-0">
                  <div className="truncate font-medium text-ink">{att.label}</div>
                  <div className="truncate text-[10px] text-ink-secondary">{att.detail}</div>
                </div>
                <button
                  type="button"
                  onClick={() =>
                    setAttachments((prev) =>
                      prev.filter((item) => !(item.kind === att.kind && item.path === att.path))
                    )
                  }
                  className="ml-0.5 rounded p-0.5 text-ink-muted hover:bg-surface hover:text-ink"
                  title="Remove attachment"
                >
                  <X className="h-3 w-3" />
                </button>
              </div>
            ))}
          </div>
        )}

        <div className="mb-2 flex items-center justify-between gap-1.5">
          <div className="flex flex-wrap items-center gap-1">
            <button
              type="button"
              disabled={attaching || running}
              onClick={() => void handleAttachProject("folder")}
              className="inline-flex items-center gap-1 rounded border border-border bg-canvas px-2 py-1 text-[11px] font-medium text-ink-secondary transition-colors hover:border-border-strong hover:text-ink disabled:opacity-50"
              title="Attach a Windows project folder (read-only scan; deploys inside Ubuntu VM)"
            >
              {attaching ? (
                <Loader2 className="h-3 w-3 animate-spin" />
              ) : (
                <FolderOpen className="h-3 w-3 text-brand-text" />
              )}
              <span>Attach Folder</span>
            </button>
            <button
              type="button"
              disabled={attaching || running}
              onClick={() => void handleAttachProject("zip")}
              className="inline-flex items-center gap-1 rounded border border-border bg-canvas px-2 py-1 text-[11px] font-medium text-ink-secondary transition-colors hover:border-border-strong hover:text-ink disabled:opacity-50"
              title="Attach a project .zip archive (ZIP-slip protected; deploys inside Ubuntu VM)"
            >
              <FileArchive className="h-3 w-3 text-brand-text" />
              <span>Attach ZIP</span>
            </button>
            <button
              type="button"
              disabled={attaching || running}
              onClick={() => void handleAttachProject("env")}
              className="inline-flex items-center gap-1 rounded border border-border bg-canvas px-2 py-1 text-[11px] font-medium text-ink-secondary transition-colors hover:border-border-strong hover:text-ink disabled:opacity-50"
              title="Attach a .env file inside your project (encrypted directly into DPAPI vault; values never sent to LLM)"
            >
              <FileKey2 className="h-3 w-3 text-status-ok" />
              <span>.env</span>
            </button>
          </div>
          <span className="hidden text-[10px] text-ink-muted sm:inline">
            Or paste any path / Git URL
          </span>
        </div>

        <div className="flex items-end gap-2">
          <textarea
            rows={2}
            value={input}
            onChange={(e) => setInput(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey) {
                e.preventDefault();
                void handleSend();
              }
            }}
            placeholder={
              attachments.length > 0
                ? "Tell CloudLab AI what to do (e.g. 'Create a Droplet and deploy this app') or press Enter..."
                : "Ask anything or attach a project folder/ZIP to create a Droplet & deploy..."
            }
            className="max-h-32 min-h-[42px] flex-1 resize-none rounded-md border border-border-strong bg-canvas px-3 py-2 text-[12.5px] leading-snug text-ink focus:border-brand focus:outline-none"
          />
          {running ? (
            <Button
              variant="danger"
              size="sm"
              type="button"
              onClick={() => void handleStopRun()}
              title="Stop generation"
            >
              <Square className="h-3.5 w-3.5" />
            </Button>
          ) : (
            <Button
              variant="primary"
              size="sm"
              type="submit"
              disabled={!input.trim() && attachments.length === 0}
              title="Send (Enter)"
            >
              <Send className="h-3.5 w-3.5" />
            </Button>
          )}
        </div>
        <div className="mt-1.5 flex items-center justify-between text-[10px] text-ink-muted">
          <span>Enter to send · Shift+Enter for newline</span>
          <span>Secrets scrubbed before cloud LLM calls</span>
        </div>
      </form>
    </aside>
  );
}
