# Changelog

## [0.6.0-beta.1] (Open Beta)

> **Note:** Premature `1.0.x` tags were withdrawn so the project stays in Open Beta until full security, reliability, and release automation milestones are complete.

### Security
- **fix(rbac):** blocked non-`root` admins from resetting `root` or other privileged admin passwords (`POST /api/admin/users/{id}/set-password`).
- **fix(rbac):** added privilege-ceiling enforcement in `POST /api/admin/roles/{name}/permissions` so admins cannot grant permissions above their own role.
- **fix(rbac):** enforced `read` vs `write` modes in `require_admin` middleware (mutations require `write`; `/api/*` returns JSON 401/403 instead of HTML redirects).
- **fix(rbac):** fixed broken SQL column in `db::get_admin_role_names` (`permission_key` → `permission`) and cleaned `role_permission_policy` on `delete_role`.
- **fix(fs/sftp):** replaced path resolution across file manager and SFTP with symlink-aware `path_guard::resolve_confined_path` (blocks dangling symlinks, multi-level symlink escapes, and root deletion/rename).
- **fix(sftp):** added per-IP brute-force rate limiting, read-only vs write access enforcement, global admin access, `MAX_SFTP_READ_LEN` (256 KiB) cap to prevent OOM DoS, handle cap (256), and SFTP audit logging.
- **fix(ws):** enforced `console:write` on WebSocket `Text`/`Binary` stdin frames, audit-logged binary commands, fixed UTF-8 truncation panic, and added periodic session-revocation checks.
- **fix(backups):** sanitized backup prefixes, added pre-wipe `.tar.gz` integrity & symlink/traversal validation, disabled Axum 2 MiB body limit on restore route (capped at 10 GiB), disabled host symlink following during backup creation, enforced per-server retention limits in scheduler, and added backup audit logs.
- **fix(schedules):** enforced underlying server capabilities (`console:write`, `power:write`, `files:write`) on create/update/run-now and capped script steps/delays.
- **fix(docker):** restricted Compose YAML host bind mounts to `root` and blocked sensitive host directories (`/`, `/etc`, `/proc`, `/sys`, `/dev`, `/boot`, `/root`, `docker.sock`).
- **fix(auth):** hardened proxy IP extraction (`X-Real-IP` / rightmost untrusted `X-Forwarded-For` hop), auto-enabled `Secure` cookies behind HTTPS proxies (`X-Forwarded-Proto: https` or `PANEL_SECURE_COOKIES`), moved Argon2 hashing/verification off Tokio workers (`spawn_blocking`) with dummy timing defense, rate-limited `service-login`, fixed canonical username on UID service login, and capped `login_attempts` map size.
- **fix(audit):** closed IP search oracle without `audit.view_ip`, applied role-hierarchy IP masking on global audit, redacted `service_api_key` and webhook tokens in audit logs, and broadened per-server audit matching.
- **fix(ssrf):** added SSRF validation (blocking private/loopback/link-local/metadata IPs, internal hostnames, and HTTP redirects) on webhook settings and delivery.
- **fix(updater):** restricted `POST /api/admin/updates/apply` to `root`, restricted URLs to GitHub release downloads, added SHA-256 verification against `SHA256SUMS.txt`, safe tar extraction, and ELF magic verification.
- **fix(xss):** hardened `escHtml`/`escAttr` and eliminated inline `onclick` interpolation of dynamic strings across `admin.js`, `dashboard.js`, `schedules.js`, `backups.js`, `networking.js`, and `server_card.html`.

