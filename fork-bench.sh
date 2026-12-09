#!/bin/sh
set -eu
root=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
checkout() {
    dir=$(CDPATH= cd -- "$1/rust" && pwd -P) || return 1
    if [ ! -f "$dir/Cargo.toml" ]; then
        printf 'Missing manifest: %s/Cargo.toml\n' "$dir" >&2
        return 1
    fi
    printf '%s\n' "$dir"
}
fork=$(checkout "${1:?fork checkout}")
data=$(CDPATH= cd -- "${2:?dataset directory}" && pwd)
out=${3:?output directory}
arches="aarch64 x86_64"
double= single= hash_before= hash_after=
if [ "${HASH_ONLY:-0}" = 1 ]; then
    arches=
    : "${HASH_BEFORE:?HASH_ONLY requires HASH_BEFORE}" "${HASH_AFTER:?HASH_ONLY requires HASH_AFTER}"
else
    if [ -n "${DOUBLE:-}" ]; then double=$(checkout "$DOUBLE"); fi
    if [ -n "${SINGLE:-}" ]; then single=$(checkout "$SINGLE"); fi
fi
if [ -n "${HASH_BEFORE:-}${HASH_AFTER:-}" ]; then
    hash_before=$(checkout "${HASH_BEFORE:?HASH_AFTER requires HASH_BEFORE}")
    hash_after=$(checkout "${HASH_AFTER:?HASH_BEFORE requires HASH_AFTER}")
fi
mkdir -p "$out"
out=$(CDPATH= cd -- "$out" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$root"
cp -R Cargo.toml build.rs counters.c src "$tmp/"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
gzip -dc "$data/wiki-Vote.txt.gz" > "$tmp/wiki-Vote"
if [ -n "$arches" ]; then gzip -dc "$data/email-Eu-core.txt.gz" > "$tmp/email-Eu-core"; fi

build() (
    arch=$1 mode=$2 path=$3 features=counters,native-writes,graph3
    case $mode in direct|double|hash-before|hash-after) features=$features,direct-ids;; hinted) features=$features,direct-ids,reserve;; esac
    cp Cargo.lock "$tmp/Cargo.lock"
    if [ "$path" = stock ]; then set -- --locked; else set -- --config "patch.crates-io.link-cli.path=\"$path\""; fi
    cargo build --manifest-path "$tmp/Cargo.toml" --release --features "$features" \
        --target "$arch-apple-darwin" --message-format=json-render-diagnostics "$@" > "$tmp/build.json"
    # Cargo can succeed with an unused patch; check the artifacts before labeling the binary.
    exe=$(python3 - "$tmp/build.json" "$tmp/Cargo.toml" "$path" "$mode" <<'PY'
import json
import os
import sys

log, manifest, checkout, mode = sys.argv[1:]
artifacts = []
with open(log) as stream:
    for line in stream:
        if line.startswith("{"):
            message = json.loads(line)
            if message.get("reason") == "compiler-artifact":
                artifacts.append(message)

def manifest_is(artifact, path):
    return os.path.realpath(artifact["manifest_path"]) == os.path.realpath(path)

if checkout != "stock" and not any(
    manifest_is(a, os.path.join(checkout, "Cargo.toml")) for a in artifacts
):
    sys.exit(f"{mode}: Cargo did not use link-cli from {checkout}")
for artifact in artifacts:
    if artifact.get("executable") and manifest_is(artifact, manifest):
        print(artifact["executable"])
        break
else:
    sys.exit(f"{mode}: Cargo did not report the benchmark executable")
PY
    )
    cp "$exe" "$tmp/$arch-$mode"
)
for arch in $arches; do
    build "$arch" stock stock
    for mode in compat direct hinted; do build "$arch" "$mode" "$fork"; done
done
if [ -n "${double:-}" ]; then build aarch64 double "$double"; fi
if [ -n "${single:-}" ]; then build aarch64 single "$single"; fi
if [ -n "${hash_before:-}" ]; then
    build aarch64 hash-before "$hash_before"
    build aarch64 hash-after "$hash_after"
fi

for arch in $arches; do
    for mode in stock compat direct hinted; do
        for dataset in email-Eu-core wiki-Vote; do
            "$tmp/$arch-$mode" < "$tmp/$dataset" > "$out/$arch-$mode-$dataset.csv"
        done
    done
done
for pair in 'stock single' 'double direct' 'hash-before hash-after'; do
    set -- $pair
    [ -x "$tmp/aarch64-$1" ] && [ -x "$tmp/aarch64-$2" ] || continue
    for r in 1 2 3 4; do
        case $r in 1|4) order="$1 $2";; *) order="$2 $1";; esac
        for mode in $order; do
            "$tmp/aarch64-$mode" < "$tmp/wiki-Vote" > "$out/ab-$r-$mode.csv"
        done
    done
done
