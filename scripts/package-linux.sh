#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$ROOT/target/package/zen-rust-linux-x86_64"
rm -rf "$OUT"
mkdir -p "$OUT"
cp "$ROOT/target/release/zen" "$OUT/zen"
cp "$ROOT/README.md" "$ROOT/CHANGELOG.md" "$ROOT/LICENSE" "$OUT/"
mkdir -p "$OUT/docs"
cp "$ROOT/docs/ARCHITECTURE.md" "$ROOT/docs/AUDIT-1227.md" "$ROOT/docs/DESIGN.md" "$ROOT/docs/SECURITY.md" "$ROOT/docs/PARITY.md" "$ROOT/docs/TESTING.md" "$ROOT/docs/BENCHMARKS.md" "$ROOT/docs/READINESS.md" "$ROOT/docs/VISUAL-RESET.md" "$ROOT/docs/FINAL-TRACE-1228.md" "$ROOT/docs/RELEASE-AUDIT-1228.md" "$ROOT/docs/DEPENDENCY-LICENSES.md" "$OUT/docs/"
mkdir -p "$ROOT/target/artifacts"
tar -C "$ROOT/target/package" -cJf "$ROOT/target/artifacts/zen-rust-linux-x86_64.tar.xz" zen-rust-linux-x86_64
(cd "$ROOT/target/artifacts" && sha256sum zen-rust-linux-x86_64.tar.xz > zen-rust-linux-x86_64.tar.xz.sha256)
ls -lh "$ROOT/target/artifacts/zen-rust-linux-x86_64.tar.xz" "$ROOT/target/artifacts/zen-rust-linux-x86_64.tar.xz.sha256"
