import { useCallback, useEffect, useState } from "react";
import { Download, ScrollText, Search } from "lucide-react";
import type { AuditEntry } from "@sdk";
import { useToast } from "../../components/Toast";
import { api, getErrorMessage } from "../../lib/api";
import { formatTime } from "../../lib/format";
import { useServer } from "./ServerLayout";

export function ServerAuditPage() {
  const { server } = useServer();
  const toast = useToast();

  const [entries, setEntries] = useState<AuditEntry[]>([]);
  const [page, setPage] = useState(1);
  const [pages, setPages] = useState(1);
  const [total, setTotal] = useState(0);
  const [action, setAction] = useState("");
  const [actor, setActor] = useState("");
  const [search, setSearch] = useState("");
  const [loading, setLoading] = useState(true);

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const res = await api.audit.listServer(server.id, {
        page,
        limit: 50,
        action: action.trim() || undefined,
        actor: actor.trim() || undefined,
        search: search.trim() || undefined,
      });
      setEntries(res.entries);
      setPages(res.pages);
      setTotal(res.total);
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setLoading(false);
    }
  }, [server.id, page, action, actor, search, toast]);

  useEffect(() => {
    void load();
  }, [load]);

  return (
    <div className="cp-panel">
      <div className="cp-panel-hd">
        <span className="cp-panel-title">
          <ScrollText size={14} />
          <span>Server Audit Log</span>
          <span className="cp-badge nums">{total}</span>
        </span>
        <a
          href={api.audit.downloadServerUrl(server.id, {
            action: action.trim() || undefined,
            actor: actor.trim() || undefined,
            search: search.trim() || undefined,
          })}
          className="cp-btn cp-btn-sm"
        >
          <Download size={13} />
          <span>Download .log</span>
        </a>
      </div>

      <div
        className="cp-row-wrap"
        style={{ padding: "10px 14px", borderBottom: "1px solid var(--line)" }}
      >
        <input
          className="cp-input"
          style={{ width: 170 }}
          placeholder="Filter actor..."
          value={actor}
          onChange={(ev) => {
            setPage(1);
            setActor(ev.target.value);
          }}
        />
        <input
          className="cp-input mono"
          style={{ width: 190 }}
          placeholder="Action (e.g. file.save)..."
          value={action}
          onChange={(ev) => {
            setPage(1);
            setAction(ev.target.value);
          }}
        />
        <div style={{ position: "relative", flex: "1 1 200px", maxWidth: 320 }}>
          <Search
            size={13}
            style={{
              position: "absolute",
              left: 9,
              top: "50%",
              transform: "translateY(-50%)",
              color: "var(--txt-3)",
            }}
          />
          <input
            className="cp-input"
            style={{ paddingLeft: 28 }}
            placeholder="Search target or detail..."
            value={search}
            onChange={(ev) => {
              setPage(1);
              setSearch(ev.target.value);
            }}
          />
        </div>
      </div>

      <div className="cp-table-wrap">
        {loading ? (
          <div className="cp-empty">Loading audit events...</div>
        ) : entries.length === 0 ? (
          <div className="cp-empty">No events recorded.</div>
        ) : (
          <table className="cp-table">
            <thead>
              <tr>
                <th>Time</th>
                <th>Actor</th>
                <th>Action</th>
                <th>Target</th>
                <th>Detail</th>
                <th>IP</th>
              </tr>
            </thead>
            <tbody>
              {entries.map((e) => (
                <tr key={e.id}>
                  <td className="nums" style={{ fontSize: 12, color: "var(--txt-2)", whiteSpace: "nowrap" }}>
                    {formatTime(e.created_at)}
                  </td>
                  <td>
                    <span className="mono">{e.actor}</span>{" "}
                    <span className="cp-badge">{e.actor_role}</span>
                  </td>
                  <td className="mono" style={{ fontSize: 12 }}>
                    {e.action}
                  </td>
                  <td className="mono" style={{ fontSize: 12, color: "var(--txt-2)" }}>
                    {e.target}
                  </td>
                  <td style={{ fontSize: 12, color: "var(--txt-2)", maxWidth: 340 }}>
                    {e.detail || "—"}
                  </td>
                  <td className="mono" style={{ fontSize: 12, color: "var(--txt-3)" }}>
                    {e.ip ?? "masked"}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>

      {pages > 1 && (
        <div className="cp-between" style={{ padding: "10px 14px", borderTop: "1px solid var(--line)" }}>
          <span className="nums" style={{ fontSize: 12, color: "var(--txt-3)" }}>
            Page {page} of {pages}
          </span>
          <div className="cp-row">
            <button
              type="button"
              className="cp-btn cp-btn-sm"
              disabled={page <= 1}
              onClick={() => setPage((p) => Math.max(1, p - 1))}
            >
              Prev
            </button>
            <button
              type="button"
              className="cp-btn cp-btn-sm"
              disabled={page >= pages}
              onClick={() => setPage((p) => Math.min(pages, p + 1))}
            >
              Next
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
