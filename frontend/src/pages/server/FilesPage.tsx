import React, { useCallback, useEffect, useRef, useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import {
  Archive,
  Copy,
  Download,
  FileCode2,
  FilePlus,
  Folder,
  FolderPlus,
  MoveRight,
  PackageOpen,
  Pencil,
  RefreshCw,
  Trash2,
  Upload,
} from "lucide-react";
import type { FileEntry } from "@sdk";
import { useToast } from "../../components/Toast";
import { ConfirmModal, Modal } from "../../components/ui";
import { api, getErrorMessage } from "../../lib/api";
import { useServer } from "./ServerLayout";

const CHUNK_THRESHOLD = 85 * 1024 * 1024;

export function FilesPage() {
  const { server, canWrite } = useServer();
  const toast = useToast();
  const [searchParams, setSearchParams] = useSearchParams();
  const dir = searchParams.get("path") || "/";
  const writable = canWrite("files");

  const [entries, setEntries] = useState<FileEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [dragActive, setDragActive] = useState(false);
  const [uploadStatus, setUploadStatus] = useState<string | null>(null);
  const [uploadPct, setUploadPct] = useState(0);
  const fileInputRef = useRef<HTMLInputElement>(null);

  const [createKind, setCreateKind] = useState<"file" | "folder" | null>(null);
  const [createName, setCreateName] = useState("");
  const [renameTarget, setRenameTarget] = useState<FileEntry | null>(null);
  const [renameValue, setRenameValue] = useState("");
  const [transfer, setTransfer] = useState<{ mode: "copy" | "move"; entry: FileEntry } | null>(null);
  const [transferDst, setTransferDst] = useState("/");
  const [archiveModal, setArchiveModal] = useState(false);
  const [archiveName, setArchiveName] = useState("archive.tar.gz");
  const [deleteTarget, setDeleteTarget] = useState<string[] | null>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const list = await api.files.list(server.id, dir);
      setEntries(list);
      setSelected(new Set());
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setLoading(false);
    }
  }, [server.id, dir, toast]);

  useEffect(() => {
    void load();
  }, [load]);

  const openDir = (nextPath: string) => {
    setSearchParams(nextPath === "/" ? {} : { path: nextPath });
  };

  const segments = dir.split("/").filter(Boolean);

  const toggleSelect = (p: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(p)) next.delete(p);
      else next.add(p);
      return next;
    });
  };

  const toggleAll = () => {
    if (selected.size === entries.length) setSelected(new Set());
    else setSelected(new Set(entries.map((e) => e.path)));
  };

  const handleUploadFiles = async (fileList: FileList | File[]) => {
    const files = Array.from(fileList);
    if (!files.length || !writable) return;
    try {
      const large = files.filter((f) => f.size > CHUNK_THRESHOLD);
      const small = files.filter((f) => f.size <= CHUNK_THRESHOLD);

      if (small.length > 0) {
        setUploadStatus(`Uploading ${small.length} file(s)...`);
        setUploadPct(45);
        await api.files.upload(server.id, dir, small);
      }

      for (const lf of large) {
        setUploadStatus(`Uploading ${lf.name} (chunked)...`);
        setUploadPct(0);
        await api.files.uploadChunked(server.id, dir, lf, (pct) => setUploadPct(pct));
      }

      toast.push(`Uploaded ${files.length} file(s).`, "ok");
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setUploadStatus(null);
      setUploadPct(0);
    }
  };

  const submitCreate = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (!createKind || !createName.trim()) return;
    setBusy(true);
    try {
      await api.files.create(server.id, dir, createName.trim(), createKind);
      toast.push(`Created ${createName.trim()}.`, "ok");
      setCreateKind(null);
      setCreateName("");
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const submitRename = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (!renameTarget || !renameValue.trim()) return;
    setBusy(true);
    try {
      await api.files.rename(server.id, renameTarget.path, renameValue.trim());
      toast.push("Renamed.", "ok");
      setRenameTarget(null);
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const submitTransfer = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (!transfer) return;
    setBusy(true);
    try {
      if (transfer.mode === "copy") {
        await api.files.copy(server.id, transfer.entry.path, transferDst.trim() || "/");
      } else {
        await api.files.move(server.id, transfer.entry.path, transferDst.trim() || "/");
      }
      toast.push(transfer.mode === "copy" ? "Copied." : "Moved.", "ok");
      setTransfer(null);
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const submitArchive = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (selected.size === 0 || !archiveName.trim()) return;
    setBusy(true);
    try {
      await api.files.archive(server.id, dir, archiveName.trim(), Array.from(selected));
      toast.push(`Created ${archiveName.trim()}.`, "ok");
      setArchiveModal(false);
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
      if (deleteTarget.length === 1) {
        await api.files.delete(server.id, deleteTarget[0]);
      } else {
        await api.files.bulkDelete(server.id, deleteTarget);
      }
      toast.push(`Deleted ${deleteTarget.length} item(s).`, "ok");
      setDeleteTarget(null);
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const extractArchive = async (entry: FileEntry) => {
    setBusy(true);
    try {
      await api.files.extract(server.id, entry.path, dir);
      toast.push(`Extracted ${entry.name}.`, "ok");
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      className="cp-col"
      style={{ gap: 12 }}
      onDragOver={(ev) => {
        if (!writable) return;
        ev.preventDefault();
        setDragActive(true);
      }}
      onDragLeave={() => setDragActive(false)}
      onDrop={(ev) => {
        ev.preventDefault();
        setDragActive(false);
        if (writable && ev.dataTransfer.files.length > 0) {
          void handleUploadFiles(ev.dataTransfer.files);
        }
      }}
    >
      {server.sftp_enabled && (
        <div
          className="cp-panel"
          style={{
            padding: "8px 12px",
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 10,
            flexWrap: "wrap",
          }}
        >
          <span style={{ fontSize: 12, color: "var(--txt-2)" }}>
            SFTP endpoint:{" "}
            <code style={{ color: "var(--txt)" }}>
              sftp://{server.sftp_username_hint}@{window.location.hostname}:{server.sftp_port}
            </code>
          </span>
          <button
            type="button"
            className="cp-btn cp-btn-sm"
            onClick={() => {
              void navigator.clipboard.writeText(
                `sftp://${server.sftp_username_hint}@${window.location.hostname}:${server.sftp_port}`
              );
              toast.push("Copied SFTP URI.", "ok");
            }}
          >
            Copy URI
          </button>
        </div>
      )}

      {uploadStatus && (
        <div className="cp-panel" style={{ padding: "10px 14px" }}>
          <div className="cp-between" style={{ marginBottom: 6, fontSize: 12 }}>
            <span>{uploadStatus}</span>
            <span className="nums">{uploadPct}%</span>
          </div>
          <div className="cp-bar">
            <div className="cp-bar-fill" style={{ width: `${uploadPct}%` }} />
          </div>
        </div>
      )}

      <div
        className="cp-panel"
        style={dragActive ? { borderColor: "var(--accent)", background: "var(--bg-elevated)" } : undefined}
      >
        <div className="cp-panel-hd">
          <div className="cp-row-wrap mono" style={{ fontSize: 12.5 }}>
            <button
              type="button"
              className="cp-btn cp-btn-sm cp-btn-ghost"
              onClick={() => openDir("/")}
            >
              /
            </button>
            {segments.map((seg, idx) => {
              const segPath = `/${segments.slice(0, idx + 1).join("/")}`;
              return (
                <React.Fragment key={segPath}>
                  <span style={{ color: "var(--txt-3)" }}>/</span>
                  <button
                    type="button"
                    className="cp-btn cp-btn-sm cp-btn-ghost"
                    onClick={() => openDir(segPath)}
                  >
                    {seg}
                  </button>
                </React.Fragment>
              );
            })}
          </div>

          <div className="cp-row-wrap">
            {selected.size > 0 && writable && (
              <>
                <button
                  type="button"
                  className="cp-btn cp-btn-sm"
                  onClick={() => setArchiveModal(true)}
                >
                  <Archive size={13} />
                  <span>Archive ({selected.size})</span>
                </button>
                <button
                  type="button"
                  className="cp-btn cp-btn-sm cp-btn-danger"
                  onClick={() => setDeleteTarget(Array.from(selected))}
                >
                  <Trash2 size={13} />
                  <span>Delete ({selected.size})</span>
                </button>
              </>
            )}

            {writable && (
              <>
                <button
                  type="button"
                  className="cp-btn cp-btn-sm"
                  onClick={() => {
                    setCreateKind("file");
                    setCreateName("");
                  }}
                >
                  <FilePlus size={13} />
                  <span>File</span>
                </button>
                <button
                  type="button"
                  className="cp-btn cp-btn-sm"
                  onClick={() => {
                    setCreateKind("folder");
                    setCreateName("");
                  }}
                >
                  <FolderPlus size={13} />
                  <span>Folder</span>
                </button>
                <button
                  type="button"
                  className="cp-btn cp-btn-sm cp-btn-primary"
                  onClick={() => fileInputRef.current?.click()}
                >
                  <Upload size={13} />
                  <span>Upload</span>
                </button>
                <input
                  ref={fileInputRef}
                  type="file"
                  multiple
                  style={{ display: "none" }}
                  onChange={(ev) => {
                    if (ev.target.files?.length) void handleUploadFiles(ev.target.files);
                    ev.target.value = "";
                  }}
                />
              </>
            )}

            <button type="button" className="cp-btn cp-btn-sm cp-btn-icon" onClick={() => void load()}>
              <RefreshCw size={13} />
            </button>
          </div>
        </div>

        <div className="cp-table-wrap">
          {loading ? (
            <div className="cp-empty">Loading directory...</div>
          ) : entries.length === 0 ? (
            <div className="cp-empty">
              Directory is empty.{writable ? " Drop files here to upload." : ""}
            </div>
          ) : (
            <table className="cp-table">
              <thead>
                <tr>
                  {writable && (
                    <th style={{ width: 34 }}>
                      <input
                        type="checkbox"
                        checked={entries.length > 0 && selected.size === entries.length}
                        onChange={toggleAll}
                      />
                    </th>
                  )}
                  <th>Name</th>
                  <th className="num" style={{ width: 130 }}>
                    Details
                  </th>
                  <th style={{ width: 220 }}>Actions</th>
                </tr>
              </thead>
              <tbody>
                {dir !== "/" && (
                  <tr>
                    {writable && <td />}
                    <td colSpan={3}>
                      <button
                        type="button"
                        className="cp-btn cp-btn-sm cp-btn-ghost mono"
                        onClick={() => {
                          const parent = `/${segments.slice(0, -1).join("/")}`;
                          openDir(parent || "/");
                        }}
                      >
                        ..
                      </button>
                    </td>
                  </tr>
                )}

                {entries.map((entry) => (
                  <tr key={entry.path}>
                    {writable && (
                      <td>
                        <input
                          type="checkbox"
                          checked={selected.has(entry.path)}
                          onChange={() => toggleSelect(entry.path)}
                        />
                      </td>
                    )}
                    <td>
                      <div className="cp-row">
                        {entry.is_dir ? (
                          <Folder size={15} style={{ color: "#eab308", flexShrink: 0 }} />
                        ) : (
                          <FileCode2 size={15} style={{ color: "var(--txt-3)", flexShrink: 0 }} />
                        )}
                        {entry.is_dir ? (
                          <button
                            type="button"
                            className="cp-btn cp-btn-sm cp-btn-ghost"
                            style={{ padding: "0 4px", fontWeight: 550 }}
                            onClick={() => openDir(entry.path)}
                          >
                            {entry.name}
                          </button>
                        ) : entry.editable ? (
                          <Link
                            to={`/servers/${server.id}/files/edit?path=${encodeURIComponent(entry.path)}`}
                            className="mono"
                            style={{ fontSize: 12.5, color: "var(--txt)" }}
                          >
                            {entry.name}
                          </Link>
                        ) : (
                          <span className="mono" style={{ fontSize: 12.5 }}>
                            {entry.name}
                          </span>
                        )}
                      </div>
                    </td>
                    <td className="num" style={{ fontSize: 12, color: "var(--txt-3)" }}>
                      {entry.meta}
                    </td>
                    <td>
                      <div className="cp-row">
                        {!entry.is_dir && (
                          <a
                            href={api.files.downloadUrl(server.id, entry.path)}
                            className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                            title="Download"
                          >
                            <Download size={13} />
                          </a>
                        )}
                        {writable && entry.is_archive && (
                          <button
                            type="button"
                            className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                            title="Extract here"
                            disabled={busy}
                            onClick={() => void extractArchive(entry)}
                          >
                            <PackageOpen size={13} />
                          </button>
                        )}
                        {writable && (
                          <>
                            <button
                              type="button"
                              className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                              title="Rename"
                              onClick={() => {
                                setRenameTarget(entry);
                                setRenameValue(entry.name);
                              }}
                            >
                              <Pencil size={13} />
                            </button>
                            <button
                              type="button"
                              className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                              title="Copy"
                              onClick={() => {
                                setTransfer({ mode: "copy", entry });
                                setTransferDst(dir);
                              }}
                            >
                              <Copy size={13} />
                            </button>
                            <button
                              type="button"
                              className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                              title="Move"
                              onClick={() => {
                                setTransfer({ mode: "move", entry });
                                setTransferDst(dir);
                              }}
                            >
                              <MoveRight size={13} />
                            </button>
                            <button
                              type="button"
                              className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                              title="Delete"
                              onClick={() => setDeleteTarget([entry.path])}
                            >
                              <Trash2 size={13} style={{ color: "var(--err)" }} />
                            </button>
                          </>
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
        open={createKind !== null}
        onClose={() => setCreateKind(null)}
        title={createKind === "folder" ? "New folder" : "New file"}
        footer={
          <>
            <button type="button" className="cp-btn" onClick={() => setCreateKind(null)}>
              Cancel
            </button>
            <button type="submit" form="file-create-form" className="cp-btn cp-btn-primary" disabled={busy}>
              Create
            </button>
          </>
        }
      >
        <form id="file-create-form" onSubmit={(ev) => void submitCreate(ev)} className="cp-field">
          <label className="cp-label">Name in {dir}</label>
          <input
            className="cp-input mono"
            value={createName}
            onChange={(ev) => setCreateName(ev.target.value)}
            autoFocus
            required
          />
        </form>
      </Modal>

      <Modal
        open={renameTarget !== null}
        onClose={() => setRenameTarget(null)}
        title={`Rename ${renameTarget?.name ?? ""}`}
        footer={
          <>
            <button type="button" className="cp-btn" onClick={() => setRenameTarget(null)}>
              Cancel
            </button>
            <button type="submit" form="file-rename-form" className="cp-btn cp-btn-primary" disabled={busy}>
              Rename
            </button>
          </>
        }
      >
        <form id="file-rename-form" onSubmit={(ev) => void submitRename(ev)} className="cp-field">
          <label className="cp-label">New name</label>
          <input
            className="cp-input mono"
            value={renameValue}
            onChange={(ev) => setRenameValue(ev.target.value)}
            autoFocus
            required
          />
        </form>
      </Modal>

      <Modal
        open={transfer !== null}
        onClose={() => setTransfer(null)}
        title={`${transfer?.mode === "copy" ? "Copy" : "Move"} ${transfer?.entry.name ?? ""}`}
        footer={
          <>
            <button type="button" className="cp-btn" onClick={() => setTransfer(null)}>
              Cancel
            </button>
            <button type="submit" form="file-transfer-form" className="cp-btn cp-btn-primary" disabled={busy}>
              {transfer?.mode === "copy" ? "Copy" : "Move"}
            </button>
          </>
        }
      >
        <form id="file-transfer-form" onSubmit={(ev) => void submitTransfer(ev)} className="cp-field">
          <label className="cp-label">Destination directory</label>
          <input
            className="cp-input mono"
            value={transferDst}
            onChange={(ev) => setTransferDst(ev.target.value)}
            autoFocus
            required
          />
        </form>
      </Modal>

      <Modal
        open={archiveModal}
        onClose={() => setArchiveModal(false)}
        title={`Archive ${selected.size} selected item(s)`}
        footer={
          <>
            <button type="button" className="cp-btn" onClick={() => setArchiveModal(false)}>
              Cancel
            </button>
            <button type="submit" form="file-archive-form" className="cp-btn cp-btn-primary" disabled={busy}>
              Create archive
            </button>
          </>
        }
      >
        <form id="file-archive-form" onSubmit={(ev) => void submitArchive(ev)} className="cp-field">
          <label className="cp-label">Archive filename</label>
          <input
            className="cp-input mono"
            value={archiveName}
            onChange={(ev) => setArchiveName(ev.target.value)}
            autoFocus
            required
          />
        </form>
      </Modal>

      <ConfirmModal
        open={deleteTarget !== null}
        onClose={() => setDeleteTarget(null)}
        onConfirm={confirmDelete}
        title="Delete files"
        message={`Permanently delete ${deleteTarget?.length ?? 0} item(s)?`}
        confirmLabel="Delete"
        busy={busy}
      />
    </div>
  );
}