### Added
- **feat(cluster):** added distributed **Yunexal 2.0** control-plane + node architecture with a standalone static musl `yunexal-node` daemon supporting both **Direct HTTP/WS API (`:8443`)** and **Outbound WebSocket Reverse Tunnel** (works behind NAT with zero open inbound node ports), per-node bearer token rotation, `/api/admin/nodes` management UI & SDK, and remote container deployment/power dispatch.
- **feat(runtime):** added selectable **Docker** (`/var/run/docker.sock`) and **Podman** (rootful `/run/podman/podman.sock`) container runtime abstraction (`src/runtime.rs`, `CONTAINER_ENGINE=docker|podman|auto`, `PANEL_MODE=panel|hybrid|lite`) enabling mixed Docker + Podman clusters and control-plane-only hosts.
- **feat(blueprints):** added built-in & custom **Blueprints** catalog (`/api/blueprints`, `/admin/blueprints`, YAML export, one-click preset apply in New Server) with 8 seeded presets (Minecraft Paper, Valheim, Factorio, PostgreSQL 16, Redis 7, Node.js 22, Python 3.12, Nginx).
- **feat(os):** created **Yunexal OS** (`distro/yunexal-os/`): interactive English-default (+ Ukrainian) installer with 4 deployment profiles (`Panel only`, `Node only`, `Panel + Node`, `Lite`), Docker vs Podman selector with workload hints, `ext4+prjquota` / `xfs+pquota` / `btrfs` filesystem selector with guidance, OpenRC service units (`yunexal-panel`, `yunexal-node`, `yunexal-podman`), `yunexal-ctl`, and hybrid BIOS+UEFI bootable ISO builder (`build-iso.sh`).
- **feat(ui):** rewrote the entire web interface in **React + TypeScript + Vite** (`frontend/`) with an Industrial Control Plane visual system (matte graphite surfaces, 1px borders, tabular monospace telemetry, functional signal colors only, zero external CDNs), compiled into the single Rust binary via `rust-embed` (`static/dist/`).
- **feat(sdk):** added official zero-dependency TypeScript SDK (`sdk/ts/`, `@yunexal/panel-sdk`), live OpenAPI 3.1 schema (`GET /api/openapi.json`), stateless Bearer / `X-API-Key` authentication with optional `X-Act-As` RBAC scoping, and JSON endpoints (`/api/meta`, `/api/me`, `/api/auth/login`, `/api/auth/logout`, `/api/servers/{id}`, `/api/servers/{id}/networking`, `/api/servers/{id}/files/read`, `/api/servers/create`, `/api/admin/bootstrap`, `/api/admin/users`, `/api/admin/servers/{id}`).
- **feat(distro):** added Alpine Linux + static musl + OpenRC packaging (`distro/alpine/`: OpenRC init script, nginx config, `APKBUILD`, `install-alpine.sh`, and `build-alpine-bundle.sh`).
- **feat(notifications):** implemented real webhook notification delivery (Discord / Slack / custom JSON) for `notifications_on_user_create`, plus background monitor driving `notifications_on_server_down` (60 s poll) and `notifications_on_disk_high` (≥ 90%, 6 h cooldown).
- **ci:** added GitHub Actions CI (`frontend` + `sdk/ts` build, `cargo test --locked`, `cargo clippy --all-targets --locked`) and automated static musl release workflow with `SHA256SUMS.txt`.
- **test:** added 15 unit tests and 10 end-to-end HTTP integration tests covering RBAC, privilege boundaries, embedded SPA CSP nonce injection, JSON auth, stateless SDK API key + `X-Act-As`, OpenAPI 3.1, audit IP privacy, service-login, DB integrity fail-closed, SSRF, SFTP, backup validation, and path confinement.

### Fixed
- **fix(db):** enabled SQLite `PRAGMA foreign_keys = ON` and 5 s busy timeout; transactionally cleaned dependent tables on server deletion; made `POST /api/admin/db-integrity` fail closed (503) if Docker is unreachable so a daemon outage cannot wipe the `servers` table.
- **fix(docker):** preserved container metadata (`cmd`, `entrypoint`, `working_dir`, `user`, `hostname`, `exposed_ports`, `healthcheck`, `stop_signal`) and added safe rename-before-create rollback on recreate; made isolation `iptables`/`ip6tables` rules idempotent; fixed `chattr -R +P`, `--memory 0` reset, and non-fatal cleanup paths.
- **fix(files):** removed hidden `.example`/`.test` filter, added 5 MiB editor size cap, isolated concurrent upload/chunk temp directories, fixed shell escaping (`sh_esc`), and added Alpine fallback for root-owned delete/rename.
- **fix(privacy):** hid global user directory from non-admin server owners in `/api/servers/{id}/members` and hid webhook secrets/user table in `build_admin_template` from unauthorized roles.
- **chore(repo):** removed committed 42.8 MB release binaries (`yunex-release/`) from git and aligned `package-github-release.sh` with `yunexal-panel-linux-x86_64.tar.gz` + `SHA256SUMS.txt`.

### Previous Open Beta changes (merged from withdrawn 1.0.x draft)
- **fix(console):** macro delete in the Command Macros modal now stays available when the container is stopped; only macro run actions are blocked.
- **fix(console):** popular-macros hover panel now waits 500ms before hiding after mouse leave, so moving the cursor into the popup is reliable.
- **fix(console):** bumped `console.js` cache-bust to `v=6` to ship the hotfix immediately.
- **feat(console):** command macro strip above the terminal with quick-run chips and a manage modal.
- **feat(console):** per-server browser-stored command history with ArrowUp / ArrowDown recall and deduped submission history.
- **feat(console):** autocomplete dropdown for terminal commands that combines macros and recent history, including custom project-specific commands saved by the user.

