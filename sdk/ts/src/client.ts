import type {
  AdminBootstrapResponse,
  AdminContainerRow,
  AdminRolesResponse,
  AdminServerDetailResponse,
  AdminUserRecord,
  AuditListResponse,
  BackupsListResponse,
  BatchStatItem,
  BlueprintItem,
  ConsoleStatsFrame,
  CreateBlueprintInput,
  CreateNodeInput,
  CreateServerInput,
  DashboardResponse,
  DeviceSession,
  DockerImageRecord,
  EditServerInput,
  FileEntry,
  FileReadResponse,
  MeResponse,
  NodesListResponse,
  PanelMeta,
  PolicyMode,
  QuotaCheckResponse,
  ScheduleItem,
  ScheduleRun,
  ScheduleTaskType,
  ServerDetailResponse,
  ServerDiskResponse,
  ServerEnvResponse,
  ServerMembersResponse,
  ServerNetworkingResponse,
  ServerStats,
  StorageDiskCandidate,
  StorageMountsResponse,
  UpdateCheckResponse,
} from "./types.js";

export interface YunexalClientOptions {
  /** Base URL of the panel, e.g. "https://panel.example.com" or "" for same-origin browser calls. */
  baseUrl?: string;
  /** Optional service API key for stateless Bearer authentication (Node / backend / CLI). */
  apiKey?: string;
  /** Optional username or UID passed via X-Act-As when using an API key. */
  actAs?: string;
  /** Custom fetch implementation (defaults to globalThis.fetch). */
  fetch?: typeof globalThis.fetch;
}

export class YunexalApiError extends Error {
  readonly status: number;
  readonly body: unknown;

  constructor(status: number, message: string, body?: unknown) {
    super(message);
    this.name = "YunexalApiError";
    this.status = status;
    this.body = body;
  }
}

export interface ConsoleConnection {
  socket: WebSocket;
  sendCommand: (command: string) => void;
  sendRaw: (data: string) => void;
  close: () => void;
}

export interface ConsoleHandlers {
  onOutput?: (chunk: string) => void;
  onStats?: (stats: ConsoleStatsFrame) => void;
  onOpen?: () => void;
  onClose?: (ev: CloseEvent) => void;
  onError?: (ev: Event) => void;
}

export interface StatsConnection {
  socket: WebSocket;
  close: () => void;
}

export class YunexalClient {
  readonly baseUrl: string;
  private apiKey?: string;
  private actAs?: string;
  private readonly fetchImpl: typeof globalThis.fetch;

  constructor(options: YunexalClientOptions = {}) {
    this.baseUrl = (options.baseUrl ?? "").replace(/\/+$/, "");
    this.apiKey = options.apiKey;
    this.actAs = options.actAs;
    this.fetchImpl = options.fetch ?? globalThis.fetch.bind(globalThis);
  }

  setApiKey(apiKey?: string, actAs?: string): void {
    this.apiKey = apiKey;
    this.actAs = actAs;
  }

  private url(path: string): string {
    return `${this.baseUrl}${path}`;
  }

  private wsUrl(path: string): string {
    if (this.baseUrl) {
      const u = new URL(path, this.baseUrl);
      u.protocol = u.protocol === "https:" ? "wss:" : "ws:";
      return u.toString();
    }
    const proto = globalThis.location?.protocol === "https:" ? "wss:" : "ws:";
    const host = globalThis.location?.host ?? "localhost:3000";
    return `${proto}//${host}${path}`;
  }

  private buildHeaders(extra?: Record<string, string>): Headers {
    const headers = new Headers(extra);
    if (!headers.has("Accept")) {
      headers.set("Accept", "application/json");
    }
    if (this.apiKey) {
      headers.set("Authorization", `Bearer ${this.apiKey}`);
    }
    if (this.actAs) {
      headers.set("X-Act-As", this.actAs);
    }
    return headers;
  }

