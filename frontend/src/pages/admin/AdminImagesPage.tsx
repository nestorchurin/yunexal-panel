import React, { useCallback, useEffect, useState } from "react";
import { Copy, Download, Layers, RefreshCw, Sliders, Trash2 } from "lucide-react";
import type { DockerImageRecord } from "@sdk";
import { useToast } from "../../components/Toast";
import { ConfirmModal, Modal } from "../../components/ui";
import { api, getErrorMessage } from "../../lib/api";
import { useAuth } from "../../lib/auth";

export function AdminImagesPage() {
  const { hasWrite } = useAuth();
  const writable = hasWrite("images.manage");
  const toast = useToast();

  const [images, setImages] = useState<DockerImageRecord[]>([]);
  const [loading, setLoading] = useState(true);
  const [pullRef, setPullRef] = useState("");
  const [pulling, setPulling] = useState(false);
  const [busy, setBusy] = useState(false);
  const [deleteTarget, setDeleteTarget] = useState<DockerImageRecord | null>(null);

  const [envTarget, setEnvTarget] = useState<string | null>(null);
  const [envText, setEnvText] = useState("");

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const res = await api.admin.listImages();
      setImages(res.images);
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setLoading(false);
    }
  }, [toast]);

  useEffect(() => {
    void load();
  }, [load]);

  const pullImage = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (!pullRef.trim()) return;
    setPulling(true);
    try {
      await api.admin.pullImage(pullRef.trim());
      toast.push(`Pulled ${pullRef.trim()}.`, "ok");
      setPullRef("");
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setPulling(false);
    }
  };

  const duplicate = async (img: DockerImageRecord) => {
    const ref = img.repo_tags[0] || img.full_id;
    setBusy(true);
    try {
      await api.admin.duplicateImage(ref);
      toast.push("Image duplicated.", "ok");
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const openEnvModal = async (img: DockerImageRecord) => {
    const ref = img.repo_tags[0] || img.id;
    setEnvTarget(ref);
    setEnvText("");
    try {
      const res = await api.admin.getImageEnv(ref);
      setEnvText(res.env || "");
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    }
  };

  const saveImageEnv = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (!envTarget) return;
    setBusy(true);
    try {
      await api.admin.setImageEnv(envTarget, envText);
      toast.push(`Saved default ENV for ${envTarget}.`, "ok");
      setEnvTarget(null);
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
      await api.admin.deleteImage(deleteTarget.full_id || deleteTarget.id);
      toast.push("Image removed.", "ok");
      setDeleteTarget(null);
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="cp-col" style={{ gap: 14 }}>
      {writable && (
        <div className="cp-panel">
          <div className="cp-panel-hd">
            <span className="cp-panel-title">
              <Download size={14} />
              <span>Pull Image</span>
            </span>
          </div>
          <form onSubmit={(ev) => void pullImage(ev)} className="cp-panel-bd cp-row-wrap">
            <input
              className="cp-input mono"
              style={{ maxWidth: 420 }}
              placeholder="registry/repo:tag (e.g. itzg/minecraft-server:latest)"
              value={pullRef}
              onChange={(ev) => setPullRef(ev.target.value)}
              required
            />
            <button type="submit" className="cp-btn cp-btn-primary" disabled={pulling}>
              <Download size={13} />
              <span>{pulling ? "Pulling..." : "Pull"}</span>
            </button>
          </form>
        </div>
      )}

      <div className="cp-panel">
        <div className="cp-panel-hd">
          <span className="cp-panel-title">
            <Layers size={14} />
            <span>Local Docker Images</span>
            <span className="cp-badge nums">{images.length}</span>
          </span>
          <button type="button" className="cp-btn cp-btn-sm" onClick={() => void load()}>
            <RefreshCw size={12} />
            <span>Refresh</span>
          </button>
        </div>

        <div className="cp-table-wrap">
          {loading ? (
            <div className="cp-empty">Loading images...</div>
          ) : images.length === 0 ? (
            <div className="cp-empty">No local Docker images found.</div>
          ) : (
            <table className="cp-table">
              <thead>
                <tr>
                  <th>Tags</th>
                  <th>ID</th>
                  <th className="num">Size</th>
                  <th>Status</th>
                  {writable && <th style={{ width: 150 }}>Actions</th>}
                </tr>
              </thead>
              <tbody>
                {images.map((img) => (
                  <tr key={img.full_id}>
                    <td>
                      <div className="cp-row-wrap">
                        {img.repo_tags.length ? (
                          img.repo_tags.map((t) => (
                            <span key={t} className="cp-badge mono">
                              {t}
                            </span>
                          ))
                        ) : (
                          <span className="mono" style={{ color: "var(--txt-3)" }}>
                            &lt;none&gt;
                          </span>
                        )}
                      </div>
                    </td>
                    <td className="mono" style={{ fontSize: 12, color: "var(--txt-3)" }}>
                      {img.id}
                    </td>
                    <td className="num">{img.size_mb}</td>
                    <td>
                      <span className={`cp-badge ${img.in_use ? "cp-badge-ok" : ""}`}>
                        {img.in_use ? "in use" : "unused"}
                      </span>
                    </td>
                    {writable && (
                      <td>
                        <div className="cp-row">
                          <button
                            type="button"
                            className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                            title="Default ENV overrides"
                            onClick={() => void openEnvModal(img)}
                          >
                            <Sliders size={13} />
                          </button>
                          <button
                            type="button"
                            className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                            title="Duplicate tag"
                            disabled={busy}
                            onClick={() => void duplicate(img)}
                          >
                            <Copy size={13} />
                          </button>
                          <button
                            type="button"
                            className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                            title="Delete image"
                            disabled={img.in_use}
                            onClick={() => setDeleteTarget(img)}
                          >
                            <Trash2 size={13} style={{ color: "var(--err)" }} />
                          </button>
                        </div>
                      </td>
                    )}
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      </div>

      <Modal
        open={envTarget !== null}
        onClose={() => setEnvTarget(null)}
        title={`Default ENV overrides: ${envTarget ?? ""}`}
        wide
        footer={
          <>
            <button type="button" className="cp-btn" onClick={() => setEnvTarget(null)}>
              Cancel
            </button>
            <button type="submit" form="img-env-form" className="cp-btn cp-btn-primary" disabled={busy}>
              Save overrides
            </button>
          </>
        }
      >
        <form id="img-env-form" onSubmit={(ev) => void saveImageEnv(ev)} className="cp-field">
          <label className="cp-label">KEY=VALUE pairs (one per line)</label>
          <textarea
            className="cp-textarea"
            rows={10}
            value={envText}
            onChange={(ev) => setEnvText(ev.target.value)}
            placeholder="EULA=TRUE&#10;MEMORY=2G"
          />
        </form>
      </Modal>

      <ConfirmModal
        open={deleteTarget !== null}
        onClose={() => setDeleteTarget(null)}
        onConfirm={confirmDelete}
        title="Delete Docker image"
        message={
          <>
            Remove image{" "}
            <code className="mono">{deleteTarget?.repo_tags[0] || deleteTarget?.id}</code> from the
            local daemon?
          </>
        }
        confirmLabel="Remove"
        busy={busy}
      />
    </div>
  );
}
