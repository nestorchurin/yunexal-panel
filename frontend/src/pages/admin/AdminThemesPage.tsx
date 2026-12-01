import React, { useState } from "react";
import { Palette, Save, Upload } from "lucide-react";
import { useToast } from "../../components/Toast";
import { api, getErrorMessage } from "../../lib/api";
import { useAuth } from "../../lib/auth";
import { useAdmin } from "./AdminLayout";

const ACCENT_PRESETS = [
  { label: "Cobalt", hex: "#3b82f6" },
  { label: "Steel Cyan", hex: "#0ea5e9" },
  { label: "Emerald", hex: "#10b981" },
  { label: "Amber", hex: "#f59e0b" },
  { label: "Crimson", hex: "#ef4444" },
  { label: "Slate", hex: "#94a3b8" },
];

export function AdminThemesPage() {
  const { data, refresh: refreshAdmin } = useAdmin();
  const { refresh: refreshAuth, hasWrite } = useAuth();
  const writable = hasWrite("theme.manage");
  const toast = useToast();

  const [panelName, setPanelName] = useState(data.panel.name || "Yunexal");
  const [accent, setAccent] = useState(
    data.panel.accent?.toLowerCase() === "#7c3aed" ? "#3b82f6" : data.panel.accent || "#3b82f6"
  );
  const [faviconFile, setFaviconFile] = useState<File | null>(null);
  const [busy, setBusy] = useState(false);

  const saveBranding = async (ev: React.FormEvent) => {
    ev.preventDefault();
    setBusy(true);
    try {
      await Promise.all([
        api.admin.setSetting("panel_name", panelName.trim() || "Yunexal"),
        api.admin.setSetting("panel_accent", accent),
      ]);
      toast.push("Appearance updated.", "ok");
      await Promise.all([refreshAdmin(), refreshAuth()]);
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const uploadFavicon = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (!faviconFile) return;
    setBusy(true);
    try {
      await api.admin.uploadFavicon(faviconFile);
      toast.push("Favicon uploaded.", "ok");
      setFaviconFile(null);
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="cp-grid-2">
      <form onSubmit={(ev) => void saveBranding(ev)} className="cp-panel">
        <div className="cp-panel-hd">
          <span className="cp-panel-title">
            <Palette size={14} />
            <span>Panel Identity</span>
          </span>
        </div>
        <div className="cp-panel-bd cp-col" style={{ gap: 14 }}>
          <div className="cp-field">
            <label className="cp-label">Panel title</label>
            <input
              className="cp-input"
              value={panelName}
              disabled={!writable}
              onChange={(ev) => setPanelName(ev.target.value)}
              required
            />
          </div>

          <div className="cp-field">
            <label className="cp-label">Accent color</label>
            <div className="cp-row-wrap">
              <input
                type="color"
                value={accent}
                disabled={!writable}
                onChange={(ev) => setAccent(ev.target.value)}
                style={{
                  width: 36,
                  height: 30,
                  background: "var(--bg-inset)",
                  border: "1px solid var(--line-strong)",
                  borderRadius: "var(--r-sm)",
                }}
              />
              <input
                className="cp-input mono"
                style={{ width: 110 }}
                value={accent}
                disabled={!writable}
                onChange={(ev) => setAccent(ev.target.value)}
              />
              {ACCENT_PRESETS.map((p) => (
                <button
                  key={p.hex}
                  type="button"
                  className="cp-btn cp-btn-sm"
                  disabled={!writable}
                  onClick={() => setAccent(p.hex)}
                >
                  <span
                    style={{
                      width: 10,
                      height: 10,
                      borderRadius: 2,
                      background: p.hex,
                    }}
                  />
                  <span>{p.label}</span>
                </button>
              ))}
            </div>
          </div>

          {writable && (
            <div>
              <button type="submit" className="cp-btn cp-btn-primary" disabled={busy}>
                <Save size={13} />
                <span>Save appearance</span>
              </button>
            </div>
          )}
        </div>
      </form>

      <form onSubmit={(ev) => void uploadFavicon(ev)} className="cp-panel">
        <div className="cp-panel-hd">
          <span className="cp-panel-title">
            <Upload size={14} />
            <span>Favicon</span>
          </span>
        </div>
        <div className="cp-panel-bd cp-col" style={{ gap: 14 }}>
          <div className="cp-field">
            <label className="cp-label">Image file (PNG, ICO, WebP, SVG)</label>
            <input
              type="file"
              accept=".png,.ico,.webp,.svg"
              className="cp-input"
              disabled={!writable}
              onChange={(ev) => setFaviconFile(ev.target.files?.[0] ?? null)}
            />
          </div>
          {writable && (
            <div>
              <button
                type="submit"
                className="cp-btn cp-btn-primary"
                disabled={busy || !faviconFile}
              >
                <Upload size={13} />
                <span>Upload favicon</span>
              </button>
            </div>
          )}
        </div>
      </form>
    </div>
  );
}