  private async request<T>(
    method: string,
    path: string,
    opts?: {
      json?: unknown;
      form?: Record<string, string>;
      body?: BodyInit;
      headers?: Record<string, string>;
      expectText?: boolean;
    }
  ): Promise<T> {
    const headers = this.buildHeaders(opts?.headers);
    let body: BodyInit | undefined = opts?.body;

    if (opts?.json !== undefined) {
      headers.set("Content-Type", "application/json");
      body = JSON.stringify(opts.json);
    } else if (opts?.form !== undefined) {
      headers.set("Content-Type", "application/x-www-form-urlencoded");
      body = new URLSearchParams(opts.form).toString();
    }

    const res = await this.fetchImpl(this.url(path), {
      method,
      credentials: "same-origin",
      headers,
      body,
    });

    const contentType = res.headers.get("content-type") ?? "";
    const isJson = contentType.includes("application/json");

    if (!res.ok) {
      let errBody: unknown = null;
      let errMsg = `HTTP ${res.status}`;
      if (isJson) {
        errBody = await res.json().catch(() => null);
        if (errBody && typeof errBody === "object" && "error" in errBody) {
          errMsg = String((errBody as { error: unknown }).error);
        }
      } else {
        const text = await res.text().catch(() => "");
        if (text.trim()) errMsg = text.trim();
        errBody = text;
      }
      throw new YunexalApiError(res.status, errMsg, errBody);
    }

    if (opts?.expectText || !isJson) {
      return (await res.text()) as unknown as T;
    }
    return (await res.json()) as T;
  }

  // ── Core discovery & identity ───────────────────────────────────────────────

  meta(): Promise<PanelMeta> {
    return this.request<PanelMeta>("GET", "/api/meta");
  }

  me(): Promise<MeResponse> {
    return this.request<MeResponse>("GET", "/api/me");
  }

  openapi(): Promise<Record<string, unknown>> {
    return this.request<Record<string, unknown>>("GET", "/api/openapi.json");
  }

  // ── Auth & Account ──────────────────────────────────────────────────────────

  readonly auth = {
    login: (username: string, password: string) =>
      this.request<{ ok: boolean; user: { id: number; uid: string; nickname: string; username: string; role: string } }>(
        "POST",
        "/api/auth/login",
        { json: { username, password } }
      ),
    logout: () => this.request<{ ok: boolean }>("POST", "/api/auth/logout"),
    serviceLogin: (apiKey: string, username?: string) =>
      this.request<{ ok: boolean; username: string; expires_days: number }>(
        "POST",
        "/api/auth/service-login",
        {
          headers: { Authorization: `Bearer ${apiKey}` },
          json: { username },
        }
      ),
    changePassword: (current: string, newPassword: string) =>
      this.request<{ ok: boolean }>("POST", "/api/user/change-password", {
        json: { current, new_password: newPassword },
      }),
    listDevices: () =>
      this.request<{ ok: boolean; current_session_id: string; devices: DeviceSession[] }>(
        "GET",
        "/api/user/devices"
      ),
    logoutDevice: (sessionId: string) =>
      this.request<{ ok: boolean }>("POST", "/api/user/devices/logout", {
        json: { session_id: sessionId },
      }),
  };

  // ── Servers ─────────────────────────────────────────────────────────────────

