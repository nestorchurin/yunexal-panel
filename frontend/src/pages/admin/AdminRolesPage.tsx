import React, { useCallback, useEffect, useState } from "react";
import { Plus, Save, ShieldCheck, Trash2 } from "lucide-react";
import type { AdminRoleRecord, AdminRolesResponse, PolicyMode } from "@sdk";
import { useToast } from "../../components/Toast";
import { ConfirmModal, Modal, TriStateControl } from "../../components/ui";
import { api, getErrorMessage } from "../../lib/api";
import { useAuth } from "../../lib/auth";

export function AdminRolesPage() {
  const { hasWrite } = useAuth();
  const toast = useToast();
  const [data, setData] = useState<AdminRolesResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [selectedName, setSelectedName] = useState<string>("");
  const [policyDraft, setPolicyDraft] = useState<Record<string, PolicyMode>>({});
  const [colorDraft, setColorDraft] = useState("#3b82f6");
  const [busy, setBusy] = useState(false);

  const [createOpen, setCreateOpen] = useState(false);
  const [newName, setNewName] = useState("");
  const [newDesc, setNewDesc] = useState("");
  const [newColor, setNewColor] = useState("#3b82f6");
  const [deleteTarget, setDeleteTarget] = useState<AdminRoleRecord | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const res = await api.admin.listRoles();
      setData(res);
      setSelectedName((prev) => {
        if (prev && res.roles.some((r) => r.name === prev)) return prev;
        return res.roles[0]?.name ?? "";
      });
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setLoading(false);
    }
  }, [toast]);

  useEffect(() => {
    void load();
  }, [load]);

  const activeRole = data?.roles.find((r) => r.name === selectedName) ?? null;

  useEffect(() => {
    if (!activeRole) return;
    setPolicyDraft({ ...activeRole.policy });
    setColorDraft(activeRole.color || "#3b82f6");
  }, [activeRole]);

  const saveRole = async () => {
    if (!activeRole) return;
    setBusy(true);
    try {
      await api.admin.setRolePermissions(activeRole.name, policyDraft, colorDraft);
      toast.push(`Saved permissions for "${activeRole.name}".`, "ok");
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const createRole = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (!newName.trim()) return;
    setBusy(true);
    try {
      await api.admin.createRole(newName.trim().toLowerCase(), newDesc.trim(), newColor);
      toast.push(`Created role "${newName.trim()}".`, "ok");
      setSelectedName(newName.trim().toLowerCase());
      setCreateOpen(false);
      setNewName("");
      setNewDesc("");
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const confirmDelete = async () => {
    if (!deleteTarget) return;
    setBusy(true);
    try {
      await api.admin.deleteRole(deleteTarget.name);
      toast.push(`Deleted role "${deleteTarget.name}".`, "ok");
      setDeleteTarget(null);
      setSelectedName("");
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  if (loading) {
    return (
      <div className="cp-panel">
        <div className="cp-empty">Loading RBAC matrix...</div>
      </div>
    );
  }

  if (!data) return null;

  const canManage = hasWrite("roles.manage");
  const catalogByKey = new Map((data.permissions ?? []).map((c) => [c.key, c]));
  const lockedRole = !canManage || activeRole?.name === "root";

  return (
    <div style={{ display: "grid", gridTemplateColumns: "230px 1fr", gap: 14 }}>
      <div className="cp-panel" style={{ alignSelf: "start" }}>
        <div className="cp-panel-hd">
          <span className="cp-panel-title">
            <ShieldCheck size={14} />
            <span>Roles</span>
          </span>
          {canManage && (
            <button
              type="button"
              className="cp-btn cp-btn-sm cp-btn-primary cp-btn-icon"
              onClick={() => setCreateOpen(true)}
              title="Create role"
            >
              <Plus size={13} />
            </button>
          )}
        </div>
        <div style={{ padding: 6 }} className="cp-nav-list">
          {data.roles.map((r) => (
            <button
              key={r.name}
              type="button"
              className={`cp-nav-item${r.name === selectedName ? " active" : ""}`}
              style={{ justifyContent: "space-between" }}
              onClick={() => setSelectedName(r.name)}
            >
              <span className="cp-row" style={{ gap: 7 }}>
                <span
                  style={{
                    width: 8,
                    height: 8,
                    borderRadius: "50%",
                    background: r.color || "#64748b",
                  }}
                />
                <span className="mono">{r.name}</span>
              </span>
              <span className="nums" style={{ fontSize: 11, color: "var(--txt-3)" }}>
                {r.users_count}
              </span>
            </button>
          ))}
        </div>
      </div>

      {activeRole && (
        <div className="cp-panel">
          <div className="cp-panel-hd">
            <div className="cp-row">
              <span className="cp-panel-title mono">{activeRole.name}</span>
              {activeRole.is_system && <span className="cp-badge">system</span>}
              {activeRole.description && (
                <span style={{ fontSize: 12, color: "var(--txt-3)" }}>
                  {activeRole.description}
                </span>
              )}
            </div>
            <div className="cp-row">
              <input
                type="color"
                value={colorDraft}
                disabled={lockedRole}
                onChange={(ev) => setColorDraft(ev.target.value)}
                style={{
                  width: 28,
                  height: 26,
                  padding: 1,
                  background: "var(--bg-inset)",
                  border: "1px solid var(--line-strong)",
                  borderRadius: "var(--r-sm)",
                }}
              />
              {!activeRole.is_system && canManage && (
                <button
                  type="button"
                  className="cp-btn cp-btn-sm cp-btn-danger"
                  onClick={() => setDeleteTarget(activeRole)}
                >
                  <Trash2 size={12} />
                  <span>Delete</span>
                </button>
              )}
              {!lockedRole && (
                <button
                  type="button"
                  className="cp-btn cp-btn-sm cp-btn-primary"
                  disabled={busy}
                  onClick={() => void saveRole()}
                >
                  <Save size={12} />
                  <span>{busy ? "Saving..." : "Save role"}</span>
                </button>
              )}
            </div>
          </div>

          <div className="cp-panel-bd cp-col" style={{ gap: 16 }}>
            {activeRole.name === "root" && (
              <div className="cp-alert">
                The <code>root</code> role has immutable full write access across all control-plane
                and server capabilities.
              </div>
            )}

            {(data.permission_groups ?? []).map((grp) => (
              <div key={grp.name} className="cp-col" style={{ gap: 6 }}>
                <div className="cp-label">{grp.name}</div>
                <div className="cp-table-wrap" style={{ border: "1px solid var(--line)", borderRadius: "var(--r-sm)" }}>
                  <table className="cp-table">
                    <tbody>
                      {grp.permissions.map((permKey) => {
                        const info = catalogByKey.get(permKey);
                        const val: PolicyMode =
                          activeRole.name === "root" ? "write" : policyDraft[permKey] ?? "none";
                        return (
                          <tr key={permKey}>
                            <td>
                              <div style={{ fontWeight: 550 }}>{info?.label ?? permKey}</div>
                              <div className="mono" style={{ fontSize: 11, color: "var(--txt-3)" }}>
                                {permKey}
                                {info?.description ? ` — ${info.description}` : ""}
                              </div>
                            </td>
                            <td style={{ width: 170, textAlign: "right" }}>
                              <TriStateControl
                                value={val}
                                disabled={lockedRole}
                                onChange={(mode) =>
                                  setPolicyDraft((prev) => ({ ...prev, [permKey]: mode }))
                                }
                              />
                            </td>
                          </tr>
                        );
                      })}
                    </tbody>
                  </table>
                </div>
              </div>
            ))}
          </div>
        </div>
      )}

      <Modal
        open={createOpen}
        onClose={() => setCreateOpen(false)}
        title="Create custom role"
        footer={
          <>
            <button type="button" className="cp-btn" onClick={() => setCreateOpen(false)}>
              Cancel
            </button>
            <button type="submit" form="role-create" className="cp-btn cp-btn-primary" disabled={busy}>
              Create
            </button>
          </>
        }
      >
        <form id="role-create" onSubmit={(ev) => void createRole(ev)} className="cp-col">
          <div className="cp-field">
            <label className="cp-label">Role slug</label>
            <input
              className="cp-input mono"
              placeholder="operator"
              value={newName}
              onChange={(ev) => setNewName(ev.target.value)}
              required
              autoFocus
            />
          </div>
          <div className="cp-field">
            <label className="cp-label">Description</label>
            <input
              className="cp-input"
              placeholder="Read-only telemetry and restart access"
              value={newDesc}
              onChange={(ev) => setNewDesc(ev.target.value)}
            />
          </div>
          <div className="cp-field">
            <label className="cp-label">Badge color</label>
            <input
              type="color"
              value={newColor}
              onChange={(ev) => setNewColor(ev.target.value)}
              style={{ width: 48, height: 30, background: "var(--bg-inset)", border: "1px solid var(--line)" }}
            />
          </div>
        </form>
      </Modal>

      <ConfirmModal
        open={deleteTarget !== null}
        onClose={() => setDeleteTarget(null)}
        onConfirm={confirmDelete}
        title="Delete role"
        message={`Delete role "${deleteTarget?.name ?? ""}"? Assigned users will fall back to standard user access.`}
        confirmLabel="Delete"
        busy={busy}
      />
    </div>
  );
}
