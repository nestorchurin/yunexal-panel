import React, { useEffect, useMemo, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";
import { Search, Server, Shield, Plus, Terminal, Settings } from "lucide-react";
import type { DashboardContainer } from "@sdk";
import { api } from "../lib/api";
import { useAuth } from "../lib/auth";

interface CommandEntry {
  id: string;
  label: string;
  meta: string;
  to: string;
  icon: React.ReactNode;
}

export function CommandPalette({ open, onClose }: { open: boolean; onClose: () => void }) {
  const navigate = useNavigate();
  const { session, hasRead, hasWrite } = useAuth();
  const [query, setQuery] = useState("");
  const [servers, setServers] = useState<DashboardContainer[]>([]);
  const [cursor, setCursor] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!open) return;
    setQuery("");
    setCursor(0);
    window.setTimeout(() => inputRef.current?.focus(), 10);
    api.servers
      .list()
      .then((res) => setServers(res.containers))
      .catch(() => {});
  }, [open]);

  const entries = useMemo<CommandEntry[]>(() => {
    const base: CommandEntry[] = [
      { id: "dash", label: "Servers", meta: "Fleet overview", to: "/", icon: <Server size={14} /> },
    ];
    if (session?.user.is_admin || hasWrite("servers.create")) {
      base.push({
        id: "new",
        label: "New Server",
        meta: "Deploy container",
        to: "/servers/new",
        icon: <Plus size={14} />,
      });
    }
    if (session?.user.is_admin) {
      const adminItems: Array<[string, string, string]> = [
        ["overview", "Admin: Overview", "/admin"],
        ["nodes", "Admin: Cluster Nodes", "/admin/nodes"],
        ["containers", "Admin: Containers", "/admin/containers"],
        ["blueprints", "Admin: Blueprints", "/admin/blueprints"],
        ["images", "Admin: Images", "/admin/images"],
        ["users", "Admin: Users", "/admin/users"],
        ["roles", "Admin: Roles", "/admin/roles"],
        ["audit", "Admin: Audit Log", "/admin/audit"],
        ["settings", "Admin: Settings & SDK", "/admin/settings"],
        ["notifications", "Admin: Notifications", "/admin/notifications"],
        ["themes", "Admin: Appearance", "/admin/themes"],
      ];
      for (const [key, label, to] of adminItems) {
        const perm =
          key === "overview"
            ? "tab.overview"
            : key === "containers"
            ? "tab.containers"
            : key === "images"
            ? "tab.images"
            : key === "users"
            ? "tab.users"
            : key === "roles"
            ? "tab.roles"
            : key === "audit"
            ? "tab.audit"
            : key === "themes"
            ? "theme.manage"
            : "tab.settings";
        if (hasRead(perm)) {
          base.push({
            id: `admin-${key}`,
            label,
            meta: to,
            to,
            icon: key === "settings" ? <Settings size={14} /> : <Shield size={14} />,
          });
        }
      }
    }
    for (const s of servers) {
      base.push({
        id: `srv-${s.db_id}`,
        label: s.name,
        meta: `#${s.db_id} · ${s.state} · Console`,
        to: `/servers/${s.db_id}`,
        icon: <Terminal size={14} />,
      });
      base.push({
        id: `srv-files-${s.db_id}`,
        label: `${s.name} / Files`,
        meta: `#${s.db_id} · File manager`,
        to: `/servers/${s.db_id}/files`,
        icon: <Server size={14} />,
      });
    }

    const q = query.trim().toLowerCase();
    if (!q) return base.slice(0, 14);
    return base
      .filter((e) => e.label.toLowerCase().includes(q) || e.meta.toLowerCase().includes(q))
      .slice(0, 14);
  }, [query, servers, session, hasRead, hasWrite]);

  useEffect(() => {
    setCursor(0);
  }, [query]);

  if (!open) return null;

  const choose = (entry: CommandEntry | undefined) => {
    if (!entry) return;
    onClose();
    navigate(entry.to);
  };

  return (
    <div
      className="cp-modal-backdrop"
      onMouseDown={(ev) => {
        if (ev.target === ev.currentTarget) onClose();
      }}
    >
      <div className="cp-modal" style={{ maxWidth: 520 }}>
        <div
          style={{
            display: "flex",
            alignItems: "center",
            gap: 8,
            padding: "10px 14px",
            borderBottom: "1px solid var(--line)",
          }}
        >
          <Search size={15} style={{ color: "var(--txt-3)" }} />
          <input
            ref={inputRef}
            value={query}
            onChange={(ev) => setQuery(ev.target.value)}
            onKeyDown={(ev) => {
              if (ev.key === "Escape") onClose();
              else if (ev.key === "ArrowDown") {
                ev.preventDefault();
                setCursor((c) => Math.min(entries.length - 1, c + 1));
              } else if (ev.key === "ArrowUp") {
                ev.preventDefault();
                setCursor((c) => Math.max(0, c - 1));
              } else if (ev.key === "Enter") {
                ev.preventDefault();
                choose(entries[cursor]);
              }
            }}
            placeholder="Jump to server, files, or admin view..."
            style={{
              flex: 1,
              background: "transparent",
              border: "none",
              outline: "none",
              fontSize: 13.5,
            }}
          />
          <span className="cp-kbd">ESC</span>
        </div>
        <div style={{ maxHeight: 360, overflowY: "auto", padding: 6 }}>
          {entries.length === 0 ? (
            <div className="cp-empty" style={{ padding: "24px 12px" }}>
              No matching targets.
            </div>
          ) : (
            entries.map((entry, idx) => (
              <button
                key={entry.id}
                type="button"
                className={`cp-nav-item${idx === cursor ? " active" : ""}`}
                onMouseEnter={() => setCursor(idx)}
                onClick={() => choose(entry)}
                style={{ justifyContent: "space-between" }}
              >
                <span className="cp-row" style={{ minWidth: 0 }}>
                  {entry.icon}
                  <span
                    style={{
                      overflow: "hidden",
                      textOverflow: "ellipsis",
                      whiteSpace: "nowrap",
                    }}
                  >
                    {entry.label}
                  </span>
                </span>
                <span className="mono" style={{ fontSize: 11, color: "var(--txt-3)" }}>
                  {entry.meta}
                </span>
              </button>
            ))
          )}
        </div>
      </div>
    </div>
  );
}