  readonly servers = {
    list: () => this.request<DashboardResponse>("GET", "/api/dashboard"),
    get: (id: number) => this.request<ServerDetailResponse>("GET", `/api/servers/${id}`),
    create: (input: CreateServerInput) =>
      this.request<{ ok: boolean; id: number; container_id: string }>(
        "POST",
        "/api/servers/create",
        { json: input }
      ),
    start: (id: number) =>
      this.request<{ ok: boolean; state: string; status: string }>("POST", `/api/servers/${id}/start`),
    stop: (id: number) =>
      this.request<{ ok: boolean; state: string; status: string }>("POST", `/api/servers/${id}/stop`),
    restart: (id: number) =>
      this.request<{ ok: boolean; state: string; status: string }>("POST", `/api/servers/${id}/restart`),
    kill: (id: number) =>
      this.request<{ ok: boolean; state: string; status: string }>("POST", `/api/servers/${id}/kill`),
    rename: (id: number, name: string) =>
      this.request<{ ok: boolean; id: number; name: string }>("POST", `/api/servers/${id}/rename`, {
        form: { name },
      }),
    delete: (id: number) =>
      this.request<{ ok: boolean; id: number }>("POST", `/api/servers/${id}/delete`),
    stats: (id: number) => this.request<ServerStats>("GET", `/api/servers/${id}/stats`),
    disk: (id: number) => this.request<ServerDiskResponse>("GET", `/api/servers/${id}/disk`),
    factoryReset: (id: number, password: string) =>
      this.request<{ ok: boolean; message: string }>("POST", `/api/servers/${id}/factory-reset`, {
        json: { password },
      }),

    connectConsole: (id: number, handlers: ConsoleHandlers): ConsoleConnection => {
      const ws = new WebSocket(this.wsUrl(`/api/servers/${id}/ws`));
      ws.binaryType = "arraybuffer";
      ws.onopen = () => handlers.onOpen?.();
      ws.onclose = (ev) => handlers.onClose?.(ev);
      ws.onerror = (ev) => handlers.onError?.(ev);
      ws.onmessage = (ev) => {
        if (typeof ev.data === "string") {
          handlers.onOutput?.(ev.data);
        } else if (ev.data instanceof ArrayBuffer) {
          try {
            const text = new TextDecoder().decode(ev.data);
            const parsed = JSON.parse(text) as ConsoleStatsFrame;
            handlers.onStats?.(parsed);
          } catch {
            // ignore malformed frame
          }
        }
      };
      return {
        socket: ws,
        sendCommand: (cmd: string) => {
          if (ws.readyState === WebSocket.OPEN) {
            ws.send(cmd.endsWith("\n") ? cmd : `${cmd}\n`);
          }
        },
        sendRaw: (data: string) => {
          if (ws.readyState === WebSocket.OPEN) {
            ws.send(data);
          }
        },
        close: () => ws.close(),
      };
    },

    connectStats: (handlers: {
      onStats: (items: BatchStatItem[]) => void;
      onClose?: (ev: CloseEvent) => void;
    }): StatsConnection => {
      const ws = new WebSocket(this.wsUrl("/ws/stats"));
      ws.onmessage = (ev) => {
        if (typeof ev.data === "string") {
          try {
            const msg = JSON.parse(ev.data) as { ok?: boolean; stats?: BatchStatItem[] };
            if (Array.isArray(msg.stats)) handlers.onStats(msg.stats);
          } catch {
            // ignore
          }
        }
      };
      ws.onclose = (ev) => handlers.onClose?.(ev);
      return { socket: ws, close: () => ws.close() };
    },
  };

  // ── Files ───────────────────────────────────────────────────────────────────

