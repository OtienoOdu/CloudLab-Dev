import React from "react";
import { Terminal as XTerm } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { WebLinksAddon } from "@xterm/addon-web-links";
import "@xterm/xterm/css/xterm.css";
import { RefreshCw, Copy, Trash2 } from "lucide-react";
import { api, events, formatApiError, isTauriRuntime } from "@/lib/tauri";
import { Button } from "@/components/ui/primitives";
import { useCloudLabStore } from "@/stores/useCloudLabStore";

interface XTermSessionProps {
  sessionId: string;
  dropletId: string;
  dropletName: string;
  sshUser: string;
  sshPort: number;
  active: boolean;
}

export function XTermSession({
  sessionId,
  dropletId,
  dropletName,
  sshUser,
  sshPort,
  active,
}: XTermSessionProps) {
  const containerRef = React.useRef<HTMLDivElement | null>(null);
  const termRef = React.useRef<XTerm | null>(null);
  const fitRef = React.useRef<FitAddon | null>(null);
  const { settings, updateTerminalTabStatus, pushToast } = useCloudLabStore();
  const [connStatus, setConnStatus] = React.useState<"connecting" | "connected" | "disconnected" | "error">(
    "connecting"
  );
  const [statusDetail, setStatusDetail] = React.useState<string>("");

  const connect = React.useCallback(async () => {
    const term = termRef.current;
    const fit = fitRef.current;
    if (!term || !fit) return;

    fit.fit();
    const cols = Math.max(40, term.cols);
    const rows = Math.max(12, term.rows);

    setConnStatus("connecting");
    setStatusDetail(`Opening SSH session to ${sshUser}@127.0.0.1:${sshPort}...`);
    updateTerminalTabStatus(sessionId, "connecting");

    if (!isTauriRuntime()) {
      setConnStatus("error");
      const msg = "Interactive SSH requires the CloudLab Windows desktop application.";
      setStatusDetail(msg);
      term.writeln(`\r\n\x1b[33m[CloudLab]\x1b[0m ${msg}`);
      term.writeln(
        `\x1b[90mLaunch CloudLab natively to connect via real SSH to ${sshUser}@127.0.0.1:${sshPort}.\x1b[0m\r\n`
      );
      return;
    }

    try {
      await api.terminalOpen(sessionId, dropletId, cols, rows);
    } catch (err) {
      const msg = formatApiError(err);
      setConnStatus("error");
      setStatusDetail(msg);
      updateTerminalTabStatus(sessionId, "error", msg);
      term.writeln(`\r\n\x1b[31m[SSH Error]\x1b[0m ${msg}\r\n`);
    }
  }, [dropletId, sessionId, sshPort, sshUser, updateTerminalTabStatus]);

  React.useEffect(() => {
    const el = containerRef.current;
    if (!el) return;

    const term = new XTerm({
      cursorBlink: true,
      fontFamily: "'JetBrains Mono', 'Cascadia Code', Consolas, monospace",
      fontSize: settings?.terminalFontSize ?? 13,
      lineHeight: 1.25,
      scrollback: 5000,
      theme: {
        background: "#111111",
        foreground: "#f4f4f5",
        cursor: "#f4f4f5",
        selectionBackground: "rgba(255, 255, 255, 0.2)",
        black: "#18181b",
        red: "#ef4444",
        green: "#22c55e",
        yellow: "#eab308",
        blue: "#3b82f6",
        magenta: "#a855f7",
        cyan: "#06b6d4",
        white: "#f4f4f5",
      },
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.loadAddon(new WebLinksAddon());
    term.open(el);
    fit.fit();

    termRef.current = term;
    fitRef.current = fit;

    const dataSub = term.onData((data) => {
      if (isTauriRuntime()) {
        void api.terminalWrite(sessionId, data).catch(() => {});
      }
    });

    // Keyboard copy/paste support (Ctrl+Shift+C / Ctrl+Shift+V)
    term.attachCustomKeyEventHandler((ev) => {
      if (ev.ctrlKey && ev.shiftKey && ev.code === "KeyC" && ev.type === "keydown") {
        const sel = term.getSelection();
        if (sel) void navigator.clipboard.writeText(sel);
        return false;
      }
      if (ev.ctrlKey && ev.shiftKey && ev.code === "KeyV" && ev.type === "keydown") {
        void navigator.clipboard.readText().then((text) => {
          if (text && isTauriRuntime()) {
            void api.terminalWrite(sessionId, text);
          }
        });
        return false;
      }
      return true;
    });

    let unlistenOut: (() => void) | null = null;
    let unlistenStatus: (() => void) | null = null;

    void events
      .onTerminalOutput((ev) => {
        if (ev.sessionId === sessionId) {
          term.write(ev.data);
        }
      })
      .then((u) => {
        unlistenOut = u;
      });

    void events
      .onTerminalStatus((ev) => {
        if (ev.sessionId === sessionId) {
          setConnStatus(ev.status);
          setStatusDetail(ev.message ?? "");
          updateTerminalTabStatus(sessionId, ev.status, ev.message);
        }
      })
      .then((u) => {
        unlistenStatus = u;
      });

    const ro = new ResizeObserver(() => {
      if (!fitRef.current || !termRef.current) return;
      try {
        fitRef.current.fit();
        if (isTauriRuntime()) {
          void api
            .terminalResize(sessionId, termRef.current.cols, termRef.current.rows)
            .catch(() => {});
        }
      } catch {
        // ignore layout race
      }
    });
    ro.observe(el);

    void connect();

    return () => {
      ro.disconnect();
      dataSub.dispose();
      if (unlistenOut) unlistenOut();
      if (unlistenStatus) unlistenStatus();
      term.dispose();
      termRef.current = null;
      fitRef.current = null;
      if (isTauriRuntime()) {
        void api.terminalClose(sessionId).catch(() => {});
      }
    };
  }, [connect, sessionId, settings?.terminalFontSize, updateTerminalTabStatus]);

  React.useEffect(() => {
    if (active && fitRef.current && termRef.current) {
      setTimeout(() => {
        fitRef.current?.fit();
        termRef.current?.focus();
      }, 40);
    }
  }, [active]);

  const handleCopySelection = async () => {
    const sel = termRef.current?.getSelection();
    if (sel) {
      await navigator.clipboard.writeText(sel);
      pushToast({ title: "Copied terminal selection", tone: "info" });
    }
  };

  return (
    <div className={active ? "flex h-full flex-col" : "hidden"}>
      {/* Session Toolbar */}
      <div className="flex items-center justify-between border-b border-border bg-surface-elevated/60 px-3 py-1.5 text-[11px]">
        <div className="flex items-center gap-2 font-mono">
          <span
            className={
              connStatus === "connected"
                ? "h-2 w-2 rounded-full bg-emerald-400"
                : connStatus === "connecting"
                ? "h-2 w-2 animate-pulse rounded-full bg-amber-400"
                : "h-2 w-2 rounded-full bg-rose-400"
            }
          />
          <span className="text-ink">
            {sshUser}@{dropletName}
          </span>
          <span className="text-ink-muted">(127.0.0.1:{sshPort})</span>
          {statusDetail && <span className="truncate text-ink-secondary">· {statusDetail}</span>}
        </div>
        <div className="flex items-center gap-1">
          <Button variant="ghost" size="xs" onClick={handleCopySelection} title="Copy selection (Ctrl+Shift+C)">
            <Copy className="h-3 w-3" />
          </Button>
          <Button variant="ghost" size="xs" onClick={() => termRef.current?.clear()} title="Clear screen">
            <Trash2 className="h-3 w-3" />
          </Button>
          <Button variant="secondary" size="xs" onClick={() => void connect()}>
            <RefreshCw className="h-3 w-3" />
            Reconnect
          </Button>
        </div>
      </div>

      {/* Real xterm.js mount */}
      <div ref={containerRef} className="min-h-0 flex-1 bg-[#111111] p-2" />
    </div>
  );
}
