import React, { useEffect, useState } from "react";
import { Link, NavLink, useLocation, useNavigate } from "react-router-dom";
import {
  KeyRound,
  LogOut,
  Menu,
  MonitorSmartphone,
  Plus,
  Search,
  Server,
  Shield,
  Terminal,
  UserCog,
} from "lucide-react";
import type { DeviceSession } from "@sdk";
import { api, getErrorMessage } from "../lib/api";
import { useAuth } from "../lib/auth";
import { formatTime, parseUserAgent } from "../lib/format";
import { CommandPalette } from "./CommandPalette";
import { useToast } from "./Toast";
import { Modal } from "./ui";

export interface BreadcrumbItem {
  label: string;
  to?: string;
}

export function Shell({
  crumbs,
  railSection,
  topbarActions,
  children,
}: {
  crumbs: BreadcrumbItem[];
  railSection?: React.ReactNode;
  topbarActions?: React.ReactNode;
  children: React.ReactNode;
}) {
  const { session, refresh, hasWrite } = useAuth();
  const toast = useToast();
  const navigate = useNavigate();
  const location = useLocation();
  const [railOpen, setRailOpen] = useState(false);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [accountOpen, setAccountOpen] = useState(false);

  useEffect(() => {
    setRailOpen(false);
  }, [location.pathname]);

  useEffect(() => {
    const onKey = (ev: KeyboardEvent) => {
      if ((ev.ctrlKey || ev.metaKey) && ev.key.toLowerCase() === "k") {
        ev.preventDefault();
        setPaletteOpen((v) => !v);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const handleLogout = async () => {
    try {
      await api.auth.logout();
    } catch {
      // ignore
    }
    await refresh();
    navigate("/login", { replace: true });
  };

  const panelName = session?.panel.name ?? "Yunexal";
  const panelVer = session?.panel.version ?? "";
  const user = session?.user;

  return (
    <div className="cp-app">
      <div
        className={`cp-rail-backdrop${railOpen ? " open" : ""}`}
        onClick={() => setRailOpen(false)}
      />

      <aside className={`cp-rail${railOpen ? " open" : ""}`}>
        <div className="cp-rail-brand">
          <Link to="/" className="cp-brand-link">
            <span className="cp-brand-mark">
              <Terminal size={13} style={{ color: "var(--accent)" }} />
            </span>
            <span className="cp-brand-name">{panelName}</span>
          </Link>
          {panelVer && <span className="cp-ver-tag">v{panelVer}</span>}
        </div>

        <div className="cp-rail-scroll">
          <div>
            <div className="cp-nav-group-title">Control Plane</div>
            <nav className="cp-nav-list">
              <NavLink to="/" end className={({ isActive }) => `cp-nav-item${isActive ? " active" : ""}`}>
                <Server />
                <span>Servers</span>
              </NavLink>
              {(user?.is_admin || hasWrite("servers.create")) && (
                <NavLink
                  to="/servers/new"
                  className={({ isActive }) => `cp-nav-item${isActive ? " active" : ""}`}
                >
                  <Plus />
                  <span>New Server</span>
                </NavLink>
              )}
              {user?.is_admin && (
                <NavLink
                  to="/admin"
                  className={({ isActive }) => `cp-nav-item${isActive ? " active" : ""}`}
                >
                  <Shield />
                  <span>Admin</span>
                </NavLink>
              )}
            </nav>
          </div>

          {railSection}
        </div>

        {user && (
          <div className="cp-rail-footer">
            <div className="cp-user-chip">
              <div className="cp-user-meta">
                <span className="cp-user-name">{user.nickname || user.username}</span>
                <span className="cp-user-sub">
                  @{user.username} · {user.role}
                </span>
              </div>
              <button
                type="button"
                className="cp-btn cp-btn-ghost cp-btn-sm cp-btn-icon"
                onClick={() => setAccountOpen(true)}
                title="Account & sessions"
              >
                <UserCog size={14} />
              </button>
            </div>
            <button
              type="button"
              className="cp-btn cp-btn-sm"
              style={{ width: "100%" }}
              onClick={() => void handleLogout()}
            >
              <LogOut size={13} />
              <span>Sign out</span>
            </button>
          </div>
        )}
      </aside>

      <div className="cp-main-wrap">
        <header className="cp-topbar">
          <div className="cp-topbar-left">
            <button
              type="button"
              className="cp-btn cp-btn-ghost cp-btn-sm cp-btn-icon cp-mobile-btn"
              onClick={() => setRailOpen((v) => !v)}
              aria-label="Toggle navigation"
            >
              <Menu size={16} />
            </button>
            <nav className="cp-crumbs" aria-label="Breadcrumb">
              {crumbs.map((c, idx) => (
                <React.Fragment key={`${c.label}-${idx}`}>
                  {idx > 0 && <span className="cp-crumb-sep">/</span>}
                  {c.to && idx < crumbs.length - 1 ? (
                    <Link to={c.to} className="cp-crumb-muted">
                      {c.label}
                    </Link>
                  ) : (
                    <span className="cp-crumb-current">{c.label}</span>
                  )}
                </React.Fragment>
              ))}
            </nav>
          </div>

          <div className="cp-topbar-right">
            {topbarActions}
            <button
              type="button"
              className="cp-btn cp-btn-sm"
              onClick={() => setPaletteOpen(true)}
              title="Quick jump (Ctrl+K)"
            >
              <Search size={13} />
              <span className="cp-kbd">Ctrl K</span>
            </button>
          </div>
        </header>

        <main className="cp-content">{children}</main>
      </div>

      <CommandPalette open={paletteOpen} onClose={() => setPaletteOpen(false)} />
      <AccountModal open={accountOpen} onClose={() => setAccountOpen(false)} onToast={toast.push} />
    </div>
  );
}

function AccountModal({
  open,
  onClose,
  onToast,
}: {
  open: boolean;
  onClose: () => void;
  onToast: (msg: string, tone?: "info" | "ok" | "err" | "warn") => void;
}) {
  const { session } = useAuth();
  const [tab, setTab] = useState<"password" | "devices">("password");
  const [current, setCurrent] = useState("");
  const [nextPass, setNextPass] = useState("");
  const [confirmPass, setConfirmPass] = useState("");
  const [busy, setBusy] = useState(false);
  const [devices, setDevices] = useState<DeviceSession[]>([]);
  const [loadingDevices, setLoadingDevices] = useState(false);

  const loadDevices = async () => {
    setLoadingDevices(true);
    try {
      const res = await api.auth.listDevices();
      setDevices(res.devices);
    } catch (err) {
      onToast(getErrorMessage(err), "err");
    } finally {
      setLoadingDevices(false);
    }
  };

  useEffect(() => {
    if (open && tab === "devices") {
      void loadDevices();
    }
  }, [open, tab]);

  const submitPassword = async (ev: React.FormEvent) => {
    ev.preventDefault();
    if (nextPass.length < 8) {
      onToast("New password must be at least 8 characters.", "err");
      return;
    }
    if (nextPass !== confirmPass) {
      onToast("Passwords do not match.", "err");
      return;
    }
    setBusy(true);
    try {
      await api.auth.changePassword(current, nextPass);
      onToast("Password updated.", "ok");
      setCurrent("");
      setNextPass("");
      setConfirmPass("");
    } catch (err) {
      onToast(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const revokeDevice = async (sessionId: string) => {
    try {
      await api.auth.logoutDevice(sessionId);
      onToast("Session revoked.", "ok");
      void loadDevices();
    } catch (err) {
      onToast(getErrorMessage(err), "err");
    }
  };

  return (
    <Modal open={open} onClose={onClose} title="Account" wide>
      {session && (
        <div className="cp-row-wrap" style={{ justifyContent: "space-between", fontSize: 12 }}>
          <span className="mono" style={{ color: "var(--txt-2)" }}>
            UID: {session.user.uid}
          </span>
          <div className="cp-row">
            <button
              type="button"
              className={`cp-btn cp-btn-sm ${tab === "password" ? "cp-btn-primary" : ""}`}
              onClick={() => setTab("password")}
            >
              <KeyRound size={13} />
              <span>Password</span>
            </button>
            <button
              type="button"
              className={`cp-btn cp-btn-sm ${tab === "devices" ? "cp-btn-primary" : ""}`}
              onClick={() => setTab("devices")}
            >
              <MonitorSmartphone size={13} />
              <span>Sessions</span>
            </button>
          </div>
        </div>
      )}

      {tab === "password" ? (
        <form className="cp-col" onSubmit={(ev) => void submitPassword(ev)}>
          <div className="cp-field">
            <label className="cp-label">Current password</label>
            <input
              type="password"
              className="cp-input"
              value={current}
              onChange={(ev) => setCurrent(ev.target.value)}
              required
              autoComplete="current-password"
            />
          </div>
          <div className="cp-grid-2">
            <div className="cp-field">
              <label className="cp-label">New password</label>
              <input
                type="password"
                className="cp-input"
                value={nextPass}
                onChange={(ev) => setNextPass(ev.target.value)}
                required
                minLength={8}
                autoComplete="new-password"
              />
            </div>
            <div className="cp-field">
              <label className="cp-label">Confirm password</label>
              <input
                type="password"
                className="cp-input"
                value={confirmPass}
                onChange={(ev) => setConfirmPass(ev.target.value)}
                required
                minLength={8}
                autoComplete="new-password"
              />
            </div>
          </div>
          <div className="cp-row" style={{ justifyContent: "flex-end" }}>
            <button type="submit" className="cp-btn cp-btn-primary" disabled={busy}>
              {busy ? "Updating..." : "Update password"}
            </button>
          </div>
        </form>
      ) : (
        <div className="cp-table-wrap">
          {loadingDevices ? (
            <div className="cp-empty">Loading active sessions...</div>
          ) : devices.length === 0 ? (
            <div className="cp-empty">No active sessions found.</div>
          ) : (
            <table className="cp-table">
              <thead>
                <tr>
                  <th>Client</th>
                  <th>IP</th>
                  <th>Last active</th>
                  <th style={{ width: 90 }} />
                </tr>
              </thead>
              <tbody>
                {devices.map((d) => (
                  <tr key={d.session_id}>
                    <td>
                      <div>{parseUserAgent(d.user_agent)}</div>
                      {d.is_current && (
                        <span className="cp-badge cp-badge-ok" style={{ marginTop: 3 }}>
                          Current
                        </span>
                      )}
                    </td>
                    <td className="mono">{d.ip || "—"}</td>
                    <td className="nums" style={{ fontSize: 12, color: "var(--txt-2)" }}>
                      {formatTime(d.last_seen_at)}
                    </td>
                    <td>
                      {!d.is_current && (
                        <button
                          type="button"
                          className="cp-btn cp-btn-sm cp-btn-danger"
                          onClick={() => void revokeDevice(d.session_id)}
                        >
                          Revoke
                        </button>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      )}
    </Modal>
  );
}