  readonly files = {
    list: (serverId: number, path = "/") =>
      this.request<FileEntry[]>(
        "GET",
        `/api/servers/${serverId}/files/list-json?path=${encodeURIComponent(path)}`
      ),
    read: (serverId: number, path: string) =>
      this.request<FileReadResponse>(
        "GET",
        `/api/servers/${serverId}/files/read?path=${encodeURIComponent(path)}`
      ),
    save: (serverId: number, path: string, content: string) =>
      this.request<string>("POST", `/api/servers/${serverId}/files/save`, {
        form: { path, content },
        expectText: true,
      }),
    create: (serverId: number, dirPath: string, name: string, entryType: "file" | "folder" = "file") =>
      this.request<string>("POST", `/api/servers/${serverId}/files/create`, {
        form: { path: dirPath, name, entry_type: entryType },
        expectText: true,
      }),
    delete: (serverId: number, path: string) =>
      this.request<string>(
        "POST",
        `/api/servers/${serverId}/files/delete?path=${encodeURIComponent(path)}`,
        { expectText: true }
      ),
    bulkDelete: (serverId: number, paths: string[]) =>
      this.request<string>("POST", `/api/servers/${serverId}/files/bulk-delete`, {
        form: { paths: paths.join("\n") },
        expectText: true,
      }),
    rename: (serverId: number, path: string, newName: string) =>
      this.request<string>("POST", `/api/servers/${serverId}/files/rename`, {
        form: { path, new_name: newName },
        expectText: true,
      }),
    copy: (serverId: number, src: string, dstDir: string) =>
      this.request<string>("POST", `/api/servers/${serverId}/files/copy`, {
        form: { src, dst_dir: dstDir },
        expectText: true,
      }),
    move: (serverId: number, src: string, dstDir: string) =>
      this.request<string>("POST", `/api/servers/${serverId}/files/move`, {
        form: { src, dst_dir: dstDir },
        expectText: true,
      }),
    archive: (serverId: number, dir: string, name: string, paths: string[]) =>
      this.request<string>("POST", `/api/servers/${serverId}/files/archive`, {
        form: { dir, name, paths: paths.join("\n") },
        expectText: true,
      }),
    extract: (serverId: number, path: string, destination = "") =>
      this.request<string>("POST", `/api/servers/${serverId}/files/extract`, {
        form: { path, destination },
        expectText: true,
      }),
    upload: (serverId: number, dirPath: string, files: File[]) => {
      const fd = new FormData();
      for (const file of files) {
        fd.append("file", file, file.name);
      }
      return this.request<string>(
        "POST",
        `/api/servers/${serverId}/files/upload?path=${encodeURIComponent(dirPath)}`,
        { body: fd, expectText: true }
      );
    },
    uploadChunked: async (
      serverId: number,
      dirPath: string,
      file: File,
      onProgress?: (pct: number) => void,
      chunkSize = 10 * 1024 * 1024
    ): Promise<void> => {
      const totalChunks = Math.max(1, Math.ceil(file.size / chunkSize));
      const uploadId = `${Date.now()}_${Math.random().toString(36).slice(2, 10)}`;
      for (let i = 0; i < totalChunks; i++) {
        const slice = file.slice(i * chunkSize, Math.min(file.size, (i + 1) * chunkSize));
        const q = new URLSearchParams({
          path: dirPath,
          filename: file.name,
          upload_id: uploadId,
          chunk_index: String(i),
          total_chunks: String(totalChunks),
        });
        await this.request<unknown>("POST", `/api/servers/${serverId}/files/upload-chunk?${q}`, {
          body: slice,
          headers: { "Content-Type": "application/octet-stream" },
        });
        onProgress?.(Math.round(((i + 1) / totalChunks) * 95));
      }
      const fin = new URLSearchParams({
        path: dirPath,
        filename: file.name,
        upload_id: uploadId,
        total_chunks: String(totalChunks),
      });
      await this.request<unknown>("POST", `/api/servers/${serverId}/files/upload-complete?${fin}`);
      onProgress?.(100);
    },
    downloadUrl: (serverId: number, path: string) =>
      this.url(`/api/servers/${serverId}/files/download?path=${encodeURIComponent(path)}`),
  };

  // ── Backups ─────────────────────────────────────────────────────────────────

  readonly backups = {
    list: (serverId: number) =>
      this.request<BackupsListResponse>("GET", `/api/servers/${serverId}/backups`),
    create: (serverId: number, prefix = "backup") =>
      this.request<{ ok: boolean; filename?: string }>(
        "POST",
        `/api/servers/${serverId}/backups/create`,
        { json: { prefix } }
      ),
    delete: (serverId: number, filename: string) =>
      this.request<{ ok: boolean }>(
        "POST",
        `/api/servers/${serverId}/backups/${encodeURIComponent(filename)}/delete`
      ),
    downloadUrl: (serverId: number, filename: string) =>
      this.url(`/api/servers/${serverId}/backups/${encodeURIComponent(filename)}/download`),
    restore: (serverId: number, file: File) => {
      const fd = new FormData();
      fd.append("file", file, file.name);
      return this.request<{ ok: boolean; message?: string }>(
        "POST",
        `/api/servers/${serverId}/backups/restore`,
        { body: fd }
      );
    },
  };

  // ── Schedules ───────────────────────────────────────────────────────────────

