import React, { createContext, useCallback, useContext, useEffect, useState } from "react";
import type { MeResponse, PolicyMode } from "@sdk";
import { api } from "./api";

interface AuthContextValue {
  session: MeResponse | null;
  loading: boolean;
  refresh: () => Promise<void>;
  hasRead: (perm: string) => boolean;
  hasWrite: (perm: string) => boolean;
}

const AuthContext = createContext<AuthContextValue>({
  session: null,
  loading: true,
  refresh: async () => {},
  hasRead: () => false,
  hasWrite: () => false,
});

function applyPanelBranding(accent?: string, name?: string) {
  if (accent && /^#[0-9a-fA-F]{3,6}$/.test(accent.trim())) {
    // Replace legacy purple default with sharp industrial blue unless customized
    const val = accent.trim().toLowerCase() === "#7c3aed" ? "#3b82f6" : accent.trim();
    document.documentElement.style.setProperty("--accent", val);
  }
  if (name) {
    document.title = name;
  }
}

export function AuthProvider({ children }: { children: React.ReactNode }) {
  const [session, setSession] = useState<MeResponse | null>(null);
  const [loading, setLoading] = useState(true);

  const refresh = useCallback(async () => {
    try {
      const me = await api.me();
      setSession(me);
      applyPanelBranding(me.panel.accent, me.panel.name);
    } catch {
      setSession(null);
      try {
        const meta = await api.meta();
        applyPanelBranding(meta.panel_accent, meta.panel_name);
      } catch {
        // offline or unavailable
      }
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const hasRead = useCallback(
    (perm: string) => {
      if (!session) return false;
      if (session.user.is_root) return true;
      const mode: PolicyMode | undefined = session.permissions[perm];
      return mode === "read" || mode === "write";
    },
    [session]
  );

  const hasWrite = useCallback(
    (perm: string) => {
      if (!session) return false;
      if (session.user.is_root) return true;
      return session.permissions[perm] === "write";
    },
    [session]
  );

  return (
    <AuthContext.Provider value={{ session, loading, refresh, hasRead, hasWrite }}>
      {children}
    </AuthContext.Provider>
  );
}

export function useAuth() {
  return useContext(AuthContext);
}
