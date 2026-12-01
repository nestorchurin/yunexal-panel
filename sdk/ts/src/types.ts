export type PolicyMode = "none" | "read" | "write";

export interface PanelMeta {
  ok: boolean;
  panel_name: string;
  panel_accent: string;
  panel_version: string;
  sdk_version: string;
}

export interface AuthUser {
  id: number;
  uid: string;
  nickname: string;
  username: string;
  role: string;
  role_color: string;
  is_admin: boolean;
  is_root: boolean;
  created_at: string;
}

export interface MeResponse {
  ok: boolean;
  user: AuthUser;
  permissions: Record<string, PolicyMode>;
  panel: {
    name: string;
    accent: string;
    version: string;
    sftp_enabled: boolean;
    sftp_port: string;
  };
}

export interface DashboardContainer {
  db_id: number;
  name: string;
  owner: string;
  state: string;
  status: string;
}

export interface DashboardResponse {
  ok: boolean;
  is_admin: boolean;
  containers: DashboardContainer[];
}

export interface DeviceSession {
  session_id: string;
  ip: string;
  user_agent: string;
  created_at: string;
  last_seen_at: string;
  is_current: boolean;
}

export interface ServerContainerInfo {
  id: string;
  short_id: string;
  name: string;
  state: string;
  status: string;
  db_id: number;
}

export interface ServerPermissions {
  console: PolicyMode;
  files: PolicyMode;
  networking: PolicyMode;
  audit: PolicyMode;
  settings: PolicyMode;
  power: PolicyMode;
  members: PolicyMode;
  schedules: PolicyMode;
  [key: string]: PolicyMode;
}

export interface ServerDetailResponse {
  ok: boolean;
  id: number;
  container: ServerContainerInfo;
  is_admin: boolean;
  is_owner: boolean;
  can_edit_keys: boolean;
  permissions: ServerPermissions;
  sftp_enabled: boolean;
  sftp_port: string;
  sftp_username_hint: string;
  max_backups: number;
  max_schedule_runs: number;
}

export interface ServerStats {
  state: string;
  status: string;
  cpu: number;
  ram: number;
  ram_limit: number;
  rx: number;
  tx: number;
  blk_read: number;
  blk_write: number;
}

export interface ConsoleStatsFrame {
  state: string;
  cpu: number;
  ram: number;
  ram_limit: number;
  rx: number;
  tx: number;
  blk_read: number;
  blk_write: number;
}

export interface BatchStatItem {
  db_id: number;
  cpu: number;
  ram: number;
  ram_limit: number;
}

export interface ServerDiskResponse {
  used_bytes: number;
  limit_bytes: number | null;
  used_mb?: number;
  limit_mb?: number | null;
}

export interface FileEntry {
  name: string;
  path: string;
  is_dir: boolean;
  editable: boolean;
  meta: string;
  icon: string;
  color: string;
  is_archive: boolean;
}

export interface FileReadResponse {
  ok: boolean;
  path: string;
  filename: string;
  content: string;
  size_bytes: number;
  can_write: boolean;
}

export interface BackupEntry {
  name: string;
  size_bytes: number;
  created_at: string;
}

export interface BackupsListResponse {
  ok: boolean;
  backups: BackupEntry[];
  max_backups: number;
}

export type ScheduleTaskType = "command" | "power" | "backup" | "script";

export interface ScheduleScriptStep {
  type: "command" | "power" | "backup" | "delay";
  cmd?: string;
  action?: "start" | "stop" | "restart" | "kill";
  prefix?: string;
  seconds?: number;
}

export interface ScheduleItem {
  id: number;
  server_id: number;
  name: string;
  cron_expression: string;
  task_type: ScheduleTaskType;
  task_payload: string;
  enabled: boolean;
  last_run_at: string | null;
  next_run_at: string | null;
  created_at: string;
}

export interface ScheduleRun {
  id: number;
  schedule_id: number;
  status: string;
  output: string;
  started_at: string;
  finished_at: string | null;
}

export interface PortEntry {
  host_port: number;
  container_port: number;
  tag: string;
  enabled: boolean;
  ufw_blocked: boolean;
}

