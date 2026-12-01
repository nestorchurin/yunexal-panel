import React, { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { Terminal } from "lucide-react";
import type { PanelMeta } from "@sdk";
import { api, getErrorMessage } from "../lib/api";
import { useAuth } from "../lib/auth";

export function LoginPage() {
  const { session, refresh } = useAuth();
  const navigate = useNavigate();
  const [meta, setMeta] = useState<PanelMeta | null>(null);
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (session) {
      navigate("/", { replace: true });
      return;
    }
    api
      .meta()
      .then(setMeta)
      .catch(() => {});
  }, [session, navigate]);

  const submit = async (ev: React.FormEvent) => {
    ev.preventDefault();
    setError(null);
    setBusy(true);
    try {
      await api.auth.login(username.trim(), password);
      await refresh();
      navigate("/", { replace: true });
    } catch (err) {
      setError(getErrorMessage(err, "Authentication failed."));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="cp-login-shell">
      <div className="cp-login-card">
        <div
          style={{
            padding: "16px 18px",
            borderBottom: "1px solid var(--line)",
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
          }}
        >
          <div className="cp-row">
            <span className="cp-brand-mark">
              <Terminal size={13} style={{ color: "var(--accent)" }} />
            </span>
            <span className="cp-brand-name">{meta?.panel_name ?? "Yunexal"}</span>
          </div>
          {meta?.panel_version && <span className="cp-ver-tag">v{meta.panel_version}</span>}
        </div>

        <form onSubmit={(ev) => void submit(ev)} style={{ padding: 18 }} className="cp-col">
          {error && <div className="cp-alert cp-alert-err">{error}</div>}

          <div className="cp-field">
            <label className="cp-label" htmlFor="login-user">
              Username
            </label>
            <input
              id="login-user"
              className="cp-input"
              type="text"
              value={username}
              onChange={(ev) => setUsername(ev.target.value)}
              autoComplete="username"
              autoFocus
              required
            />
          </div>

          <div className="cp-field">
            <label className="cp-label" htmlFor="login-pass">
              Password
            </label>
            <input
              id="login-pass"
              className="cp-input"
              type="password"
              value={password}
              onChange={(ev) => setPassword(ev.target.value)}
              autoComplete="current-password"
              required
            />
          </div>

          <button
            type="submit"
            className="cp-btn cp-btn-primary"
            style={{ width: "100%", height: 34, marginTop: 4 }}
            disabled={busy}
          >
            {busy ? "Signing in..." : "Sign in"}
          </button>
        </form>
      </div>
    </div>
  );
}
