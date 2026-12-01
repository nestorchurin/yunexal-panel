import React, { createContext, useCallback, useContext, useEffect, useState } from "react";
import { NavLink, Outlet, useLocation, useParams } from "react-router-dom";
import {
  Archive,
  CalendarClock,
  FolderOpen,
  Network,
  Play,
  RotateCw,
  ScrollText,
  Settings,
  Skull,
  Square,
  Terminal,
  Users,
} from "lucide-react";
import type { PolicyMode, ServerDetailResponse } from "@sdk";
import { Shell } from "../../components/Shell";
import { useToast } from "../../components/Toast";
import { ConfirmModal, StatusBadge } from "../../components/ui";
import { api, getErrorMessage } from "../../lib/api";

interface ServerContextValue {
  server: ServerDetailResponse;
  refresh: () => Promise<void>;
  updateState: (state: string, status?: string) => void;
  canRead: (perm: string) => boolean;
  canWrite: (perm: string) => boolean;
}

const ServerContext = createContext<ServerContextValue | null>(null);

export function useServer() {
  const ctx = useContext(ServerContext);
  if (!ctx) throw new Error("useServer must be used within ServerLayout");
  return ctx;
}

function permRead(mode?: PolicyMode): boolean {
  return mode === "read" || mode === "write";
}

function permWrite(mode?: PolicyMode): boolean {
  return mode === "write";
}

const TAB_TITLES: Record<string, string> = {
  files: "Files",
  backups: "Backups",
  networking: "Networking",
  schedules: "Schedules",
  members: "Members",
  audit: "Audit Log",
  settings: "Settings",
};