export interface ServerNetworkingResponse {
  ok: boolean;
  bandwidth_mbit: number | null;
  ufw_enabled: boolean;
  bandwidth_enabled: boolean;
  is_admin: boolean;
  ports: PortEntry[];
}

export interface EnvPermission {
  user_editable: boolean;
  user_visible: boolean;
}

export interface ServerEnvResponse {
  ok: boolean;
  env: string;
  permissions: Record<string, EnvPermission>;
}

export interface ServerMember {
  user_id: number;
  username: string;
  uid: string;
  nickname: string;
  display_name: string;
  is_owner: boolean;
  permissions: Record<string, PolicyMode>;
}

export interface ServerMembersResponse {
  ok: boolean;
  can_write: boolean;
  permissions: string[];
  members: ServerMember[];
  users: Array<{
    id: number;
    username: string;
    uid: string;
    nickname: string;
    display_name: string;
  }>;
}

export interface AuditEntry {
  id: number;
  actor: string;
  actor_role: string;
  action: string;
  target: string;
  detail: string;
  ip: string | null;
  user_agent: string;
  created_at: string;
}

export interface AuditListResponse {
  ok: boolean;
  entries: AuditEntry[];
  total: number;
  page: number;
  pages: number;
}

export interface AdminUserRecord {
  id: number;
  uid: string;
  nickname: string;
  username: string;
  role: string;
  created_at: string;
}

export interface AdminContainerRow {
  db_id: number;
  name: string;
  short_id: string;
  owner: string;
  state: string;
  status: string;
  cpu_usage: string;
  ram_usage: string;
}

export interface AdminRoleRecord {
  name: string;
  description: string;
  color: string;
  is_system: boolean;
  users_count: number;
  permissions: string[];
  policy: Record<string, PolicyMode>;
}

export interface PermissionCatalogItem {
  key: string;
  label: string;
  description: string;
  group?: string;
}

export interface AdminRolesResponse {
  ok: boolean;
  roles: AdminRoleRecord[];
  permissions: PermissionCatalogItem[];
  permission_groups: Array<{ name: string; permissions: string[] }>;
}

export interface DockerImageRecord {
  id: string;
  full_id: string;
  repo_tags: string[];
  size_mb: string;
  created: string;
  in_use: boolean;
}

export interface AdminBootstrapResponse {
  ok: boolean;
  summary: {
    total_containers: number;
    running_containers: number;
    stopped_containers: number;
    users_count: number;
    nodes_total?: number;
    nodes_online?: number;
  };
  docker: {
    engine?: "docker" | "podman";
    available?: boolean;
    version: string;
    api_version: string;
    os: string;
    arch: string;
    mem_gb: string;
    cpus: number;
    storage_driver: string;
  };
  host: {
    kernel: string;
    uptime: string;
    load_avg: string;
    ram_used_gb: string;
    ram_total_gb: string;
    swap_used_gb: string;
    swap_total_gb: string;
  };
  zram: {
    active: boolean;
    devices: number;
    disk_mb: string;
    orig_mb: string;
    compr_mb: string;
    ratio: string;
    algorithm: string;
  };
  panel: {
    version: string;
    mode?: "lite" | "panel" | "hybrid";
    engine?: "docker" | "podman";
    listen_addr: string;
    memory_mb: string;
    name: string;
    accent: string;
  };
  settings: {
    ufw_enabled: boolean;
    bandwidth_enabled: boolean;
    docker_default_quota: string;
    container_storage_path: string;
    storage_unsafe_override: boolean;
    sftp_enabled: boolean;
    sftp_port: string;
    has_service_api_key: boolean;
  };
  notifications: {
    enabled: boolean;
    webhook_url: string;
    email_to: string;
    on_server_down: boolean;
    on_disk_high: boolean;
    on_user_create: boolean;
  };
}

export interface AdminServerDetailResponse {
  ok: boolean;
  id: number;
  container: ServerContainerInfo;
  edit: {
    name: string;
    image: string;
    env: string;
    ports: string;
    cpu: number;
    memory_mb: number;
    disk_limit: string;
    bandwidth_mbit: string;
    owner_id: number;
    max_schedule_runs: number;
    max_backups: number;
  };
  current_storage_source: string;
  current_storage_base: string;
  users: Array<{
    id: number;
    uid: string;
    nickname: string;
    username: string;
    role: string;
  }>;
}

