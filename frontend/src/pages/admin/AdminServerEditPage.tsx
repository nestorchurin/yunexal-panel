import React, { useEffect, useState } from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import { ArrowLeft, HardDrive, Save } from "lucide-react";
import type { AdminServerDetailResponse, StorageMountsResponse } from "@sdk";
import { useToast } from "../../components/Toast";
import { api, getErrorMessage } from "../../lib/api";

export function AdminServerEditPage() {
  const { id } = useParams();
  const serverId = Number(id);
  const navigate = useNavigate();
  const toast = useToast();

  const [detail, setDetail] = useState<AdminServerDetailResponse | null>(null);
  const [mounts, setMounts] = useState<StorageMountsResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [migrating, setMigrating] = useState(false);

  const [name, setName] = useState("");
  const [image, setImage] = useState("");
  const [ownerId, setOwnerId] = useState(1);
  const [memoryMb, setMemoryMb] = useState(512);
  const [cpu, setCpu] = useState(1);
  const [diskLimit, setDiskLimit] = useState("");
  const [bandwidthMbit, setBandwidthMbit] = useState("");
  const [ports, setPorts] = useState("");
  const [env, setEnv] = useState("");
  const [maxScheduleRuns, setMaxScheduleRuns] = useState(100);
  const [maxBackups, setMaxBackups] = useState(10);
  const [migrateTarget, setMigrateTarget] = useState("");

  useEffect(() => {
    if (!Number.isFinite(serverId)) return;
    setLoading(true);
    Promise.all([
      api.admin.getServer(serverId),
      api.admin.storageMounts(false).catch(() => null),
    ])
      .then(([srv, m]) => {
        setDetail(srv);
        setMounts(m);
        setName(srv.edit.name);
        setImage(srv.edit.image);
        setOwnerId(srv.edit.owner_id);
        setMemoryMb(srv.edit.memory_mb);
        setCpu(srv.edit.cpu);
        setDiskLimit(srv.edit.disk_limit);
        setBandwidthMbit(srv.edit.bandwidth_mbit);
        setPorts(srv.edit.ports);
        setEnv(srv.edit.env);
        setMaxScheduleRuns(srv.edit.max_schedule_runs);
        setMaxBackups(srv.edit.max_backups);
      })
      .catch((err) => toast.push(getErrorMessage(err), "err"))
      .finally(() => setLoading(false));
  }, [serverId, toast]);

  const submit = async (ev: React.FormEvent) => {
    ev.preventDefault();
    setSaving(true);
    try {
      const res = await api.admin.editServer(serverId, {
        name: name.trim(),
        image: image.trim(),
        owner_id: ownerId,
        memory_mb: memoryMb,
        cpu,
        disk_limit: diskLimit.trim(),
        bandwidth_mbit: bandwidthMbit.trim(),
        ports,
        env,
        max_schedule_runs: maxScheduleRuns,
        max_backups: maxBackups,
      });
      toast.push("Container updated and recreated.", "ok");
      if (res.new_id && res.new_id !== serverId) {
        navigate(`/admin/servers/${res.new_id}/edit`, { replace: true });
      }
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setSaving(false);
    }
  };

  const runMigrate = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (!migrateTarget.trim()) return;
    setMigrating(true);
    try {
      const res = await api.admin.migrateStorage(serverId, migrateTarget.trim());
      toast.push(res.message || "Storage migrated.", "ok");
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setMigrating(false);
    }
  };

  if (loading) {
    return (
      <div className="cp-panel">
        <div className="cp-empty">Loading server configuration...</div>
      </div>
    );
  }

  if (!detail) {
    return <div className="cp-alert cp-alert-err">Server #{id} not found.</div>;
  }

  return (
    <div className="cp-col" style={{ gap: 14 }}>
      <div className="cp-page-hd">
        <div className="cp-row">
          <Link to="/admin/containers" className="cp-btn cp-btn-sm">
            <ArrowLeft size={13} />
            <span>Containers</span>
          </Link>
          <div>
            <h1 className="cp-page-title">
              Edit #{detail.id} · {detail.container.name}
            </h1>
            <p className="cp-page-sub">
              Saving recreates the Docker container in place while keeping its data volume.
            </p>
          </div>
        </div>
      </div>

      <form onSubmit={(ev) => void submit(ev)} className="cp-col" style={{ gap: 14 }}>
        <div className="cp-panel">
          <div className="cp-panel-hd">
            <span className="cp-panel-title">Runtime Specification</span>
          </div>
          <div className="cp-panel-bd cp-grid-3">
            <div className="cp-field">
              <label className="cp-label">Name</label>
              <input
                className="cp-input"
                value={name}
                onChange={(ev) => setName(ev.target.value)}
                required
              />
            </div>
            <div className="cp-field">
              <label className="cp-label">Image</label>
              <input
                className="cp-input mono"
                value={image}
                onChange={(ev) => setImage(ev.target.value)}
                required
              />
            </div>
            <div className="cp-field">
              <label className="cp-label">Owner</label>
              <select
                className="cp-select"
                value={ownerId}
                onChange={(ev) => setOwnerId(Number(ev.target.value))}
              >
                {detail.users.map((u) => (
                  <option key={u.id} value={u.id}>
                    {u.nickname || u.username} (@{u.username})
                  </option>
                ))}
              </select>
            </div>
            <div className="cp-field">
              <label className="cp-label">CPU cores</label>
              <input
                className="cp-input nums"
                type="number"
                step="0.25"
                min="0"
                value={cpu}
                onChange={(ev) => setCpu(Number(ev.target.value))}
              />
            </div>
            <div className="cp-field">
              <label className="cp-label">Memory (MiB)</label>
              <input
                className="cp-input nums"
                type="number"
                min="0"
                value={memoryMb}
                onChange={(ev) => setMemoryMb(Number(ev.target.value))}
              />
            </div>
            <div className="cp-field">
              <label className="cp-label">Disk quota</label>
              <input
                className="cp-input mono"
                placeholder="10G"
                value={diskLimit}
                onChange={(ev) => setDiskLimit(ev.target.value)}
              />
            </div>
            <div className="cp-field">
              <label className="cp-label">Bandwidth (Mbit/s)</label>
              <input
                className="cp-input nums"
                placeholder="Unlimited"
                value={bandwidthMbit}
                onChange={(ev) => setBandwidthMbit(ev.target.value)}
              />
            </div>
            <div className="cp-field">
              <label className="cp-label">Max backups</label>
              <input
                className="cp-input nums"
                type="number"
                min="0"
                value={maxBackups}
                onChange={(ev) => setMaxBackups(Number(ev.target.value))}
              />
            </div>
            <div className="cp-field">
              <label className="cp-label">Max schedule runs</label>
              <input
                className="cp-input nums"
                type="number"
                min="1"
                value={maxScheduleRuns}
                onChange={(ev) => setMaxScheduleRuns(Number(ev.target.value))}
              />
            </div>
          </div>
        </div>

        <div className="cp-grid-2">
          <div className="cp-panel">
            <div className="cp-panel-hd">
              <span className="cp-panel-title">Port bindings (one host:container per line)</span>
            </div>
            <div className="cp-panel-bd">
              <textarea
                className="cp-textarea"
                rows={6}
                placeholder="25565:25565"
                value={ports}
                onChange={(ev) => setPorts(ev.target.value)}
              />
            </div>
          </div>

          <div className="cp-panel">
            <div className="cp-panel-hd">
              <span className="cp-panel-title">Environment (KEY=VALUE per line)</span>
            </div>
            <div className="cp-panel-bd">
              <textarea
                className="cp-textarea"
                rows={6}
                placeholder="EULA=TRUE"
                value={env}
                onChange={(ev) => setEnv(ev.target.value)}
              />
            </div>
          </div>
        </div>

        <div className="cp-row" style={{ justifyContent: "flex-end" }}>
          <button type="submit" className="cp-btn cp-btn-primary" disabled={saving}>
            <Save size={13} />
            <span>{saving ? "Applying..." : "Save & Recreate"}</span>
          </button>
        </div>
      </form>

      <div className="cp-panel">
        <div className="cp-panel-hd">
          <span className="cp-panel-title">
            <HardDrive size={14} />
            <span>Storage Placement & Migration</span>
          </span>
        </div>
        <form onSubmit={(ev) => void runMigrate(ev)} className="cp-panel-bd cp-col">
          <div className="cp-hint">
            Current volume path:{" "}
            <code className="mono">{detail.current_storage_source || "default"}</code>
          </div>
          <div className="cp-row-wrap">
            <select
              className="cp-select mono"
              style={{ maxWidth: 460 }}
              value={migrateTarget}
              onChange={(ev) => setMigrateTarget(ev.target.value)}
            >
              <option value="">Select destination mount...</option>
              {(mounts?.mounts ?? []).map((m) => (
                <option key={m.mount} value={m.suggested_path} disabled={!m.selectable}>
                  {m.suggested_path} ({m.fs_type}, {m.free_gib} GiB free)
                </option>
              ))}
            </select>
            <button
              type="submit"
              className="cp-btn cp-btn-warn"
              disabled={migrating || !migrateTarget}
            >
              {migrating ? "Migrating..." : "Migrate volume"}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}
