import React, { createContext, useCallback, useContext, useState } from "react";
import { X } from "lucide-react";

export type ToastTone = "info" | "ok" | "err" | "warn";

interface ToastItem {
  id: number;
  message: string;
  tone: ToastTone;
}

interface ToastContextValue {
  push: (message: string, tone?: ToastTone) => void;
}

const ToastContext = createContext<ToastContextValue>({
  push: () => {},
});

let nextId = 1;

export function ToastProvider({ children }: { children: React.ReactNode }) {
  const [items, setItems] = useState<ToastItem[]>([]);

  const dismiss = useCallback((id: number) => {
    setItems((prev) => prev.filter((item) => item.id !== id));
  }, []);

  const push = useCallback(
    (message: string, tone: ToastTone = "info") => {
      const id = nextId++;
      setItems((prev) => [...prev.slice(-4), { id, message, tone }]);
      window.setTimeout(() => dismiss(id), tone === "err" ? 5500 : 3400);
    },
    [dismiss]
  );

  return (
    <ToastContext.Provider value={{ push }}>
      {children}
      <div className="cp-toasts" role="status" aria-live="polite">
        {items.map((item) => (
          <div key={item.id} className={`cp-toast ${item.tone}`}>
            <span>{item.message}</span>
            <button
              type="button"
              className="cp-btn cp-btn-ghost cp-btn-sm cp-btn-icon"
              onClick={() => dismiss(item.id)}
              aria-label="Dismiss"
            >
              <X size={13} />
            </button>
          </div>
        ))}
      </div>
    </ToastContext.Provider>
  );
}

export function useToast() {
  return useContext(ToastContext);
}
