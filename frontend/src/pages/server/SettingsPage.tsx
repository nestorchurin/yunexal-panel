import React, { useCallback, useEffect, useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import { AlertTriangle, Plus, RotateCcw, Save, Sliders, Trash2 } from "lucide-react";
import type { EnvPermission } from "@sdk";
import { useToast } from "../../components/Toast";
import { ConfirmModal, Modal } from "../../components/ui";
import { api, getErrorMessage } from "../../lib/api";
import { useServer } from "./ServerLayout";

interface EnvRow {
  key: string;
  value: string;
}

function parseEnv(raw: string): EnvRow[] {
  return raw
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith("#"))
    .map((line) => {
      const idx = line.indexOf("=");
      if (idx === -1) return { key: line, value: "" };
      return { key: line.slice(0, idx), value: line.slice(idx + 1) };
    });
}

export function SettingsPage() {
  const { server, refresh, canWrite } = useServer();
  const navigate = useNavigate();
  const toast = useToast();
  const writable = canWrite("settings");

  const [envRows, setEnvRows] = useState<EnvRow[]>([]);
  const [envPerms, setEnvPerms] = useState<Record<string, EnvPermission>>({});
  const [loadingEnv, setLoadingEnv] = useState(true);
  const [serverName, setServerName] = useState(server.container.name);
  const [busy, setBusy] = useState(false);

  const [resetModal, setResetModal] = useState(false);
  const [resetPassword, setResetPassword] = useState("");
  const [deleteModal, setDeleteModal] = useState(false);

  const loadEnv = useCallback(async () => {
    setLoadingEnv(true);
    try {
      const res = await api.env.get(server.id);
      setEnvRows(parseEnv(res.env));
      setEnvPerms(res.permissions);
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setLoadingEnv(false);
    }
  }, [server.id, toast]);

  useEffect(() => {
    void loadEnv();
  }, [loadEnv]);

  useEffect(() => {
    setServerName(server.container.name);
  }, [server.container.name]);

  const saveEnv = async () => {
    setBusy(true);
    try {
      const serialized = envRows
        .filter((r) => r.key.trim())
        .map((r) => `${r.key.trim()}=${r.value}`)
        .join("\n");
      await api.env.update(server.id, serialized);
      toast.push("Environment updated and container recreated.", "ok");
      await refresh();
      void loadEnv();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const toggleEnvPerm = async (key: string, field: "user_editable" | "user_visible") => {
    const curr = envPerms[key] ?? { user_editable: true, user_visible: true };
    const nextEditable = field === "user_editable" ? !curr.user_editable : curr.user_editable;
    const nextVisible = field === "user_visible" ? !curr.user_visible : curr.user_visible;
    try {
      await api.env.setPermission(server.id, key, nextEditable, nextVisible);
      setEnvPerms((prev) => ({
        ...prev,
        [key]: { user_editable: nextEditable, user_visible: nextVisible },
      }));
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    }
  };

  const submitRename = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (!serverName.trim()) return;
    setBusy(true);
    try {
      await api.servers.rename(server.id, serverName.trim());
      toast.push("Server renamed.", "ok");
      await refresh();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const submitReset = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (!resetPassword) return;
    setBusy(true);
    try {
      await api.servers.factoryReset(server.id, resetPassword);
      toast.push("Factory reset completed.", "ok");
      setResetModal(false);
      setResetPassword("");
      await refresh();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const deleteServer = async () => {
    setBusy(true);
    try {
      await api.servers.delete(server.id);
      toast.push(`Deleted ${server.container.name}.`, "ok");
      navigate("/", { replace: true });
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
      setBusy(false);
    }
  };

  return (
    <div className="cp-col" style={{ gap: 14 }}>
      <div className="cp-panel">
        <div className="cp-panel-hd">
          <span className="cp-panel-title">
            <Sliders size={14} />
            <span>Environment Variables</span>
          </span>
          <div className="cp-row">
            {server.can_edit_keys && (
              <button
                type="button"
                className="cp-btn cp-btn-sm"
                onClick={() => setEnvRows((prev) => [...prev, { key: "", value: "" }])}
              >
                <Plus size={12} />
                <span>Add variable</span>
              </button>
            )}
            {writable && (
              <button
                type="button"
                className="cp-btn cp-btn-sm cp-btn-primary"
                disabled={busy}
                onClick={() => void saveEnv()}
              >
                <Save size={12} />
                <span>{busy ? "Applying..." : "Apply & Recreate"}</span>
              </button>
            )}
          </div>
        </div>

        <div className="cp-table-wrap">
          {loadingEnv ? (
            <div className="cp-empty">Loading environment...</div>
          ) : envRows.length === 0 ? (
            <div className="cp-empty">No environment variables configured.</div>
          ) : (
            <table className="cp-table">
              <thead>
                <tr>
                  <th style={{ width: "32%" }}>Key</th>
                  <th>Value</th>
                  {server.can_edit_keys && (
                    <>
                      <th style={{ width: 90 }}>Visible</th>
                      <th style={{ width: 90 }}>Editable</th>
                      <th style={{ width: 48 }} />
                    </>
                  )}
                </tr>
              </thead>
              <tbody>
                {envRows.map((row, idx) => {
                  const perm = envPerms[row.key] ?? { user_editable: true, user_visible: true };
                  const valueLocked = !writable || (!server.can_edit_keys && !perm.user_editable);
                  return (
                    <tr key={idx}>
                      <td>
                        <input
                          className="cp-input mono"
                          value={row.key}
                          disabled={!server.can_edit_keys}
                          onChange={(ev) =>
                            setEnvRows((prev) =>
                              prev.map((r, i) => (i === idx ? { ...r, key: ev.target.value } : r))
                            )
                          }
                        />
                      </td>
                      <td>
                        <input
                          className="cp-input mono"
                          value={row.value}
                          disabled={valueLocked}
                          onChange={(ev) =>
                            setEnvRows((prev) =>
                              prev.map((r, i) => (i === idx ? { ...r, value: ev.target.value } : r))
                            )
                          }
                        />
                      </td>
                      {server.can_edit_keys && (
                        <>
                          <td>
                            <label className="cp-switch">
                              <input
                                type="checkbox"
                                checked={perm.user_visible}
                                disabled={!row.key.trim()}
                                onChange={() => void toggleEnvPerm(row.key, "user_visible")}
                              />
                            </label>
                          </td>
                          <td>
                            <label className="cp-switch">
                              <input
                                type="checkbox"
                                checked={perm.user_editable}
                                disabled={!row.key.trim()}
                                onChange={() => void toggleEnvPerm(row.key, "user_editable")}
                              />
                            </label>
                          </td>
                          <td>
                            <button
                              type="button"
                              className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                              onClick={() => setEnvRows((prev) => prev.filter((_, i) => i !== idx))}
                            >
                              <Trash2 size={13} style={{ color: "var(--err)" }} />
                            </button>
                          </td>
                        </>
                      )}
                    </tr>
                  );
                })}
              </tbody>
            </table>
          )}
        </div>
      </div>

      <div className="cp-grid-2">
        <div className="cp-panel">
          <div className="cp-panel-hd">
            <span className="cp-panel-title">Identity</span>
            {server.is_admin && (
              <Link to={`/admin/servers/${server.id}/edit`} className="cp-btn cp-btn-sm">
                Admin edit
              </Link>
            )}
          </div>
          <form onSubmit={(ev) => void submitRename(ev)} className="cp-panel-bd cp-col">
            <div className="cp-field">
              <label className="cp-label">Server name</label>
              <input
                className="cp-input"
                value={serverName}
                disabled={!writable}
                onChange={(ev) => setServerName(ev.target.value)}
                required
              />
            </div>
            {writable && (
              <div>
                <button type="submit" className="cp-btn cp-btn-primary" disabled={busy}>
                  Rename
                </button>
              </div>
            )}
          </form>
        </div>

        <div className="cp-panel" style={{ borderColor: "var(--err-bdr)" }}>
          <div className="cp-panel-hd">
            <span className="cp-panel-title" style={{ color: "#f87171" }}>
              <AlertTriangle size={14} />
              <span>Danger Zone</span>
            </span>
          </div>
          <div className="cp-panel-bd cp-col">
            {writable && (
              <div className="cp-between">
                <div>
                  <div style={{ fontWeight: 550 }}>Factory Reset</div>
                  <div className="cp-hint">Wipes all data files and recreates container cleanly.</div>
                </div>
                <button
                  type="button"
                  className="cp-btn cp-btn-warn"
                  onClick={() => setResetModal(true)}
                >
                  <RotateCcw size={13} />
                  <span>Reset</span>
                </button>
              </div>
            )}

            {server.is_admin && (
              <div
                className="cp-between"
                style={{ paddingTop: 10, borderTop: "1px solid var(--line)" }}
              >
                <div>
                  <div style={{ fontWeight: 550 }}>Delete Server</div>
                  <div className="cp-hint">Removes container, bindings, and panel metadata.</div>
                </div>
                <button
                  type="button"
                  className="cp-btn cp-btn-danger"
                  onClick={() => setDeleteModal(true)}
                >
                  <Trash2 size={13} />
                  <span>Delete</span>
                </button>
              </div>
            )}
          </div>
        </div>
      </div>

      <Modal
        open={resetModal}
        onClose={() => setResetModal(false)}
        title="Confirm factory reset"
        footer={
          <>
            <button type="button" className="cp-btn" onClick={() => setResetModal(false)}>
              Cancel
            </button>
            <button
              type="submit"
              form="factory-reset-form"
              className="cp-btn cp-btn-danger"
              disabled={busy}
            >
              {busy ? "Resetting..." : "Wipe & Reset"}
            </button>
          </>
        }
      >
        <form id="factory-reset-form" onSubmit={(ev) => void submitReset(ev)} className="cp-col">
          <div className="cp-alert cp-alert-err">
            All files inside this server&apos;s storage directory will be permanently deleted. Enter
            your account password to confirm.
          </div>
          <div className="cp-field">
            <label className="cp-label">Account password</label>
            <input
              type="password"
              className="cp-input"
              value={resetPassword}
              onChange={(ev) => setResetPassword(ev.target.value)}
              autoFocus
              required
            />
          </div>
        </form>
      </Modal>

      <ConfirmModal
        open={deleteModal}
        onClose={() => setDeleteModal(false)}
        onConfirm={deleteServer}
        title="Delete server"
        message={
          <>
            Permanently remove container <strong className="mono">{server.container.name}</strong>?
          </>
        }
        confirmLabel="Delete server"
        busy={busy}
      />
    </div>
  );
}