### Changed
- **feat(console):** bumped console asset cache-bust versions so the updated command UI loads immediately after deploy.
- **chore(release):** added `scripts/release/package-github-release.sh` to bundle `yunexal-panel.bin`, `yunexal-setup.bin`, and a 1.0.0 source archive for GitHub Releases.
- **fix(console):** command macros now stay disabled until the container is running, and `type a command` autocomplete now uses recent history only.
- **fix(console):** deleting a macro now asks for confirmation before removing it.
- **fix(console):** removed command history from the console input; Enter now sends only the current line, with no recall or typeahead.
- **fix(console):** removed the extra wrapper around the command input so the field stretches full width again.
- **feat(console):** macro bar can now collapse/expand, and it defaults to a compact collapsed state on phones.
- **fix(console):** macro bar collapse state is now stored separately for mobile vs desktop, so phones stay compact by default.
- **fix(console):** moved the macro chips out of the page flow and into the macros modal to keep the console header compact.
- **fix(console):** moved the macros access button into the command bar so it sits inline with `type a command`.
- **feat(console):** macros launcher is now icon-only, with a hover popover showing the top 5 most-used user macros and a click opening macro settings.
- **fix(console):** phone users now get a long-press preview for popular macros, while a normal tap still opens macro settings.
- **feat(console):** macros can now have editable hotkeys, and matching key combos trigger the saved macro instantly.
- **fix(console):** macro chips and the popular-macros popup now sort by usage and recency metadata instead of saved order.
- **feat(schedules):** added script schedules with ordered steps, so a cron entry can run command, delay, power, and backup actions in sequence.
- **fix(schedules):** optimized the scenario editor design with clearer step hierarchy, type accents, and mobile-friendly spacing.
- **fix(schedules):** moved the schedule modal inside `.yu-main` for SPA navigation and added null-safe guards in `openModal()` to prevent DOM null crashes.
- **fix(schedules):** script-step numbers now auto-renumber after deletions, so numbering always stays continuous (1, 2, 3...).
- **style(schedules):** redesigned the modal `Enabled` control into a clearer toggle switch with helper copy for better desktop/mobile UX.
- **docs(schedules):** added a small cron format instruction with examples below `Cron Expression` in the schedule modal.
- **fix(files):** prevented SPA race on Files tab entry by deduplicating rapid page-shown eager loads and using safe element-targeted HTMX reload calls (fixes `querySelector` null crash).
- **fix(console):** switched to a local patched xterm CSS bundle and rewrote overline+underline decoration rules, removing browser `text-decoration` parse warnings.
- **fix(console):** moved console modals (`macroModal`, `killModal`) inside `.yu-main`, so macro launcher and kill dialog work immediately after sidebar SPA navigation.
- **fix(spa):** sidebar navigation now force-detaches all non-target `.yu-main` views before attach, preventing runaway page scroll after leaving Console.
- **fix(console):** cleanup now removes orphan xterm measurement probe nodes (`top:-50000px`, `width:50000px`) on SPA page switches, fixing runaway bi-directional scrolling after leaving Console.
- **fix(console):** bumped `console.js` cache-bust to `v=5` so the orphan xterm cleanup ships immediately.
- **fix(spa):** sidebar tab cache now stores the initial page title, so `document.title` correctly updates when returning to cached tabs (e.g., Settings -> Console).
- **fix(spa):** bumped `sidebar.js` cache-bust to `v=12` so the title-sync fix loads without stale browser assets.
- **fix(files):** cancelling the Upload file picker no longer crashes `fbUploadFiles`; added empty-selection early return and null-safe progress UI updates.
- **fix(files):** bumped `files.js` cache-bust to `v=5` so the upload-cancel crash fix is delivered immediately.
- **fix(files):** moved Files page auxiliary UI nodes (toasts, upload progress, rename/create modals, context menu) inside `.yu-main`, so they are available after sidebar SPA tab swaps.
- **fix(files):** normalized Files modal/backdrop z-index on open, fixing blocked modal controls when backdrop intercepted clicks after SPA attach.
- **fix(files):** bumped `files.js` cache-bust to `v=6` for the modal stacking fix.
- **fix(files):** Files modals now open with Bootstrap `backdrop: false` and cleanup stray backdrops, fixing pointer interception in SPA stacking contexts.
- **fix(files):** bumped `files.js` cache-bust to `v=7` for the backdrop interception fix.
- **fix(sidebar):** pressing `Escape` now closes the mobile sidebar in both server pages and admin panel.
- **fix(sidebar):** bumped `sidebar.js` to `v=13` and `admin.js` to `v=25` so the Escape shortcut ships without stale cache.
- **fix(admin):** added explicit `/admin/` route alias to `admin_page`, so trailing-slash admin URL no longer returns 404.
- **feat(admin):** implemented the `Notifications` tab with real persisted settings (global toggle, webhook URL, email recipients, and event toggles) instead of a placeholder panel.
- **feat(admin):** added root-only `POST /api/admin/notifications/test` webhook test API with URL validation and audit logging.
- **fix(admin):** removed the `SOON` marker for `Notifications` in admin sidebar and bumped `admin.js` cache-bust to `v=26`.

## [0.5.1] - 2026-05-24

### Added
- **feat(sftp):** built-in SFTP server with Pterodactyl-style authentication
  — username `{server_id}.{panel_username}`, password verified via Argon2id,
  session chrooted to server volume, Ed25519 host key auto-generated and
  encrypted in DB, configurable port (default 2022), Cloudflare Spectrum and
  DNS-only modes documented in admin settings.

### Fixed
- **fix(docker):** `--cpus` now always passed to `docker update`, including
  when the value is `0`, so clearing the CPU limit is correctly applied.
- **fix(installer):** export `PATH` explicitly for busybox init environments.
- **fix(installer):** replace `lsblk` with `/sys/block` for disk detection.
- **fix(installer):** auto-select system disk when only one is available.

### Security
- **feat(audit):** IP addresses in audit log hidden behind `audit.view_ip`
  permission.
