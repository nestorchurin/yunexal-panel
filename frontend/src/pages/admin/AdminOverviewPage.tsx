import { useState } from "react";
import { Cpu, Download, HardDrive, RefreshCw, Server } from "lucide-react";
import type { UpdateCheckResponse } from "@sdk";
import { useToast } from "../../components/Toast";
import { ConfirmModal } from "../../components/ui";
import { api, getErrorMessage } from "../../lib/api";
import { useAuth } from "../../lib/auth";
import { useAdmin } from "./AdminLayout";

export function AdminOverviewPage() {
  const { data, refresh } = useAdmin();
  const { hasWrite } = useAuth();
  const toast = useToast();

  const [channel, setChannel] = useState<"stable" | "unstable">("stable");
  const [checking, setChecking] = useState(false);
  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResponse | null>(null);
  const [applyConfirm, setApplyConfirm] = useState(false);
  const [applying, setApplying] = useState(false);

  const checkUpdates = async (ch: "stable" | "unstable" = channel) => {
    setChecking(true);
    try {
      const res = await api.admin.checkUpdates(ch);
      setUpdateInfo(res);
      if (!res.ok && res.error) toast.push(res.error, "err");
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setChecking(false);
    }
  };

  const applyUpdate = async () => {
    if (!updateInfo?.download_url) return;
    setApplying(true);
    try {
      const res = await api.admin.applyUpdate(updateInfo.download_url, updateInfo.checksum_url);
      toast.push(res.message || "Binary replaced. Service restarting...", "ok");
      setApplyConfirm(false);
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setApplying(false);
    }
  };

  return (
    <div className="cp-col" style={{ gap: 14 }}>
      <div className="cp-page-hd">
        <div>
          <h1 className="cp-page-title">System Overview</h1>
          <p className="cp-page-sub">
            Host telemetry, Docker engine status, and panel update channel.
          </p>
        </div>
        <button type="button" className="cp-btn cp-btn-sm" onClick={() => void refresh()}>
          <RefreshCw size={13} />
          <span>Refresh</span>
        </button>
      </div>

      <div className="cp-metrics">
        <div className="cp-metric">
          <span className="cp-metric-label">Containers</span>
          <span className="cp-metric-value">{data.summary.total_containers}</span>
          <span className="cp-metric-sub">
            {data.summary.running_containers} running · {data.summary.stopped_containers} stopped
          </span>
        </div>
        <div className="cp-metric">
          <span className="cp-metric-label">Users</span>
          <span className="cp-metric-value">{data.summary.users_count}</span>
          <span className="cp-metric-sub">registered accounts</span>
        </div>
        <div className="cp-metric">
          <span className="cp-metric-label">Host RAM</span>
          <span className="cp-metric-value">
            {data.host.ram_used_gb} / {data.host.ram_total_gb} GiB
          </span>
          <span className="cp-metric-sub">
            swap {data.host.swap_used_gb} / {data.host.swap_total_gb} GiB
          </span>
        </div>
        <div className="cp-metric">
          <span className="cp-metric-label">Cluster Nodes</span>
          <span className="cp-metric-value">
            {data.summary.nodes_online ?? 0} / {data.summary.nodes_total ?? 0}
          </span>
          <span className="cp-metric-sub">
            mode: {data.panel.mode ?? "lite"} · {data.docker.engine ?? "docker"}
          </span>
        </div>
        <div className="cp-metric">
          <span className="cp-metric-label">Panel Process</span>
          <span className="cp-metric-value">{data.panel.memory_mb}</span>
          <span className="cp-metric-sub">
            v{data.panel.version} · {data.panel.listen_addr}
          </span>
        </div>
      </div>

      <div className="cp-grid-2">
        <div className="cp-panel">
          <div className="cp-panel-hd">
            <span className="cp-panel-title">
              <Cpu size={14} />
              <span>Host Node</span>
            </span>
          </div>
          <div className="cp-table-wrap">
            <table className="cp-table">
              <tbody>
                <tr>
                  <td style={{ color: "var(--txt-3)", width: 150 }}>Kernel</td>
                  <td className="mono">{data.host.kernel}</td>
                </tr>
                <tr>
                  <td style={{ color: "var(--txt-3)" }}>Uptime</td>
                  <td className="mono">{data.host.uptime}</td>
                </tr>
                <tr>
                  <td style={{ color: "var(--txt-3)" }}>Load average</td>
                  <td className="mono">{data.host.load_avg}</td>
                </tr>
                <tr>
                  <td style={{ color: "var(--txt-3)" }}>ZRAM</td>
                  <td className="mono">
                    {data.zram.active
                      ? `${data.zram.devices} dev · ${data.zram.orig_mb} -> ${data.zram.compr_mb} MiB (${data.zram.ratio}x, ${data.zram.algorithm})`
                      : "inactive"}
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
        </div>

        <div className="cp-panel">
          <div className="cp-panel-hd">
            <span className="cp-panel-title">
              <Server size={14} />
              <span>Container Engine ({data.docker.engine === "podman" ? "Podman" : "Docker"})</span>
            </span>
          </div>
          <div className="cp-table-wrap">
            <table className="cp-table">
              <tbody>
                <tr>
                  <td style={{ color: "var(--txt-3)", width: 150 }}>Version</td>
                  <td className="mono">
                    {data.docker.version} (API {data.docker.api_version})
                  </td>
                </tr>
                <tr>
                  <td style={{ color: "var(--txt-3)" }}>OS / Arch</td>
                  <td className="mono">
                    {data.docker.os} ({data.docker.arch})
                  </td>
                </tr>
                <tr>
                  <td style={{ color: "var(--txt-3)" }}>Resources</td>
                  <td className="mono">
                    {data.docker.cpus} vCPU · {data.docker.mem_gb} GiB
                  </td>
                </tr>
                <tr>
                  <td style={{ color: "var(--txt-3)" }}>Storage driver</td>
                  <td className="mono">{data.docker.storage_driver}</td>
                </tr>
              </tbody>
            </table>
          </div>
        </div>
      </div>

      <div className="cp-panel">
        <div className="cp-panel-hd">
          <span className="cp-panel-title">
            <HardDrive size={14} />
            <span>Update Center</span>
          </span>
          <div className="cp-row">
            <div className="cp-seg">
              {(["stable", "unstable"] as const).map((ch) => (
                <button
                  key={ch}
                  type="button"
                  className={channel === ch ? "active-read" : ""}
                  onClick={() => setChannel(ch)}
                >
                  {ch}
                </button>
              ))}
            </div>
            <button
              type="button"
              className="cp-btn cp-btn-sm cp-btn-primary"
              disabled={checking}
              onClick={() => void checkUpdates(channel)}
            >
              <RefreshCw size={12} />
              <span>{checking ? "Checking..." : "Check GitHub"}</span>
            </button>
          </div>
        </div>

        <div className="cp-panel-bd cp-col">
          {!updateInfo ? (
            <span className="cp-hint">
              Current build: <code className="mono">v{data.panel.version}</code>. Run a check to
              inspect the latest release or commit.
            </span>
          ) : !updateInfo.ok ? (
            <div className="cp-alert cp-alert-err">{updateInfo.error || "Update check failed."}</div>
          ) : updateInfo.channel === "unstable" ? (
            <div className="cp-col">
              <div className="cp-row-wrap">
                <span className="cp-badge">HEAD {updateInfo.latest_commit}</span>
                <span style={{ fontSize: 12.5 }}>{updateInfo.commit_message}</span>
              </div>
              {updateInfo.source_url && (
                <a
                  href={updateInfo.source_url}
                  target="_blank"
                  rel="noreferrer"
                  className="mono"
                  style={{ fontSize: 12, color: "var(--accent)" }}
                >
                  {updateInfo.source_url}
                </a>
              )}
            </div>
          ) : (
            <div className="cp-col">
              <div className="cp-between">
                <div className="cp-row">
                  <span className={`cp-badge ${updateInfo.has_update ? "cp-badge-warn" : "cp-badge-ok"}`}>
                    {updateInfo.has_update
                      ? `Update available: v${updateInfo.latest_version}`
                      : `Up to date (v${updateInfo.current_version})`}
                  </span>
                  {updateInfo.release_url && (
                    <a
                      href={updateInfo.release_url}
                      target="_blank"
                      rel="noreferrer"
                      className="mono"
                      style={{ fontSize: 12, color: "var(--accent)" }}
                    >
                      Release notes
                    </a>
                  )}
                </div>
                {updateInfo.has_update &&
                  updateInfo.can_auto_apply &&
                  updateInfo.download_url &&
                  hasWrite("panel.update") && (
                    <button
                      type="button"
                      className="cp-btn cp-btn-sm cp-btn-ok"
                      onClick={() => setApplyConfirm(true)}
                    >
                      <Download size={13} />
                      <span>Download & Apply (SHA-256)</span>
                    </button>
                  )}
              </div>
              {updateInfo.changelog && (
                <pre
                  className="mono"
                  style={{
                    margin: 0,
                    padding: 10,
                    background: "var(--bg-inset)",
                    border: "1px solid var(--line)",
                    borderRadius: "var(--r-sm)",
                    fontSize: 12,
                    color: "var(--txt-2)",
                    whiteSpace: "pre-wrap",
                    maxHeight: 200,
                    overflowY: "auto",
                  }}
                >
                  {updateInfo.changelog}
                </pre>
              )}
            </div>
          )}
        </div>
      </div>

      <ConfirmModal
        open={applyConfirm}
        onClose={() => setApplyConfirm(false)}
        onConfirm={applyUpdate}
        title="Apply panel binary update"
        message={
          <>
            Download <code>v{updateInfo?.latest_version}</code>, verify its SHA-256 digest, replace
            the executable, and trigger a service restart?
          </>
        }
        confirmLabel="Apply update"
        danger={false}
        busy={applying}
      />
    </div>
  );
}
