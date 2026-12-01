import React, { useState } from "react";
import { Bell, Save, Send } from "lucide-react";
import { useToast } from "../../components/Toast";
import { api, getErrorMessage } from "../../lib/api";
import { useAuth } from "../../lib/auth";
import { useAdmin } from "./AdminLayout";

export function AdminNotificationsPage() {
  const { data, refresh } = useAdmin();
  const { hasWrite } = useAuth();
  const writable = hasWrite("panel.settings");
  const toast = useToast();

  const [enabled, setEnabled] = useState(data.notifications.enabled);
  const [webhookUrl, setWebhookUrl] = useState(data.notifications.webhook_url);
  const [emailTo, setEmailTo] = useState(data.notifications.email_to);
  const [onServerDown, setOnServerDown] = useState(data.notifications.on_server_down);
  const [onDiskHigh, setOnDiskHigh] = useState(data.notifications.on_disk_high);
  const [onUserCreate, setOnUserCreate] = useState(data.notifications.on_user_create);
  const [busy, setBusy] = useState(false);

  const saveAll = async (ev: React.FormEvent) => {
    ev.preventDefault();
    setBusy(true);
    try {
      await Promise.all([
        api.admin.setSetting("notifications_enabled", enabled ? "1" : "0"),
        api.admin.setSetting("notifications_webhook_url", webhookUrl.trim()),
        api.admin.setSetting("notifications_email_to", emailTo.trim()),
        api.admin.setSetting("notifications_on_server_down", onServerDown ? "1" : "0"),
        api.admin.setSetting("notifications_on_disk_high", onDiskHigh ? "1" : "0"),
        api.admin.setSetting("notifications_on_user_create", onUserCreate ? "1" : "0"),
      ]);
      toast.push("Notification settings saved.", "ok");
      await refresh();
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  const testWebhook = async () => {
    setBusy(true);
    try {
      const res = await api.admin.testNotification();
      toast.push(`Webhook delivered (HTTP ${res.status}).`, "ok");
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setBusy(false);
    }
  };

  return (
    <form onSubmit={(ev) => void saveAll(ev)} className="cp-panel">
      <div className="cp-panel-hd">
        <span className="cp-panel-title">
          <Bell size={14} />
          <span>Event Notifications</span>
        </span>
        <div className="cp-row">
          {writable && (
            <>
              <button
                type="button"
                className="cp-btn cp-btn-sm"
                disabled={busy || !webhookUrl.trim()}
                onClick={() => void testWebhook()}
              >
                <Send size={12} />
                <span>Test webhook</span>
              </button>
              <button type="submit" className="cp-btn cp-btn-sm cp-btn-primary" disabled={busy}>
                <Save size={12} />
                <span>Save</span>
              </button>
            </>
          )}
        </div>
      </div>

      <div className="cp-panel-bd cp-col" style={{ gap: 14 }}>
        <div className="cp-between">
          <div>
            <div style={{ fontWeight: 550 }}>Enable notifications</div>
            <div className="cp-hint">Dispatch outbound HTTP webhooks on matching control-plane events.</div>
          </div>
          <label className="cp-switch">
            <input
              type="checkbox"
              checked={enabled}
              disabled={!writable}
              onChange={(ev) => setEnabled(ev.target.checked)}
            />
          </label>
        </div>

        <div className="cp-grid-2">
          <div className="cp-field">
            <label className="cp-label">Webhook URL (Discord / Slack / HTTP JSON)</label>
            <input
              className="cp-input mono"
              placeholder="https://discord.com/api/webhooks/..."
              value={webhookUrl}
              disabled={!writable}
              onChange={(ev) => setWebhookUrl(ev.target.value)}
            />
          </div>
          <div className="cp-field">
            <label className="cp-label">Email recipients (metadata / relay)</label>
            <input
              className="cp-input"
              placeholder="ops@example.com"
              value={emailTo}
              disabled={!writable}
              onChange={(ev) => setEmailTo(ev.target.value)}
            />
          </div>
        </div>

        <div className="cp-col" style={{ borderTop: "1px solid var(--line)", paddingTop: 12 }}>
          <div className="cp-label">Triggers</div>
          <label className="cp-switch">
            <input
              type="checkbox"
              checked={onServerDown}
              disabled={!writable}
              onChange={(ev) => setOnServerDown(ev.target.checked)}
            />
            <span>Container stopped or crashed unexpectedly</span>
          </label>
          <label className="cp-switch">
            <input
              type="checkbox"
              checked={onDiskHigh}
              disabled={!writable}
              onChange={(ev) => setOnDiskHigh(ev.target.checked)}
            />
            <span>Disk usage threshold exceeded</span>
          </label>
          <label className="cp-switch">
            <input
              type="checkbox"
              checked={onUserCreate}
              disabled={!writable}
              onChange={(ev) => setOnUserCreate(ev.target.checked)}
            />
            <span>New user account created</span>
          </label>
        </div>
      </div>
    </form>
  );
}
