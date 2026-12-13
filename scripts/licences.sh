#!/usr/bin/env bash
# Fails if any Rust dependency has a licence outside the permissive allow-list (see COMPLIANCE.md).
# Usage: scripts/licences.sh [manifest ...]   (default: core/Cargo.toml)
set -euo pipefail
cd "$(dirname "$0")/.."
manifests=("$@")
[ ${#manifests[@]} -gt 0 ] || manifests=(core/Cargo.toml)
for m in "${manifests[@]}"; do
  cargo metadata --format-version 1 --manifest-path "$m" ${CARGO_FLAGS:-} | python3 -c '
import json, re, sys
allowed = {"MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "Unicode-3.0",
           "Unicode-DFS-2016", "0BSD", "CC0-1.0", "Unlicense", "BSL-1.0", "Apache-2.0 WITH LLVM-exception", "MIT-0"}
meta = json.load(sys.stdin)
ours = set(meta["workspace_members"])
bad = []
for p in meta["packages"]:
    if p["id"] in ours:
        continue
    lic = (p.get("license") or "").replace("/", " OR ")
    # Any one permissive choice in an "OR" is enough; every part of an "AND" must be permissive.
    options = [o.strip(" ()") for o in re.split(r"\s+OR\s+", lic) if o.strip()]
    ok = any(all(part.strip(" ()") in allowed for part in re.split(r"\s+AND\s+", o)) for o in options)
    if not ok:
        bad.append("%s %s: %s" % (p["name"], p["version"], lic or "no licence given"))
if bad:
    print("Licences outside the allow-list:\n  " + "\n  ".join(bad))
    sys.exit(1)
print("%d dependencies, all permissive." % (len(meta["packages"]) - len(ours)))
'
done
