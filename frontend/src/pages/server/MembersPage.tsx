import React, { useCallback, useEffect, useState } from "react";
import { Plus, Trash2, Users } from "lucide-react";
import type { PolicyMode, ServerMember, ServerMembersResponse } from "@sdk";
import { useToast } from "../../components/Toast";
import { ConfirmModal, TriStateControl } from "../../components/ui";
import { api, getErrorMessage } from "../../lib/api";
import { useServer } from "./ServerLayout";

export function MembersPage() {
  const { server } = useServer();
  const toast = useToast();
  const [data, setData] = useState<ServerMembersResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [uid, setUid] = useState("");
  const [busy, setBusy] = useState(false);
  const [removeTarget, setRemoveTarget] = useState<ServerMember | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const res = await api.members.list(server.id);
      setData(res);
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setLoading(false);
    }
  }, [server.id, toast]);

  useEffect(() => {
    void load();
  }, [load]);

  const addMember = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (!uid.trim()) return;
    setBusy(true);
    try {
      await api.members.add(server.id, uid.trim());
      setUid("");
      toast.push("Member added.", "ok");
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const setPerm = async (member: ServerMember, permission: string, mode: PolicyMode) => {
    try {
      await api.members.setPermission(server.id, member.user_id, permission, mode);
      setData((prev) =>
        prev
          ? {
              ...prev,
              members: prev.members.map((m) =>
                m.user_id === member.user_id
                  ? { ...m, permissions: { ...m.permissions, [permission]: mode } }
                  : m
              ),
            }
          : prev
      );
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    }
  };

  const removeMember = async () => {
    if (!removeTarget) return;
    setBusy(true);
    try {
      await api.members.remove(server.id, removeTarget.user_id);
      toast.push(`Removed ${removeTarget.username}.`, "ok");
      setRemoveTarget(null);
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
        <div className="cp-empty">Loading members...</div>
      </div>
    );
  }

  const perms = data?.permissions ?? [];
  const canWrite = Boolean(data?.can_write);

  return (
    <div className="cp-col" style={{ gap: 14 }}>
      {canWrite && (
        <div className="cp-panel">
          <div className="cp-panel-hd">
            <span className="cp-panel-title">
              <Users size={14} />
              <span>Grant Server Access</span>
            </span>
          </div>
          <form onSubmit={(ev) => void addMember(ev)} className="cp-panel-bd cp-row-wrap">
            <input
              className="cp-input mono"
              style={{ maxWidth: 320 }}
              list="ynx-member-uids"
              placeholder="User UID..."
              value={uid}
              onChange={(ev) => setUid(ev.target.value)}
              required
            />
            <datalist id="ynx-member-uids">
              {(data?.users ?? []).map((u) => (
                <option key={u.id} value={u.uid}>
                  {u.display_name} (@{u.username})
                </option>
              ))}
            </datalist>
            <button type="submit" className="cp-btn cp-btn-primary" disabled={busy}>
              <Plus size={13} />
              <span>Add member</span>
            </button>
          </form>
        </div>
      )}

      <div className="cp-panel">
        <div className="cp-panel-hd">
          <span className="cp-panel-title">Access Matrix</span>
        </div>

        <div className="cp-table-wrap">
          {!data || data.members.length === 0 ? (
            <div className="cp-empty">No additional members assigned.</div>
          ) : (
            <table className="cp-table">
              <thead>
                <tr>
                  <th>User</th>
                  {perms.map((p) => (
                    <th key={p}>{p}</th>
                  ))}
                  {canWrite && <th style={{ width: 60 }} />}
                </tr>
              </thead>
              <tbody>
                {data.members.map((m) => (
                  <tr key={m.user_id}>
                    <td>
                      <div style={{ fontWeight: 550 }}>{m.display_name || m.username}</div>
                      <div className="mono" style={{ fontSize: 11, color: "var(--txt-3)" }}>
                        @{m.username} · {m.uid}
                        {m.is_owner ? " · owner" : ""}
                      </div>
                    </td>
                    {perms.map((p) => (
                      <td key={p}>
                        {m.is_owner ? (
                          <span className="cp-badge cp-badge-ok">write</span>
                        ) : (
                          <TriStateControl
                            value={m.permissions[p] ?? "none"}
                            disabled={!canWrite}
                            onChange={(mode) => void setPerm(m, p, mode)}
                          />
                        )}
                      </td>
                    ))}
                    {canWrite && (
                      <td>
                        {!m.is_owner && (
                          <button
                            type="button"
                            className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                            onClick={() => setRemoveTarget(m)}
                            title="Revoke access"
                          >
                            <Trash2 size={13} style={{ color: "var(--err)" }} />
                          </button>
                        )}
                      </td>
                    )}
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      </div>

      <ConfirmModal
        open={removeTarget !== null}
        onClose={() => setRemoveTarget(null)}
        onConfirm={removeMember}
        title="Revoke member access"
        message={`Remove ${removeTarget?.username ?? ""} from this server?`}
        confirmLabel="Remove"
        busy={busy}
      />
    </div>
  );
}
