import React, { useCallback, useEffect, useMemo, useState } from "react";
import { Link } from "react-router-dom";
import {
  LayoutGrid,
  List,
  Pencil,
  Play,
  Plus,
  RefreshCw,
  Search,
  Square,
  Terminal,
  Trash2,
} from "lucide-react";
import type { BatchStatItem, DashboardContainer } from "@sdk";
import { Shell } from "../components/Shell";
import { useToast } from "../components/Toast";
import { ConfirmModal, Modal, StatusBadge } from "../components/ui";
import { api, getErrorMessage } from "../lib/api";
import { useAuth } from "../lib/auth";
import { formatBytes } from "../lib/format";

export function DashboardPage() {
  const { session, hasWrite } = useAuth();
  const toast = useToast();
  const [containers, setContainers] = useState<DashboardContainer[]>([]);
  const [loading, setLoading] = useState(true);
  const [stats, setStats] = useState<Record<number, BatchStatItem>>({});
  const [search, setSearch] = useState("");
  const [stateFilter, setStateFilter] = useState<"all" | "running" | "stopped">("all");
  const [mineOnly, setMineOnly] = useState(false);
  const [view, setView] = useState<"grid" | "table">(() =>
    localStorage.getItem("ynx_dash_view") === "table" ? "table" : "grid"
  );
  const [busyId, setBusyId] = useState<number | null>(null);
  const [renameTarget, setRenameTarget] = useState<DashboardContainer | null>(null);
  const [renameValue, setRenameValue] = useState("");
  const [deleteTarget, setDeleteTarget] = useState<DashboardContainer | null>(null);

  const load = useCallback(async () => {
    try {
      const res = await api.servers.list();
      setContainers(res.containers);
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setLoading(false);
    }
  }, [toast]);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    let closed = false;
    let timer: number | undefined;
    let conn: ReturnType<typeof api.servers.connectStats> | null = null;

    const connect = () => {
      if (closed) return;
      conn = api.servers.connectStats({
        onStats: (items) => {
          setStats((prev) => {
            const next = { ...prev };
            for (const item of items) next[item.db_id] = item;
            return next;
          });
        },
        onClose: () => {
          if (!closed) {
            timer = window.setTimeout(connect, 3000);
          }
        },
      });
    };
    connect();
    return () => {
      closed = true;
      if (timer) window.clearTimeout(timer);
      conn?.close();
    };
  }, []);

  const setViewMode = (mode: "grid" | "table") => {
    setView(mode);
    localStorage.setItem("ynx_dash_view", mode);
  };

  const runningCount = useMemo(
    () => containers.filter((c) => c.state.toLowerCase() === "running").length,
    [containers]
  );

  const totalCpu = useMemo(
    () => Object.values(stats).reduce((acc, s) => acc + (Number.isFinite(s.cpu) ? s.cpu : 0), 0),
    [stats]
  );

  const totalRam = useMemo(
    () => Object.values(stats).reduce((acc, s) => acc + (Number.isFinite(s.ram) ? s.ram : 0), 0),
    [stats]
  );

  const filtered = useMemo(() => {
    const q = search.trim().toLowerCase();
    const myName = session?.user.username ?? "";
    return containers.filter((c) => {
      if (stateFilter === "running" && c.state.toLowerCase() !== "running") return false;
      if (stateFilter === "stopped" && c.state.toLowerCase() === "running") return false;
      if (mineOnly && c.owner !== myName) return false;
      if (q && !c.name.toLowerCase().includes(q) && !c.owner.toLowerCase().includes(q) && !String(c.db_id).includes(q)) {
        return false;
      }
      return true;
    });
  }, [containers, search, stateFilter, mineOnly, session]);

  const powerAction = async (c: DashboardContainer, action: "start" | "stop") => {
    setBusyId(c.db_id);
    try {
      const res = action === "start" ? await api.servers.start(c.db_id) : await api.servers.stop(c.db_id);
      setContainers((prev) =>
        prev.map((row) =>
          row.db_id === c.db_id ? { ...row, state: res.state, status: res.status } : row
        )
      );
      toast.push(`${c.name}: ${res.state}`, "ok");
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusyId(null);
    }
  };

  const submitRename = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (!renameTarget) return;
    const nextName = renameValue.trim();
    if (!nextName) return;
    setBusyId(renameTarget.db_id);
    try {
      await api.servers.rename(renameTarget.db_id, nextName);
      setContainers((prev) =>
        prev.map((row) => (row.db_id === renameTarget.db_id ? { ...row, name: nextName } : row))
      );
      toast.push(`Renamed to ${nextName}.`, "ok");
      setRenameTarget(null);
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusyId(null);
    }
  };

  const confirmDelete = async () => {
    if (!deleteTarget) return;
    setBusyId(deleteTarget.db_id);
    try {
      await api.servers.delete(deleteTarget.db_id);
      setContainers((prev) => prev.filter((row) => row.db_id !== deleteTarget.db_id));
      toast.push(`Deleted ${deleteTarget.name}.`, "ok");
      setDeleteTarget(null);
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusyId(null);
    }
  };

  const canCreate = Boolean(session?.user.is_admin || hasWrite("servers.create"));

  return (
    <Shell
      crumbs={[{ label: "Servers" }]}
      topbarActions={
        <>
          <button type="button" className="cp-btn cp-btn-sm" onClick={() => void load()}>
            <RefreshCw size={13} />
            <span>Refresh</span>
          </button>
          {canCreate && (
            <Link to="/servers/new" className="cp-btn cp-btn-sm cp-btn-primary">
              <Plus size={13} />
              <span>New Server</span>
            </Link>
          )}
        </>
      }
    >
      <div className="cp-page-hd">
        <div>
          <h1 className="cp-page-title">Servers</h1>
          <p className="cp-page-sub">Live Docker workloads assigned to your account.</p>
        </div>
      </div>

      <div className="cp-metrics" style={{ marginBottom: 14 }}>
        <div className="cp-metric">
          <span className="cp-metric-label">Total</span>
          <span className="cp-metric-value">{containers.length}</span>
          <span className="cp-metric-sub">managed containers</span>
        </div>
        <div className="cp-metric">
          <span className="cp-metric-label">Running</span>
          <span className="cp-metric-value" style={{ color: runningCount > 0 ? "var(--ok)" : undefined }}>
            {runningCount}
          </span>
          <span className="cp-metric-sub">{containers.length - runningCount} stopped</span>
        </div>
        <div className="cp-metric">
          <span className="cp-metric-label">Fleet CPU</span>
          <span className="cp-metric-value">{totalCpu.toFixed(1)}%</span>
          <span className="cp-metric-sub">live aggregate</span>
        </div>
        <div className="cp-metric">
          <span className="cp-metric-label">Fleet RAM</span>
          <span className="cp-metric-value">{formatBytes(totalRam)}</span>
          <span className="cp-metric-sub">active resident set</span>
        </div>
      </div>

      <div className="cp-panel" style={{ marginBottom: 14 }}>
        <div className="cp-panel-hd">
          <div className="cp-row-wrap" style={{ flex: 1 }}>
            <div style={{ position: "relative", minWidth: 220, flex: "1 1 220px", maxWidth: 340 }}>
              <Search
                size={13}
                style={{
                  position: "absolute",
                  left: 9,
                  top: "50%",
                  transform: "translateY(-50%)",
                  color: "var(--txt-3)",
                }}
              />
              <input
                className="cp-input"
                style={{ paddingLeft: 28, height: 30 }}
                placeholder="Filter by name, ID, or owner..."
                value={search}
                onChange={(ev) => setSearch(ev.target.value)}
              />
            </div>

            <div className="cp-seg">
              {(["all", "running", "stopped"] as const).map((st) => (
                <button
                  key={st}
                  type="button"
                  className={stateFilter === st ? "active-read" : ""}
                  onClick={() => setStateFilter(st)}
                >
                  {st}
                </button>
              ))}
            </div>

            {session?.user.is_admin && (
              <label className="cp-switch" style={{ fontSize: 12, color: "var(--txt-2)" }}>
                <input
                  type="checkbox"
                  checked={mineOnly}
                  onChange={(ev) => setMineOnly(ev.target.checked)}
                />
                <span>Mine only</span>
              </label>
            )}
          </div>

          <div className="cp-row">
            <button
              type="button"
              className={`cp-btn cp-btn-sm cp-btn-icon ${view === "grid" ? "cp-btn-primary" : ""}`}
              onClick={() => setViewMode("grid")}
              title="Card view"
            >
              <LayoutGrid size={14} />
            </button>
            <button
              type="button"
              className={`cp-btn cp-btn-sm cp-btn-icon ${view === "table" ? "cp-btn-primary" : ""}`}
              onClick={() => setViewMode("table")}
              title="Table view"
            >
              <List size={14} />
            </button>
          </div>
        </div>
      </div>

      {loading ? (
        <div className="cp-panel">
          <div className="cp-empty">Loading containers...</div>
        </div>
      ) : filtered.length === 0 ? (
        <div className="cp-panel">
          <div className="cp-empty">
            {containers.length === 0 ? "No servers deployed yet." : "No servers match this filter."}
          </div>
        </div>
      ) : view === "grid" ? (
        <div className="cp-server-grid">
          {filtered.map((c) => {
            const st = stats[c.db_id];
            const isRunning = c.state.toLowerCase() === "running";
            const busy = busyId === c.db_id;
            return (
              <div key={c.db_id} className="cp-server-card">
                <div className="cp-between" style={{ alignItems: "flex-start" }}>
                  <div style={{ minWidth: 0 }}>
                    <Link
                      to={`/servers/${c.db_id}`}
                      style={{
                        fontWeight: 600,
                        fontSize: 14,
                        display: "block",
                        overflow: "hidden",
                        textOverflow: "ellipsis",
                        whiteSpace: "nowrap",
                      }}
                    >
                      {c.name}
                    </Link>
                    <div className="mono" style={{ fontSize: 11, color: "var(--txt-3)", marginTop: 2 }}>
                      #{c.db_id} · @{c.owner}
                    </div>
                  </div>
                  <StatusBadge state={c.state} />
                </div>

                <div className="cp-server-stats-row">
                  <div className="cp-stat-cell">
                    <div className="cp-stat-cell-lbl">CPU</div>
                    <div className="cp-stat-cell-val">
                      {isRunning && st ? `${st.cpu.toFixed(1)}%` : "—"}
                    </div>
                  </div>
                  <div className="cp-stat-cell">
                    <div className="cp-stat-cell-lbl">RAM</div>
                    <div className="cp-stat-cell-val">
                      {isRunning && st
                        ? st.ram_limit > 0
                          ? `${formatBytes(st.ram)} / ${formatBytes(st.ram_limit)}`
                          : formatBytes(st.ram)
                        : "—"}
                    </div>
                  </div>
                </div>

                <div className="cp-between" style={{ borderTop: "1px solid var(--line-subtle)", paddingTop: 10 }}>
                  <div className="cp-row">
                    <Link to={`/servers/${c.db_id}`} className="cp-btn cp-btn-sm">
                      <Terminal size={13} />
                      <span>Console</span>
                    </Link>
                    {isRunning ? (
                      <button
                        type="button"
                        className="cp-btn cp-btn-sm cp-btn-warn"
                        disabled={busy}
                        onClick={() => void powerAction(c, "stop")}
                      >
                        <Square size={12} />
                        <span>Stop</span>
                      </button>
                    ) : (
                      <button
                        type="button"
                        className="cp-btn cp-btn-sm cp-btn-ok"
                        disabled={busy}
                        onClick={() => void powerAction(c, "start")}
                      >
                        <Play size={12} />
                        <span>Start</span>
                      </button>
                    )}
                  </div>
                  <div className="cp-row">
                    <button
                      type="button"
                      className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                      title="Rename"
                      onClick={() => {
                        setRenameTarget(c);
                        setRenameValue(c.name);
                      }}
                    >
                      <Pencil size={13} />
                    </button>
                    {session?.user.is_admin && (
                      <button
                        type="button"
                        className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                        title="Delete"
                        onClick={() => setDeleteTarget(c)}
                      >
                        <Trash2 size={13} style={{ color: "var(--err)" }} />
                      </button>
                    )}
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      ) : (
        <div className="cp-panel">
          <div className="cp-table-wrap">
            <table className="cp-table">
              <thead>
                <tr>
                  <th>ID</th>
                  <th>Name</th>
                  <th>Owner</th>
                  <th>State</th>
                  <th className="num">CPU</th>
                  <th className="num">RAM</th>
                  <th style={{ width: 220 }}>Actions</th>
                </tr>
              </thead>
              <tbody>
                {filtered.map((c) => {
                  const st = stats[c.db_id];
                  const isRunning = c.state.toLowerCase() === "running";
                  const busy = busyId === c.db_id;
                  return (
                    <tr key={c.db_id}>
                      <td className="mono" style={{ color: "var(--txt-3)" }}>
                        #{c.db_id}
                      </td>
                      <td>
                        <Link to={`/servers/${c.db_id}`} style={{ fontWeight: 600 }}>
                          {c.name}
                        </Link>
                      </td>
                      <td className="mono" style={{ fontSize: 12, color: "var(--txt-2)" }}>
                        @{c.owner}
                      </td>
                      <td>
                        <StatusBadge state={c.state} />
                      </td>
                      <td className="num">{isRunning && st ? `${st.cpu.toFixed(1)}%` : "—"}</td>
                      <td className="num">
                        {isRunning && st
                          ? st.ram_limit > 0
                            ? `${formatBytes(st.ram)} / ${formatBytes(st.ram_limit)}`
                            : formatBytes(st.ram)
                          : "—"}
                      </td>
                      <td>
                        <div className="cp-row">
                          <Link to={`/servers/${c.db_id}`} className="cp-btn cp-btn-sm">
                            Open
                          </Link>
                          <button
                            type="button"
                            className={`cp-btn cp-btn-sm ${isRunning ? "cp-btn-warn" : "cp-btn-ok"}`}
                            disabled={busy}
                            onClick={() => void powerAction(c, isRunning ? "stop" : "start")}
                          >
                            {isRunning ? "Stop" : "Start"}
                          </button>
                          <button
                            type="button"
                            className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                            onClick={() => {
                              setRenameTarget(c);
                              setRenameValue(c.name);
                            }}
                            title="Rename"
                          >
                            <Pencil size={13} />
                          </button>
                          {session?.user.is_admin && (
                            <button
                              type="button"
                              className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                              onClick={() => setDeleteTarget(c)}
                              title="Delete"
                            >
                              <Trash2 size={13} style={{ color: "var(--err)" }} />
                            </button>
                          )}
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        </div>
      )}

      <Modal
        open={Boolean(renameTarget)}
        onClose={() => setRenameTarget(null)}
        title={`Rename ${renameTarget?.name ?? ""}`}
        footer={
          <>
            <button type="button" className="cp-btn" onClick={() => setRenameTarget(null)}>
              Cancel
            </button>
            <button
              type="submit"
              form="dash-rename-form"
              className="cp-btn cp-btn-primary"
              disabled={busyId !== null}
            >
              Save
            </button>
          </>
        }
      >
        <form id="dash-rename-form" onSubmit={(ev) => void submitRename(ev)} className="cp-field">
          <label className="cp-label">Server name</label>
          <input
            className="cp-input"
            value={renameValue}
            onChange={(ev) => setRenameValue(ev.target.value)}
            autoFocus
            required
          />
        </form>
      </Modal>

      <ConfirmModal
        open={Boolean(deleteTarget)}
        onClose={() => setDeleteTarget(null)}
        onConfirm={confirmDelete}
        title="Delete server"
        message={
          <>
            Remove container <strong className="mono">{deleteTarget?.name}</strong> and its database
            record? This cannot be undone.
          </>
        }
        confirmLabel="Delete"
        busy={busyId !== null}
      />
    </Shell>
  );
}
