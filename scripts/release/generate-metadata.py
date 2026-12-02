#!/usr/bin/env python3
"""Generate CycloneDX 1.5 SBOM, SHA256SUMS.txt, and release manifest.json."""

import datetime
import hashlib
import json
import pathlib
import re
import subprocess
import sys
import uuid


def sha256_file(path: pathlib.Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def parse_cargo_lock(lock_path: pathlib.Path) -> list[dict]:
    if not lock_path.exists():
        return []
    components = []
    text = lock_path.read_text(encoding="utf-8", errors="ignore")
    blocks = text.split("[[package]]")
    for blk in blocks[1:]:
        m_name = re.search(r'^name\s*=\s*"([^"]+)"', blk, re.M)
        m_ver = re.search(r'^version\s*=\s*"([^"]+)"', blk, re.M)
        if not m_name or not m_ver:
            continue
        name, ver = m_name.group(1), m_ver.group(1)
        components.append(
            {
                "type": "library",
                "name": name,
                "version": ver,
                "purl": f"pkg:cargo/{name}@{ver}",
            }
        )
    return components


def parse_npm_lock(lock_path: pathlib.Path) -> list[dict]:
    if not lock_path.exists():
        return []
    data = json.loads(lock_path.read_text(encoding="utf-8"))
    pkgs = data.get("packages", {})
    seen = set()
    components = []
    for key, meta in pkgs.items():
        if not key or not key.startswith("node_modules/"):
            continue
        name = key.split("node_modules/")[-1]
        ver = meta.get("version")
        if not ver or (name, ver) in seen:
            continue
        seen.add((name, ver))
        components.append(
            {
                "type": "library",
                "name": name,
                "version": ver,
                "purl": f"pkg:npm/{name}@{ver}",
            }
        )
    return components


def classify_artifact(name: str) -> dict:
    arch = "any"
    for candidate in ("x86_64", "aarch64", "amd64", "arm64"):
        if candidate in name:
            arch = "x86_64" if candidate == "amd64" else ("aarch64" if candidate == "arm64" else candidate)
            break

    libc = None
    if "-musl" in name or "alpine" in name or "yunexal-os-" in name:
        libc = "musl"
    elif "-glibc" in name:
        libc = "glibc"

    kind = "other"
    experimental = "experimental" in name
    if name.endswith(".iso"):
        kind = "iso"
    elif "lxc-alpine" in name:
        kind = "proxmox-lxc"
    elif "oci-" in name and name.endswith(".tar.gz"):
        kind = "oci-image"
    elif name.endswith(".apk"):
        kind = "android-apk"
        arch = "android-universal"
        experimental = True
    elif name.endswith(".tgz") and "sdk" in name:
        kind = "sdk-npm"
        arch = "noarch"
    elif name.endswith(".tar.gz") and ("-musl" in name or "-glibc" in name):
        kind = "binary-archive"
    elif name == "compose.yaml":
        kind = "compose"
        arch = "noarch"
    elif name == "sbom-cyclonedx.json":
        kind = "sbom"
        arch = "noarch"

    return {
        "kind": kind,
        "arch": arch,
        "libc": libc,
        "experimental": experimental,
    }


def git_commit(root: pathlib.Path) -> str:
    try:
        return subprocess.check_output(
            ["git", "-C", str(root), "rev-parse", "--short=12", "HEAD"],
            text=True,
            stderr=subprocess.DEVNULL,
        ).strip()
    except Exception:
        return "unknown"


def main() -> None:
    if len(sys.argv) < 4:
        print("Usage: generate-metadata.py <root_dir> <release_dir> <version> [signer_method]", file=sys.stderr)
        sys.exit(1)

    root = pathlib.Path(sys.argv[1]).resolve()
    rel_dir = pathlib.Path(sys.argv[2]).resolve()
    version = sys.argv[3]
    signer_method = sys.argv[4] if len(sys.argv) > 4 else "none"
    now_iso = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    commit = git_commit(root)

    # 1. Generate CycloneDX 1.5 SBOM
    cargo_deps = parse_cargo_lock(root / "Cargo.lock")
    npm_deps = parse_npm_lock(root / "frontend" / "package-lock.json")
    sbom = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": f"urn:uuid:{uuid.uuid4()}",
        "version": 1,
        "metadata": {
            "timestamp": now_iso,
            "component": {
                "type": "application",
                "name": "yunexal-panel",
                "version": version,
                "purl": f"pkg:generic/yunexal-panel@{version}",
            },
            "properties": [
                {"name": "yunexal:git_commit", "value": commit},
                {"name": "yunexal:cargo_components", "value": str(len(cargo_deps))},
                {"name": "yunexal:npm_components", "value": str(len(npm_deps))},
            ],
        },
        "components": cargo_deps + npm_deps,
    }
    sbom_path = rel_dir / "sbom-cyclonedx.json"
    sbom_path.write_text(json.dumps(sbom, indent=2) + "\n", encoding="utf-8")

    # 2. Hash all release artifacts (excluding metadata/signature files generated after)
    skip_names = {
        "SHA256SUMS.txt",
        "SHA256SUMS.txt.minisig",
        "SHA256SUMS.txt.sig",
        "manifest.json",
        "manifest.json.minisig",
        "manifest.json.sig",
        "yunexal-release.pub",
    }
    files = sorted(
        p for p in rel_dir.iterdir()
        if p.is_file() and p.name not in skip_names and not p.name.endswith((".sha256", ".minisig", ".sig"))
    )

    sums_lines = []
    artifacts = []
    for p in files:
        digest = sha256_file(p)
        sums_lines.append(f"{digest}  {p.name}")
        meta = classify_artifact(p.name)
        artifacts.append(
            {
                "filename": p.name,
                "kind": meta["kind"],
                "arch": meta["arch"],
                "libc": meta["libc"],
                "experimental": meta["experimental"],
                "size_bytes": p.stat().st_size,
                "sha256": digest,
            }
        )

    sums_path = rel_dir / "SHA256SUMS.txt"
    sums_path.write_text("\n".join(sums_lines) + ("\n" if sums_lines else ""), encoding="utf-8")

    manifest = {
        "schema_version": 1,
        "project": "yunexal-panel",
        "version": version,
        "tag": f"v{version}",
        "git_commit": commit,
        "built_at": now_iso,
        "sbom": "sbom-cyclonedx.json",
        "checksums": "SHA256SUMS.txt",
        "signing": {
            "method": signer_method,
            "public_key": "yunexal-release.pub" if signer_method != "none" else None,
        },
        "artifacts": artifacts,
    }
    manifest_path = rel_dir / "manifest.json"
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")

    print(
        f"==> Generated metadata: {len(artifacts)} artifact(s), "
        f"SBOM ({len(cargo_deps)} cargo + {len(npm_deps)} npm components), SHA256SUMS.txt, manifest.json"
    )


if __name__ == "__main__":
    main()
