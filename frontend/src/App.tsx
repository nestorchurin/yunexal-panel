import React from "react";
import { BrowserRouter, Navigate, Route, Routes } from "react-router-dom";
import { ToastProvider } from "./components/Toast";
import { AuthProvider, useAuth } from "./lib/auth";
import { DashboardPage } from "./pages/DashboardPage";
import { LoginPage } from "./pages/LoginPage";
import { NewServerPage } from "./pages/NewServerPage";
import { AdminAuditPage } from "./pages/admin/AdminAuditPage";
import { AdminBlueprintsPage } from "./pages/admin/AdminBlueprintsPage";
import { AdminContainersPage } from "./pages/admin/AdminContainersPage";
import { AdminImagesPage } from "./pages/admin/AdminImagesPage";
import { AdminLayout } from "./pages/admin/AdminLayout";
import { AdminNodesPage } from "./pages/admin/AdminNodesPage";
import { AdminNotificationsPage } from "./pages/admin/AdminNotificationsPage";
import { AdminOverviewPage } from "./pages/admin/AdminOverviewPage";
import { AdminRolesPage } from "./pages/admin/AdminRolesPage";
import { AdminServerEditPage } from "./pages/admin/AdminServerEditPage";
import { AdminSettingsPage } from "./pages/admin/AdminSettingsPage";
import { AdminThemesPage } from "./pages/admin/AdminThemesPage";
import { AdminUsersPage } from "./pages/admin/AdminUsersPage";
import { BackupsPage } from "./pages/server/BackupsPage";
import { ConsolePage } from "./pages/server/ConsolePage";
import { FileEditorPage } from "./pages/server/FileEditorPage";
import { FilesPage } from "./pages/server/FilesPage";
import { MembersPage } from "./pages/server/MembersPage";
import { NetworkingPage } from "./pages/server/NetworkingPage";
import { SchedulesPage } from "./pages/server/SchedulesPage";
import { ServerAuditPage } from "./pages/server/ServerAuditPage";
import { ServerLayout } from "./pages/server/ServerLayout";
import { SettingsPage } from "./pages/server/SettingsPage";

function RequireAuth({ children }: { children: React.ReactNode }) {
  const { session, loading } = useAuth();
  if (loading) {
    return (
      <div className="cp-login-shell">
        <span className="mono" style={{ color: "var(--txt-3)", fontSize: 12.5 }}>
          initializing control plane...
        </span>
      </div>
    );
  }
  if (!session) {
    return <Navigate to="/login" replace />;
  }
  return <>{children}</>;
}

function RequireAdmin({ children }: { children: React.ReactNode }) {
  const { session, loading } = useAuth();
  if (loading) return null;
  if (!session) return <Navigate to="/login" replace />;
  if (!session.user.is_admin) return <Navigate to="/" replace />;
  return <>{children}</>;
}

export function App() {
  return (
    <AuthProvider>
      <ToastProvider>
        <BrowserRouter>
          <Routes>
            <Route path="/login" element={<LoginPage />} />

            <Route
              path="/"
              element={
                <RequireAuth>
                  <DashboardPage />
                </RequireAuth>
              }
            />
            <Route
              path="/servers/new"
              element={
                <RequireAuth>
                  <NewServerPage />
                </RequireAuth>
              }
            />

            <Route
              path="/servers/:id"
              element={
                <RequireAuth>
                  <ServerLayout />
                </RequireAuth>
              }
            >
              <Route index element={<ConsolePage />} />
              <Route path="console" element={<ConsolePage />} />
              <Route path="files" element={<FilesPage />} />
              <Route path="files/edit" element={<FileEditorPage />} />
              <Route path="backups" element={<BackupsPage />} />
              <Route path="networking" element={<NetworkingPage />} />
              <Route path="schedules" element={<SchedulesPage />} />
              <Route path="members" element={<MembersPage />} />
              <Route path="users" element={<MembersPage />} />
              <Route path="audit" element={<ServerAuditPage />} />
              <Route path="settings" element={<SettingsPage />} />
            </Route>

            <Route
              path="/admin"
              element={
                <RequireAdmin>
                  <AdminLayout />
                </RequireAdmin>
              }
            >
              <Route index element={<AdminOverviewPage />} />
              <Route path="nodes" element={<AdminNodesPage />} />
              <Route path="containers" element={<AdminContainersPage />} />
              <Route path="blueprints" element={<AdminBlueprintsPage />} />
              <Route path="servers/:id/edit" element={<AdminServerEditPage />} />
              <Route path="images" element={<AdminImagesPage />} />
              <Route path="users" element={<AdminUsersPage />} />
              <Route path="roles" element={<AdminRolesPage />} />
              <Route path="audit" element={<AdminAuditPage />} />
              <Route path="settings" element={<AdminSettingsPage />} />
              <Route path="notifications" element={<AdminNotificationsPage />} />
              <Route path="themes" element={<AdminThemesPage />} />
            </Route>

            <Route path="*" element={<Navigate to="/" replace />} />
          </Routes>
        </BrowserRouter>
      </ToastProvider>
    </AuthProvider>
  );
}
