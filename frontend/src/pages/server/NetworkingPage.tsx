import React, { useCallback, useEffect, useState } from "react";
import { Gauge, Network, Plus, ShieldAlert, ShieldCheck, Trash2 } from "lucide-react";
import type { PortEntry, ServerNetworkingResponse } from "@sdk";
import { useToast } from "../../components/Toast";
import { ConfirmModal, Modal } from "../../components/ui";
import { api, getErrorMessage } from "../../lib/api";
import { useServer } from "./ServerLayout";

export function NetworkingPage() {
  const { server, canWrite } = useServer();
  const toast = useToast();
  const writable = canWrite("networking");

  const [data, setData] = useState<ServerNetworkingResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [hostPort, setHostPort] = useState("");
  const [containerPort, setContainerPort] = useState("");
  const [portTag, setPortTag] = useState("");
  const [bwInput, setBwInput] = useState("");
  const [busy, setBusy] = useState(false);
  const [removeTarget, setRemoveTarget] = useState<PortEntry | null>(null);
  const [tagDrafts, setTagDrafts] = useState<Record<string, string>>({});
  const [sudoFixCmd, setSudoFixCmd] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const res = await api.networking.get(server.id);
      setData(res);
      setBwInput(res.bandwidth_mbit ? String(res.bandwidth_mbit) : "");
      const drafts: Record<string, string> = {};
      for (const p of res.ports) {
        drafts[`${p.host_port}:${p.container_port}`] = p.tag;
      }
      setTagDrafts(drafts);
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setLoading(false);
    }
  }, [server.id, toast]);

  useEffect(() => {
    void load();
  }, [load]);

  const addPort = async (ev: React.FormEvent) => {
    ev.preventDefault();
    const hp = Number(hostPort);
    const cp = Number(containerPort);
    if (!hp || !cp) return;
    setBusy(true);
    try {
      await api.networking.addPort(server.id, hp, cp, portTag.trim());
      setHostPort("");
      setContainerPort("");
      setPortTag("");
      toast.push(`Bound ${hp} -> ${cp}.`, "ok");
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const removePort = async () => {
    if (!removeTarget) return;
    setBusy(true);
    try {
      await api.networking.removePort(server.id, removeTarget.host_port, removeTarget.container_port);
      toast.push(`Removed port ${removeTarget.host_port}.`, "ok");
      setRemoveTarget(null);
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const saveTag = async (p: PortEntry) => {
    const key = `${p.host_port}:${p.container_port}`;
    const nextTag = (tagDrafts[key] ?? "").trim();
    if (nextTag === p.tag) return;
    try {
      await api.networking.tagPort(server.id, p.host_port, p.container_port, nextTag);
      toast.push("Port tag updated.", "ok");
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    }
  };

  const togglePort = async (p: PortEntry) => {
    setBusy(true);
    try {
      await api.networking.togglePort(server.id, p.host_port, p.container_port, !p.enabled);
      toast.push(`Port ${p.host_port} ${!p.enabled ? "enabled" : "disabled"}.`, "ok");
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const toggleUfw = async (p: PortEntry) => {
    setBusy(true);
    try {
      const res = await api.networking.toggleUfw(
        server.id,
        p.host_port,
        p.container_port,
        !p.ufw_blocked
      );
      if (res.needs_permission && res.fix_command) {
        setSudoFixCmd(res.fix_command);
        return;
      }
      toast.push(
        `UFW rule for ${p.host_port}: ${!p.ufw_blocked ? "blocked" : "allowed"}.`,
        "ok"
      );
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const saveBandwidth = async (ev: React.FormEvent) => {
    ev.preventDefault();
    const val = bwInput.trim() === "" || Number(bwInput) <= 0 ? null : Number(bwInput);
    setBusy(true);
    try {
      await api.networking.setBandwidth(server.id, val);
      toast.push(val ? `Bandwidth capped at ${val} Mbit/s.` : "Bandwidth limit removed.", "ok");
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  if (loading) {
    return (
      <div className="cp-panel">
        <div className="cp-empty">Loading network configuration...</div>
      </div>
    );
  }

  return (
    <div className="cp-col" style={{ gap: 14 }}>
      <div className="cp-panel">
        <div className="cp-panel-hd">
          <span className="cp-panel-title">
            <Network size={14} />
            <span>Port Allocations</span>
          </span>
        </div>

        <div className="cp-table-wrap">
          {!data || data.ports.length === 0 ? (
            <div className="cp-empty">No port allocations configured.</div>
          ) : (
            <table className="cp-table">
              <thead>
                <tr>
                  <th>Host</th>
                  <th>Container</th>
                  <th>Tag</th>
                  <th>Active</th>
                  {data.ufw_enabled && <th>Firewall</th>}
                  {writable && <th style={{ width: 64 }} />}
                </tr>
              </thead>
              <tbody>
                {data.ports.map((p) => {
                  const key = `${p.host_port}:${p.container_port}`;
                  return (
                    <tr key={key}>
                      <td className="mono">{p.host_port}</td>
                      <td className="mono">{p.container_port}</td>
                      <td style={{ maxWidth: 220 }}>
                        {writable ? (
                          <input
                            className="cp-input"
                            style={{ height: 26, padding: "2px 7px", fontSize: 12 }}
                            value={tagDrafts[key] ?? ""}
                            placeholder="Label..."
                            onChange={(ev) =>
                              setTagDrafts((prev) => ({ ...prev, [key]: ev.target.value }))
                            }
                            onBlur={() => void saveTag(p)}
                            onKeyDown={(ev) => {
                              if (ev.key === "Enter") (ev.target as HTMLInputElement).blur();
                            }}
                          />
                        ) : (
                          <span>{p.tag || "—"}</span>
                        )}
                      </td>
                      <td>
                        <label className="cp-switch">
                          <input
                            type="checkbox"
                            checked={p.enabled}
                            disabled={!writable || busy}
                            onChange={() => void togglePort(p)}
                          />
                          <span className="mono" style={{ fontSize: 11.5, color: "var(--txt-2)" }}>
                            {p.enabled ? "bound" : "disabled"}
                          </span>
                        </label>
                      </td>
                      {data.ufw_enabled && (
                        <td>
                          <button
                            type="button"
                            className={`cp-btn cp-btn-sm ${p.ufw_blocked ? "cp-btn-danger" : "cp-btn-ok"}`}
                            disabled={!writable || busy}
                            onClick={() => void toggleUfw(p)}
                          >
                            {p.ufw_blocked ? <ShieldAlert size={12} /> : <ShieldCheck size={12} />}
                            <span>{p.ufw_blocked ? "Blocked" : "Allowed"}</span>
                          </button>
                        </td>
                      )}
                      {writable && (
                        <td>
                          <button
                            type="button"
                            className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                            onClick={() => setRemoveTarget(p)}
                            title="Remove port"
                          >
                            <Trash2 size={13} style={{ color: "var(--err)" }} />
                          </button>
                        </td>
                      )}
                    </tr>
                  );
                })}
              </tbody>
            </table>
          )}
        </div>

        {writable && (
          <form
            onSubmit={(ev) => void addPort(ev)}
            style={{
              padding: "12px 14px",
              borderTop: "1px solid var(--line)",
              display: "flex",
              gap: 8,
              flexWrap: "wrap",
              alignItems: "flex-end",
            }}
          >
            <div className="cp-field" style={{ width: 130 }}>
              <label className="cp-label">Host port</label>
              <input
                className="cp-input nums"
                type="number"
                min={1}
                max={65535}
                value={hostPort}
                onChange={(ev) => setHostPort(ev.target.value)}
                required
              />
            </div>
            <div className="cp-field" style={{ width: 130 }}>
              <label className="cp-label">Container port</label>
              <input
                className="cp-input nums"
                type="number"
                min={1}
                max={65535}
                value={containerPort}
                onChange={(ev) => setContainerPort(ev.target.value)}
                required
              />
            </div>
            <div className="cp-field" style={{ flex: "1 1 180px" }}>
              <label className="cp-label">Tag (optional)</label>
              <input
                className="cp-input"
                placeholder="HTTP, RCON, Game..."
                value={portTag}
                onChange={(ev) => setPortTag(ev.target.value)}
              />
            </div>
            <button type="submit" className="cp-btn cp-btn-primary" disabled={busy}>
              <Plus size={13} />
              <span>Bind port</span>
            </button>
          </form>
        )}
      </div>

      {data?.bandwidth_enabled && (
        <div className="cp-panel">
          <div className="cp-panel-hd">
            <span className="cp-panel-title">
              <Gauge size={14} />
              <span>Bandwidth Shaping (tc)</span>
            </span>
          </div>
          <form onSubmit={(ev) => void saveBandwidth(ev)} className="cp-panel-bd cp-row-wrap">
            <div className="cp-field" style={{ width: 220 }}>
              <label className="cp-label">Rate limit (Mbit/s)</label>
              <input
                className="cp-input nums"
                type="number"
                min={0}
                placeholder="Unlimited"
                value={bwInput}
                disabled={!writable}
                onChange={(ev) => setBwInput(ev.target.value)}
              />
            </div>
            {writable && (
              <button
                type="submit"
                className="cp-btn cp-btn-primary"
                style={{ alignSelf: "flex-end" }}
                disabled={busy}
              >
                Apply limit
              </button>
            )}
          </form>
        </div>
      )}

      <ConfirmModal
        open={removeTarget !== null}
        onClose={() => setRemoveTarget(null)}
        onConfirm={removePort}
        title="Remove port binding"
        message={
          <>
            Remove binding{" "}
            <code className="mono">
              {removeTarget?.host_port}:{removeTarget?.container_port}
            </code>
            ? The container will be recreated with updated bindings.
          </>
        }
        confirmLabel="Remove"
        busy={busy}
      />

      <Modal
        open={sudoFixCmd !== null}
        onClose={() => setSudoFixCmd(null)}
        title="UFW sudoers permission required"
        wide
      >
        <div className="cp-alert cp-alert-warn">
          The panel service lacks passwordless sudo access for UFW. Run this on the host:
        </div>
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
          {sudoFixCmd}
        </pre>
      </Modal>
    </div>
  );
}
