import { useEffect, useState } from "react";
import { useNavigate, useSearchParams } from "react-router-dom";
import { ArrowLeft, Save } from "lucide-react";
import { useToast } from "../../components/Toast";
import { CodeEditor } from "../../components/ui";
import { api, getErrorMessage } from "../../lib/api";
import { formatBytes } from "../../lib/format";
import { useServer } from "./ServerLayout";

export function FileEditorPage() {
  const { server } = useServer();
  const [searchParams] = useSearchParams();
  const navigate = useNavigate();
  const toast = useToast();
  const path = searchParams.get("path") || "";

  const [content, setContent] = useState("");
  const [savedContent, setSavedContent] = useState("");
  const [canWrite, setCanWrite] = useState(false);
  const [sizeBytes, setSizeBytes] = useState(0);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (!path) {
      setLoading(false);
      return;
    }
    setLoading(true);
    api.files
      .read(server.id, path)
      .then((res) => {
        setContent(res.content);
        setSavedContent(res.content);
        setCanWrite(res.can_write);
        setSizeBytes(res.size_bytes);
      })
      .catch((err) => toast.push(getErrorMessage(err), "err"))
      .finally(() => setLoading(false));
  }, [server.id, path, toast]);

  const dirty = content !== savedContent;
  const parentDir = path.includes("/") ? path.slice(0, path.lastIndexOf("/")) || "/" : "/";

  const save = async () => {
    if (!canWrite || saving) return;
    setSaving(true);
    try {
      await api.files.save(server.id, path, content);
      setSavedContent(content);
      setSizeBytes(new TextEncoder().encode(content).length);
      toast.push("File saved.", "ok");
    } catch (err) {
      toast.push(getErrorMessage(err), "err");
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="cp-col" style={{ gap: 12 }}>
      <div className="cp-panel">
        <div className="cp-panel-hd">
          <div className="cp-row">
            <button
              type="button"
              className="cp-btn cp-btn-sm"
              onClick={() =>
                navigate(
                  parentDir === "/"
                    ? `/servers/${server.id}/files`
                    : `/servers/${server.id}/files?path=${encodeURIComponent(parentDir)}`
                )
              }
            >
              <ArrowLeft size={13} />
              <span>Files</span>
            </button>
            <span className="mono" style={{ fontSize: 13 }}>
              {path}
            </span>
            {dirty && <span className="cp-badge cp-badge-warn">modified</span>}
            {!canWrite && <span className="cp-badge">read-only</span>}
          </div>

          <div className="cp-row">
            <span className="nums" style={{ fontSize: 12, color: "var(--txt-3)" }}>
              {formatBytes(sizeBytes)}
            </span>
            {canWrite && (
              <button
                type="button"
                className="cp-btn cp-btn-sm cp-btn-primary"
                disabled={saving || !dirty}
                onClick={() => void save()}
              >
                <Save size={13} />
                <span>{saving ? "Saving..." : "Save (Ctrl+S)"}</span>
              </button>
            )}
          </div>
        </div>
      </div>

      {loading ? (
        <div className="cp-panel">
          <div className="cp-empty">Loading file...</div>
        </div>
      ) : (
        <CodeEditor
          value={content}
          onChange={setContent}
          onSave={() => void save()}
          readOnly={!canWrite}
          minHeight={520}
        />
      )}
    </div>
  );
}