export function ServerLayout() {
  const { id } = useParams();
  const serverId = Number(id);
  const location = useLocation();
  const toast = useToast();
  const [server, setServer] = useState<ServerDetailResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [powerBusy, setPowerBusy] = useState<string | null>(null);
  const [killConfirm, setKillConfirm] = useState(false);

  const load = useCallback(async () => {
    if (!Number.isFinite(serverId) || serverId <= 0) {
      setError("Invalid server ID.");
      setLoading(false);
      return;
    }
    try {
      const detail = await api.servers.get(serverId);
      setServer(detail);
      setError(null);
    } catch (err) {
      setError(getErrorMessage(err, "Failed to load server."));
    } finally {
      setLoading(false);
    }
  }, [serverId]);

  useEffect(() => {
    setLoading(true);
    void load();
  }, [load]);

  const updateState = useCallback((state: string, status?: string) => {
    setServer((prev) =>
      prev
        ? {
            ...prev,
            container: {
              ...prev.container,
              state,
              status: status ?? prev.container.status,
            },
          }
        : prev
    );
  }, []);

  const runPower = async (action: "start" | "stop" | "restart" | "kill") => {
    if (!server) return;
    setPowerBusy(action);
    try {
      const res =
        action === "start"
          ? await api.servers.start(server.id)
          : action === "stop"
          ? await api.servers.stop(server.id)
          : action === "restart"
          ? await api.servers.restart(server.id)
          : await api.servers.kill(server.id);
      updateState(res.state, res.status);
      toast.push(`${server.container.name}: ${res.state}`, "ok");
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setPowerBusy(null);
      setKillConfirm(false);
    }
  };

  if (loading) {
    return (
      <Shell crumbs={[{ label: "Servers", to: "/" }, { label: `#${id}` }]}>
        <div className="cp-panel">
          <div className="cp-empty">Loading container...</div>
        </div>
      </Shell>
    );
  }

  if (error || !server) {
    return (
      <Shell crumbs={[{ label: "Servers", to: "/" }, { label: `#${id}` }]}>
        <div className="cp-alert cp-alert-err">{error ?? "Server not found."}</div>
      </Shell>
    );
  }

  const perms = server.permissions;
  const canRead = (p: string) => server.is_admin || server.is_owner || permRead(perms[p]);
  const canWrite = (p: string) => server.is_admin || server.is_owner || permWrite(perms[p]);
  const canPower = canWrite("power");
  const isRunning = server.container.state.toLowerCase() === "running";

  const subPath = location.pathname.replace(`/servers/${server.id}`, "").replace(/^\/+/, "");
  const sectionKey = subPath.split("/")[0] || "";
  const sectionLabel = sectionKey ? TAB_TITLES[sectionKey] ?? sectionKey : "Console";

  const navItems: Array<{ to: string; end?: boolean; label: string; icon: React.ReactNode; show: boolean }> = [
    { to: `/servers/${server.id}`, end: true, label: "Console", icon: <Terminal />, show: canRead("console") },
    { to: `/servers/${server.id}/files`, label: "Files", icon: <FolderOpen />, show: canRead("files") },
    { to: `/servers/${server.id}/backups`, label: "Backups", icon: <Archive />, show: canRead("files") },
    { to: `/servers/${server.id}/networking`, label: "Networking", icon: <Network />, show: canRead("networking") },
    { to: `/servers/${server.id}/schedules`, label: "Schedules", icon: <CalendarClock />, show: canRead("schedules") },
    { to: `/servers/${server.id}/members`, label: "Members", icon: <Users />, show: canRead("members") },
    { to: `/servers/${server.id}/audit`, label: "Audit Log", icon: <ScrollText />, show: canRead("audit") },
    { to: `/servers/${server.id}/settings`, label: "Settings", icon: <Settings />, show: canRead("settings") },
  ];

  const railSection = (
    <div>
      <div className="cp-nav-group-title">
        #{server.id} · {server.container.name}
      </div>
      <nav className="cp-nav-list">
        {navItems
          .filter((i) => i.show)
          .map((item) => (
            <NavLink
              key={item.to}
              to={item.to}
              end={item.end}
              className={({ isActive }) => `cp-nav-item${isActive ? " active" : ""}`}
            >
              {item.icon}
              <span>{item.label}</span>
            </NavLink>
          ))}
      </nav>
    </div>
  );

  const topbarActions = (
    <div className="cp-row">
      <StatusBadge state={server.container.state} />
      {canPower && (
        <>
          <button
            type="button"
            className="cp-btn cp-btn-sm cp-btn-ok"
            disabled={powerBusy !== null || isRunning}
            onClick={() => void runPower("start")}
            title="Start"
          >
            <Play size={12} />
            <span>Start</span>
          </button>
          <button
            type="button"
            className="cp-btn cp-btn-sm"
            disabled={powerBusy !== null}
            onClick={() => void runPower("restart")}
            title="Restart"
          >
            <RotateCw size={12} />
            <span>Restart</span>
          </button>
          <button
            type="button"
            className="cp-btn cp-btn-sm cp-btn-warn"
            disabled={powerBusy !== null || !isRunning}
            onClick={() => void runPower("stop")}
            title="Stop"
          >
            <Square size={12} />
            <span>Stop</span>
          </button>
          <button
            type="button"
            className="cp-btn cp-btn-sm cp-btn-danger cp-btn-icon"
            disabled={powerBusy !== null || !isRunning}
            onClick={() => setKillConfirm(true)}
            title="Force kill (SIGKILL)"
          >
            <Skull size={13} />
          </button>
        </>
      )}
    </div>
  );

  return (
    <ServerContext.Provider value={{ server, refresh: load, updateState, canRead, canWrite }}>
      <Shell
        crumbs={[
          { label: "Servers", to: "/" },
          { label: server.container.name, to: `/servers/${server.id}` },
          { label: sectionLabel },
        ]}
        railSection={railSection}
        topbarActions={topbarActions}
      >
        <Outlet />
      </Shell>

      <ConfirmModal
        open={killConfirm}
        onClose={() => setKillConfirm(false)}
        onConfirm={() => runPower("kill")}
        title="Force kill container"
        message={
          <>
            Send <code>SIGKILL</code> to <strong>{server.container.name}</strong>? Unsaved process
            state may be lost.
          </>
        }
        confirmLabel="Kill process"
        busy={powerBusy === "kill"}
      />
    </ServerContext.Provider>
  );
}
