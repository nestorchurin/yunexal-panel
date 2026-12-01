import React, { useCallback, useEffect, useState } from "react";
import {
  CalendarClock,
  ChevronDown,
  ChevronRight,
  Pencil,
  Play,
  Plus,
  Trash2,
} from "lucide-react";
import type { ScheduleItem, ScheduleRun, ScheduleScriptStep, ScheduleTaskType } from "@sdk";
import { useToast } from "../../components/Toast";
import { ConfirmModal, Modal, StatusBadge } from "../../components/ui";
import { api, getErrorMessage } from "../../lib/api";
import { formatTime } from "../../lib/format";
import { useServer } from "./ServerLayout";

export function SchedulesPage() {
  const { server, canWrite } = useServer();
  const toast = useToast();
  const writable = canWrite("schedules");

  const [items, setItems] = useState<ScheduleItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [expandedId, setExpandedId] = useState<number | null>(null);
  const [runs, setRuns] = useState<Record<number, ScheduleRun[]>>({});
  const [modalOpen, setModalOpen] = useState(false);
  const [editing, setEditing] = useState<ScheduleItem | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<ScheduleItem | null>(null);
  const [busy, setBusy] = useState(false);

  const [name, setName] = useState("");
  const [cron, setCron] = useState("0 4 * * *");
  const [taskType, setTaskType] = useState<ScheduleTaskType>("command");
  const [payload, setPayload] = useState("");
  const [steps, setSteps] = useState<ScheduleScriptStep[]>([{ type: "command", cmd: "" }]);
  const [enabled, setEnabled] = useState(true);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const res = await api.schedules.list(server.id);
      setItems(res.schedules);
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setLoading(false);
    }
  }, [server.id, toast]);

  useEffect(() => {
    void load();
  }, [load]);

  const loadRuns = async (scheduleId: number) => {
    try {
      const res = await api.schedules.runs(server.id, scheduleId);
      setRuns((prev) => ({ ...prev, [scheduleId]: res.runs }));
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    }
  };

  const openCreate = () => {
    setEditing(null);
    setName("");
    setCron("0 4 * * *");
    setTaskType("command");
    setPayload("");
    setSteps([{ type: "command", cmd: "" }]);
    setEnabled(true);
    setModalOpen(true);
  };

  const openEdit = (item: ScheduleItem) => {
    setEditing(item);
    setName(item.name);
    setCron(item.cron_expression);
    setTaskType(item.task_type);
    setEnabled(item.enabled);
    if (item.task_type === "script") {
      try {
        const parsed = JSON.parse(item.task_payload) as ScheduleScriptStep[];
        setSteps(Array.isArray(parsed) && parsed.length ? parsed : [{ type: "command", cmd: "" }]);
      } catch {
        setSteps([{ type: "command", cmd: "" }]);
      }
      setPayload("");
    } else {
      setPayload(item.task_payload);
      setSteps([{ type: "command", cmd: "" }]);
    }
    setModalOpen(true);
  };

  const saveSchedule = async (ev: React.FormEvent) => {
    ev.preventDefault();
    const taskPayload =
      taskType === "script"
        ? JSON.stringify(steps)
        : taskType === "power"
        ? payload || "restart"
        : taskType === "backup"
        ? payload || "scheduled"
        : payload;

    setBusy(true);
    try {
      const body = {
        name: name.trim(),
        cron_expression: cron.trim(),
        task_type: taskType,
        task_payload: taskPayload,
        enabled,
      };
      if (editing) {
        await api.schedules.update(server.id, editing.id, body);
        toast.push("Schedule updated.", "ok");
      } else {
        await api.schedules.create(server.id, body);
        toast.push("Schedule created.", "ok");
      }
      setModalOpen(false);
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const toggleItem = async (item: ScheduleItem) => {
    try {
      await api.schedules.toggle(server.id, item.id, !item.enabled);
      void load();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    }
  };

  const runNow = async (item: ScheduleItem) => {
    try {
      await api.schedules.runNow(server.id, item.id);
      toast.push(`Triggered "${item.name}".`, "ok");
      if (expandedId === item.id) {
        window.setTimeout(() => void loadRuns(item.id), 1200);
      }
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    }
  };

  const confirmDelete = async () => {
    if (!deleteTarget) return;
    setBusy(true);
    try {
      await api.schedules.delete(server.id, deleteTarget.id);
      toast.push(`Deleted "${deleteTarget.name}".`, "ok");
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
      <div className="cp-panel">
        <div className="cp-panel-hd">
          <span className="cp-panel-title">
            <CalendarClock size={14} />
            <span>Scheduled Tasks</span>
          </span>
          {writable && (
            <button type="button" className="cp-btn cp-btn-sm cp-btn-primary" onClick={openCreate}>
              <Plus size={13} />
              <span>New schedule</span>
            </button>
          )}
        </div>

        <div className="cp-table-wrap">
          {loading ? (
            <div className="cp-empty">Loading schedules...</div>
          ) : items.length === 0 ? (
            <div className="cp-empty">No schedules configured for this server.</div>
          ) : (
            <table className="cp-table">
              <thead>
                <tr>
                  <th style={{ width: 28 }} />
                  <th>Name</th>
                  <th>Cron (UTC)</th>
                  <th>Type</th>
                  <th>Next run</th>
                  <th>Enabled</th>
                  <th style={{ width: 150 }}>Actions</th>
                </tr>
              </thead>
              <tbody>
                {items.map((item) => {
                  const open = expandedId === item.id;
                  const itemRuns = runs[item.id];
                  return (
                    <React.Fragment key={item.id}>
                      <tr>
                        <td>
                          <button
                            type="button"
                            className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                            onClick={() => {
                              if (open) {
                                setExpandedId(null);
                              } else {
                                setExpandedId(item.id);
                                void loadRuns(item.id);
                              }
                            }}
                          >
                            {open ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
                          </button>
                        </td>
                        <td style={{ fontWeight: 550 }}>{item.name}</td>
                        <td className="mono">{item.cron_expression}</td>
                        <td>
                          <span className="cp-badge">{item.task_type}</span>
                        </td>
                        <td className="nums" style={{ fontSize: 12, color: "var(--txt-2)" }}>
                          {formatTime(item.next_run_at)}
                        </td>
                        <td>
                          <label className="cp-switch">
                            <input
                              type="checkbox"
                              checked={item.enabled}
                              disabled={!writable}
                              onChange={() => void toggleItem(item)}
                            />
                          </label>
                        </td>
                        <td>
                          <div className="cp-row">
                            {writable && (
                              <>
                                <button
                                  type="button"
                                  className="cp-btn cp-btn-sm cp-btn-ok cp-btn-icon"
                                  title="Run now"
                                  onClick={() => void runNow(item)}
                                >
                                  <Play size={12} />
                                </button>
                                <button
                                  type="button"
                                  className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                                  title="Edit"
                                  onClick={() => openEdit(item)}
                                >
                                  <Pencil size={13} />
                                </button>
                                <button
                                  type="button"
                                  className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                                  title="Delete"
                                  onClick={() => setDeleteTarget(item)}
                                >
                                  <Trash2 size={13} style={{ color: "var(--err)" }} />
                                </button>
                              </>
                            )}
                          </div>
                        </td>
                      </tr>
                      {open && (
                        <tr>
                          <td colSpan={7} style={{ background: "var(--bg-inset)", padding: 12 }}>
                            <div className="cp-between" style={{ marginBottom: 8 }}>
                              <span className="cp-label">Recent executions</span>
                              <button
                                type="button"
                                className="cp-btn cp-btn-sm"
                                onClick={() => void loadRuns(item.id)}
                              >
                                Reload runs
                              </button>
                            </div>
                            {!itemRuns ? (
                              <div className="cp-hint">Loading history...</div>
                            ) : itemRuns.length === 0 ? (
                              <div className="cp-hint">No runs recorded yet.</div>
                            ) : (
                              <table className="cp-table">
                                <thead>
                                  <tr>
                                    <th>Started</th>
                                    <th>Status</th>
                                    <th>Output</th>
                                  </tr>
                                </thead>
                                <tbody>
                                  {itemRuns.slice(0, 15).map((r) => (
                                    <tr key={r.id}>
                                      <td className="nums" style={{ fontSize: 12 }}>
                                        {formatTime(r.started_at)}
                                      </td>
                                      <td>
                                        <StatusBadge
                                          state={
                                            r.status === "ok" || r.status === "success"
                                              ? "running"
                                              : r.status === "running"
                                              ? "paused"
                                              : "exited"
                                          }
                                          label={r.status}
                                        />
                                      </td>
                                      <td
                                        className="mono"
                                        style={{
                                          fontSize: 11.5,
                                          color: "var(--txt-2)",
                                          maxWidth: 500,
                                          whiteSpace: "pre-wrap",
                                        }}
                                      >
                                        {r.output || "—"}
                                      </td>
                                    </tr>
                                  ))}
                                </tbody>
                              </table>
                            )}
                          </td>
                        </tr>
                      )}
                    </React.Fragment>
                  );
                })}
              </tbody>
            </table>
          )}
        </div>
      </div>

      <Modal
        open={modalOpen}
        onClose={() => setModalOpen(false)}
        title={editing ? `Edit schedule: ${editing.name}` : "New schedule"}
        wide
        footer={
          <>
            <button type="button" className="cp-btn" onClick={() => setModalOpen(false)}>
              Cancel
            </button>
            <button type="submit" form="sched-form" className="cp-btn cp-btn-primary" disabled={busy}>
              {busy ? "Saving..." : "Save schedule"}
            </button>
          </>
        }
      >
        <form id="sched-form" onSubmit={(ev) => void saveSchedule(ev)} className="cp-col">
          <div className="cp-grid-2">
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
              <label className="cp-label">Cron expression (min hour dom mon dow)</label>
              <input
                className="cp-input mono"
                value={cron}
                onChange={(ev) => setCron(ev.target.value)}
                placeholder="0 4 * * *"
                required
              />
            </div>
          </div>

          <div className="cp-grid-2">
            <div className="cp-field">
              <label className="cp-label">Task type</label>
              <select
                className="cp-select"
                value={taskType}
                onChange={(ev) => {
                  const t = ev.target.value as ScheduleTaskType;
                  setTaskType(t);
                  if (t === "power" && !["start", "stop", "restart", "kill"].includes(payload)) {
                    setPayload("restart");
                  }
                }}
              >
                <option value="command">Console command</option>
                <option value="power">Power action</option>
                <option value="backup">Create backup</option>
                <option value="script">Multi-step script</option>
              </select>
            </div>

            <div className="cp-field" style={{ justifyContent: "flex-end" }}>
              <label className="cp-switch">
                <input
                  type="checkbox"
                  checked={enabled}
                  onChange={(ev) => setEnabled(ev.target.checked)}
                />
                <span>Enabled</span>
              </label>
            </div>
          </div>

          {taskType === "command" && (
            <div className="cp-field">
              <label className="cp-label">Command</label>
              <input
                className="cp-input mono"
                placeholder="say Scheduled restart in 5m"
                value={payload}
                onChange={(ev) => setPayload(ev.target.value)}
                required
              />
            </div>
          )}

          {taskType === "power" && (
            <div className="cp-field">
              <label className="cp-label">Action</label>
              <select
                className="cp-select"
                value={payload || "restart"}
                onChange={(ev) => setPayload(ev.target.value)}
              >
                <option value="start">start</option>
                <option value="stop">stop</option>
                <option value="restart">restart</option>
                <option value="kill">kill</option>
              </select>
            </div>
          )}

          {taskType === "backup" && (
            <div className="cp-field">
              <label className="cp-label">Backup prefix</label>
              <input
                className="cp-input mono"
                placeholder="scheduled"
                value={payload}
                onChange={(ev) => setPayload(ev.target.value)}
              />
            </div>
          )}

          {taskType === "script" && (
            <div className="cp-col">
              <div className="cp-between">
                <span className="cp-label">Ordered steps</span>
                <button
                  type="button"
                  className="cp-btn cp-btn-sm"
                  onClick={() => setSteps((prev) => [...prev, { type: "command", cmd: "" }])}
                >
                  <Plus size={12} />
                  <span>Add step</span>
                </button>
              </div>
              {steps.map((st, idx) => (
                <div key={idx} className="cp-row">
                  <select
                    className="cp-select"
                    style={{ width: 130 }}
                    value={st.type}
                    onChange={(ev) => {
                      const nextType = ev.target.value as ScheduleScriptStep["type"];
                      setSteps((prev) =>
                        prev.map((row, i) =>
                          i === idx
                            ? nextType === "command"
                              ? { type: "command", cmd: "" }
                              : nextType === "power"
                              ? { type: "power", action: "restart" }
                              : nextType === "backup"
                              ? { type: "backup", prefix: "scheduled" }
                              : { type: "delay", seconds: 10 }
                            : row
                        )
                      );
                    }}
                  >
                    <option value="command">command</option>
                    <option value="power">power</option>
                    <option value="backup">backup</option>
                    <option value="delay">delay</option>
                  </select>

                  {st.type === "command" && (
                    <input
                      className="cp-input mono"
                      placeholder="Command..."
                      value={st.cmd ?? ""}
                      onChange={(ev) =>
                        setSteps((prev) =>
                          prev.map((row, i) => (i === idx ? { ...row, cmd: ev.target.value } : row))
                        )
                      }
                    />
                  )}
                  {st.type === "power" && (
                    <select
                      className="cp-select"
                      value={st.action ?? "restart"}
                      onChange={(ev) =>
                        setSteps((prev) =>
                          prev.map((row, i) =>
                            i === idx
                              ? { ...row, action: ev.target.value as ScheduleScriptStep["action"] }
                              : row
                          )
                        )
                      }
                    >
                      <option value="start">start</option>
                      <option value="stop">stop</option>
                      <option value="restart">restart</option>
                      <option value="kill">kill</option>
                    </select>
                  )}
                  {st.type === "backup" && (
                    <input
                      className="cp-input mono"
                      placeholder="Backup prefix"
                      value={st.prefix ?? ""}
                      onChange={(ev) =>
                        setSteps((prev) =>
                          prev.map((row, i) =>
                            i === idx ? { ...row, prefix: ev.target.value } : row
                          )
                        )
                      }
                    />
                  )}
                  {st.type === "delay" && (
                    <input
                      className="cp-input nums"
                      type="number"
                      min={1}
                      max={3600}
                      placeholder="Seconds"
                      value={st.seconds ?? 10}
                      onChange={(ev) =>
                        setSteps((prev) =>
                          prev.map((row, i) =>
                            i === idx ? { ...row, seconds: Number(ev.target.value) } : row
                          )
                        )
                      }
                    />
                  )}

                  <button
                    type="button"
                    className="cp-btn cp-btn-sm cp-btn-danger cp-btn-icon"
                    disabled={steps.length <= 1}
                    onClick={() => setSteps((prev) => prev.filter((_, i) => i !== idx))}
                  >
                    <Trash2 size={12} />
                  </button>
                </div>
              ))}
            </div>
          )}
        </form>
      </Modal>

      <ConfirmModal
        open={deleteTarget !== null}
        onClose={() => setDeleteTarget(null)}
        onConfirm={confirmDelete}
        title="Delete schedule"
        message={`Delete schedule "${deleteTarget?.name ?? ""}" and its execution history?`}
        confirmLabel="Delete"
        busy={busy}
      />
    </div>
  );
}
