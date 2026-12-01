import React, { useCallback, useEffect, useState } from "react";
import { KeyRound, Plus, Trash2, Users } from "lucide-react";
import type { AdminRoleRecord, AdminUserRecord } from "@sdk";
import { useToast } from "../../components/Toast";
import { ConfirmModal, Modal } from "../../components/ui";
import { api, getErrorMessage } from "../../lib/api";
import { useAuth } from "../../lib/auth";
import { formatTime } from "../../lib/format";

export function AdminUsersPage() {
  const { session, hasWrite } = useAuth();
  const writable = hasWrite("users.manage");
  const toast = useToast();

  const [users, setUsers] = useState<AdminUserRecord[]>([]);
  const [roles, setRoles] = useState<AdminRoleRecord[]>([]);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);

  const [createOpen, setCreateOpen] = useState(false);
  const [uid, setUid] = useState("");
  const [nickname, setNickname] = useState("");
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [role, setRole] = useState("user");

  const [passTarget, setPassTarget] = useState<AdminUserRecord | null>(null);
  const [newPass, setNewPass] = useState("");
  const [deleteTarget, setDeleteTarget] = useState<AdminUserRecord | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const [uRes, rRes] = await Promise.all([
        api.admin.listUsers(),
        api.admin.listRoles().catch(() => null),
      ]);
      setUsers(uRes.users);
      if (rRes) setRoles(rRes.roles);
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setLoading(false);
    }
  }, [toast]);

  useEffect(() => {
    void load();
  }, [load]);

  const createUser = async (ev: React.FormEvent) => {
    ev.preventDefault();
    setBusy(true);
    try {
      await api.admin.createUser({
        uid: uid.trim(),
        nickname: nickname.trim(),
        username: username.trim(),
        password,
        role,
      });
      toast.push(`Created user @${username.trim()}.`, "ok");
      setCreateOpen(false);
      setUid("");
      setNickname("");
      setUsername("");
      setPassword("");
      setRole("user");
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const changeRole = async (u: AdminUserRecord, nextRole: string) => {
    try {
      await api.admin.setUserRole(u.id, nextRole);
      setUsers((prev) => prev.map((row) => (row.id === u.id ? { ...row, role: nextRole } : row)));
      toast.push(`Updated @${u.username} role to ${nextRole}.`, "ok");
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    }
  };

  const submitPassword = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (!passTarget || newPass.length < 8) return;
    setBusy(true);
    try {
      await api.admin.setUserPassword(passTarget.id, newPass);
      toast.push(`Password reset for @${passTarget.username}.`, "ok");
      setPassTarget(null);
      setNewPass("");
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
      await api.admin.deleteUser(deleteTarget.id);
      toast.push(`Deleted @${deleteTarget.username}.`, "ok");
      setDeleteTarget(null);
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const availableRoles = roles.length
    ? roles.map((r) => r.name)
    : ["user", "admin", "root"];

  return (
    <div className="cp-panel">
      <div className="cp-panel-hd">
        <span className="cp-panel-title">
          <Users size={14} />
          <span>Users</span>
          <span className="cp-badge nums">{users.length}</span>
        </span>
        {writable && (
          <button
            type="button"
            className="cp-btn cp-btn-sm cp-btn-primary"
            onClick={() => setCreateOpen(true)}
          >
            <Plus size={13} />
            <span>New user</span>
          </button>
        )}
      </div>

      <div className="cp-table-wrap">
        {loading ? (
          <div className="cp-empty">Loading users...</div>
        ) : (
          <table className="cp-table">
            <thead>
              <tr>
                <th>Username</th>
                <th>Nickname</th>
                <th>UID</th>
                <th>Role</th>
                <th>Created</th>
                {writable && <th style={{ width: 110 }}>Actions</th>}
              </tr>
            </thead>
            <tbody>
              {users.map((u) => {
                const isSelf = session?.user.id === u.id;
                const roleLocked =
                  !writable || isSelf || (u.role === "root" && !session?.user.is_root);
                return (
                  <tr key={u.id}>
                    <td className="mono" style={{ fontWeight: 550 }}>
                      @{u.username}
                    </td>
                    <td>{u.nickname || "—"}</td>
                    <td className="mono" style={{ fontSize: 12, color: "var(--txt-3)" }}>
                      {u.uid}
                    </td>
                    <td>
                      {roleLocked ? (
                        <span className="cp-badge">{u.role}</span>
                      ) : (
                        <select
                          className="cp-select"
                          style={{ width: 140, height: 26, padding: "2px 6px", fontSize: 12 }}
                          value={u.role}
                          onChange={(ev) => void changeRole(u, ev.target.value)}
                        >
                          {availableRoles
                            .filter((r) => r !== "root" || session?.user.is_root)
                            .map((r) => (
                              <option key={r} value={r}>
                                {r}
                              </option>
                            ))}
                        </select>
                      )}
                    </td>
                    <td className="nums" style={{ fontSize: 12, color: "var(--txt-2)" }}>
                      {formatTime(u.created_at)}
                    </td>
                    {writable && (
                      <td>
                        <div className="cp-row">
                          <button
                            type="button"
                            className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                            title="Reset password"
                            onClick={() => {
                              setPassTarget(u);
                              setNewPass("");
                            }}
                          >
                            <KeyRound size={13} />
                          </button>
                          {!isSelf && (
                            <button
                              type="button"
                              className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                              title="Delete user"
                              onClick={() => setDeleteTarget(u)}
                            >
                              <Trash2 size={13} style={{ color: "var(--err)" }} />
                            </button>
                          )}
                        </div>
                      </td>
                    )}
                  </tr>
                );
              })}
            </tbody>
          </table>
        )}
      </div>

      <Modal
        open={createOpen}
        onClose={() => setCreateOpen(false)}
        title="Create user"
        footer={
          <>
            <button type="button" className="cp-btn" onClick={() => setCreateOpen(false)}>
              Cancel
            </button>
            <button type="submit" form="usr-create" className="cp-btn cp-btn-primary" disabled={busy}>
              Create user
            </button>
          </>
        }
      >
        <form id="usr-create" onSubmit={(ev) => void createUser(ev)} className="cp-col">
          <div className="cp-grid-2">
            <div className="cp-field">
              <label className="cp-label">Username</label>
              <input
                className="cp-input mono"
                value={username}
                onChange={(ev) => setUsername(ev.target.value)}
                required
                autoFocus
              />
            </div>
            <div className="cp-field">
              <label className="cp-label">UID (optional)</label>
              <input
                className="cp-input mono"
                placeholder="Auto-generated if empty"
                value={uid}
                onChange={(ev) => setUid(ev.target.value)}
              />
            </div>
          </div>
          <div className="cp-grid-2">
            <div className="cp-field">
              <label className="cp-label">Nickname</label>
              <input
                className="cp-input"
                value={nickname}
                onChange={(ev) => setNickname(ev.target.value)}
              />
            </div>
            <div className="cp-field">
              <label className="cp-label">Role</label>
              <select
                className="cp-select"
                value={role}
                onChange={(ev) => setRole(ev.target.value)}
              >
                {availableRoles
                  .filter((r) => r !== "root" || session?.user.is_root)
                  .map((r) => (
                    <option key={r} value={r}>
                      {r}
                    </option>
                  ))}
              </select>
            </div>
          </div>
          <div className="cp-field">
            <label className="cp-label">Password (min 8 characters)</label>
            <input
              type="password"
              className="cp-input"
              minLength={8}
              value={password}
              onChange={(ev) => setPassword(ev.target.value)}
              required
            />
          </div>
        </form>
      </Modal>

      <Modal
        open={passTarget !== null}
        onClose={() => setPassTarget(null)}
        title={`Set password for @${passTarget?.username ?? ""}`}
        footer={
          <>
            <button type="button" className="cp-btn" onClick={() => setPassTarget(null)}>
              Cancel
            </button>
            <button type="submit" form="usr-pass" className="cp-btn cp-btn-primary" disabled={busy}>
              Update password
            </button>
          </>
        }
      >
        <form id="usr-pass" onSubmit={(ev) => void submitPassword(ev)} className="cp-field">
          <label className="cp-label">New password</label>
          <input
            type="password"
            className="cp-input"
            minLength={8}
            value={newPass}
            onChange={(ev) => setNewPass(ev.target.value)}
            required
            autoFocus
          />
        </form>
      </Modal>

      <ConfirmModal
        open={deleteTarget !== null}
        onClose={() => setDeleteTarget(null)}
        onConfirm={confirmDelete}
        title="Delete user"
        message={`Permanently delete @${deleteTarget?.username ?? ""}?`}
        confirmLabel="Delete"
        busy={busy}
      />
    </div>
  );
}