  readonly schedules = {
    list: (serverId: number) =>
      this.request<{ ok: boolean; schedules: ScheduleItem[] }>(
        "GET",
        `/api/servers/${serverId}/schedules`
      ),
    create: (
      serverId: number,
      input: {
        name: string;
        cron_expression: string;
        task_type: ScheduleTaskType;
        task_payload: string;
        enabled: boolean;
      }
    ) =>
      this.request<{ ok: boolean; id: number }>("POST", `/api/servers/${serverId}/schedules`, {
        json: input,
      }),
    update: (
      serverId: number,
      scheduleId: number,
      input: {
        name: string;
        cron_expression: string;
        task_type: ScheduleTaskType;
        task_payload: string;
        enabled: boolean;
      }
    ) =>
      this.request<{ ok: boolean }>(
        "POST",
        `/api/servers/${serverId}/schedules/${scheduleId}/update`,
        { json: input }
      ),
    delete: (serverId: number, scheduleId: number) =>
      this.request<{ ok: boolean }>(
        "POST",
        `/api/servers/${serverId}/schedules/${scheduleId}/delete`
      ),
    toggle: (serverId: number, scheduleId: number, enabled: boolean) =>
      this.request<{ ok: boolean }>(
        "POST",
        `/api/servers/${serverId}/schedules/${scheduleId}/toggle`,
        { json: { enabled } }
      ),
    runs: (serverId: number, scheduleId: number) =>
      this.request<{ ok: boolean; runs: ScheduleRun[] }>(
        "GET",
        `/api/servers/${serverId}/schedules/${scheduleId}/runs`
      ),
    runNow: (serverId: number, scheduleId: number) =>
      this.request<{ ok: boolean }>(
        "POST",
        `/api/servers/${serverId}/schedules/${scheduleId}/run-now`
      ),
  };

  // ── Networking ──────────────────────────────────────────────────────────────

  readonly networking = {
    get: (serverId: number) =>
      this.request<ServerNetworkingResponse>("GET", `/api/servers/${serverId}/networking`),
    getBandwidth: (serverId: number) =>
      this.request<{ mbit: number | null }>("GET", `/api/servers/${serverId}/bandwidth`),
    setBandwidth: (serverId: number, mbit: number | null) =>
      this.request<{ ok: boolean }>("POST", `/api/servers/${serverId}/bandwidth`, {
        json: { mbit },
      }),
    addPort: (serverId: number, hostPort: number, containerPort: number, tag = "") =>
      this.request<{ ok: boolean }>("POST", `/api/servers/${serverId}/ports/add`, {
        json: { host_port: hostPort, container_port: containerPort, tag },
      }),
    removePort: (serverId: number, hostPort: number, containerPort: number) =>
      this.request<{ ok: boolean }>("POST", `/api/servers/${serverId}/ports/remove`, {
        json: { host_port: hostPort, container_port: containerPort },
      }),
    tagPort: (serverId: number, hostPort: number, containerPort: number, tag: string) =>
      this.request<{ ok: boolean }>("POST", `/api/servers/${serverId}/ports/tag`, {
        json: { host_port: hostPort, container_port: containerPort, tag },
      }),
    togglePort: (serverId: number, hostPort: number, containerPort: number, enabled: boolean) =>
      this.request<{ ok: boolean }>("POST", `/api/servers/${serverId}/ports/toggle`, {
        json: { host_port: hostPort, container_port: containerPort, enabled },
      }),
    toggleUfw: (serverId: number, hostPort: number, containerPort: number, block: boolean) =>
      this.request<{ ok: boolean; blocked?: boolean; needs_permission?: boolean; fix_command?: string }>(
        "POST",
        `/api/servers/${serverId}/ports/ufw`,
        { json: { host_port: hostPort, container_port: containerPort, block } }
      ),
  };

  // ── Environment ─────────────────────────────────────────────────────────────

  readonly env = {
    get: (serverId: number) =>
      this.request<ServerEnvResponse>("GET", `/api/servers/${serverId}/env`),
    update: (serverId: number, env: string) =>
      this.request<{ ok: boolean }>("POST", `/api/servers/${serverId}/env`, { json: { env } }),
    setPermission: (serverId: number, key: string, editable: boolean, visible: boolean) =>
      this.request<{ ok: boolean }>("POST", `/api/servers/${serverId}/env/permissions`, {
        json: { key, editable, visible },
      }),
  };

  // ── Members ─────────────────────────────────────────────────────────────────

