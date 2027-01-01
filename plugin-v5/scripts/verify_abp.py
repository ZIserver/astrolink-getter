#!/usr/bin/env python3
"""Structural checks for the built v5 .abp (Python 3.8+, stdlib only).

This is not a substitute for importing the package into an API Level 5 host.
It checks the archive layout, the v5 manifest contract, self-contained web HTML,
component magic, and that the required v5/queue interface names are compiled in.
"""
from __future__ import annotations

import hashlib
import json
import re
import sys
import zipfile
from pathlib import Path

EXPECTED = {"manifest.json", "icon.png", "index.html", "plugin.wasm"}
REQUIRED_PERMISSIONS = {
    "device",
    "request",
    "queue",
    "watchface",
    "mass",
    "interconnect",
    "thirdpartyapp",
    "register_interconnect_recv",
}


def fail(message: str) -> None:
    print(f"FAIL: {message}")
    raise SystemExit(1)


def main() -> None:
    if len(sys.argv) != 2:
        print("usage: verify_abp.py <plugin.abp>")
        raise SystemExit(2)
    path = Path(sys.argv[1])
    if not path.is_file():
        fail(f"missing package: {path}")

    raw = path.read_bytes()
    try:
        with zipfile.ZipFile(path) as archive:
            names = set(archive.namelist())
            if names != EXPECTED:
                fail(f"unexpected archive members: {sorted(names)}")
            manifest = json.loads(archive.read("manifest.json").decode("utf-8"))
            html = archive.read("index.html").decode("utf-8")
            wasm = archive.read("plugin.wasm")
            icon = archive.read("icon.png")
    except zipfile.BadZipFile as exc:
        fail(f"not a zip archive: {exc}")

    if manifest.get("api_level") != 5:
        fail("manifest api_level is not numeric 5")
    if manifest.get("runtime") != "component":
        fail("manifest runtime is not component")
    if manifest.get("wasi_version") != 2:
        fail("manifest wasi_version is not 2")
    if manifest.get("entry") != "plugin.wasm":
        fail("manifest entry is not plugin.wasm")
    if manifest.get("web_entry") != "index.html":
        fail("manifest web_entry is not index.html")
    if "index.html" not in manifest.get("additional_files", []):
        fail("web_entry was not added to additional_files")
    missing = REQUIRED_PERMISSIONS - set(manifest.get("permissions", []))
    if missing:
        fail(f"manifest misses permissions: {sorted(missing)}")
    # Note: id is intentionally omitted while AstroBox-NG-Plugin-Repo's
    # generate-index.mjs drops manifest.id and the client matches id strictly.
    if not manifest.get("name"):
        fail("manifest has no name")

    # The HTML must be self-contained in the API Level 5 sandbox iframe.
    if len(html.encode("utf-8")) > 8 * 1024 * 1024:
        fail("index.html exceeds the 8 MiB v5 limit")
    if not html.strip():
        fail("index.html is empty")
    if "__ASTROBOX_WEB_SESSION__" not in html:
        fail("Web SDK handshake is missing from the built page")
    if re.search(r"<script[^>]+\bsrc\s*=", html, flags=re.I):
        fail("index.html still references an external script")
    if re.search(r"<link[^>]+\bhref\s*=", html, flags=re.I):
        fail("index.html still references an external stylesheet")
    if "state.get" not in html or "state.changed" not in html:
        fail("built page does not reference the v5 state bridge")
    if "install" not in html or "avatar.confirm" not in html:
        fail("built page is missing app action wiring")

    # wasm32-wasip2 component: magic + component-model version bytes.
    if wasm[:8] != b"\x00asm\r\x00\x01\x00":
        fail(f"plugin.wasm is not a component: magic={wasm[:8]!r}")
    for needle in (b"enqueue-package", b"astrobox:psys-web-v5", b"queue.task", b"state.changed"):
        if needle not in wasm:
            fail(f"compiled component does not contain {needle!r}")
    if b"canopus" not in wasm:
        fail("compiled component does not mention canopus")
    if len(icon) == 0 or icon[:8] != b"\x89PNG\r\n\x1a\n":
        fail("icon.png is not a PNG")

    digest = hashlib.sha256(raw).hexdigest()
    print(f"PASS  {path.name}  {len(raw)} bytes")
    print(f"      api_level=5 runtime=component wasi_version=2")
    print(f"      index.html {len(html.encode('utf-8'))} bytes (self-contained)")
    print(f"      plugin.wasm {len(wasm)} bytes (component)")
    print(f"      sha256 {digest}")


if __name__ == "__main__":
    main()
