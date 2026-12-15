import React, { Suspense, lazy } from "react";
import { BrowserRouter, Navigate, Route, Routes, useNavigate } from "react-router-dom";
import { AppShell } from "@/components/layout/AppShell";
import { ToastContainer } from "@/components/ui/primitives";
import { useCloudLabStore } from "@/stores/useCloudLabStore";
import { events } from "@/lib/tauri";

const OverviewPage = lazy(() => import("@/pages/OverviewPage").then((m) => ({ default: m.OverviewPage })));
const DropletsPage = lazy(() => import("@/pages/DropletsPage").then((m) => ({ default: m.DropletsPage })));
const CreateDropletPage = lazy(() => import("@/pages/CreateDropletPage").then((m) => ({ default: m.CreateDropletPage })));
const DropletDetailPage = lazy(() => import("@/pages/DropletDetailPage").then((m) => ({ default: m.DropletDetailPage })));
const TerminalPage = lazy(() => import("@/pages/TerminalPage").then((m) => ({ default: m.TerminalPage })));
const DeploymentsPage = lazy(() => import("@/pages/DeploymentsPage").then((m) => ({ default: m.DeploymentsPage })));
const ProjectsPage = lazy(() => import("@/pages/ProjectsPage").then((m) => ({ default: m.ProjectsPage })));
const ProjectDetailPage = lazy(() => import("@/pages/ProjectDetailPage").then((m) => ({ default: m.ProjectDetailPage })));
const DomainsPage = lazy(() => import("@/pages/DomainsPage").then((m) => ({ default: m.DomainsPage })));
const SnapshotsPage = lazy(() => import("@/pages/SnapshotsPage").then((m) => ({ default: m.SnapshotsPage })));
const NetworkingPage = lazy(() => import("@/pages/NetworkingPage").then((m) => ({ default: m.NetworkingPage })));
const VolumesPage = lazy(() => import("@/pages/VolumesPage").then((m) => ({ default: m.VolumesPage })));
const FirewallsPage = lazy(() => import("@/pages/FirewallsPage").then((m) => ({ default: m.FirewallsPage })));
const LearningLabPage = lazy(() => import("@/pages/LearningLabPage").then((m) => ({ default: m.LearningLabPage })));
const ActivityPage = lazy(() => import("@/pages/ActivityPage").then((m) => ({ default: m.ActivityPage })));
const HelpPage = lazy(() => import("@/pages/HelpPage").then((m) => ({ default: m.HelpPage })));
const SettingsPage = lazy(() => import("@/pages/SettingsPage").then((m) => ({ default: m.SettingsPage })));
const OnboardingWizard = lazy(() => import("@/pages/OnboardingWizard").then((m) => ({ default: m.OnboardingWizard })));

class AppErrorBoundary extends React.Component<
  { children: React.ReactNode },
  { error: Error | null }
> {
  constructor(props: { children: React.ReactNode }) {
    super(props);
    this.state = { error: null };
  }

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  render() {
    if (this.state.error) {
      return (
        <div className="flex h-screen w-screen items-center justify-center bg-canvas p-6 text-ink">
          <div className="max-w-md space-y-3 rounded-lg border border-border bg-surface p-6 text-xs">
            <h1 className="text-sm font-semibold text-ink">Something went wrong in this view</h1>
            <p className="font-mono text-[11px] text-ink-secondary">
              {this.state.error.message}
            </p>
            <button
              onClick={() => {
                this.setState({ error: null });
                window.location.href = "/";
              }}
              className="rounded-md bg-brand px-3 py-1.5 font-medium text-white hover:opacity-90"
            >
              Return to Overview
            </button>
          </div>
        </div>
      );
    }
    return this.props.children;
  }
}

function PageLoader() {
  return (
    <div className="flex h-64 items-center justify-center text-xs text-ink-muted">
      Loading view...
    </div>
  );
}

function AppBootstrap() {
  const navigate = useNavigate();
  const {
    initialized,
    desktopReady,
    settings,
    bootstrap,
    handleDropletStatusEvent,
    appendProvisionLog,
    appendDeploymentLog,
    setImageProgress,
  } = useCloudLabStore();

  React.useEffect(() => {
    void bootstrap();
  }, [bootstrap]);

  React.useEffect(() => {
    if (initialized && desktopReady && settings && !settings.onboardingCompleted) {
      navigate("/onboarding", { replace: true });
    }
  }, [initialized, desktopReady, settings, navigate]);

  React.useEffect(() => {
    let unsubs: (() => void)[] = [];
    void Promise.all([
      events.onDropletStatus((ev) =>
        handleDropletStatusEvent(ev.dropletId, ev.status, ev.message)
      ),
      events.onProvisionLog((ev) => appendProvisionLog(ev)),
      events.onDeploymentLog((ev) => appendDeploymentLog(ev)),
      events.onImageDownloadProgress((ev) => setImageProgress(ev)),
    ]).then((list) => {
      unsubs = list;
    });
    return () => {
      unsubs.forEach((u) => u());
    };
  }, [handleDropletStatusEvent, appendProvisionLog, appendDeploymentLog, setImageProgress]);

  return (
    <>
      <Suspense fallback={<PageLoader />}>
        <Routes>
          <Route path="/onboarding" element={<OnboardingWizard />} />
          <Route element={<AppShell />}>
            <Route path="/" element={<OverviewPage />} />
            <Route path="/droplets" element={<DropletsPage />} />
            <Route path="/droplets/new" element={<CreateDropletPage />} />
            <Route path="/droplets/:id" element={<DropletDetailPage />} />
            <Route path="/networking" element={<NetworkingPage />} />
            <Route path="/volumes" element={<VolumesPage />} />
            <Route path="/snapshots" element={<SnapshotsPage />} />
            <Route path="/firewalls" element={<FirewallsPage />} />
            <Route path="/deployments" element={<DeploymentsPage />} />
            <Route path="/projects" element={<ProjectsPage />} />
            <Route path="/projects/:id" element={<ProjectDetailPage />} />
            <Route path="/domains" element={<DomainsPage />} />
            <Route path="/learning" element={<LearningLabPage />} />
            <Route path="/terminal" element={<TerminalPage />} />
            <Route path="/activity" element={<ActivityPage />} />
            <Route path="/help" element={<HelpPage />} />
            <Route path="/settings" element={<SettingsPage />} />
            <Route path="*" element={<Navigate to="/" replace />} />
          </Route>
        </Routes>
      </Suspense>
      <ToastContainer />
    </>
  );
}

export default function App() {
  return (
    <AppErrorBoundary>
      <BrowserRouter>
        <AppBootstrap />
      </BrowserRouter>
    </AppErrorBoundary>
  );
}