  readonly members = {
    list: (serverId: number) =>
      this.request<ServerMembersResponse>("GET", `/api/servers/${serverId}/members`),
    add: (serverId: number, uid: string) =>
      this.request<{ ok: boolean }>("POST", `/api/servers/${serverId}/members/add`, {
        json: { uid },
      }),
    setPermission: (serverId: number, userId: number, permission: string, mode: PolicyMode) =>
      this.request<{ ok: boolean }>(
        "POST",
        `/api/servers/${serverId}/members/${userId}/permissions`,
        { json: { permission, mode } }
      ),
    remove: (serverId: number, userId: number) =>
      this.request<{ ok: boolean }>("POST", `/api/servers/${serverId}/members/${userId}/remove`),
  };

  // ── Audit ───────────────────────────────────────────────────────────────────

  readonly audit = {
    listGlobal: (params?: { page?: number; limit?: number; action?: string; actor?: string; search?: string }) => {
      const q = new URLSearchParams();
      if (params?.page) q.set("page", String(params.page));
      if (params?.limit) q.set("limit", String(params.limit));
      if (params?.action) q.set("action", params.action);
      if (params?.actor) q.set("actor", params.actor);
      if (params?.search) q.set("search", params.search);
      return this.request<AuditListResponse>("GET", `/api/admin/audit?${q}`);
    },
    listServer: (
      serverId: number,
      params?: { page?: number; limit?: number; action?: string; actor?: string; search?: string }
    ) => {
      const q = new URLSearchParams();
      if (params?.page) q.set("page", String(params.page));
      if (params?.limit) q.set("limit", String(params.limit));
      if (params?.action) q.set("action", params.action);
      if (params?.actor) q.set("actor", params.actor);
      if (params?.search) q.set("search", params.search);
      return this.request<AuditListResponse>("GET", `/api/servers/${serverId}/audit?${q}`);
    },
    downloadServerUrl: (
      serverId: number,
      params?: { action?: string; actor?: string; search?: string }
    ) => {
      const q = new URLSearchParams();
      if (params?.action) q.set("action", params.action);
      if (params?.actor) q.set("actor", params.actor);
      if (params?.search) q.set("search", params.search);
      return this.url(`/api/servers/${serverId}/audit/download?${q}`);
    },
  };

  // ── Admin Control Plane ─────────────────────────────────────────────────────

