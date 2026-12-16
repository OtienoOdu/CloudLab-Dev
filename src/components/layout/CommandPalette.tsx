import React from "react";
import { useNavigate } from "react-router-dom";
import {
  Activity,
  Camera,
  Download,
  FolderGit2,
  Globe,
  GraduationCap,
  HardDrive,
  HelpCircle,
  LayoutDashboard,
  Moon,
  Network,
  Plus,
  RefreshCw,
  Rocket,
  Server,
  Settings,
  Shield,
  Sparkles,
  Sun,
  Terminal as TerminalIcon,
} from "lucide-react";
import {
  CommandDialog,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
  CommandSeparator,
  CommandShortcut,
} from "@/components/ui/command";
import { useCloudLabStore } from "@/stores/useCloudLabStore";

interface CommandPaletteProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onSyncVms: () => void;
  onToggleAi: () => void;
  onCheckUpdates: () => void;
  isDark: boolean;
  onToggleTheme: () => void;
}

export function CommandPalette({
  open,
  onOpenChange,
  onSyncVms,
  onToggleAi,
  onCheckUpdates,
  isDark,
  onToggleTheme,
}: CommandPaletteProps) {
  const navigate = useNavigate();
  const { droplets, openTerminalTab } = useCloudLabStore();

  const run = (fn: () => void) => {
    onOpenChange(false);
    fn();
  };

  return (
    <CommandDialog open={open} onOpenChange={onOpenChange}>
      <CommandInput placeholder="Type a command, Droplet name, or page to jump to..." />
      <CommandList>
        <CommandEmpty>No matching commands or resources found.</CommandEmpty>

        <CommandGroup heading="Quick Actions">
          <CommandItem onSelect={() => run(() => navigate("/droplets/new"))}>
            <Plus className="h-3.5 w-3.5 text-brand-text" />
            <span>Create New Ubuntu Droplet</span>
            <CommandShortcut>New VM</CommandShortcut>
          </CommandItem>
          <CommandItem onSelect={() => run(onToggleAi)}>
            <Sparkles className="h-3.5 w-3.5 text-brand-text" />
            <span>Toggle Ask AI Infrastructure Assistant</span>
            <CommandShortcut>Ctrl+Shift+A</CommandShortcut>
          </CommandItem>
          <CommandItem onSelect={() => run(onSyncVms)}>
            <RefreshCw className="h-3.5 w-3.5 text-ink-muted" />
            <span>Sync VirtualBox VM States</span>
          </CommandItem>
          <CommandItem onSelect={() => run(onCheckUpdates)}>
            <Download className="h-3.5 w-3.5 text-ink-muted" />
            <span>Check for CloudLab OTA Updates</span>
          </CommandItem>
          <CommandItem onSelect={() => run(onToggleTheme)}>
            {isDark ? (
              <Sun className="h-3.5 w-3.5 text-ink-muted" />
            ) : (
              <Moon className="h-3.5 w-3.5 text-ink-muted" />
            )}
            <span>Switch to {isDark ? "Light" : "Dark"} Theme</span>
          </CommandItem>
        </CommandGroup>

        {droplets.length > 0 && (
          <>
            <CommandSeparator />
            <CommandGroup heading="Local Ubuntu Droplets">
              {droplets.map((d) => (
                <React.Fragment key={d.id}>
                  <CommandItem onSelect={() => run(() => navigate(`/droplets/${d.id}`))}>
                    <Server className="h-3.5 w-3.5 text-ink-muted" />
                    <span className="font-mono text-ink">{d.name}</span>
                    <span className="text-[11px] text-ink-muted">
                      {d.vcpus} vCPU · {(d.ramMb / 1024).toFixed(0)} GB · {d.status}
                    </span>
                    <CommandShortcut>Inspect</CommandShortcut>
                  </CommandItem>
                  {d.status === "running" && (
                    <CommandItem
                      value={`ssh terminal ${d.name}`}
                      onSelect={() =>
                        run(() => {
                          openTerminalTab(d);
                          navigate("/terminal");
                        })
                      }
                    >
                      <TerminalIcon className="h-3.5 w-3.5 text-status-ok" />
                      <span>
                        SSH Terminal → <span className="font-mono text-ink">{d.name}</span>
                      </span>
                      <CommandShortcut>:{d.sshPort}</CommandShortcut>
                    </CommandItem>
                  )}
                </React.Fragment>
              ))}
            </CommandGroup>
          </>
        )}

        <CommandSeparator />

        <CommandGroup heading="Navigation">
          {[
            { label: "Overview Dashboard", to: "/", icon: LayoutDashboard },
            { label: "Droplets", to: "/droplets", icon: Server },
            { label: "Projects (Full-Stack Import & Deploy)", to: "/projects", icon: FolderGit2 },
            { label: "Domains, Multi-Registrar DNS & Tunnels", to: "/domains", icon: Globe },
            { label: "Deployments", to: "/deployments", icon: Rocket },
            { label: "SSH Terminal", to: "/terminal", icon: TerminalIcon },
            { label: "Networking", to: "/networking", icon: Network },
            { label: "Snapshots", to: "/snapshots", icon: Camera },
            { label: "Firewalls (UFW & Cloud)", to: "/firewalls", icon: Shield },
            { label: "Volumes", to: "/volumes", icon: HardDrive },
            { label: "Learning Lab & Challenges", to: "/learning", icon: GraduationCap },
            { label: "Activity Timeline", to: "/activity", icon: Activity },
            { label: "Help, MCP Server & CLI", to: "/help", icon: HelpCircle },
            { label: "Settings & OTA Updates", to: "/settings", icon: Settings },
          ].map((item) => {
            const Icon = item.icon;
            return (
              <CommandItem key={item.to} onSelect={() => run(() => navigate(item.to))}>
                <Icon className="h-3.5 w-3.5 text-ink-muted" />
                <span>{item.label}</span>
              </CommandItem>
            );
          })}
        </CommandGroup>
      </CommandList>
    </CommandDialog>
  );
}
