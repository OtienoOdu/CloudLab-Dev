import React from "react";
import { useNavigate } from "react-router-dom";
import {
  AlertTriangle,
  BookOpen,
  CheckCircle2,
  Copy,
  Flame,
  HelpCircle,
  Play,
  Terminal,
  Trophy,
  XCircle,
} from "lucide-react";
import { Button, Card, ScopeBadge, cn } from "@/components/ui/primitives";
import { CHALLENGES, LEARNING_LESSONS } from "@/data/catalog";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import { api, formatApiError } from "@/lib/tauri";
import type { LessonValidationResult } from "@/types/cloudlab";

export function LearningLabPage() {
  const navigate = useNavigate();
  const {
    droplets,
    learningProgress,
    openTerminalTab,
    refreshLearningProgress,
    pushToast,
  } = useCloudLabStore();

  const runningDroplets = droplets.filter((d) => d.status === "running");
  const [mode, setMode] = React.useState<"courses" | "challenges">("courses");
  const [selectedLessonId, setSelectedLessonId] = React.useState(LEARNING_LESSONS[0].id);
  const [selectedChallengeId, setSelectedChallengeId] = React.useState(CHALLENGES[0].id);
  const [targetDropletId, setTargetDropletId] = React.useState("");
  const [showHints, setShowHints] = React.useState(false);
  const [validating, setValidating] = React.useState(false);
  const [injecting, setInjecting] = React.useState(false);
  const [validationResult, setValidationResult] = React.useState<LessonValidationResult | null>(null);
  const [startedAt] = React.useState(() => Date.now());

  React.useEffect(() => {
    if (!targetDropletId && runningDroplets.length > 0) {
      setTargetDropletId(runningDroplets[0].id);
    }
  }, [runningDroplets, targetDropletId]);

  const completedIds = new Set(learningProgress.filter((p) => p.completed).map((p) => p.itemId));
  const courses = Array.from(new Set(LEARNING_LESSONS.map((l) => l.course)));
  const activeLesson =
    LEARNING_LESSONS.find((l) => l.id === selectedLessonId) ?? LEARNING_LESSONS[0];
  const activeChallenge =
    CHALLENGES.find((c) => c.id === selectedChallengeId) ?? CHALLENGES[0];

  const handleValidate = async (itemId: string, itemType: "lesson" | "challenge") => {
    if (!targetDropletId) {
      pushToast({
        title: "No running Droplet selected",
        description: "Start an Ubuntu Droplet first so CloudLab can inspect live guest state.",
        tone: "warning",
      });
      return;
    }
    setValidating(true);
    setValidationResult(null);
    try {
      const elapsedSecs = Math.round((Date.now() - startedAt) / 1000);
      const res = await api.validateLearningItem(targetDropletId, itemId, itemType, elapsedSecs);
      setValidationResult(res);
      await refreshLearningProgress();
      pushToast({
        title: res.passed ? "Live Ubuntu validation passed!" : "Some checks are not met yet",
        description: res.passed
          ? "Verified actual system state inside your Ubuntu VM."
          : "Inspect the failed checks and hints below.",
        tone: res.passed ? "success" : "warning",
      });
    } catch (err) {
      pushToast({ title: "Validation error", description: formatApiError(err), tone: "error" });
    } finally {
      setValidating(false);
    }
  };

  const handleInjectBroken = async () => {
    if (!targetDropletId) return;
    setInjecting(true);
    try {
      const msg = await api.injectBrokenServer(targetDropletId);
      pushToast({ title: "Broken Server faults injected", description: msg, tone: "warning" });
    } catch (err) {
      pushToast({ title: "Injection failed", description: formatApiError(err), tone: "error" });
    } finally {
      setInjecting(false);
    }
  };

  const openTargetTerminal = () => {
    const d = runningDroplets.find((x) => x.id === targetDropletId);
    if (d) {
      openTerminalTab(d);
      navigate("/terminal");
    }
  };

  return (
    <div className="mx-auto max-w-7xl space-y-5">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <div className="flex items-center gap-2.5">
            <h1 className="text-xl font-semibold tracking-tight text-ink">Learning Lab</h1>
            <ScopeBadge mode="real" />
          </div>
          <p className="mt-1 text-xs text-ink-secondary">
            Hands-on Ubuntu Server administration, Nginx, Docker, PostgreSQL, UFW, and Broken Server incident response—validated against real VM state.
          </p>
        </div>

        <div className="flex items-center gap-2">
          <select
            value={targetDropletId}
            onChange={(e) => setTargetDropletId(e.target.value)}
            className="h-8 rounded-md border border-border bg-surface px-3 font-mono text-xs text-ink"
          >
            {runningDroplets.length === 0 ? (
              <option value="">No running Ubuntu VM</option>
            ) : (
              runningDroplets.map((d) => (
                <option key={d.id} value={d.id}>
                  Lab Target: {d.name}
                </option>
              ))
            )}
          </select>
          <Button
            variant="secondary"
            size="sm"
            disabled={!targetDropletId}
            onClick={openTargetTerminal}
          >
            <Terminal className="h-3.5 w-3.5" />
            Open SSH Terminal
          </Button>
        </div>
      </div>

      {/* Mode Tabs */}
      <div className="flex items-center justify-between border-b border-border pb-2">
        <div className="flex gap-2">
          <button
            onClick={() => {
              setMode("courses");
              setValidationResult(null);
              setShowHints(false);
            }}
            className={cn(
              "inline-flex items-center gap-2 rounded-md px-3 py-1.5 text-xs font-medium",
              mode === "courses" ? "bg-brand-subtle text-brand" : "text-ink-secondary hover:text-ink"
            )}
          >
            <BookOpen className="h-3.5 w-3.5" />
            Structured Courses ({LEARNING_LESSONS.length})
          </button>
          <button
            onClick={() => {
              setMode("challenges");
              setValidationResult(null);
              setShowHints(false);
            }}
            className={cn(
              "inline-flex items-center gap-2 rounded-md px-3 py-1.5 text-xs font-medium",
              mode === "challenges"
                ? "bg-brand-subtle text-brand"
                : "text-ink-secondary hover:text-ink"
            )}
          >
            <Trophy className="h-3.5 w-3.5" />
            Challenges & Broken Server ({CHALLENGES.length})
          </button>
        </div>
        <div className="font-mono text-xs text-ink-muted">
          Completed: {completedIds.size} / {LEARNING_LESSONS.length + CHALLENGES.length}
        </div>
      </div>

      {mode === "courses" ? (
        <div className="grid grid-cols-1 gap-5 lg:grid-cols-12">
          {/* Curriculum Sidebar */}
          <Card className="p-3 lg:col-span-4 space-y-4">
            {courses.map((course) => (
              <div key={course}>
                <div className="px-2 pb-1 text-[10px] font-semibold uppercase tracking-wider text-ink-muted">
                  {course}
                </div>
                <div className="space-y-0.5">
                  {LEARNING_LESSONS.filter((l) => l.course === course).map((l) => (
                    <button
                      key={l.id}
                      onClick={() => {
                        setSelectedLessonId(l.id);
                        setValidationResult(null);
                        setShowHints(false);
                      }}
                      className={cn(
                        "flex w-full items-center justify-between rounded-md px-2.5 py-2 text-left text-xs transition-colors",
                        selectedLessonId === l.id
                          ? "bg-brand-subtle text-brand font-medium"
                          : "text-ink-secondary hover:bg-surface-elevated hover:text-ink"
                      )}
                    >
                      <span className="truncate">{l.title}</span>
                      {completedIds.has(l.id) && (
                        <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-status-ok" />
                      )}
                    </button>
                  ))}
                </div>
              </div>
            ))}
          </Card>

          {/* Active Lesson Workspace */}
          <Card className="p-6 lg:col-span-8 space-y-5">
            <div className="flex flex-wrap items-start justify-between gap-2">
              <div>
                <div className="flex items-center gap-2 text-[11px] text-ink-muted">
                  <span>{activeLesson.course}</span>
                  <span>·</span>
                  <span>{activeLesson.difficulty}</span>
                </div>
                <h2 className="mt-1 text-lg font-semibold text-ink">{activeLesson.title}</h2>
              </div>
              {completedIds.has(activeLesson.id) && (
                <span className="inline-flex items-center gap-1.5 rounded border border-border-strong bg-surface-elevated px-2.5 py-1 text-xs font-medium text-status-ok">
                  <CheckCircle2 className="h-3.5 w-3.5" />
                  Completed
                </span>
              )}
            </div>

            <div className="rounded-md border border-border bg-surface-elevated/40 p-3.5 text-xs">
              <div className="font-semibold text-ink">Learning Objective</div>
              <p className="mt-1 text-ink-secondary">{activeLesson.objective}</p>
            </div>

            <p className="text-xs leading-relaxed text-ink-secondary">{activeLesson.explanation}</p>

            <div>
              <h3 className="text-xs font-semibold uppercase tracking-wider text-ink">
                Interactive Tasks (Run Inside Your Ubuntu VM)
              </h3>
              <ol className="mt-2 list-decimal space-y-1.5 pl-4 text-xs text-ink-secondary">
                {activeLesson.steps.map((s, i) => (
                  <li key={i}>{s}</li>
                ))}
              </ol>
            </div>

            <div>
              <h3 className="text-xs font-semibold uppercase tracking-wider text-ink">
                Reference Commands
              </h3>
              <div className="mt-2 space-y-1.5">
                {activeLesson.commands.map((cmd, idx) => (
                  <div
                    key={idx}
                    className="flex items-center justify-between rounded-md border border-border bg-[#0c0c11] px-3 py-2 font-mono text-xs text-[#e4e4ee]"
                  >
                    <code className="overflow-x-auto">{cmd}</code>
                    <button
                      onClick={() => {
                        void navigator.clipboard.writeText(cmd);
                        pushToast({ title: "Copied command", tone: "info" });
                      }}
                      className="ml-3 shrink-0 text-slate-400 hover:text-white"
                      title="Copy command"
                    >
                      <Copy className="h-3.5 w-3.5" />
                    </button>
                  </div>
                ))}
              </div>
            </div>

            <div className="flex flex-wrap items-center gap-2.5 pt-2">
              <Button
                variant="primary"
                size="sm"
                loading={validating}
                disabled={!targetDropletId}
                onClick={() => void handleValidate(activeLesson.id, "lesson")}
              >
                <Play className="h-3.5 w-3.5" />
                Validate Live Ubuntu State
              </Button>
              <Button
                variant="ghost"
                size="sm"
                onClick={() => setShowHints((h) => !h)}
              >
                <HelpCircle className="h-3.5 w-3.5" />
                {showHints ? "Hide Hints" : "Show Hints"}
              </Button>
            </div>

            {showHints && (
              <div className="rounded-md border border-border-strong bg-surface-elevated p-3.5 text-xs text-status-warn space-y-1">
                {activeLesson.hints.map((h, i) => (
                  <p key={i}>• {h}</p>
                ))}
              </div>
            )}

            {validationResult && <ValidationBox result={validationResult} />}
          </Card>
        </div>
      ) : (
        <div className="grid grid-cols-1 gap-5 lg:grid-cols-12">
          <div className="space-y-3 lg:col-span-4">
            {CHALLENGES.map((c) => (
              <button
                key={c.id}
                onClick={() => {
                  setSelectedChallengeId(c.id);
                  setValidationResult(null);
                  setShowHints(false);
                }}
                className={cn(
                  "w-full rounded-lg border p-4 text-left transition-colors",
                  selectedChallengeId === c.id
                    ? "border-brand bg-brand-subtle"
                    : "border-border bg-surface hover:border-border-strong"
                )}
              >
                <div className="flex items-center justify-between">
                  <span className="text-xs font-semibold text-ink">{c.title}</span>
                  {completedIds.has(c.id) ? (
                    <CheckCircle2 className="h-4 w-4 text-status-ok" />
                  ) : (
                    <span className="font-mono text-[10px] text-ink-muted">{c.difficulty}</span>
                  )}
                </div>
                <p className="mt-1.5 text-[11px] leading-snug text-ink-secondary">{c.summary}</p>
              </button>
            ))}
          </div>

          <Card className="p-6 lg:col-span-8 space-y-5">
            <div>
              <div className="text-[11px] font-mono uppercase text-brand">
                {activeChallenge.difficulty} Challenge
              </div>
              <h2 className="mt-1 text-lg font-semibold text-ink">{activeChallenge.title}</h2>
              <p className="mt-1.5 text-xs leading-relaxed text-ink-secondary">
                {activeChallenge.summary}
              </p>
            </div>

            {activeChallenge.supportsFaultInjection && (
              <div className="flex flex-wrap items-center justify-between gap-3 rounded-md border border-destructive/40 bg-surface-elevated p-4">
                <div className="flex items-start gap-2.5 text-xs text-ink">
                  <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-status-danger" />
                  <div>
                    <div className="font-semibold text-status-danger">Real Fault Injection</div>
                    <p className="mt-0.5 text-[11px] text-ink-secondary">
                      Breaks Nginx config syntax, stops Nginx, blocks port 80 in UFW, and sets index.html to chmod 000 inside your selected Ubuntu VM. Take a Snapshot first if needed!
                    </p>
                  </div>
                </div>
                <Button
                  variant="danger"
                  size="sm"
                  loading={injecting}
                  disabled={!targetDropletId}
                  onClick={() => void handleInjectBroken()}
                >
                  <Flame className="h-3.5 w-3.5" />
                  Inject Broken Server Faults
                </Button>
              </div>
            )}

            <div>
              <h3 className="text-xs font-semibold uppercase tracking-wider text-ink">
                Objectives
              </h3>
              <ol className="mt-2 list-decimal space-y-1.5 pl-4 text-xs text-ink-secondary">
                {activeChallenge.objectives.map((o, i) => (
                  <li key={i}>{o}</li>
                ))}
              </ol>
            </div>

            <div className="flex flex-wrap items-center gap-2.5">
              <Button
                variant="primary"
                size="sm"
                loading={validating}
                disabled={!targetDropletId}
                onClick={() => void handleValidate(activeChallenge.id, "challenge")}
              >
                <Trophy className="h-3.5 w-3.5" />
                Verify Challenge in Ubuntu
              </Button>
              <Button variant="ghost" size="sm" onClick={() => setShowHints((h) => !h)}>
                <HelpCircle className="h-3.5 w-3.5" />
                {showHints ? "Hide Hints" : "Need a Hint?"}
              </Button>
            </div>

            {showHints && (
              <div className="rounded-md border border-border-strong bg-surface-elevated p-3.5 text-xs text-status-warn space-y-1">
                {activeChallenge.hints.map((h, i) => (
                  <p key={i}>• {h}</p>
                ))}
              </div>
            )}

            {validationResult && <ValidationBox result={validationResult} />}
          </Card>
        </div>
      )}
    </div>
  );
}

function ValidationBox({ result }: { result: LessonValidationResult }) {
  return (
    <div
      className={cn(
        "rounded-md border p-4 space-y-2 text-xs",
        result.passed
          ? "border-border-strong bg-surface-elevated"
          : "border-border-strong bg-surface-elevated"
      )}
    >
      <div className="font-semibold text-ink">
        {result.passed ? "All Ubuntu checks passed!" : "Validation Check Results"}
      </div>
      {result.checks.map((c, idx) => (
        <div key={idx} className="flex items-start gap-2">
          {c.passed ? (
            <CheckCircle2 className="mt-0.5 h-3.5 w-3.5 shrink-0 text-status-ok" />
          ) : (
            <XCircle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-status-danger" />
          )}
          <div>
            <div className="font-medium text-ink">{c.label}</div>
            <div className="font-mono text-[11px] text-ink-secondary">{c.detail}</div>
          </div>
        </div>
      ))}
    </div>
  );
}
