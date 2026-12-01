# Yunexal OS (Alpine musl + OpenRC)

Bootable server distribution and interactive installer for **Yunexal 2.0** (distributed Panel + Node architecture with selectable Docker or Podman runtimes).

## Deployment Profiles (Installer Step 2)

| Profile | Binaries Active | Local Container Engine | Intended Role |
|---|---|---|---|
| **Panel only** | `yunexal-panel`, `nginx` | None (`PANEL_MODE=panel`) | Control plane managing remote `yunexal-node` hosts |
| **Node only** | `yunexal-node` | Docker or Podman | Headless compute/game node (Direct API `:8443` or Outbound Reverse Tunnel for NAT) |
| **Panel + Node** | `yunexal-panel`, `yunexal-node`, `nginx` | Docker or Podman | Full distributed stack on one host + ready to attach additional remote nodes |
| **Lite (All-in-One)** | `yunexal-panel`, `nginx` | Docker or Podman | Single monolithic binary talking directly to local runtime; minimal RAM footprint |

## Container Runtime Choice (Installer Step 3)

- **Docker** (`/var/run/docker.sock`): Best for Docker Compose stacks, third-party game images expecting `docker.sock`, native Buildx Dockerfile builds, and widest template compatibility.
- **Podman** (rootful `/run/podman/podman.sock` via `yunexal-podman` OpenRC service): Daemonless OCI engine with fork-exec container isolation, lower idle overhead, and full Docker-compatible socket API.

## Container Storage Filesystem Recommendation (Installer Step 4)

- **`ext4 + prjquota` (Recommended default)**: Best match for Docker `overlay2` and Podman `overlay`, SQLite/Minecraft world I/O, native Yunexal per-container disk quotas (`chattr +P`), and minimal memory usage.
- **`xfs + pquota` (`ftype=1`)**: Recommended for dedicated multi-TB NVMe/RAID data disks with millions of small files (cannot be shrunk online).
- **`btrfs` (`compress=zstd`)**: Built-in subvolume snapshots and transparent compression; disable CoW (`nodatacow`) on heavy database directories.

## Build Bootable ISO

```sh
./distro/yunexal-os/build-iso.sh
```

Produces hybrid BIOS + UEFI image `out/yunexal-os-0.6.0-beta.1-x86_64.iso` and `.sha256` checksum.
