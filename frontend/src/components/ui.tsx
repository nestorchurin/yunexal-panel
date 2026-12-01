import React, { useEffect, useRef } from "react";
import { X } from "lucide-react";
import type { PolicyMode } from "@sdk";
import { stateTone } from "../lib/format";

export function StatusBadge({ state, label }: { state: string; label?: string }) {
  const tone = stateTone(state);
  const cls =
    tone === "ok"
      ? "cp-badge cp-badge-ok"
      : tone === "warn"
      ? "cp-badge cp-badge-warn"
      : tone === "err"
      ? "cp-badge cp-badge-err"
      : "cp-badge";

  return (
    <span className={cls}>
      <span className="cp-dot" />
      <span>{label ?? state}</span>
    </span>
  );
}

export function Modal({
  open,
  onClose,
  title,
  wide,
  footer,
  children,
}: {
  open: boolean;
  onClose: () => void;
  title: React.ReactNode;
  wide?: boolean;
  footer?: React.ReactNode;
  children: React.ReactNode;
}) {
  useEffect(() => {
    if (!open) return;
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  if (!open) return null;

  return (
    <div
      className="cp-modal-backdrop"
      onMouseDown={(ev) => {
        if (ev.target === ev.currentTarget) onClose();
      }}
    >
      <div className={`cp-modal${wide ? " wide" : ""}`} role="dialog" aria-modal="true">
        <div className="cp-modal-hd">
          <span>{title}</span>
          <button
            type="button"
            className="cp-btn cp-btn-ghost cp-btn-sm cp-btn-icon"
            onClick={onClose}
            aria-label="Close"
          >
            <X size={15} />
          </button>
        </div>
        <div className="cp-modal-bd">{children}</div>
        {footer && <div className="cp-modal-ft">{footer}</div>}
      </div>
    </div>
  );
}

export function ConfirmModal({
  open,
  onClose,
  onConfirm,
  title,
  message,
  confirmLabel = "Confirm",
  danger = true,
  busy = false,
}: {
  open: boolean;
  onClose: () => void;
  onConfirm: () => void | Promise<void>;
  title: string;
  message: React.ReactNode;
  confirmLabel?: string;
  danger?: boolean;
  busy?: boolean;
}) {
  return (
    <Modal
      open={open}
      onClose={onClose}
      title={title}
      footer={
        <>
          <button type="button" className="cp-btn" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button
            type="button"
            className={`cp-btn ${danger ? "cp-btn-danger" : "cp-btn-primary"}`}
            onClick={() => void onConfirm()}
            disabled={busy}
          >
            {busy ? "Working..." : confirmLabel}
          </button>
        </>
      }
    >
      <div style={{ color: "var(--txt-2)", fontSize: "13px" }}>{message}</div>
    </Modal>
  );
}

export function Sparkline({
  values,
  max,
  color = "var(--accent)",
  height = 38,
}: {
  values: number[];
  max?: number;
  color?: string;
  height?: number;
}) {
  const width = 220;
  const data = values.length > 1 ? values : [0, values[0] ?? 0];
  const peak = Math.max(max ?? 0, ...data, 1);
  const points = data.map((v, idx) => {
    const x = (idx / Math.max(1, data.length - 1)) * width;
    const clamped = Math.max(0, Math.min(peak, v));
    const y = height - 2 - (clamped / peak) * (height - 5);
    return `${x.toFixed(1)},${y.toFixed(1)}`;
  });
  const area = `0,${height} ${points.join(" ")} ${width},${height}`;

  return (
    <svg
      viewBox={`0 0 ${width} ${height}`}
      preserveAspectRatio="none"
      style={{ width: "100%", height, display: "block" }}
      aria-hidden="true"
    >
      <polygon points={area} fill={color} fillOpacity="0.11" />
      <polyline
        points={points.join(" ")}
        fill="none"
        stroke={color}
        strokeWidth="1.5"
        vectorEffect="non-scaling-stroke"
      />
    </svg>
  );
}

export function TriStateControl({
  value,
  onChange,
  disabled,
}: {
  value: PolicyMode;
  onChange: (next: PolicyMode) => void;
  disabled?: boolean;
}) {
  const modes: PolicyMode[] = ["none", "read", "write"];
  return (
    <div className="cp-seg">
      {modes.map((mode) => (
        <button
          key={mode}
          type="button"
          disabled={disabled}
          className={value === mode ? `active-${mode}` : ""}
          onClick={() => onChange(mode)}
        >
          {mode}
        </button>
      ))}
    </div>
  );
}

export function CodeEditor({
  value,
  onChange,
  onSave,
  readOnly = false,
  minHeight = 460,
  placeholder,
}: {
  value: string;
  onChange: (next: string) => void;
  onSave?: () => void;
  readOnly?: boolean;
  minHeight?: number;
  placeholder?: string;
}) {
  const gutterRef = useRef<HTMLDivElement>(null);
  const taRef = useRef<HTMLTextAreaElement>(null);
  const lineCount = Math.max(1, value.split("\n").length);

  const syncScroll = () => {
    if (gutterRef.current && taRef.current) {
      gutterRef.current.scrollTop = taRef.current.scrollTop;
    }
  };

  const handleKeyDown = (ev: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if ((ev.ctrlKey || ev.metaKey) && ev.key.toLowerCase() === "s") {
      ev.preventDefault();
      onSave?.();
      return;
    }
    if (ev.key === "Tab" && !readOnly) {
      ev.preventDefault();
      const el = ev.currentTarget;
      const start = el.selectionStart;
      const end = el.selectionEnd;
      const next = `${value.slice(0, start)}  ${value.slice(end)}`;
      onChange(next);
      window.requestAnimationFrame(() => {
        el.selectionStart = start + 2;
        el.selectionEnd = start + 2;
      });
    }
  };

  return (
    <div className="cp-code-editor" style={{ minHeight }}>
      <div className="cp-code-gutter" ref={gutterRef} style={{ maxHeight: minHeight + 180 }}>
        {Array.from({ length: lineCount }, (_, i) => (
          <div key={i + 1}>{i + 1}</div>
        ))}
      </div>
      <textarea
        ref={taRef}
        className="cp-code-textarea"
        style={{ minHeight }}
        value={value}
        readOnly={readOnly}
        spellCheck={false}
        placeholder={placeholder}
        onChange={(ev) => onChange(ev.target.value)}
        onScroll={syncScroll}
        onKeyDown={handleKeyDown}
      />
    </div>
  );
}
