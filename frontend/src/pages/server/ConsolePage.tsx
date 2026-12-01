import React, { useEffect, useRef, useState } from "react";
import { Terminal as XTerm } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import { Plus, Send, Trash2, Wifi, WifiOff } from "lucide-react";
import type { ConsoleConnection, ConsoleStatsFrame, ServerDiskResponse } from "@sdk";
import { useToast } from "../../components/Toast";
import { Modal, Sparkline } from "../../components/ui";
import { api } from "../../lib/api";
import { formatBytes, formatRate } from "../../lib/format";
import { useServer } from "./ServerLayout";

interface MacroItem {
  id: string;
  label: string;
  command: string;
}

const MAX_POINTS = 48;

export function ConsolePage() {
  const { server, updateState, canWrite } = useServer();
  const toast = useToast();
  const termHostRef = useRef<HTMLDivElement>(null);
  const xtermRef = useRef<XTerm | null>(null);
  const connRef = useRef<ConsoleConnection | null>(null);
  const prevNetRef = useRef<{ rx: number; tx: number; read: number; write: number } | null>(null);

  const [connected, setConnected] = useState(false);
  const [command, setCommand] = useState("");
  const [history, setHistory] = useState<string[]>([]);
  const [histIdx, setHistIdx] = useState(-1);
  const [latest, setLatest] = useState<ConsoleStatsFrame | null>(null);
  const [cpuSeries, setCpuSeries] = useState<number[]>([]);
  const [ramSeries, setRamSeries] = useState<number[]>([]);
  const [netSeries, setNetSeries] = useState<number[]>([]);
  const [blkSeries, setBlkSeries] = useState<number[]>([]);
  const [netRate, setNetRate] = useState({ rx: 0, tx: 0 });
  const [blkRate, setBlkRate] = useState({ r: 0, w: 0 });
  const [disk, setDisk] = useState<ServerDiskResponse | null>(null);

  const macroStorageKey = `ynx_macros_${server.id}`;
  const [macros, setMacros] = useState<MacroItem[]>(() => {
    try {
      const raw = localStorage.getItem(macroStorageKey);
      return raw ? (JSON.parse(raw) as MacroItem[]) : [];
    } catch {
      return [];
    }
  });
  const [macroModal, setMacroModal] = useState(false);
  const [macroLabel, setMacroLabel] = useState("");
  const [macroCmd, setMacroCmd] = useState("");

  const writable = canWrite("console");

  useEffect(() => {
    let active = true;
    const loadDisk = () => {
      api.servers
        .disk(server.id)
        .then((res) => {
          if (active) setDisk(res);
        })
        .catch(() => {});
    };
    loadDisk();
    const timer = window.setInterval(loadDisk, 15000);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, [server.id]);

  useEffect(() => {
    const el = termHostRef.current;
    if (!el) return;

    const term = new XTerm({
      cursorBlink: true,
      convertEol: true,
      scrollback: 4000,
      fontFamily: '"JetBrains Mono", ui-monospace, Menlo, Consolas, monospace',
      fontSize: 12.5,
      lineHeight: 1.38,
      theme: {
        background: "#07080a",
        foreground: "#d4d8e1",
        cursor: "#3b82f6",
        selectionBackground: "rgba(59, 130, 246, 0.3)",
        black: "#111318",
        red: "#ef4444",
        green: "#22c55e",
        yellow: "#eab308",
        blue: "#3b82f6",
        magenta: "#a78bfa",
        cyan: "#38bdf8",
        white: "#e6e8ec",
      },
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(el);
    fit.fit();
    xtermRef.current = term;

    const onResize = () => fit.fit();
    window.addEventListener("resize", onResize);

    if (writable) {
      term.onData((data) => {
        connRef.current?.sendRaw(data);
      });
    }

    let closed = false;
    let reconnectTimer: number | undefined;

    const connect = () => {
      if (closed) return;
      const conn = api.servers.connectConsole(server.id, {
        onOpen: () => {
          setConnected(true);
          term.writeln("\x1b[90m[console stream attached]\x1b[0m");
        },
        onOutput: (chunk) => {
          term.write(chunk);
        },
        onStats: (frame) => {
          setLatest(frame);
          if (frame.state) updateState(frame.state);

          setCpuSeries((prev) => [...prev.slice(-(MAX_POINTS - 1)), frame.cpu]);
          const ramMb = frame.ram / (1024 * 1024);
          setRamSeries((prev) => [...prev.slice(-(MAX_POINTS - 1)), ramMb]);

          const prev = prevNetRef.current;
          if (prev) {
            const rx = Math.max(0, frame.rx - prev.rx);
            const tx = Math.max(0, frame.tx - prev.tx);
            const r = Math.max(0, frame.blk_read - prev.read);
            const w = Math.max(0, frame.blk_write - prev.write);
            setNetRate({ rx, tx });
            setBlkRate({ r, w });
            setNetSeries((s) => [...s.slice(-(MAX_POINTS - 1)), (rx + tx) / 1024]);
            setBlkSeries((s) => [...s.slice(-(MAX_POINTS - 1)), (r + w) / 1024]);
          }
          prevNetRef.current = {
            rx: frame.rx,
            tx: frame.tx,
            read: frame.blk_read,
            write: frame.blk_write,
          };
        },
        onClose: () => {
          setConnected(false);
          if (!closed) {
            term.writeln("\r\n\x1b[33m[disconnected — reconnecting in 3s]\x1b[0m");
            reconnectTimer = window.setTimeout(connect, 3000);
          }
        },
      });
      connRef.current = conn;
    };

    connect();

    return () => {
      closed = true;
      window.removeEventListener("resize", onResize);
      if (reconnectTimer) window.clearTimeout(reconnectTimer);
      connRef.current?.close();
      connRef.current = null;
      term.dispose();
      xtermRef.current = null;
    };
  }, [server.id, writable, updateState]);

  const sendCmd = (raw: string) => {
    const cmd = raw.trim();
    if (!cmd) return;
    if (!connRef.current || !connected) {
      toast.push("Console stream is not connected.", "warn");
      return;
    }
    connRef.current.sendCommand(cmd);
    setHistory((prev) => [cmd, ...prev.slice(0, 49)]);
    setHistIdx(-1);
  };

  const submitCommand = (ev: React.FormEvent) => {
    ev.preventDefault();
    sendCmd(command);
    setCommand("");
  };

  const saveMacros = (next: MacroItem[]) => {
    setMacros(next);
    localStorage.setItem(macroStorageKey, JSON.stringify(next));
  };

  const addMacro = (ev: React.FormEvent) => {
    ev.preventDefault();
    if (!macroLabel.trim() || !macroCmd.trim()) return;
    const item: MacroItem = {
      id: `${Date.now()}`,
      label: macroLabel.trim(),
      command: macroCmd.trim(),
    };
    saveMacros([...macros, item]);
    setMacroLabel("");
    setMacroCmd("");
    setMacroModal(false);
  };

  const diskPct =
    disk && disk.limit_bytes && disk.limit_bytes > 0
      ? Math.min(100, Math.round((disk.used_bytes / disk.limit_bytes) * 100))
      : null;

  return (
    <div className="cp-col" style={{ gap: 14 }}>
      <div className="cp-metrics">
        <div className="cp-metric">
          <span className="cp-metric-label">CPU</span>
          <span className="cp-metric-value">{latest ? `${latest.cpu.toFixed(1)}%` : "—"}</span>
          <Sparkline values={cpuSeries} max={100} color="var(--accent)" />
        </div>

        <div className="cp-metric">
          <span className="cp-metric-label">Memory</span>
          <span className="cp-metric-value">
            {latest ? formatBytes(latest.ram) : "—"}
          </span>
          <span className="cp-metric-sub">
            {latest && latest.ram_limit > 0 ? `of ${formatBytes(latest.ram_limit)}` : "no hard cap"}
          </span>
          <Sparkline
            values={ramSeries}
            max={latest && latest.ram_limit > 0 ? latest.ram_limit / (1024 * 1024) : undefined}
            color="#38bdf8"
          />
        </div>

        <div className="cp-metric">
          <span className="cp-metric-label">Network I/O</span>
          <span className="cp-metric-value" style={{ fontSize: 14 }}>
            ↓ {formatRate(netRate.rx)} / ↑ {formatRate(netRate.tx)}
          </span>
          <Sparkline values={netSeries} color="var(--ok)" />
        </div>

        <div className="cp-metric">
          <span className="cp-metric-label">Disk & Block I/O</span>
          <span className="cp-metric-value" style={{ fontSize: 14 }}>
            {disk ? formatBytes(disk.used_bytes) : "—"}
            {disk?.limit_bytes ? ` / ${formatBytes(disk.limit_bytes)}` : ""}
          </span>
          <span className="cp-metric-sub">
            R {formatRate(blkRate.r)} · W {formatRate(blkRate.w)}
          </span>
          {diskPct !== null ? (
            <div className="cp-bar" style={{ marginTop: 4 }}>
              <div
                className={`cp-bar-fill ${diskPct > 90 ? "err" : diskPct > 75 ? "warn" : ""}`}
                style={{ width: `${diskPct}%` }}
              />
            </div>
          ) : (
            <Sparkline values={blkSeries} color="var(--warn)" height={26} />
          )}
        </div>
      </div>

      <div className="cp-terminal-wrap">
        <div
          className="cp-between"
          style={{
            padding: "7px 12px",
            borderBottom: "1px solid var(--line)",
            background: "var(--bg-rail)",
          }}
        >
          <div className="cp-row" style={{ fontSize: 12 }}>
            {connected ? (
              <Wifi size={13} style={{ color: "var(--ok)" }} />
            ) : (
              <WifiOff size={13} style={{ color: "var(--err)" }} />
            )}
            <span className="mono" style={{ color: "var(--txt-2)" }}>
              {server.container.short_id || `#${server.id}`} · {connected ? "attached" : "disconnected"}
            </span>
          </div>
          <div className="cp-row-wrap">
            {macros.map((m) => (
              <div key={m.id} className="cp-row" style={{ gap: 2 }}>
                <button
                  type="button"
                  className="cp-btn cp-btn-sm"
                  disabled={!writable}
                  onClick={() => sendCmd(m.command)}
                  title={m.command}
                >
                  {m.label}
                </button>
                <button
                  type="button"
                  className="cp-btn cp-btn-sm cp-btn-ghost cp-btn-icon"
                  onClick={() => saveMacros(macros.filter((x) => x.id !== m.id))}
                  title="Remove macro"
                >
                  <Trash2 size={11} />
                </button>
              </div>
            ))}
            {writable && (
              <button
                type="button"
                className="cp-btn cp-btn-sm"
                onClick={() => setMacroModal(true)}
              >
                <Plus size={12} />
                <span>Macro</span>
              </button>
            )}
            <button
              type="button"
              className="cp-btn cp-btn-sm cp-btn-ghost"
              onClick={() => xtermRef.current?.clear()}
            >
              Clear
            </button>
          </div>
        </div>

        <div className="cp-terminal-viewport" ref={termHostRef} />

        {writable && (
          <form className="cp-terminal-input-bar" onSubmit={submitCommand}>
            <span className="mono" style={{ color: "var(--accent)", fontWeight: 600 }}>
              $
            </span>
            <input
              className="cp-terminal-input"
              placeholder="Send command to stdin..."
              value={command}
              onChange={(ev) => setCommand(ev.target.value)}
              onKeyDown={(ev) => {
                if (ev.key === "ArrowUp" && history.length > 0) {
                  ev.preventDefault();
                  const next = Math.min(history.length - 1, histIdx + 1);
                  setHistIdx(next);
                  setCommand(history[next] ?? "");
                } else if (ev.key === "ArrowDown") {
                  ev.preventDefault();
                  const next = histIdx - 1;
                  if (next < 0) {
                    setHistIdx(-1);
                    setCommand("");
                  } else {
                    setHistIdx(next);
                    setCommand(history[next] ?? "");
                  }
                }
              }}
            />
            <button type="submit" className="cp-btn cp-btn-sm cp-btn-primary">
              <Send size={12} />
              <span>Send</span>
            </button>
          </form>
        )}
      </div>

      <Modal
        open={macroModal}
        onClose={() => setMacroModal(false)}
        title="Add console macro"
        footer={
          <>
            <button type="button" className="cp-btn" onClick={() => setMacroModal(false)}>
              Cancel
            </button>
            <button type="submit" form="macro-form" className="cp-btn cp-btn-primary">
              Save macro
            </button>
          </>
        }
      >
        <form id="macro-form" onSubmit={addMacro} className="cp-col">
          <div className="cp-field">
            <label className="cp-label">Button label</label>
            <input
              className="cp-input"
              placeholder="Save world"
              value={macroLabel}
              onChange={(ev) => setMacroLabel(ev.target.value)}
              required
              autoFocus
            />
          </div>
          <div className="cp-field">
            <label className="cp-label">Command</label>
            <input
              className="cp-input mono"
              placeholder="save-all"
              value={macroCmd}
              onChange={(ev) => setMacroCmd(ev.target.value)}
              required
            />
          </div>
        </form>
      </Modal>
    </div>
  );
}
