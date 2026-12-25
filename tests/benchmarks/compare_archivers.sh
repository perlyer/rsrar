#!/usr/bin/env bash
set -euo pipefail
ARCHIVE="${1:-tests/benchmarks/corpora/sample.tar.zst}"
WORK="${TMPDIR:-/tmp}/rsrar-bench"
mkdir -p "${WORK}"

hyperfine --warmup 2 --runs 7 \
  --prepare "rm -rf '${WORK}/out' && mkdir -p '${WORK}/out'" \
  "./target/release/rsrar extract '${ARCHIVE}' -d '${WORK}/out' --here -q" \
  "tar -xf '${ARCHIVE}' -C '${WORK}/out'"
