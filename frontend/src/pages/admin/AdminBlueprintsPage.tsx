import React, { useCallback, useEffect, useState } from "react";
import { BookTemplate, Download, Plus, Trash2 } from "lucide-react";
import type { BlueprintItem } from "@sdk";
import { useToast } from "../../components/Toast";
import { CodeEditor, ConfirmModal, Modal } from "../../components/ui";
import { api, getErrorMessage } from "../../lib/api";
import { useAuth } from "../../lib/auth";

export function AdminBlueprintsPage() {
  const { hasWrite } = useAuth();
  const writable = hasWrite("images.manage");
  const toast = useToast();

  const [items, setItems] = useState<BlueprintItem[]>([]);
  const [category, setCategory] = useState("all");
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);

  const [modalOpen, setModalOpen] = useState(false);
  const [name, setName] = useState("");
  const [slug, setSlug] = useState("");
  const [bpCategory, setBpCategory] = useState("game");
  const [description, setDescription] = useState("");
  const [engineCompat, setEngineCompat] = useState<"both" | "docker" | "podman">("both");
  const [image, setImage] = useState("");
  const [cpu, setCpu] = useState("2");
  const [mem, setMem] = useState("2048");
  const [disk, setDisk] = useState("10G");
  const [ports, setPorts] = useState("");
  const [env, setEnv] = useState("");
  const [yaml, setYaml] = useState("restart: unless-stopped\n");
  const [deleteTarget, setDeleteTarget] = useState<BlueprintItem | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const res = await api.blueprints.list();
      setItems(res.blueprints);
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setLoading(false);
    }
  }, [toast]);

  useEffect(() => {
    void load();
  }, [load]);

  const createBlueprint = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (!name.trim() || !image.trim()) return;
    setBusy(true);
    try {
      await api.blueprints.create({
        slug: slug.trim() || undefined,
        name: name.trim(),
        category: bpCategory,
        description: description.trim(),
        engine_compat: engineCompat,
        image: image.trim(),
        compose_yaml: yaml,
        default_ports: ports.trim(),
        default_env: env.trim(),
        default_cpu: Number(cpu) || 1,
        default_memory_mb: Number(mem) || 512,
        default_disk_limit: disk.trim(),
      });
      toast.push(`Blueprint "${name.trim()}" created.`, "ok");
      setModalOpen(false);
      setName("");
      setSlug("");
      setImage("");
      setDescription("");
      setPorts("");
      setEnv("");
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
      await api.blueprints.delete(deleteTarget.id);
      toast.push(`Deleted blueprint "${deleteTarget.name}".`, "ok");
      setDeleteTarget(null);
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const categories = ["all", "game", "database", "runtime", "web", "utility"];
  const visible = category === "all" ? items : items.filter((b) => b.category === category);

  return (
    <div className="cp-col" style={{ gap: 14 }}>
      <div className="cp-page-hd">
        <div>
          <h1 className="cp-page-title">Blueprints</h1>
          <p className="cp-page-sub">
            Reusable OCI &amp; Compose presets compatible with Docker and Podman nodes.
          </p>
        </div>
        {writable && (
          <button
            type="button"
            className="cp-btn cp-btn-sm cp-btn-primary"
            onClick={() => setModalOpen(true)}
          >
            <Plus size={13} />
            <span>New blueprint</span>
          </button>
        )}
      </div>

      <div className="cp-panel">
        <div className="cp-panel-hd">
          <span className="cp-panel-title">
            <BookTemplate size={14} />
            <span>Catalog</span>
            <span className="cp-badge nums">{visible.length}</span>
          </span>
          <div className="cp-seg">
            {categories.map((cat) => (
              <button
                key={cat}
                type="button"
                className={category === cat ? "active-read" : ""}
                onClick={() => setCategory(cat)}
              >
                {cat}
              </button>
            ))}
          </div>
        </div>

        <div className="cp-table-wrap">
          {loading ? (
            <div className="cp-empty">Loading blueprints...</div>
          ) : visible.length === 0 ? (
            <div className="cp-empty">No blueprints in this category.</div>
          ) : (
            <table className="cp-table">
              <thead>
                <tr>
                  <th>Blueprint</th>
                  <th>Image</th>
                  <th>Category</th>
                  <th>Engine</th>
                  <th className="num">Defaults</th>
                  <th style={{ width: 100 }}>Actions</th>
                </tr>
              </thead>
              <tbody>
                {visible.map((b) => (
                  <tr key={b.id}>
                    <td>
                      <div style={{ fontWeight: 600 }}>
                        {b.name}{" "}
                        {b.is_builtin && <span className="cp-badge">builtin</span>}
                      </div>
                      <div style={{ fontSize: 12, color: "var(--txt-3)" }}>{b.description}</div>
                    </td>
                    <td className="mono" style={{ fontSize: 12 }}>
                      {b.image}
                    </td>
                    <td>
                      <span className="cp-badge">{b.category}</span>
                    </td>
                    <td>
                      <span className="cp-badge cp-badge-accent">
                        {b.engine_compat === "both" ? "docker + podman" : b.engine_compat}
                      </span>
                    </td>
                    <td className="num" style={{ fontSize: 12 }}>
                      {b.default_cpu}C · {b.default_memory_mb}M
                      {b.default_disk_limit ? ` · ${b.default_disk_limit}` : ""}
                    </td>
                    <td>
                      <div className="cp-row">
                        <a
                          href={api.blueprints.exportUrl(b.id)}
                          className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                          title="Export YAML"
                        >
                          <Download size={13} />
                        </a>
                        {writable && !b.is_builtin && (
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
        open={modalOpen}
        onClose={() => setModalOpen(false)}
        title="New Blueprint"
        wide
        footer={
          <>
            <button type="button" className="cp-btn" onClick={() => setModalOpen(false)}>
              Cancel
            </button>
            <button type="submit" form="bp-form" className="cp-btn cp-btn-primary" disabled={busy}>
              Save blueprint
            </button>
          </>
        }
      >
        <form id="bp-form" onSubmit={(ev) => void createBlueprint(ev)} className="cp-col">
          <div className="cp-grid-2">
            <div className="cp-field">
              <label className="cp-label">Name</label>
              <input
                className="cp-input"
                placeholder="Palworld Dedicated"
                value={name}
                onChange={(ev) => setName(ev.target.value)}
                required
                autoFocus
              />
            </div>
            <div className="cp-field">
              <label className="cp-label">Image</label>
              <input
                className="cp-input mono"
                placeholder="thijsvanloef/palworld-server-docker:latest"
                value={image}
                onChange={(ev) => setImage(ev.target.value)}
                required
              />
            </div>
          </div>
          <div className="cp-grid-3">
            <div className="cp-field">
              <label className="cp-label">Category</label>
              <select
                className="cp-select"
                value={bpCategory}
                onChange={(ev) => setBpCategory(ev.target.value)}
              >
                <option value="game">game</option>
                <option value="database">database</option>
                <option value="runtime">runtime</option>
                <option value="web">web</option>
                <option value="utility">utility</option>
              </select>
            </div>
            <div className="cp-field">
              <label className="cp-label">Engine support</label>
              <select
                className="cp-select"
                value={engineCompat}
                onChange={(ev) =>
                  setEngineCompat(ev.target.value as "both" | "docker" | "podman")
                }
              >
                <option value="both">Docker + Podman</option>
                <option value="docker">Docker only</option>
                <option value="podman">Podman only</option>
              </select>
            </div>
            <div className="cp-field">
              <label className="cp-label">Slug (optional)</label>
              <input
                className="cp-input mono"
                placeholder="auto"
                value={slug}
                onChange={(ev) => setSlug(ev.target.value)}
              />
            </div>
          </div>
          <div className="cp-field">
            <label className="cp-label">Description</label>
            <input
              className="cp-input"
              value={description}
              onChange={(ev) => setDescription(ev.target.value)}
            />
          </div>
          <div className="cp-grid-3">
            <div className="cp-field">
              <label className="cp-label">CPU cores</label>
              <input
                className="cp-input nums"
                type="number"
                step="0.25"
                value={cpu}
                onChange={(ev) => setCpu(ev.target.value)}
              />
            </div>
            <div className="cp-field">
              <label className="cp-label">Memory (MiB)</label>
              <input
                className="cp-input nums"
                type="number"
                value={mem}
                onChange={(ev) => setMem(ev.target.value)}
              />
            </div>
            <div className="cp-field">
              <label className="cp-label">Disk quota</label>
              <input
                className="cp-input mono"
                value={disk}
                onChange={(ev) => setDisk(ev.target.value)}
              />
            </div>
          </div>
          <div className="cp-grid-2">
            <div className="cp-field">
              <label className="cp-label">Default ports (one per line)</label>
              <textarea
                className="cp-textarea"
                rows={3}
                placeholder="8211:8211/udp"
                value={ports}
                onChange={(ev) => setPorts(ev.target.value)}
              />
            </div>
            <div className="cp-field">
              <label className="cp-label">Default ENV (KEY=VALUE)</label>
              <textarea
                className="cp-textarea"
                rows={3}
                placeholder="PLAYERS=16"
                value={env}
                onChange={(ev) => setEnv(ev.target.value)}
              />
            </div>
          </div>
          <div className="cp-field">
            <label className="cp-label">Compose YAML spec</label>
            <CodeEditor value={yaml} onChange={setYaml} minHeight={140} />
          </div>
        </form>
      </Modal>

      <ConfirmModal
        open={deleteTarget !== null}
        onClose={() => setDeleteTarget(null)}
        onConfirm={confirmDelete}
        title="Delete blueprint"
        message={`Delete custom blueprint "${deleteTarget?.name ?? ""}"?`}
        confirmLabel="Delete"
        busy={busy}
      />
    </div>
  );
}
