#!/usr/bin/env bash
set -euo pipefail
ARCHIVE="${1:-tests/benchmarks/corpora/sample.tar.zst}"
WORK="${TMPDIR:-/tmp}/rsrar-bench"
mkdir -p "${WORK}"

if [[ ! -f "${ARCHIVE}" ]]; then
  CORPUS="tests/benchmarks/corpora/C1-SourceCode-sample"
  if [[ ! -d "${CORPUS}" ]]; then
    cargo run --release -p xtask -- prepare-corpora tests/benchmarks/corpora
  fi
  mkdir -p "$(dirname "${ARCHIVE}")"
  ./target/release/rsrar compress -f tar.zst -q "${ARCHIVE}" "${CORPUS}"
fi

hyperfine --warmup 2 --runs 7 \
  --prepare "rm -rf '${WORK}/out' && mkdir -p '${WORK}/out'" \
  "./target/release/rsrar extract '${ARCHIVE}' -d '${WORK}/out' --here -q" \
  "tar -xf '${ARCHIVE}' -C '${WORK}/out'"