export interface StorageMountEntry {
  device: string;
  mount: string;
  fs_type: string;
  has_prjquota: boolean;
  has_ext4: boolean;
  free_gib: string;
  total_gib: string;
  used_pct: number;
  suggested_path: string;
  selectable: boolean;
  blocked_reason: string;
}

export interface StorageMountsResponse {
  ok: boolean;
  mounts: StorageMountEntry[];
  current_path: string;
  default_allowed: boolean;
  default_reason: string;
  default_path: string;
  unsafe_override: boolean;
}

export interface StorageDiskCandidate {
  device: string;
  kname: string;
  parent: string;
  fs_type: string;
  mountpoint: string;
  size: string;
}

export interface UpdateCheckResponse {
  ok: boolean;
  channel?: "stable" | "unstable";
  current_version?: string;
  latest_version?: string;
  has_update?: boolean;
  published_at?: string;
  changelog?: string;
  download_url?: string;
  checksum_url?: string;
  release_url?: string;
  latest_commit?: string;
  commit_message?: string;
  commit_date?: string;
  source_url?: string;
  can_auto_apply?: boolean;
  error?: string;
}

export interface CreateServerInput {
  name: string;
  image: string;
  config: string;
  bandwidth_mbit?: string;
  owner_id?: number;
  container_storage_path?: string;
  max_schedule_runs?: number;
  node_id?: number;
}

export type ContainerEngine = "docker" | "podman" | "auto";
export type NodeConnectionMode = "direct" | "tunnel" | "local";

export interface ClusterNode {
  id: number;
  uid: string;
  name: string;
  location: string;
  fqdn: string;
  scheme: "http" | "https";
  daemon_port: number;
  sftp_port: number;
  connection_mode: NodeConnectionMode;
  engine: ContainerEngine;
  memory_mb: number;
  disk_mb: number;
  cpu_cores: number;
  maintenance_mode: boolean;
  status: string;
  tunnel_connected: boolean;
  servers_count: number;
  last_heartbeat_at: string | null;
  agent_version: string;
  runtime_version: string;
  os_info: string;
  storage_fs: string;
  created_at: string;
}

export interface NodesListResponse {
  ok: boolean;
  panel_mode: "lite" | "panel" | "hybrid";
  local_engine: "docker" | "podman";
  local_available: boolean;
  nodes: ClusterNode[];
}

export interface CreateNodeInput {
  name: string;
  location?: string;
  fqdn?: string;
  scheme?: "http" | "https";
  daemon_port?: number;
  sftp_port?: number;
  connection_mode?: NodeConnectionMode;
  engine?: ContainerEngine;
  memory_mb?: number;
  disk_mb?: number;
  cpu_cores?: number;
}

export interface BlueprintItem {
  id: number;
  slug: string;
  name: string;
  category: string;
  description: string;
  engine_compat: "both" | "docker" | "podman";
  image: string;
  compose_yaml: string;
  default_ports: string;
  default_env: string;
  default_cpu: number;
  default_memory_mb: number;
  default_disk_limit: string;
  is_builtin: boolean;
  created_at: string;
}

export interface CreateBlueprintInput {
  slug?: string;
  name: string;
  category?: string;
  description?: string;
  engine_compat?: "both" | "docker" | "podman";
  image: string;
  compose_yaml: string;
  default_ports?: string;
  default_env?: string;
  default_cpu?: number;
  default_memory_mb?: number;
  default_disk_limit?: string;
}

export interface EditServerInput {
  name: string;
  image: string;
  owner_id: number;
  memory_mb: number;
  cpu: number;
  disk_limit?: string;
  bandwidth_mbit?: string;
  ports: string;
  env: string;
  max_schedule_runs?: number;
  max_backups?: number;
}

export interface QuotaCheckResponse {
  ok: boolean;
  has_quota: boolean;
  has_ext4_prjquota: boolean;
  ext4_without_prjquota: boolean;
  unsafe_override: boolean;
}
