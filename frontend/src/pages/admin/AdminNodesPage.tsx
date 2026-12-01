import React, { useCallback, useEffect, useState } from "react";
import {
  Activity,
  Copy,
  KeyRound,
  Plus,
  RefreshCw,
  Server,
  Terminal,
  Trash2,
  Wrench,
} from "lucide-react";
import type { ClusterNode, ContainerEngine, NodeConnectionMode, NodesListResponse } from "@sdk";
import { useToast } from "../../components/Toast";
import { ConfirmModal, Modal, StatusBadge } from "../../components/ui";
import { api, getErrorMessage } from "../../lib/api";
import { useAuth } from "../../lib/auth";
import { formatTime } from "../../lib/format";

export function AdminNodesPage() {
  const { hasWrite } = useAuth();
  const writable = hasWrite("containers.manage");
  const toast = useToast();

  const [data, setData] = useState<NodesListResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);

  const [createOpen, setCreateOpen] = useState(false);
  const [name, setName] = useState("");
  const [location, setLocation] = useState("eu-central");
  const [fqdn, setFqdn] = useState("");
  const [scheme, setScheme] = useState<"http" | "https">("http");
  const [daemonPort, setDaemonPort] = useState("8443");
  const [sftpPort, setSftpPort] = useState("2022");
  const [connMode, setConnMode] = useState<NodeConnectionMode>("tunnel");
  const [engine, setEngine] = useState<ContainerEngine>("docker");

  const [configModal, setConfigModal] = useState<{ title: string; env: string } | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<ClusterNode | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const res = await api.nodes.list();
      setData(res);
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setLoading(false);
    }
  }, [toast]);

  useEffect(() => {
    void load();
  }, [load]);

  const createNode = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (!name.trim()) return;
    setBusy(true);
    try {
      const res = await api.nodes.create({
        name: name.trim(),
        location: location.trim() || "default",
        fqdn: fqdn.trim(),
        scheme,
        daemon_port: Number(daemonPort) || 8443,
        sftp_port: Number(sftpPort) || 2022,
        connection_mode: connMode,
        engine,
      });
      toast.push(`Node "${name.trim()}" registered.`, "ok");
      setCreateOpen(false);
      setName("");
      setFqdn("");
      setConfigModal({
        title: `Deploy yunexal-node: ${res.uid}`,
        env: res.env_config,
      });
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const openConfig = async (node: ClusterNode) => {
    setBusy(true);
    try {
      const res = await api.nodes.config(node.id);
      setConfigModal({
        title: `Node configuration: ${node.name} (${res.uid})`,
        env: res.env_config,
      });
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const rotateToken = async (node: ClusterNode) => {
    setBusy(true);
    try {
      const res = await api.nodes.rotateToken(node.id);
      toast.push(`Rotated token for ${node.name}.`, "ok");
      setConfigModal({
        title: `New token for ${node.name}`,
        env: res.env_config,
      });
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const pingNode = async (node: ClusterNode) => {
    setBusy(true);
    try {
      await api.nodes.ping(node.id);
      toast.push(`${node.name}: healthy.`, "ok");
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
      void load();
    } finally {
      setBusy(false);
    }
  };

  const toggleMaintenance = async (node: ClusterNode) => {
    try {
      await api.nodes.update(node.id, {
        name: node.name,
        maintenance_mode: !node.maintenance_mode,
      });
      toast.push(
        `${node.name}: maintenance ${!node.maintenance_mode ? "enabled" : "disabled"}.`,
        "ok"
      );
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    }
  };

  const confirmDelete = async () => {
    if (!deleteTarget) return;
    setBusy(true);
    try {
      await api.nodes.delete(deleteTarget.id);
      toast.push(`Removed node ${deleteTarget.name}.`, "ok");
      setDeleteTarget(null);
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const nodes = data?.nodes ?? [];
  const onlineCount = nodes.filter((n) => n.status === "online" || n.tunnel_connected).length;
  const dockerCount = nodes.filter((n) => n.engine === "docker").length;
  const podmanCount = nodes.filter((n) => n.engine === "podman").length;

  return (
    <div className="cp-col" style={{ gap: 14 }}>
      <div className="cp-page-hd">
        <div>
          <h1 className="cp-page-title">Cluster Nodes</h1>
          <p className="cp-page-sub">
            Mixed Docker and Podman compute nodes over Direct API or NAT-friendly Outbound Reverse Tunnel.
          </p>
        </div>
        <div className="cp-row">
          <button type="button" className="cp-btn cp-btn-sm" onClick={() => void load()}>
            <RefreshCw size={12} />
            <span>Refresh</span>
          </button>
          {writable && (
            <button
              type="button"
              className="cp-btn cp-btn-sm cp-btn-primary"
              onClick={() => setCreateOpen(true)}
            >
              <Plus size={13} />
              <span>Add node</span>
            </button>
          )}
        </div>
      </div>

      <div className="cp-metrics">
        <div className="cp-metric">
          <span className="cp-metric-label">Panel Mode</span>
          <span className="cp-metric-value" style={{ textTransform: "uppercase" }}>
            {data?.panel_mode ?? "lite"}
          </span>
          <span className="cp-metric-sub">
            local engine: {data?.local_available ? data.local_engine : "none"}
          </span>
        </div>
        <div className="cp-metric">
          <span className="cp-metric-label">Cluster Nodes</span>
          <span className="cp-metric-value">{nodes.length}</span>
          <span className="cp-metric-sub">{onlineCount} online</span>
        </div>
        <div className="cp-metric">
          <span className="cp-metric-label">Docker Nodes</span>
          <span className="cp-metric-value">{dockerCount}</span>
          <span className="cp-metric-sub">docker.sock runtime</span>
        </div>
        <div className="cp-metric">
          <span className="cp-metric-label">Podman Nodes</span>
          <span className="cp-metric-value">{podmanCount}</span>
          <span className="cp-metric-sub">podman.socket runtime</span>
        </div>
      </div>

      <div className="cp-panel">
        <div className="cp-panel-hd">
          <span className="cp-panel-title">
            <Server size={14} />
            <span>Registered Nodes</span>
          </span>
        </div>
        <div className="cp-table-wrap">
          {loading ? (
            <div className="cp-empty">Loading cluster inventory...</div>
          ) : nodes.length === 0 ? (
            <div className="cp-empty">
              No remote nodes registered. Add a node to run distributed Docker or Podman hosts, or
              keep deploying locally in Lite mode.
            </div>
          ) : (
            <table className="cp-table">
              <thead>
                <tr>
                  <th>Node</th>
                  <th>Status</th>
                  <th>Engine / FS</th>
                  <th>Transport</th>
                  <th className="num">Capacity</th>
                  <th className="num">Servers</th>
                  <th>Last heartbeat</th>
                  {writable && <th style={{ width: 180 }}>Actions</th>}
                </tr>
              </thead>
              <tbody>
                {nodes.map((n) => (
                  <tr key={n.id}>
                    <td>
                      <div style={{ fontWeight: 600 }}>{n.name}</div>
                      <div className="mono" style={{ fontSize: 11, color: "var(--txt-3)" }}>
                        {n.uid} · {n.location}
                      </div>
                    </td>
                    <td>
                      <div className="cp-row" style={{ gap: 5 }}>
                        <StatusBadge
                          state={
                            n.status === "online" || n.tunnel_connected
                              ? "running"
                              : n.status === "pairing"
                              ? "paused"
                              : "exited"
                          }
                          label={n.tunnel_connected ? "tunnel online" : n.status}
                        />
                        {n.maintenance_mode && <span className="cp-badge cp-badge-warn">maint</span>}
                      </div>
                    </td>
                    <td>
                      <span className="cp-badge cp-badge-accent">{n.engine}</span>{" "}
                      {n.storage_fs && <span className="cp-badge">{n.storage_fs}</span>}
                      {n.runtime_version && (
                        <div className="mono" style={{ fontSize: 11, color: "var(--txt-3)", marginTop: 2 }}>
                          v{n.runtime_version}
                        </div>
                      )}
                    </td>
                    <td className="mono" style={{ fontSize: 12 }}>
                      {n.connection_mode === "tunnel"
                        ? "reverse-tunnel (NAT)"
                        : `${n.scheme}://${n.fqdn || "unset"}:${n.daemon_port}`}
                    </td>
                    <td className="num" style={{ fontSize: 12 }}>
                      {n.cpu_cores > 0 ? `${n.cpu_cores}C · ` : ""}
                      {n.memory_mb > 0 ? `${(n.memory_mb / 1024).toFixed(1)}G` : "—"}
                    </td>
                    <td className="num">{n.servers_count}</td>
                    <td className="nums" style={{ fontSize: 12, color: "var(--txt-2)" }}>
                      {formatTime(n.last_heartbeat_at)}
                    </td>
                    {writable && (
                      <td>
                        <div className="cp-row">
                          <button
                            type="button"
                            className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                            title="Ping /v1/health"
                            disabled={busy}
                            onClick={() => void pingNode(n)}
                          >
                            <Activity size={13} />
                          </button>
                          <button
                            type="button"
                            className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                            title="Show yunexal-node .env config"
                            onClick={() => void openConfig(n)}
                          >
                            <Terminal size={13} />
                          </button>
                          <button
                            type="button"
                            className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                            title="Rotate bearer token"
                            onClick={() => void rotateToken(n)}
                          >
                            <KeyRound size={13} />
                          </button>
                          <button
                            type="button"
                            className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                            title="Toggle maintenance mode"
                            onClick={() => void toggleMaintenance(n)}
                          >
                            <Wrench size={13} />
                          </button>
                          <button
                            type="button"
                            className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                            title="Delete node"
                            onClick={() => setDeleteTarget(n)}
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
        open={createOpen}
        onClose={() => setCreateOpen(false)}
        title="Register Cluster Node"
        wide
        footer={
          <>
            <button type="button" className="cp-btn" onClick={() => setCreateOpen(false)}>
              Cancel
            </button>
            <button type="submit" form="node-create-form" className="cp-btn cp-btn-primary" disabled={busy}>
              {busy ? "Creating..." : "Create & Generate Token"}
            </button>
          </>
        }
      >
        <form id="node-create-form" onSubmit={(ev) => void createNode(ev)} className="cp-col">
          <div className="cp-grid-2">
            <div className="cp-field">
              <label className="cp-label">Node name</label>
              <input
                className="cp-input"
                placeholder="eu-podman-01"
                value={name}
                onChange={(ev) => setName(ev.target.value)}
                required
                autoFocus
              />
            </div>
            <div className="cp-field">
              <label className="cp-label">Location tag</label>
              <input
                className="cp-input mono"
                value={location}
                onChange={(ev) => setLocation(ev.target.value)}
              />
            </div>
          </div>

          <div className="cp-grid-2">
            <div className="cp-field">
              <label className="cp-label">Container Engine</label>
              <select
                className="cp-select"
                value={engine}
                onChange={(ev) => setEngine(ev.target.value as ContainerEngine)}
              >
                <option value="docker">Docker (best ecosystem & Compose compatibility)</option>
                <option value="podman">Podman (daemonless, rootful podman.socket)</option>
                <option value="auto">Auto-detect on node</option>
              </select>
            </div>
            <div className="cp-field">
              <label className="cp-label">Connection Mode</label>
              <select
                className="cp-select"
                value={connMode}
                onChange={(ev) => setConnMode(ev.target.value as NodeConnectionMode)}
              >
                <option value="tunnel">Outbound Reverse Tunnel (NAT-friendly, no open node port)</option>
                <option value="direct">Direct HTTP/HTTPS API (Panel -&gt; Node :8443)</option>
              </select>
            </div>
          </div>

          {connMode === "direct" && (
            <div className="cp-grid-3">
              <div className="cp-field">
                <label className="cp-label">Scheme</label>
                <select
                  className="cp-select"
                  value={scheme}
                  onChange={(ev) => setScheme(ev.target.value as "http" | "https")}
                >
                  <option value="http">http</option>
                  <option value="https">https</option>
                </select>
              </div>
              <div className="cp-field">
                <label className="cp-label">Node FQDN or IP</label>
                <input
                  className="cp-input mono"
                  placeholder="10.20.0.131"
                  value={fqdn}
                  onChange={(ev) => setFqdn(ev.target.value)}
                  required={connMode === "direct"}
                />
              </div>
              <div className="cp-field">
                <label className="cp-label">Daemon Port</label>
                <input
                  className="cp-input nums"
                  type="number"
                  value={daemonPort}
                  onChange={(ev) => setDaemonPort(ev.target.value)}
                />
              </div>
            </div>
          )}

          <div className="cp-field" style={{ maxWidth: 180 }}>
            <label className="cp-label">Node SFTP Port</label>
            <input
              className="cp-input nums"
              type="number"
              value={sftpPort}
              onChange={(ev) => setSftpPort(ev.target.value)}
            />
          </div>
        </form>
      </Modal>

      <Modal
        open={configModal !== null}
        onClose={() => setConfigModal(null)}
        title={configModal?.title ?? "Node Configuration"}
        wide
      >
        <span className="cp-hint">
          Save this into <code>/opt/yunexal-panel/node.env</code> (or paste into the Yunexal OS
          installer when selecting <strong>Node only</strong>) and start <code>yunexal-node</code>.
        </span>
        <pre
          className="mono"
          style={{
            margin: 0,
            padding: 12,
            background: "var(--bg-inset)",
            border: "1px solid var(--line)",
            borderRadius: "var(--r-sm)",
            fontSize: 12,
            overflowX: "auto",
          }}
        >
          {configModal?.env}
        </pre>
        <div className="cp-row" style={{ justifyContent: "flex-end" }}>
          <button
            type="button"
            className="cp-btn cp-btn-primary"
            onClick={() => {
              if (!configModal) return;
              void navigator.clipboard.writeText(configModal.env);
              toast.push("Copied node.env to clipboard.", "ok");
            }}
          >
            <Copy size={13} />
            <span>Copy config</span>
          </button>
        </div>
      </Modal>

      <ConfirmModal
        open={deleteTarget !== null}
        onClose={() => setDeleteTarget(null)}
        onConfirm={confirmDelete}
        title="Delete node"
        message={`Unregister node "${deleteTarget?.name ?? ""}" from this control plane?`}
        confirmLabel="Delete"
        busy={busy}
      />
    </div>
  );
}