  readonly admin = {
    bootstrap: () => this.request<AdminBootstrapResponse>("GET", "/api/admin/bootstrap"),
    overview: () =>
      this.request<{
        ok: boolean;
        total_containers: number;
        running_containers: number;
        stopped_containers: number;
        docker_version: string;
        panel_memory_mb: string;
        users_count: number;
      }>("GET", "/api/admin/overview"),
    containers: () =>
      this.request<{
        ok: boolean;
        containers: AdminContainerRow[];
        total: number;
        running: number;
        stopped: number;
      }>("GET", "/api/admin/containers"),
    stopAll: () => this.request<unknown>("POST", "/api/admin/stop-all"),
    getServer: (id: number) =>
      this.request<AdminServerDetailResponse>("GET", `/api/admin/servers/${id}`),
    editServer: (id: number, input: EditServerInput) =>
      this.request<{ ok: boolean; new_id?: number | null; new_short?: string }>(
        "POST",
        `/api/admin/servers/${id}/edit`,
        { json: input }
      ),

    listUsers: () =>
      this.request<{ ok: boolean; users: AdminUserRecord[] }>("GET", "/api/admin/users"),
    createUser: (input: {
      uid: string;
      nickname: string;
      username: string;
      password: string;
      role: string;
    }) => this.request<{ ok: boolean; id: number }>("POST", "/api/admin/users", { json: input }),
    deleteUser: (id: number) =>
      this.request<{ ok: boolean }>("POST", `/api/admin/users/${id}/delete`),
    setUserPassword: (id: number, newPassword: string) =>
      this.request<{ ok: boolean }>("POST", `/api/admin/users/${id}/set-password`, {
        json: { new_password: newPassword },
      }),
    setUserRole: (id: number, role: string) =>
      this.request<{ ok: boolean }>("POST", `/api/admin/users/${id}/set-role`, {
        json: { role },
      }),

    listRoles: () => this.request<AdminRolesResponse>("GET", "/api/admin/roles"),
    createRole: (name: string, description: string, color: string) =>
      this.request<{ ok: boolean }>("POST", "/api/admin/roles", {
        json: { name, description, color },
      }),
    setRolePermissions: (name: string, permissions: Record<string, PolicyMode>, color?: string) =>
      this.request<{ ok: boolean }>(
        "POST",
        `/api/admin/roles/${encodeURIComponent(name)}/permissions`,
        { json: { permissions, color: color ?? "" } }
      ),
    deleteRole: (name: string) =>
      this.request<{ ok: boolean }>(
        "POST",
        `/api/admin/roles/${encodeURIComponent(name)}/delete`
      ),

    listImages: () =>
      this.request<{ ok: boolean; images: DockerImageRecord[] }>("GET", "/api/admin/images"),
    pullImage: (image: string) =>
      this.request<{ ok: boolean }>("POST", "/api/admin/images/pull", { json: { image } }),
    deleteImage: (ref: string) =>
      this.request<{ ok: boolean }>(
        "POST",
        `/api/admin/images/${encodeURIComponent(ref)}/delete`
      ),
    duplicateImage: (ref: string) =>
      this.request<{ ok: boolean; new_id: string }>(
        "POST",
        `/api/admin/images/${encodeURIComponent(ref)}/duplicate`
      ),
    getImageEnv: (ref: string) =>
      this.request<{ ok: boolean; env: string }>(
        "GET",
        `/api/admin/images/${encodeURIComponent(ref)}/env`
      ),
    setImageEnv: (ref: string, env: string) =>
      this.request<{ ok: boolean }>(
        "POST",
        `/api/admin/images/${encodeURIComponent(ref)}/env`,
        { json: { env } }
      ),

    localImages: () => this.request<{ tags: string[] }>("GET", "/api/image/local"),
    imageEnv: (image: string) =>
      this.request<{ ok?: boolean; env?: string[]; error?: string }>(
        "GET",
        `/api/image/env?image=${encodeURIComponent(image)}`
      ),
    imageEnvOverrides: (image: string) =>
      this.request<{ ok: boolean; env: string }>(
        "GET",
        `/api/image/env-overrides?image=${encodeURIComponent(image)}`
      ),
    buildDockerfile: (image: string, file: File) => {
      const fd = new FormData();
      fd.append("image", image);
      fd.append("dockerfile", file, file.name);
      return this.request<{ ok: boolean; image: string }>(
        "POST",
        "/api/image/build-dockerfile",
        { body: fd }
      );
    },
    quotaCheck: () => this.request<QuotaCheckResponse>("GET", "/api/quota-check"),

    setSetting: (key: string, value: string) =>
      this.request<{ ok: boolean }>("POST", "/api/admin/settings", { json: { key, value } }),
    testNotification: (message?: string) =>
      this.request<{ ok: boolean; status: number }>("POST", "/api/admin/notifications/test", {
        json: { message: message || undefined },
      }),
    ufwStatus: () =>
      this.request<{
        ok: boolean;
        active?: boolean;
        output?: string;
        needs_permission?: boolean;
        fix_command?: string;
      }>("GET", "/api/admin/ufw/status"),
    ufwToggle: (enable: boolean) =>
      this.request<{
        ok: boolean;
        enabled?: boolean;
        needs_permission?: boolean;
        fix_command?: string;
      }>("POST", "/api/admin/ufw/toggle", { json: { enable } }),

    storageStats: () =>
      this.request<{
        ok: boolean;
        system: { mount?: string; label?: string; total_gib?: string; used_gib?: string; free_gib?: string; pct?: number; error?: string };
        docker: { mount?: string; label?: string; total_gib?: string; used_gib?: string; free_gib?: string; pct?: number; error?: string };
        current_quota_gb: string;
      }>("GET", "/api/admin/storage/stats"),
    updateDockerDaemon: (defaultQuotaGb: number) =>
      this.request<{
        ok: boolean;
        message?: string;
        needs_permission?: boolean;
        fix_command?: string;
        error?: string;
      }>("POST", "/api/admin/storage/daemon", { json: { default_quota_gb: defaultQuotaGb } }),
    storageMounts: (includeAll = false) =>
      this.request<StorageMountsResponse>(
        "GET",
        `/api/admin/storage/mounts?include_all=${includeAll ? "true" : "false"}`
      ),
    storageDisks: () =>
      this.request<{ ok: boolean; disks: StorageDiskCandidate[]; unsafe_override: boolean }>(
        "GET",
        "/api/admin/storage/disks"
      ),
    changeDiskFs: (device: string, fsType: string, confirmPhrase: string) =>
      this.request<{
        ok: boolean;
        message?: string;
        needs_permission?: boolean;
        fix_command?: string;
        ext4_prjquota_hint?: string;
        ext4_prjquota_command?: string;
      }>("POST", "/api/admin/storage/change-fs", {
        json: { device, fs_type: fsType, confirm_phrase: confirmPhrase },
      }),
    migrateStorage: (serverId: number, targetBasePath: string) =>
      this.request<{
        ok: boolean;
        message?: string;
        quota_note?: string;
        needs_permission?: boolean;
        fix_command?: string;
      }>("POST", "/api/admin/storage/migrate", {
        json: { server_id: serverId, target_base_path: targetBasePath },
      }),

    dbIntegrity: () =>
      this.request<{
        ok: boolean;
        removed_servers: number;
        removed_orphan_ports: number;
        removed_orphan_members: number;
        removed_orphan_env: number;
        removed_orphan_schedules: number;
        removed_orphan_schedule_runs: number;
        total_fixed: number;
      }>("POST", "/api/admin/db-integrity"),

    uploadFavicon: (file: File) => {
      const fd = new FormData();
      fd.append("file", file, file.name);
      return this.request<{ ok: boolean; ext: string }>("POST", "/api/admin/theme/favicon", {
        body: fd,
      });
    },

    checkUpdates: (channel: "stable" | "unstable" = "stable") =>
      this.request<UpdateCheckResponse>("GET", `/api/admin/updates/check?channel=${channel}`),
    applyUpdate: (downloadUrl: string, checksumUrl?: string) =>
      this.request<{ ok: boolean; message?: string; error?: string }>(
        "POST",
        "/api/admin/updates/apply",
        { json: { download_url: downloadUrl, checksum_url: checksumUrl || undefined } }
      ),
  };

