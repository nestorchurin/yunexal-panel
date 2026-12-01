import { useCallback, useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { Box, OctagonX, Pencil, Plus, RefreshCw, Terminal } from "lucide-react";
import type { AdminContainerRow } from "@sdk";
import { useToast } from "../../components/Toast";
import { ConfirmModal, StatusBadge } from "../../components/ui";
import { api, getErrorMessage } from "../../lib/api";
import { useAuth } from "../../lib/auth";

export function AdminContainersPage() {
  const { hasWrite } = useAuth();
  const toast = useToast();
  const [rows, setRows] = useState<AdminContainerRow[]>([]);
  const [loading, setLoading] = useState(true);
  const [stopAllOpen, setStopAllOpen] = useState(false);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const res = await api.admin.containers();
      setRows(res.containers);
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setLoading(false);
    }
  }, [toast]);

  useEffect(() => {
    void load();
  }, [load]);

  const stopAll = async () => {
    setBusy(true);
    try {
      await api.admin.stopAll();
      toast.push("Stopped all running containers.", "ok");
      setStopAllOpen(false);
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="cp-panel">
      <div className="cp-panel-hd">
        <span className="cp-panel-title">
          <Box size={14} />
          <span>All Containers</span>
          <span className="cp-badge nums">{rows.length}</span>
        </span>
        <div className="cp-row">
          <button type="button" className="cp-btn cp-btn-sm" onClick={() => void load()}>
            <RefreshCw size={12} />
            <span>Refresh</span>
          </button>
          <Link to="/servers/new" className="cp-btn cp-btn-sm cp-btn-primary">
            <Plus size={12} />
            <span>Deploy</span>
          </Link>
          {hasWrite("containers.manage") && (
            <button
              type="button"
              className="cp-btn cp-btn-sm cp-btn-danger"
              onClick={() => setStopAllOpen(true)}
            >
              <OctagonX size={13} />
              <span>Stop all</span>
            </button>
          )}
        </div>
      </div>

      <div className="cp-table-wrap">
        {loading ? (
          <div className="cp-empty">Loading container table...</div>
        ) : rows.length === 0 ? (
          <div className="cp-empty">No containers registered.</div>
        ) : (
          <table className="cp-table">
            <thead>
              <tr>
                <th>ID</th>
                <th>Name</th>
                <th>Owner</th>
                <th>State</th>
                <th className="num">CPU</th>
                <th className="num">RAM</th>
                <th style={{ width: 170 }}>Actions</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((c) => (
                <tr key={c.db_id}>
                  <td className="mono" style={{ color: "var(--txt-3)" }}>
                    #{c.db_id}
                  </td>
                  <td>
                    <div style={{ fontWeight: 550 }}>{c.name}</div>
                    <div className="mono" style={{ fontSize: 11, color: "var(--txt-3)" }}>
                      {c.short_id || "unbound"}
                    </div>
                  </td>
                  <td className="mono" style={{ fontSize: 12, color: "var(--txt-2)" }}>
                    @{c.owner}
                  </td>
                  <td>
                    <StatusBadge state={c.state} />
                  </td>
                  <td className="num">{c.cpu_usage}</td>
                  <td className="num">{c.ram_usage}</td>
                  <td>
                    <div className="cp-row">
                      <Link to={`/servers/${c.db_id}`} className="cp-btn cp-btn-sm">
                        <Terminal size={12} />
                        <span>Open</span>
                      </Link>
                      {hasWrite("containers.manage") && (
                        <Link
                          to={`/admin/servers/${c.db_id}/edit`}
                          className="cp-btn cp-btn-sm"
                          title="Edit resources & storage"
                        >
                          <Pencil size={12} />
                          <span>Edit</span>
                        </Link>
                      )}
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>

      <ConfirmModal
        open={stopAllOpen}
        onClose={() => setStopAllOpen(false)}
        onConfirm={stopAll}
        title="Stop all containers"
        message="Send graceful stop signals to every running managed container on this host?"
        confirmLabel="Stop all"
        busy={busy}
      />
    </div>
  );
}
