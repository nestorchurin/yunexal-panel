import React, { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { AlertTriangle, Download, Hammer, Plus, Trash2 } from "lucide-react";
import type {
  AdminUserRecord,
  BlueprintItem,
  ClusterNode,
  QuotaCheckResponse,
  StorageMountsResponse,
} from "@sdk";
import { Shell } from "../components/Shell";
import { useToast } from "../components/Toast";
import { CodeEditor, Modal } from "../components/ui";
import { api, getErrorMessage } from "../lib/api";
import { useAuth } from "../lib/auth";

interface PortRow {
  host: string;
  container: string;
  proto: "tcp" | "udp" | "tcp+udp";
}

interface EnvRow {
  key: string;
  value: string;
}

function buildComposeYaml(params: {
  image: string;
  cpus: string;
  memMb: string;
  diskLimit: string;
  restart: string;
  ports: PortRow[];
  envs: EnvRow[];
}): string {
  const lines: string[] = [];
  if (params.image.trim()) lines.push(`image: ${params.image.trim()}`);
  lines.push(`restart: ${params.restart || "unless-stopped"}`);
  if (params.cpus.trim()) lines.push(`cpus: ${params.cpus.trim()}`);
  if (params.memMb.trim()) lines.push(`mem_limit: ${params.memMb.trim()}m`);
  if (params.diskLimit.trim()) lines.push(`disk_limit: ${params.diskLimit.trim()}`);

  const validPorts = params.ports.filter((p) => p.host.trim() && p.container.trim());
  if (validPorts.length > 0) {
    lines.push("ports:");
    for (const p of validPorts) {
      const suffix = p.proto === "tcp" ? "" : `/${p.proto}`;
      lines.push(`  - "${p.host.trim()}:${p.container.trim()}${suffix}"`);
    }
  }

  const validEnv = params.envs.filter((e) => e.key.trim());
  if (validEnv.length > 0) {
    lines.push("environment:");
    for (const e of validEnv) {
      lines.push(`  - ${JSON.stringify(`${e.key.trim()}=${e.value}`)}`);
    }
  }

  return `${lines.join("\n")}\n`;
}

export function NewServerPage() {
  const { session } = useAuth();
  const navigate = useNavigate();
  const toast = useToast();

  const [name, setName] = useState("");
  const [image, setImage] = useState("alpine:latest");
  const [cpus, setCpus] = useState("1");
  const [memMb, setMemMb] = useState("512");
  const [diskLimit, setDiskLimit] = useState("");
  const [bandwidth, setBandwidth] = useState("");
  const [restart, setRestart] = useState("unless-stopped");
  const [maxScheduleRuns, setMaxScheduleRuns] = useState("100");
  const [ownerId, setOwnerId] = useState<string>("");
  const [nodeId, setNodeId] = useState<string>("");
  const [storagePath, setStoragePath] = useState("");
  const [ports, setPorts] = useState<PortRow[]>([]);
  const [envs, setEnvs] = useState<EnvRow[]>([]);
  const [yamlMode, setYamlMode] = useState<"builder" | "raw">("builder");
  const [rawYaml, setRawYaml] = useState("");

  const [localImages, setLocalImages] = useState<string[]>([]);
  const [users, setUsers] = useState<AdminUserRecord[]>([]);
  const [nodes, setNodes] = useState<ClusterNode[]>([]);
  const [blueprints, setBlueprints] = useState<BlueprintItem[]>([]);
  const [mounts, setMounts] = useState<StorageMountsResponse | null>(null);
  const [quota, setQuota] = useState<QuotaCheckResponse | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [fetchingEnv, setFetchingEnv] = useState(false);

  const [buildModal, setBuildModal] = useState(false);
  const [buildTag, setBuildTag] = useState("custom-app:latest");
  const [dockerfile, setDockerfile] = useState<File | null>(null);
  const [building, setBuilding] = useState(false);

  useEffect(() => {
    api.admin
      .localImages()
      .then((r) => setLocalImages(r.tags))
      .catch(() => {});
    api.admin
      .quotaCheck()
      .then(setQuota)
      .catch(() => {});
    api.blueprints
      .list()
      .then((r) => setBlueprints(r.blueprints))
      .catch(() => {});
    if (session?.user.is_admin) {
      api.admin
        .listUsers()
        .then((r) => setUsers(r.users))
        .catch(() => {});
      api.nodes
        .list()
        .then((r) => setNodes(r.nodes))
        .catch(() => {});
      api.admin
        .storageMounts(false)
        .then((r) => {
          setMounts(r);
          if (r.current_path) setStoragePath(r.current_path);
        })
        .catch(() => {});
    }
  }, [session]);

  const generatedYaml = buildComposeYaml({
    image,
    cpus,
    memMb,
    diskLimit,
    restart,
    ports,
    envs,
  });

  const activeYaml = yamlMode === "raw" ? rawYaml : generatedYaml;

  const fetchImageEnv = async () => {
    if (!image.trim()) return;
    setFetchingEnv(true);
    try {
      const [base, overrides] = await Promise.all([
        api.admin.imageEnv(image.trim()).catch(() => ({ env: [] as string[] })),
        api.admin.imageEnvOverrides(image.trim()).catch(() => ({ ok: false, env: "" })),
      ]);

      const merged = new Map<string, string>();
      for (const line of base.env ?? []) {
        const idx = line.indexOf("=");
        if (idx > 0) merged.set(line.slice(0, idx), line.slice(idx + 1));
      }
      for (const line of (overrides.env ?? "").split("\n")) {
        const t = line.trim();
        if (!t || t.startsWith("#")) continue;
        const idx = t.indexOf("=");
        if (idx > 0) merged.set(t.slice(0, idx).trim(), t.slice(idx + 1));
      }

      if (merged.size === 0) {
        toast.push("No ENV defaults found for this image.", "info");
      } else {
        setEnvs(Array.from(merged.entries()).map(([key, value]) => ({ key, value })));
        toast.push(`Loaded ${merged.size} environment variables.`, "ok");
      }
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setFetchingEnv(false);
    }
  };

  const buildImage = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (!dockerfile || !buildTag.trim()) return;
    setBuilding(true);
    try {
      const res = await api.admin.buildDockerfile(buildTag.trim(), dockerfile);
      setImage(res.image);
      setBuildModal(false);
      setDockerfile(null);
      toast.push(`Built image ${res.image}.`, "ok");
      api.admin
        .localImages()
        .then((r) => setLocalImages(r.tags))
        .catch(() => {});
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBuilding(false);
    }
  };

  const deploy = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (!name.trim() || !image.trim()) {
      toast.push("Server name and Docker image are required.", "err");
      return;
    }
    setSubmitting(true);
    try {
      const res = await api.servers.create({
        name: name.trim(),
        image: image.trim(),
        config: activeYaml,
        bandwidth_mbit: bandwidth.trim() || undefined,
        owner_id: ownerId ? Number(ownerId) : undefined,
        node_id: nodeId ? Number(nodeId) : undefined,
        container_storage_path: storagePath.trim() || undefined,
        max_schedule_runs: Number(maxScheduleRuns) || 100,
      });
      toast.push(`Deployed ${name.trim()} (#${res.id}).`, "ok");
      navigate(`/servers/${res.id}`);
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Shell crumbs={[{ label: "Servers", to: "/" }, { label: "New Server" }]}>
      <div className="cp-page-hd">
        <div>
          <h1 className="cp-page-title">Deploy Container</h1>
          <p className="cp-page-sub">
            Configure image, resource bounds, port bindings, and storage placement.
          </p>
        </div>
        <button type="button" className="cp-btn cp-btn-sm" onClick={() => setBuildModal(true)}>
          <Hammer size={13} />
          <span>Build Dockerfile</span>
        </button>
      </div>

      {quota && !quota.has_quota && !quota.unsafe_override && (
        <div className="cp-alert cp-alert-warn" style={{ marginBottom: 14 }}>
          <AlertTriangle size={15} style={{ flexShrink: 0, marginTop: 1 }} />
          <div>
            Disk project quotas (<code>prjquota</code>) are inactive on the default mount. Disk
            limits will not be enforced unless an ext4+prjquota mount is selected or unsafe override
            is enabled in Admin Settings.
          </div>
        </div>
      )}

      <form onSubmit={(ev) => void deploy(ev)} className="cp-col" style={{ gap: 14 }}>
        <div className="cp-panel">
          <div className="cp-panel-hd">
            <span className="cp-panel-title">Identity, Target Node &amp; Image</span>
            {blueprints.length > 0 && (
              <select
                className="cp-select"
                style={{ width: 250, height: 26, padding: "2px 8px", fontSize: 12 }}
                defaultValue=""
                onChange={(ev) => {
                  const bp = blueprints.find((b) => String(b.id) === ev.target.value);
                  if (!bp) return;
                  setImage(bp.image);
                  setCpus(String(bp.default_cpu || 1));
                  setMemMb(String(bp.default_memory_mb || 512));
                  setDiskLimit(bp.default_disk_limit || "");
                  const parsedPorts: PortRow[] = bp.default_ports
                    .split("\n")
                    .map((l) => l.trim())
                    .filter(Boolean)
                    .map((spec) => {
                      const [mapPart, protoPart] = spec.split("/");
                      const [host, container] = mapPart.split(":");
                      const proto: PortRow["proto"] =
                        protoPart === "udp" || protoPart === "tcp+udp" ? protoPart : "tcp";
                      return { host: host || "", container: container || host || "", proto };
                    });
                  setPorts(parsedPorts);
                  const parsedEnv: EnvRow[] = bp.default_env
                    .split("\n")
                    .map((l) => l.trim())
                    .filter((l) => l && l.includes("="))
                    .map((l) => {
                      const idx = l.indexOf("=");
                      return { key: l.slice(0, idx), value: l.slice(idx + 1) };
                    });
                  setEnvs(parsedEnv);
                  toast.push(`Applied blueprint: ${bp.name}`, "ok");
                }}
              >
                <option value="">Apply blueprint preset...</option>
                {blueprints.map((bp) => (
                  <option key={bp.id} value={bp.id}>
                    [{bp.category}] {bp.name}
                  </option>
                ))}
              </select>
            )}
          </div>
          <div className="cp-panel-bd cp-grid-2">
            {nodes.length > 0 && (
              <div className="cp-field">
                <label className="cp-label">Target Node</label>
                <select
                  className="cp-select mono"
                  value={nodeId}
                  onChange={(ev) => setNodeId(ev.target.value)}
                >
                  <option value="">Local engine (this host)</option>
                  {nodes.map((n) => (
                    <option key={n.id} value={n.id} disabled={n.maintenance_mode}>
                      {n.name} [{n.engine} · {n.connection_mode}] ({n.status})
                    </option>
                  ))}
                </select>
              </div>
            )}
            <div className="cp-field">
              <label className="cp-label">Server name</label>
              <input
                className="cp-input"
                placeholder="mc-survival-01"
                value={name}
                onChange={(ev) => setName(ev.target.value)}
                required
              />
            </div>

            <div className="cp-field">
              <label className="cp-label">Docker image</label>
              <div className="cp-row">
                <input
                  className="cp-input mono"
                  list="ynx-local-images"
                  placeholder="alpine:latest"
                  value={image}
                  onChange={(ev) => setImage(ev.target.value)}
                  required
                />
                <datalist id="ynx-local-images">
                  {localImages.map((tag) => (
                    <option key={tag} value={tag} />
                  ))}
                </datalist>
                <button
                  type="button"
                  className="cp-btn"
                  disabled={fetchingEnv}
                  onClick={() => void fetchImageEnv()}
                  title="Inspect image ENV defaults"
                >
                  <Download size={13} />
                  <span>{fetchingEnv ? "..." : "Fetch ENV"}</span>
                </button>
              </div>
            </div>

            {session?.user.is_admin && users.length > 0 && (
              <div className="cp-field">
                <label className="cp-label">Owner</label>
                <select
                  className="cp-select"
                  value={ownerId}
                  onChange={(ev) => setOwnerId(ev.target.value)}
                >
                  <option value="">Current user (@{session.user.username})</option>
                  {users.map((u) => (
                    <option key={u.id} value={u.id}>
                      {u.nickname || u.username} (@{u.username} · {u.role})
                    </option>
                  ))}
                </select>
              </div>
            )}

            {session?.user.is_admin && mounts && (
              <div className="cp-field">
                <label className="cp-label">Storage mount</label>
                <select
                  className="cp-select mono"
                  value={storagePath}
                  onChange={(ev) => setStoragePath(ev.target.value)}
                >
                  <option value="">
                    Default ({mounts.current_path || mounts.default_path})
                  </option>
                  {mounts.mounts.map((m) => (
                    <option key={m.mount} value={m.suggested_path} disabled={!m.selectable}>
                      {m.mount} ({m.fs_type}, {m.free_gib} GiB free)
                      {m.selectable ? "" : ` [blocked: ${m.blocked_reason}]`}
                    </option>
                  ))}
                </select>
              </div>
            )}
          </div>
        </div>

        <div className="cp-panel">
          <div className="cp-panel-hd">
            <span className="cp-panel-title">Resources & Policy</span>
          </div>
          <div className="cp-panel-bd cp-grid-3">
            <div className="cp-field">
              <label className="cp-label">CPU cores</label>
              <input
                className="cp-input nums"
                type="number"
                step="0.25"
                min="0.1"
                value={cpus}
                onChange={(ev) => setCpus(ev.target.value)}
              />
            </div>
            <div className="cp-field">
              <label className="cp-label">Memory (MiB)</label>
              <input
                className="cp-input nums"
                type="number"
                min="64"
                value={memMb}
                onChange={(ev) => setMemMb(ev.target.value)}
              />
            </div>
            <div className="cp-field">
              <label className="cp-label">Disk quota (optional)</label>
              <input
                className="cp-input mono"
                placeholder="10G"
                value={diskLimit}
                onChange={(ev) => setDiskLimit(ev.target.value)}
              />
            </div>
            <div className="cp-field">
              <label className="cp-label">Bandwidth cap (Mbit/s)</label>
              <input
                className="cp-input nums"
                type="number"
                min="0"
                placeholder="Unlimited"
                value={bandwidth}
                onChange={(ev) => setBandwidth(ev.target.value)}
              />
            </div>
            <div className="cp-field">
              <label className="cp-label">Restart policy</label>
              <select
                className="cp-select"
                value={restart}
                onChange={(ev) => setRestart(ev.target.value)}
              >
                <option value="unless-stopped">unless-stopped</option>
                <option value="always">always</option>
                <option value="on-failure">on-failure</option>
                <option value="no">no</option>
              </select>
            </div>
            <div className="cp-field">
              <label className="cp-label">Max schedule history</label>
              <input
                className="cp-input nums"
                type="number"
                min="1"
                max="1000"
                value={maxScheduleRuns}
                onChange={(ev) => setMaxScheduleRuns(ev.target.value)}
              />
            </div>
          </div>
        </div>

        <div className="cp-panel">
          <div className="cp-panel-hd">
            <span className="cp-panel-title">Configuration</span>
            <div className="cp-seg">
              <button
                type="button"
                className={yamlMode === "builder" ? "active-read" : ""}
                onClick={() => setYamlMode("builder")}
              >
                Visual builder
              </button>
              <button
                type="button"
                className={yamlMode === "raw" ? "active-read" : ""}
                onClick={() => {
                  if (yamlMode === "builder") setRawYaml(generatedYaml);
                  setYamlMode("raw");
                }}
              >
                Compose YAML
              </button>
            </div>
          </div>

          <div className="cp-panel-bd cp-col" style={{ gap: 14 }}>
            {yamlMode === "builder" ? (
              <>
                <div className="cp-col">
                  <div className="cp-between">
                    <span className="cp-label">Port bindings</span>
                    <button
                      type="button"
                      className="cp-btn cp-btn-sm"
                      onClick={() =>
                        setPorts((prev) => [...prev, { host: "", container: "", proto: "tcp" }])
                      }
                    >
                      <Plus size={12} />
                      <span>Add port</span>
                    </button>
                  </div>
                  {ports.length === 0 ? (
                    <span className="cp-hint">No published ports configured.</span>
                  ) : (
                    ports.map((p, idx) => (
                      <div key={idx} className="cp-row">
                        <input
                          className="cp-input nums"
                          placeholder="Host port (e.g. 25565)"
                          value={p.host}
                          onChange={(ev) =>
                            setPorts((prev) =>
                              prev.map((row, i) => (i === idx ? { ...row, host: ev.target.value } : row))
                            )
                          }
                        />
                        <span className="mono" style={{ color: "var(--txt-3)" }}>
                          :
                        </span>
                        <input
                          className="cp-input nums"
                          placeholder="Container port"
                          value={p.container}
                          onChange={(ev) =>
                            setPorts((prev) =>
                              prev.map((row, i) =>
                                i === idx ? { ...row, container: ev.target.value } : row
                              )
                            )
                          }
                        />
                        <select
                          className="cp-select"
                          style={{ width: 120 }}
                          value={p.proto}
                          onChange={(ev) =>
                            setPorts((prev) =>
                              prev.map((row, i) =>
                                i === idx
                                  ? { ...row, proto: ev.target.value as PortRow["proto"] }
                                  : row
                              )
                            )
                          }
                        >
                          <option value="tcp">tcp</option>
                          <option value="udp">udp</option>
                          <option value="tcp+udp">tcp+udp</option>
                        </select>
                        <button
                          type="button"
                          className="cp-btn cp-btn-sm cp-btn-danger cp-btn-icon"
                          onClick={() => setPorts((prev) => prev.filter((_, i) => i !== idx))}
                        >
                          <Trash2 size={13} />
                        </button>
                      </div>
                    ))
                  )}
                </div>

                <div className="cp-col">
                  <div className="cp-between">
                    <span className="cp-label">Environment variables</span>
                    <button
                      type="button"
                      className="cp-btn cp-btn-sm"
                      onClick={() => setEnvs((prev) => [...prev, { key: "", value: "" }])}
                    >
                      <Plus size={12} />
                      <span>Add variable</span>
                    </button>
                  </div>
                  {envs.length === 0 ? (
                    <span className="cp-hint">No environment overrides set.</span>
                  ) : (
                    envs.map((e, idx) => (
                      <div key={idx} className="cp-row">
                        <input
                          className="cp-input mono"
                          placeholder="KEY"
                          value={e.key}
                          onChange={(ev) =>
                            setEnvs((prev) =>
                              prev.map((row, i) => (i === idx ? { ...row, key: ev.target.value } : row))
                            )
                          }
                        />
                        <input
                          className="cp-input mono"
                          placeholder="value"
                          value={e.value}
                          onChange={(ev) =>
                            setEnvs((prev) =>
                              prev.map((row, i) => (i === idx ? { ...row, value: ev.target.value } : row))
                            )
                          }
                        />
                        <button
                          type="button"
                          className="cp-btn cp-btn-sm cp-btn-danger cp-btn-icon"
                          onClick={() => setEnvs((prev) => prev.filter((_, i) => i !== idx))}
                        >
                          <Trash2 size={13} />
                        </button>
                      </div>
                    ))
                  )}
                </div>

                <div className="cp-field">
                  <label className="cp-label">Generated service spec (preview)</label>
                  <pre
                    className="mono"
                    style={{
                      margin: 0,
                      padding: "10px 12px",
                      background: "var(--bg-inset)",
                      border: "1px solid var(--line)",
                      borderRadius: "var(--r-sm)",
                      fontSize: 12,
                      color: "var(--txt-2)",
                      overflowX: "auto",
                    }}
                  >
                    {generatedYaml}
                  </pre>
                </div>
              </>
            ) : (
              <CodeEditor value={rawYaml} onChange={setRawYaml} minHeight={260} />
            )}
          </div>
        </div>

        <div className="cp-row" style={{ justifyContent: "flex-end" }}>
          <button type="button" className="cp-btn" onClick={() => navigate("/")}>
            Cancel
          </button>
          <button type="submit" className="cp-btn cp-btn-primary" disabled={submitting}>
            {submitting ? "Deploying..." : "Deploy container"}
          </button>
        </div>
      </form>

      <Modal
        open={buildModal}
        onClose={() => setBuildModal(false)}
        title="Build from Dockerfile"
        footer={
          <>
            <button type="button" className="cp-btn" onClick={() => setBuildModal(false)}>
              Cancel
            </button>
            <button
              type="submit"
              form="build-df-form"
              className="cp-btn cp-btn-primary"
              disabled={building || !dockerfile}
            >
              {building ? "Building..." : "Build image"}
            </button>
          </>
        }
      >
        <form id="build-df-form" onSubmit={(ev) => void buildImage(ev)} className="cp-col">
          <div className="cp-field">
            <label className="cp-label">Target image tag</label>
            <input
              className="cp-input mono"
              value={buildTag}
              onChange={(ev) => setBuildTag(ev.target.value)}
              required
            />
          </div>
          <div className="cp-field">
            <label className="cp-label">Dockerfile</label>
            <input
              type="file"
              className="cp-input"
              onChange={(ev) => setDockerfile(ev.target.files?.[0] ?? null)}
              required
            />
          </div>
        </form>
      </Modal>
    </Shell>
  );
}