  // ── Cluster Nodes (yunexal-node / Docker & Podman) ──────────────────────────

  readonly nodes = {
    list: () => this.request<NodesListResponse>("GET", "/api/admin/nodes"),
    create: (input: CreateNodeInput) =>
      this.request<{ ok: boolean; id: number; uid: string; token: string; env_config: string }>(
        "POST",
        "/api/admin/nodes",
        { json: input }
      ),
    update: (id: number, input: Partial<CreateNodeInput> & { name: string; maintenance_mode?: boolean }) =>
      this.request<{ ok: boolean }>("POST", `/api/admin/nodes/${id}/update`, { json: input }),
    delete: (id: number) =>
      this.request<{ ok: boolean }>("POST", `/api/admin/nodes/${id}/delete`),
    rotateToken: (id: number) =>
      this.request<{ ok: boolean; token: string; env_config: string }>(
        "POST",
        `/api/admin/nodes/${id}/rotate-token`
      ),
    config: (id: number) =>
      this.request<{
        ok: boolean;
        uid: string;
        connection_mode: string;
        engine: string;
        env_config: string;
      }>("GET", `/api/admin/nodes/${id}/config`),
    ping: (id: number) =>
      this.request<{ ok: boolean; health?: Record<string, unknown>; error?: string }>(
        "POST",
        `/api/admin/nodes/${id}/ping`
      ),
  };

  // ── Blueprints Catalog ──────────────────────────────────────────────────────

  readonly blueprints = {
    list: () => this.request<{ ok: boolean; blueprints: BlueprintItem[] }>("GET", "/api/blueprints"),
    create: (input: CreateBlueprintInput) =>
      this.request<{ ok: boolean; id: number; slug: string }>("POST", "/api/admin/blueprints", {
        json: input,
      }),
    update: (id: number, input: CreateBlueprintInput) =>
      this.request<{ ok: boolean }>("POST", `/api/admin/blueprints/${id}/update`, { json: input }),
    delete: (id: number) =>
      this.request<{ ok: boolean }>("POST", `/api/admin/blueprints/${id}/delete`),
    exportUrl: (id: number) => this.url(`/api/blueprints/${id}/export`),
  };
}
