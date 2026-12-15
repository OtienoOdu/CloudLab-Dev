import React from "react";
import {
  Check,
  Loader2,
  Play,
  Send,
  Settings2,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import { Button, cn } from "@/components/ui/primitives";
import { api, formatApiError, isTauriRuntime } from "@/lib/tauri";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import type { AiChatMessage, AiConfig, AiProposedAction } from "@/types/cloudlab";

interface ChatTurn {
  id: string;
  role: "user" | "assistant";
  content: string;
  actions?: AiProposedAction[];
}

const QUICK_PROMPTS = [
  "Create a 2 vCPU 4GB Ubuntu 24.04 droplet named app-staging",
  "Allow port 80 and 443 in UFW on my running droplet",
  "How do I expose my local Nginx app using Cloudflare Tunnel?",
];

export function AiChatPanel({
  open,
  onClose,
}: {
  open: boolean;
  onClose: () => void;
}) {
  const { refreshDroplets, refreshActivities, pushToast } = useCloudLabStore();
  const [turns, setTurns] = React.useState<ChatTurn[]>([
    {
      id: "welcome",
      role: "assistant",
      content:
        "I'm CloudLab AI. Ask me to create or manage Ubuntu Droplets, configure UFW rules, add port forwards, deploy projects, or troubleshoot Nginx and Cloudflare Tunnels.",
    },
  ]);
  const [input, setInput] = React.useState("");
  const [sending, setSending] = React.useState(false);
  const [showConfig, setShowConfig] = React.useState(false);
  const [aiConfig, setAiConfig] = React.useState<AiConfig>({
    provider: "gemini",
    model: "gemini-2.5-flash",
    endpoint: "",
    hasApiKey: false,
  });
  const [apiKeyInput, setApiKeyInput] = React.useState("");
  const [savingCfg, setSavingCfg] = React.useState(false);
  const [executedActionIds, setExecutedActionIds] = React.useState<Record<string, string>>({});
  const [runningActionId, setRunningActionId] = React.useState<string | null>(null);
  const bottomRef = React.useRef<HTMLDivElement | null>(null);

  React.useEffect(() => {
    if (!open || !isTauriRuntime()) return;
    void api
      .getAiConfig()
      .then(setAiConfig)
      .catch(() => {});
  }, [open]);

  React.useEffect(() => {
    bottomRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [turns, open]);

  if (!open) return null;

  const handleSaveConfig = async (e: React.FormEvent) => {
    e.preventDefault();
    setSavingCfg(true);
    try {
      const saved = await api.saveAiConfig(
        aiConfig.provider,
        aiConfig.model,
        aiConfig.endpoint,
        apiKeyInput.trim() ? apiKeyInput.trim() : null
      );
      setAiConfig(saved);
      setApiKeyInput("");
      setShowConfig(false);
      pushToast({ title: "Ask AI provider saved", tone: "success" });
    } catch (err) {
      pushToast({ title: "Could not save AI config", description: formatApiError(err), tone: "error" });
    } finally {
      setSavingCfg(false);
    }
  };

  const sendMessage = async (textOverride?: string) => {
    const prompt = (textOverride ?? input).trim();
    if (!prompt || sending) return;

    const userTurn: ChatTurn = {
      id: `u-${Date.now()}`,
      role: "user",
      content: prompt,
    };
    const nextTurns = [...turns, userTurn];
    setTurns(nextTurns);
    if (!textOverride) setInput("");
    setSending(true);

    try {
      const history: AiChatMessage[] = nextTurns
        .filter((t) => t.id !== "welcome")
        .slice(-12)
        .map((t) => ({ role: t.role, content: t.content }));

      const resp = await api.aiChat(history);
      setTurns((prev) => [
        ...prev,
        {
          id: `a-${Date.now()}`,
          role: "assistant",
          content: resp.reply,
          actions: resp.proposedActions,
        },
      ]);
    } catch (err) {
      const msg = formatApiError(err);
      setTurns((prev) => [
        ...prev,
        {
          id: `e-${Date.now()}`,
          role: "assistant",
          content: `Could not reach AI provider: ${msg}`,
        },
      ]);
      if (msg.toLowerCase().includes("api key")) {
        setShowConfig(true);
      }
    } finally {
      setSending(false);
    }
  };

  const handleExecuteAction = async (act: AiProposedAction) => {
    setRunningActionId(act.id);
    try {
      const result = await api.executeAiAction(act.tool, act.params);
      setExecutedActionIds((prev) => ({ ...prev, [act.id]: result }));
      pushToast({ title: "AI action executed", description: result, tone: "success" });
      await Promise.all([refreshDroplets(false), refreshActivities()]);
    } catch (err) {
      const msg = formatApiError(err);
      pushToast({ title: "Action failed", description: msg, tone: "error" });
    } finally {
      setRunningActionId(null);
    }
  };

  const handleProviderPreset = (provider: string) => {
    const defaults: Record<string, { model: string; endpoint: string }> = {
      gemini: { model: "gemini-2.5-flash", endpoint: "" },
      openai: { model: "gpt-4o-mini", endpoint: "" },
      anthropic: { model: "claude-3-5-sonnet-latest", endpoint: "" },
      ollama: { model: "llama3.1", endpoint: "http://127.0.0.1:11434" },
    };
    const d = defaults[provider] ?? defaults.gemini;
    setAiConfig({ ...aiConfig, provider, model: d.model, endpoint: d.endpoint });
  };

  return (
    <aside className="flex h-full w-[380px] shrink-0 flex-col border-l border-border bg-surface">
      {/* Header */}
      <div className="flex h-14 items-center justify-between border-b border-border px-4">
        <div className="flex items-center gap-2">
          <Sparkles className="h-4 w-4 text-ink" />
          <span className="text-xs font-semibold text-ink">Ask AI</span>
          <span className="font-mono text-[10px] text-ink-muted">
            {aiConfig.provider} · {aiConfig.model}
          </span>
        </div>
        <div className="flex items-center gap-1">
          <button
            onClick={() => setShowConfig((s) => !s)}
            className={cn(
              "rounded p-1.5 text-ink-secondary hover:bg-surface-elevated hover:text-ink",
              showConfig && "bg-surface-elevated text-ink"
            )}
            title="AI Provider Settings"
          >
            <Settings2 className="h-3.5 w-3.5" />
          </button>
          <button
            onClick={() =>
              setTurns([
                {
                  id: "welcome",
                  role: "assistant",
                  content: "Conversation cleared. How can I help with your Ubuntu VMs or deployments?",
                },
              ])
            }
            className="rounded p-1.5 text-ink-secondary hover:bg-surface-elevated hover:text-ink"
            title="Clear chat"
          >
            <Trash2 className="h-3.5 w-3.5" />
          </button>
          <button
            onClick={onClose}
            className="rounded p-1.5 text-ink-secondary hover:bg-surface-elevated hover:text-ink"
            title="Close Ask AI"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
      </div>

      {/* Inline Provider Config Drawer */}
      {showConfig && (
        <form
          onSubmit={handleSaveConfig}
          className="border-b border-border bg-surface-elevated p-3.5 space-y-2.5 text-xs"
        >
          <div className="font-semibold text-ink">AI Provider Configuration</div>
          <div className="grid grid-cols-2 gap-2">
            <div>
              <label className="block text-[11px] text-ink-muted">Provider</label>
              <select
                value={aiConfig.provider}
                onChange={(e) => handleProviderPreset(e.target.value)}
                className="mt-1 w-full rounded border border-border bg-canvas px-2 py-1 text-xs text-ink"
              >
                <option value="gemini">Google Gemini</option>
                <option value="openai">OpenAI</option>
                <option value="anthropic">Anthropic</option>
                <option value="ollama">Ollama (Local)</option>
              </select>
            </div>
            <div>
              <label className="block text-[11px] text-ink-muted">Model</label>
              <input
                value={aiConfig.model}
                onChange={(e) => setAiConfig({ ...aiConfig, model: e.target.value })}
                className="mt-1 w-full rounded border border-border bg-canvas px-2 py-1 font-mono text-xs text-ink"
              />
            </div>
          </div>

          {aiConfig.provider === "ollama" ? (
            <div>
              <label className="block text-[11px] text-ink-muted">Ollama Endpoint</label>
              <input
                value={aiConfig.endpoint}
                onChange={(e) => setAiConfig({ ...aiConfig, endpoint: e.target.value })}
                placeholder="http://127.0.0.1:11434"
                className="mt-1 w-full rounded border border-border bg-canvas px-2 py-1 font-mono text-xs text-ink"
              />
            </div>
          ) : (
            <div>
              <label className="block text-[11px] text-ink-muted">
                API Key {aiConfig.hasApiKey ? "(stored securely — enter to replace)" : "(required)"}
              </label>
              <input
                type="password"
                value={apiKeyInput}
                onChange={(e) => setApiKeyInput(e.target.value)}
                placeholder="Paste provider API key..."
                className="mt-1 w-full rounded border border-border bg-canvas px-2 py-1 font-mono text-xs text-ink"
              />
            </div>
          )}

          <div className="flex justify-end gap-2 pt-1">
            <Button variant="ghost" size="xs" type="button" onClick={() => setShowConfig(false)}>
              Cancel
            </Button>
            <Button variant="primary" size="xs" type="submit" loading={savingCfg}>
              Save Provider
            </Button>
          </div>
        </form>
      )}

      {/* Message Stream */}
      <div className="flex-1 overflow-y-auto p-4 space-y-3.5">
        {turns.map((turn) => (
          <div
            key={turn.id}
            className={cn(
              "flex flex-col gap-2",
              turn.role === "user" ? "items-end" : "items-start"
            )}
          >
            <div
              className={cn(
                "max-w-[92%] rounded-md px-3 py-2 text-xs leading-relaxed whitespace-pre-wrap",
                turn.role === "user"
                  ? "bg-brand text-white"
                  : "border border-border bg-surface-elevated text-ink"
              )}
            >
              {turn.content}
            </div>

            {turn.actions && turn.actions.length > 0 && (
              <div className="w-full space-y-2">
                {turn.actions.map((act) => {
                  const doneMsg = executedActionIds[act.id];
                  return (
                    <div
                      key={act.id}
                      className="rounded-md border border-border-strong bg-canvas p-3 text-xs"
                    >
                      <div className="flex items-start justify-between gap-2">
                        <div>
                          <div className="font-mono text-[10px] uppercase text-ink-muted">
                            {act.tool}
                          </div>
                          <div className="mt-0.5 font-medium text-ink">{act.summary}</div>
                        </div>
                      </div>
                      {doneMsg ? (
                        <div className="mt-2 flex items-center gap-1.5 text-[11px] text-emerald-500">
                          <Check className="h-3.5 w-3.5" />
                          <span>{doneMsg}</span>
                        </div>
                      ) : (
                        <div className="mt-2.5 flex justify-end">
                          <Button
                            variant={act.destructive ? "danger" : "primary"}
                            size="xs"
                            loading={runningActionId === act.id}
                            onClick={() => void handleExecuteAction(act)}
                          >
                            <Play className="h-3 w-3" />
                            {act.destructive ? "Confirm & Execute" : "Approve & Run"}
                          </Button>
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            )}
          </div>
        ))}

        {sending && (
          <div className="flex items-center gap-2 text-xs text-ink-muted">
            <Loader2 className="h-3.5 w-3.5 animate-spin" />
            Thinking...
          </div>
        )}

        {turns.length === 1 && (
          <div className="space-y-1.5 pt-2">
            <div className="text-[10px] font-medium uppercase tracking-wider text-ink-muted">
              Try asking
            </div>
            {QUICK_PROMPTS.map((q) => (
              <button
                key={q}
                onClick={() => void sendMessage(q)}
                className="block w-full rounded border border-border bg-canvas px-2.5 py-2 text-left text-[11px] text-ink-secondary hover:border-border-strong hover:text-ink"
              >
                {q}
              </button>
            ))}
          </div>
        )}
        <div ref={bottomRef} />
      </div>

      {/* Input Box */}
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void sendMessage();
        }}
        className="border-t border-border p-3"
      >
        <div className="flex gap-2">
          <input
            value={input}
            onChange={(e) => setInput(e.target.value)}
            placeholder="Ask AI or instruct CloudLab..."
            className="flex-1 rounded-md border border-border bg-canvas px-3 py-1.5 text-xs text-ink focus:border-border-strong focus:outline-none"
          />
          <Button variant="primary" size="sm" type="submit" disabled={sending || !input.trim()}>
            <Send className="h-3.5 w-3.5" />
          </Button>
        </div>
      </form>
    </aside>
  );
}
