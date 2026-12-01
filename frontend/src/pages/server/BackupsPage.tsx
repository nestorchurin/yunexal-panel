import React, { useCallback, useEffect, useState } from "react";
import { Archive, Download, Plus, RotateCcw, Trash2 } from "lucide-react";
import type { BackupEntry } from "@sdk";
import { useToast } from "../../components/Toast";
import { ConfirmModal, Modal } from "../../components/ui";
import { api, getErrorMessage } from "../../lib/api";
import { formatBytes, formatTime } from "../../lib/format";
import { useServer } from "./ServerLayout";

export function BackupsPage() {
  const { server, canWrite } = useServer();
  const toast = useToast();
  const writable = canWrite("files");

  const [backups, setBackups] = useState<BackupEntry[]>([]);
  const [maxBackups, setMaxBackups] = useState(server.max_backups);
  const [loading, setLoading] = useState(true);
  const [createOpen, setCreateOpen] = useState(false);
  const [prefix, setPrefix] = useState("backup");
  const [restoreOpen, setRestoreOpen] = useState(false);
  const [restoreFile, setRestoreFile] = useState<File | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<BackupEntry | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const res = await api.backups.list(server.id);
      setBackups(res.backups);
      setMaxBackups(res.max_backups);
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setLoading(false);
    }
  }, [server.id, toast]);

  useEffect(() => {
    void load();
  }, [load]);

  const createBackup = async (ev: React.FormEvent) => {
    ev.preventDefault();
    setBusy(true);
    try {
      await api.backups.create(server.id, prefix.trim() || "backup");
      toast.push("Backup created.", "ok");
      setCreateOpen(false);
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const restoreBackup = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (!restoreFile) return;
    setBusy(true);
    try {
      await api.backups.restore(server.id, restoreFile);
      toast.push("Archive restored to container storage.", "ok");
      setRestoreOpen(false);
      setRestoreFile(null);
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
      await api.backups.delete(server.id, deleteTarget.name);
      toast.push(`Deleted ${deleteTarget.name}.`, "ok");
      setDeleteTarget(null);
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const atLimit = maxBackups > 0 && backups.length >= maxBackups;

  return (
    <div className="cp-col" style={{ gap: 14 }}>
      <div className="cp-panel">
        <div className="cp-panel-hd">
          <span className="cp-panel-title">
            <Archive size={14} />
            <span>Backups</span>
            <span className="cp-badge nums">
              {backups.length} / {maxBackups > 0 ? maxBackups : "∞"}
            </span>
          </span>
          {writable && (
            <div className="cp-row">
              <button type="button" className="cp-btn cp-btn-sm" onClick={() => setRestoreOpen(true)}>
                <RotateCcw size={13} />
                <span>Restore .tar.gz</span>
              </button>
              <button
                type="button"
                className="cp-btn cp-btn-sm cp-btn-primary"
                disabled={atLimit}
                onClick={() => setCreateOpen(true)}
              >
                <Plus size={13} />
                <span>Create backup</span>
              </button>
            </div>
          )}
        </div>

        <div className="cp-table-wrap">
          {loading ? (
            <div className="cp-empty">Loading backups...</div>
          ) : backups.length === 0 ? (
            <div className="cp-empty">No backups recorded for this container.</div>
          ) : (
            <table className="cp-table">
              <thead>
                <tr>
                  <th>Archive</th>
                  <th className="num">Size</th>
                  <th>Created</th>
                  <th style={{ width: 120 }}>Actions</th>
                </tr>
              </thead>
              <tbody>
                {backups.map((b) => (
                  <tr key={b.name}>
                    <td className="mono">{b.name}</td>
                    <td className="num">{formatBytes(b.size_bytes)}</td>
                    <td className="nums" style={{ fontSize: 12, color: "var(--txt-2)" }}>
                      {formatTime(b.created_at)}
                    </td>
                    <td>
                      <div className="cp-row">
                        <a
                          href={api.backups.downloadUrl(server.id, b.name)}
                          className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                          title="Download"
                        >
                          <Download size={13} />
                        </a>
                        {writable && (
                          <button
                            type="button"
                            className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                            title="Delete"
                            onClick={() => setDeleteTarget(b)}
                          >
                            <Trash2 size={13} style={{ color: "var(--err)" }} />
                          </button>
                        )}
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      </div>

      <Modal
        open={createOpen}
        onClose={() => setCreateOpen(false)}
        title="Create backup"
        footer={
          <>
            <button type="button" className="cp-btn" onClick={() => setCreateOpen(false)}>
              Cancel
            </button>
            <button type="submit" form="bk-create" className="cp-btn cp-btn-primary" disabled={busy}>
              {busy ? "Archiving..." : "Create"}
            </button>
          </>
        }
      >
        <form id="bk-create" onSubmit={(ev) => void createBackup(ev)} className="cp-field">
          <label className="cp-label">Filename prefix</label>
          <input
            className="cp-input mono"
            value={prefix}
            onChange={(ev) => setPrefix(ev.target.value)}
            required
          />
          <span className="cp-hint">Archives the container data volume as a gzipped tarball.</span>
        </form>
      </Modal>

      <Modal
        open={restoreOpen}
        onClose={() => setRestoreOpen(false)}
        title="Restore backup archive"
        footer={
          <>
            <button type="button" className="cp-btn" onClick={() => setRestoreOpen(false)}>
              Cancel
            </button>
            <button
              type="submit"
              form="bk-restore"
              className="cp-btn cp-btn-danger"
              disabled={busy || !restoreFile}
            >
              {busy ? "Restoring..." : "Overwrite & Restore"}
            </button>
          </>
        }
      >
        <form id="bk-restore" onSubmit={(ev) => void restoreBackup(ev)} className="cp-col">
          <div className="cp-alert cp-alert-warn">
            Restoring replaces the existing files inside this server&apos;s storage directory. Stop
            the container before restoring live databases or worlds.
          </div>
          <div className="cp-field">
            <label className="cp-label">Backup file (.tar.gz / .tgz)</label>
            <input
              type="file"
              accept=".tar.gz,.tgz,.gz"
              className="cp-input"
              onChange={(ev) => setRestoreFile(ev.target.files?.[0] ?? null)}
              required
            />
          </div>
        </form>
      </Modal>

      <ConfirmModal
        open={deleteTarget !== null}
        onClose={() => setDeleteTarget(null)}
        onConfirm={confirmDelete}
        title="Delete backup"
        message={
          <>
            Permanently remove archive <code className="mono">{deleteTarget?.name}</code>?
          </>
        }
        confirmLabel="Delete"
        busy={busy}
      />
    </div>
  );
}
