import React, { createContext, useCallback, useContext, useEffect, useState } from "react";
import { NavLink, Outlet, useLocation } from "react-router-dom";
import {
  Activity,
  Bell,
  BookTemplate,
  Box,
  Layers,
  Palette,
  ScrollText,
  Server,
  Settings,
  ShieldCheck,
  Users,
} from "lucide-react";
import type { AdminBootstrapResponse } from "@sdk";
import { Shell } from "../../components/Shell";
import { api, getErrorMessage } from "../../lib/api";
import { useAuth } from "../../lib/auth";

interface AdminContextValue {
  data: AdminBootstrapResponse;
  refresh: () => Promise<void>;
}

const AdminContext = createContext<AdminContextValue | null>(null);

export function useAdmin() {
  const ctx = useContext(AdminContext);
  if (!ctx) throw new Error("useAdmin must be used inside AdminLayout");
  return ctx;
}

const ADMIN_SECTION_LABELS: Record<string, string> = {
  "": "Overview",
  nodes: "Cluster Nodes",
  containers: "Containers",
  blueprints: "Blueprints",
  images: "Images",
  users: "Users",
  roles: "Roles",
  audit: "Audit Log",
  settings: "Settings & SDK",
  notifications: "Notifications",
  themes: "Appearance",
  servers: "Edit Server",
};

export function AdminLayout() {
  const { hasRead } = useAuth();
  const location = useLocation();
  const [data, setData] = useState<AdminBootstrapResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const res = await api.admin.bootstrap();
      setData(res);
      setError(null);
    } catch (err) {
      setError(getErrorMessage(err, "Failed to load admin control plane."));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const navItems: Array<{ to: string; end?: boolean; label: string; icon: React.ReactNode; perm: string }> = [
    { to: "/admin", end: true, label: "Overview", icon: <Activity />, perm: "tab.overview" },
    { to: "/admin/nodes", label: "Nodes", icon: <Server />, perm: "tab.containers" },
    { to: "/admin/containers", label: "Containers", icon: <Box />, perm: "tab.containers" },
    { to: "/admin/blueprints", label: "Blueprints", icon: <BookTemplate />, perm: "tab.images" },
    { to: "/admin/images", label: "Images", icon: <Layers />, perm: "tab.images" },
    { to: "/admin/users", label: "Users", icon: <Users />, perm: "tab.users" },
    { to: "/admin/roles", label: "Roles", icon: <ShieldCheck />, perm: "tab.roles" },
    { to: "/admin/audit", label: "Audit Log", icon: <ScrollText />, perm: "tab.audit" },
    { to: "/admin/settings", label: "Settings & SDK", icon: <Settings />, perm: "tab.settings" },
    { to: "/admin/notifications", label: "Notifications", icon: <Bell />, perm: "tab.settings" },
    { to: "/admin/themes", label: "Appearance", icon: <Palette />, perm: "theme.manage" },
  ];

  const subKey = location.pathname.replace(/^\/admin\/?/, "").split("/")[0] || "";
  const sectionLabel = ADMIN_SECTION_LABELS[subKey] ?? subKey;

  const railSection = (
    <div>
      <div className="cp-nav-group-title">Administration</div>
      <nav className="cp-nav-list">
        {navItems
          .filter((i) => hasRead(i.perm))
          .map((item) => (
            <NavLink
              key={item.to}
              to={item.to}
              end={item.end}
              className={({ isActive }) => `cp-nav-item${isActive ? " active" : ""}`}
            >
              {item.icon}
              <span>{item.label}</span>
            </NavLink>
          ))}
      </nav>
    </div>
  );

  if (loading) {
    return (
      <Shell crumbs={[{ label: "Admin" }]} railSection={railSection}>
        <div className="cp-panel">
          <div className="cp-empty">Loading control plane...</div>
        </div>
      </Shell>
    );
  }

  if (error || !data) {
    return (
      <Shell crumbs={[{ label: "Admin" }]} railSection={railSection}>
        <div className="cp-alert cp-alert-err">{error ?? "Access denied."}</div>
      </Shell>
    );
  }

  return (
    <AdminContext.Provider value={{ data, refresh: load }}>
      <Shell
        crumbs={[{ label: "Admin", to: "/admin" }, { label: sectionLabel }]}
        railSection={railSection}
      >
        <Outlet />
      </Shell>
    </AdminContext.Provider>
  );
}
