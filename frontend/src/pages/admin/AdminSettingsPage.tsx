import React, { useEffect, useState } from "react";
import { Code2, Copy, Database, ExternalLink, HardDrive, Key, Shield } from "lucide-react";
import type { StorageDiskCandidate, StorageMountsResponse } from "@sdk";
import { useToast } from "../../components/Toast";
import { Modal } from "../../components/ui";
import { api, getErrorMessage } from "../../lib/api";
import { useAuth } from "../../lib/auth";
import { useAdmin } from "./AdminLayout";

export function AdminSettingsPage() {
  const { data, refresh } = useAdmin();
  const { hasWrite } = useAuth();
  const writable = hasWrite("panel.settings");
  const toast = useToast();

  const [busy, setBusy] = useState(false);
  const [quotaGb, setQuotaGb] = useState(data.settings.docker_default_quota || "0");
  const [sftpPort, setSftpPort] = useState(data.settings.sftp_port || "2022");
  const [apiKeyInput, setApiKeyInput] = useState("");
  const [storageStats, setStorageStats] = useState<Awaited<ReturnType<typeof api.admin.storageStats>> | null>(null);
  const [mounts, setMounts] = useState<StorageMountsResponse | null>(null);
  const [disks, setDisks] = useState<StorageDiskCandidate[]>([]);
  const [fixCmd, setFixCmd] = useState<string | null>(null);

  const [formatDisk, setFormatDisk] = useState<StorageDiskCandidate | null>(null);
  const [formatConfirm, setFormatConfirm] = useState("");

  useEffect(() => {
    api.admin.storageStats().then(setStorageStats).catch(() => {});
    api.admin.storageMounts(true).then(setMounts).catch(() => {});
    api.admin.storageDisks().then((r) => setDisks(r.disks)).catch(() => {});
  }, []);

  const setSetting = async (key: string, value: string, label: string) => {
    setBusy(true);
    try {
      await api.admin.setSetting(key, value);
      toast.push(`${label} updated.`, "ok");
      await refresh();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const toggleUfw = async () => {
    setBusy(true);
    try {
      const res = await api.admin.ufwToggle(!data.settings.ufw_enabled);
      if (res.needs_permission && res.fix_command) {
        setFixCmd(res.fix_command);
        return;
      }
      toast.push(`UFW ${!data.settings.ufw_enabled ? "enabled" : "disabled"}.`, "ok");
      await refresh();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const applyDaemonQuota = async (ev: React.FormEvent) => {
    ev.preventDefault();
    setBusy(true);
    try {
      const res = await api.admin.updateDockerDaemon(Number(quotaGb) || 0);
      if (res.needs_permission && res.fix_command) {
        setFixCmd(res.fix_command);
        return;
      }
      toast.push(res.message || "Daemon quota updated.", "ok");
      await refresh();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const generateApiKey = () => {
    const bytes = new Uint8Array(24);
    crypto.getRandomValues(bytes);
    const hex = Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
    setApiKeyInput(`ynx_${hex}`);
  };

  const saveApiKey = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (!apiKeyInput.trim()) return;
    await setSetting("service_api_key", apiKeyInput.trim(), "Service API key");
  };

  const runIntegrity = async () => {
    setBusy(true);
    try {
      const res = await api.admin.dbIntegrity();
      toast.push(`Integrity check complete: ${res.total_fixed} orphan record(s) cleaned.`, "ok");
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const runFormat = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (!formatDisk) return;
    setBusy(true);
    try {
      const res = await api.admin.changeDiskFs(formatDisk.device, "ext4", formatConfirm.trim());
      if (res.needs_permission && res.fix_command) {
        setFixCmd(res.fix_command);
        return;
      }
      toast.push(res.message || `Formatted ${formatDisk.device} as ext4.`, "ok");
      setFormatDisk(null);
      setFormatConfirm("");
      api.admin.storageMounts(true).then(setMounts).catch(() => {});
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const sdkSnippet = `import { YunexalClient } from "@yunexal/panel-sdk";

const client = new YunexalClient({
  baseUrl: "${window.location.origin}",
  apiKey: process.env.YUNEXAL_API_KEY,
  // Optional: act as a specific user subject to their RBAC role
  // actAs: "operator",
});

const { containers } = await client.servers.list();
await client.servers.restart(containers[0].db_id);`;

  return (
    <div className="cp-col" style={{ gap: 14 }}>
      <div className="cp-panel">
        <div className="cp-panel-hd">
          <span className="cp-panel-title">
            <Key size={14} />
            <span>Service API Key & TypeScript SDK</span>
          </span>
          <a
            href="/api/openapi.json"
            target="_blank"
            rel="noreferrer"
            className="cp-btn cp-btn-sm"
          >
            <ExternalLink size={12} />
            <span>OpenAPI 3.1 Spec</span>
          </a>
        </div>
        <div className="cp-panel-bd cp-col" style={{ gap: 12 }}>
          <div className="cp-row-wrap">
            <span className={`cp-badge ${data.settings.has_service_api_key ? "cp-badge-ok" : "cp-badge-warn"}`}>
              {data.settings.has_service_api_key ? "API key configured" : "No API key set"}
            </span>
            <span className="cp-hint">
              Send <code>Authorization: Bearer &lt;key&gt;</code> or <code>X-API-Key</code> on any{" "}
              <code>/api/*</code> route. Optional <code>X-Act-As: &lt;username|uid&gt;</code>{" "}
              scopes requests to that user&apos;s RBAC policy.
            </span>
          </div>

          {writable && (
            <form onSubmit={(ev) => void saveApiKey(ev)} className="cp-row-wrap">
              <input
                className="cp-input mono"
                style={{ maxWidth: 420 }}
                placeholder="Enter or generate a service API key..."
                value={apiKeyInput}
                onChange={(ev) => setApiKeyInput(ev.target.value)}
              />
              <button type="button" className="cp-btn" onClick={generateApiKey}>
                Generate
              </button>
              <button
                type="submit"
                className="cp-btn cp-btn-primary"
                disabled={busy || !apiKeyInput.trim()}
              >
                Save key
              </button>
              {apiKeyInput && (
                <button
                  type="button"
                  className="cp-btn"
                  onClick={() => {
                    void navigator.clipboard.writeText(apiKeyInput);
                    toast.push("Copied key to clipboard.", "ok");
                  }}
                >
                  <Copy size={13} />
                  <span>Copy</span>
                </button>
              )}
            </form>
          )}

          <div className="cp-field">
            <div className="cp-between">
              <span className="cp-label">
                <Code2 size={12} style={{ verticalAlign: -2, marginRight: 4 }} />
                @yunexal/panel-sdk quickstart
              </span>
              <button
                type="button"
                className="cp-btn cp-btn-sm cp-btn-ghost"
                onClick={() => {
                  void navigator.clipboard.writeText(sdkSnippet);
                  toast.push("Copied SDK snippet.", "ok");
                }}
              >
                <Copy size={12} />
                <span>Copy</span>
              </button>
            </div>
            <pre
              className="mono"
              style={{
                margin: 0,
                padding: 12,
                background: "var(--bg-inset)",
                border: "1px solid var(--line)",
                borderRadius: "var(--r-sm)",
                fontSize: 12,
                color: "var(--txt-2)",
                overflowX: "auto",
              }}
            >
              {sdkSnippet}
            </pre>
          </div>
        </div>
      </div>

      <div className="cp-grid-2">
        <div className="cp-panel">
          <div className="cp-panel-hd">
            <span className="cp-panel-title">
              <Shield size={14} />
              <span>Network & SFTP Controls</span>
            </span>
          </div>
          <div className="cp-panel-bd cp-col" style={{ gap: 12 }}>
            <div className="cp-between">
              <div>
                <div style={{ fontWeight: 550 }}>UFW Firewall Integration</div>
                <div className="cp-hint">Allow per-port firewall blocking on host ports.</div>
              </div>
              <label className="cp-switch">
                <input
                  type="checkbox"
                  checked={data.settings.ufw_enabled}
                  disabled={!writable || busy}
                  onChange={() => void toggleUfw()}
                />
              </label>
            </div>

            <div className="cp-between" style={{ borderTop: "1px solid var(--line-subtle)", paddingTop: 10 }}>
              <div>
                <div style={{ fontWeight: 550 }}>Traffic Shaping (tc)</div>
                <div className="cp-hint">Enable per-container Mbit/s rate caps.</div>
              </div>
              <label className="cp-switch">
                <input
                  type="checkbox"
                  checked={data.settings.bandwidth_enabled}
                  disabled={!writable || busy}
                  onChange={() =>
                    void setSetting(
                      "bandwidth_enabled",
                      data.settings.bandwidth_enabled ? "0" : "1",
                      "Bandwidth shaping"
                    )
                  }
                />
              </label>
            </div>

            <div className="cp-between" style={{ borderTop: "1px solid var(--line-subtle)", paddingTop: 10 }}>
              <div>
                <div style={{ fontWeight: 550 }}>Built-in SFTP Daemon</div>
                <div className="cp-hint">Requires restart after toggling or changing port.</div>
              </div>
              <label className="cp-switch">
                <input
                  type="checkbox"
                  checked={data.settings.sftp_enabled}
                  disabled={!writable || busy}
                  onChange={() =>
                    void setSetting(
                      "sftp_enabled",
                      data.settings.sftp_enabled ? "0" : "1",
                      "SFTP daemon"
                    )
                  }
                />
              </label>
            </div>

            <div className="cp-row">
              <input
                className="cp-input nums"
                style={{ width: 120 }}
                value={sftpPort}
                disabled={!writable}
                onChange={(ev) => setSftpPort(ev.target.value)}
              />
              {writable && (
                <button
                  type="button"
                  className="cp-btn"
                  disabled={busy}
                  onClick={() => void setSetting("sftp_port", sftpPort.trim(), "SFTP port")}
                >
                  Save SFTP port
                </button>
              )}
            </div>
          </div>
        </div>

        <div className="cp-panel">
          <div className="cp-panel-hd">
            <span className="cp-panel-title">
              <Database size={14} />
              <span>Storage Policy & Database</span>
            </span>
          </div>
          <div className="cp-panel-bd cp-col" style={{ gap: 12 }}>
            {storageStats && (
              <div className="cp-grid-2">
                <div className="cp-stat-cell">
                  <div className="cp-stat-cell-lbl">System ({storageStats.system.mount || "/"})</div>
                  <div className="cp-stat-cell-val">
                    {storageStats.system.used_gib ?? "—"} / {storageStats.system.total_gib ?? "—"} GiB
                  </div>
                </div>
                <div className="cp-stat-cell">
                  <div className="cp-stat-cell-lbl">Docker ({storageStats.docker.mount || "/var/lib/docker"})</div>
                  <div className="cp-stat-cell-val">
                    {storageStats.docker.used_gib ?? "—"} / {storageStats.docker.total_gib ?? "—"} GiB
                  </div>
                </div>
              </div>
            )}

            <form onSubmit={(ev) => void applyDaemonQuota(ev)} className="cp-row-wrap">
              <div className="cp-field" style={{ width: 180 }}>
                <label className="cp-label">Default quota (GB)</label>
                <input
                  className="cp-input nums"
                  type="number"
                  min={0}
                  value={quotaGb}
                  disabled={!writable}
                  onChange={(ev) => setQuotaGb(ev.target.value)}
                />
              </div>
              {writable && (
                <button
                  type="submit"
                  className="cp-btn"
                  style={{ alignSelf: "flex-end" }}
                  disabled={busy}
                >
                  Apply daemon quota
                </button>
              )}
            </form>

            <div className="cp-between" style={{ borderTop: "1px solid var(--line-subtle)", paddingTop: 10 }}>
              <div>
                <div style={{ fontWeight: 550 }}>Allow storage without prjquota</div>
                <div className="cp-hint">Bypass ext4+prjquota check when deploying containers.</div>
              </div>
              <label className="cp-switch">
                <input
                  type="checkbox"
                  checked={data.settings.storage_unsafe_override}
                  disabled={!writable || busy}
                  onChange={() =>
                    void setSetting(
                      "storage_unsafe_override",
                      data.settings.storage_unsafe_override ? "0" : "1",
                      "Storage safety override"
                    )
                  }
                />
              </label>
            </div>

            {writable && (
              <div className="cp-between" style={{ borderTop: "1px solid var(--line-subtle)", paddingTop: 10 }}>
                <div>
                  <div style={{ fontWeight: 550 }}>SQLite Integrity Check</div>
                  <div className="cp-hint">Prune orphaned ports, members, schedules, and env rows.</div>
                </div>
                <button type="button" className="cp-btn" disabled={busy} onClick={() => void runIntegrity()}>
                  Run check
                </button>
              </div>
            )}
          </div>
        </div>
      </div>

      {mounts && (
        <div className="cp-panel">
          <div className="cp-panel-hd">
            <span className="cp-panel-title">
              <HardDrive size={14} />
              <span>Detected Mounts</span>
            </span>
          </div>
          <div className="cp-table-wrap">
            <table className="cp-table">
              <thead>
                <tr>
                  <th>Mount</th>
                  <th>Device</th>
                  <th>FS</th>
                  <th>prjquota</th>
                  <th className="num">Free / Total</th>
                  <th>Status</th>
                </tr>
              </thead>
              <tbody>
                {mounts.mounts.map((m) => (
                  <tr key={`${m.device}-${m.mount}`}>
                    <td className="mono">{m.mount}</td>
                    <td className="mono" style={{ fontSize: 12, color: "var(--txt-3)" }}>
                      {m.device}
                    </td>
                    <td className="mono">{m.fs_type}</td>
                    <td>
                      <span className={`cp-badge ${m.has_prjquota ? "cp-badge-ok" : ""}`}>
                        {m.has_prjquota ? "yes" : "no"}
                      </span>
                    </td>
                    <td className="num">
                      {m.free_gib} / {m.total_gib} GiB
                    </td>
                    <td style={{ fontSize: 12, color: "var(--txt-2)" }}>
                      {m.selectable ? (
                        <span className="cp-badge cp-badge-ok">eligible</span>
                      ) : (
                        m.blocked_reason || "blocked"
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      )}

      {writable && disks.length > 0 && (
        <div className="cp-panel">
          <div className="cp-panel-hd">
            <span className="cp-panel-title">Non-system Block Devices</span>
          </div>
          <div className="cp-table-wrap">
            <table className="cp-table">
              <thead>
                <tr>
                  <th>Device</th>
                  <th>FS</th>
                  <th>Mountpoint</th>
                  <th className="num">Size</th>
                  <th style={{ width: 130 }} />
                </tr>
              </thead>
              <tbody>
                {disks.map((d) => (
                  <tr key={d.device}>
                    <td className="mono">{d.device}</td>
                    <td className="mono">{d.fs_type || "raw"}</td>
                    <td className="mono">{d.mountpoint || "—"}</td>
                    <td className="num">{d.size}</td>
                    <td>
                      <button
                        type="button"
                        className="cp-btn cp-btn-sm cp-btn-danger"
                        onClick={() => {
                          setFormatDisk(d);
                          setFormatConfirm("");
                        }}
                      >
                        Format ext4
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      )}

      <Modal
        open={formatDisk !== null}
        onClose={() => setFormatDisk(null)}
        title={`Format ${formatDisk?.device ?? ""} as ext4`}
        footer={
          <>
            <button type="button" className="cp-btn" onClick={() => setFormatDisk(null)}>
              Cancel
            </button>
            <button
              type="submit"
              form="fmt-disk-form"
              className="cp-btn cp-btn-danger"
              disabled={busy || formatConfirm.trim() !== `FORMAT ${formatDisk?.device}`}
            >
              Format device
            </button>
          </>
        }
      >
        <form id="fmt-disk-form" onSubmit={(ev) => void runFormat(ev)} className="cp-col">
          <div className="cp-alert cp-alert-err">
            This erases all data on <code>{formatDisk?.device}</code>. Type{" "}
            <code>FORMAT {formatDisk?.device}</code> to proceed.
          </div>
          <input
            className="cp-input mono"
            value={formatConfirm}
            onChange={(ev) => setFormatConfirm(ev.target.value)}
            placeholder={`FORMAT ${formatDisk?.device ?? ""}`}
            required
          />
        </form>
      </Modal>

      <Modal open={fixCmd !== null} onClose={() => setFixCmd(null)} title="Host permission command" wide>
        <pre
          className="mono"
          style={{
            margin: 0,
            padding: 12,
            background: "var(--bg-inset)",
            border: "1px solid var(--line)",
            borderRadius: "var(--r-sm)",
            overflowX: "auto",
            fontSize: 12,
          }}
        >
          {fixCmd}
        </pre>
      </Modal>
    </div>
  );
}
