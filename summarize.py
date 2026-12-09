import csv
import sys
from math import isfinite
from pathlib import Path
from statistics import median

BACKENDS = ("link-cli", "indexed-graph3")
DATASETS = {"email-Eu-core": "build_52147", "wiki-Vote": "build_215676"}
PAIRS = (("stock", "single"), ("hash-before", "hash-after"), ("double", "direct"))
REPS = range(1, 5)
HEADER = ["backend", "workload", "median_ms", "min_ms", "max_ms", "instructions_per_op"]


def read_summary(path, dataset):
    with path.open(newline="") as f:
        rows = list(csv.reader(f, strict=True))
    if len(rows) < 2 or rows[1] != HEADER:
        raise ValueError("missing benchmark header")

    workloads = (DATASETS[dataset], "enumerate_100000", "update_10000")
    expected = {(backend, workload) for backend in BACKENDS for workload in workloads}
    summary = {}
    for row in rows[2:]:
        key = tuple(row[:2])
        if key not in expected:
            continue
        if key in summary or len(row) != len(HEADER):
            raise ValueError(f"duplicate or incomplete row: {', '.join(key)}")
        if not all(isfinite(float(value)) for value in row[2:]):
            raise ValueError(f"non-finite metric: {', '.join(key)}")
        summary[key] = row

    missing = expected - summary.keys()
    if missing:
        raise ValueError("missing summary rows: " + ", ".join(":".join(key) for key in sorted(missing)))
    # The producer writes cycles and per-query latencies after the summary rows.
    footer = {(tuple(row[:3]), len(row)) for row in rows[2:] if row[:1] == ["median_cycles_per_op"]}
    if footer != {(('median_cycles_per_op', *key), 4) for key in expected}:
        raise ValueError("missing or incomplete cycle rows")
    latencies = {(tuple(row[:2]), len(row)) for row in rows[2:] if row[:1] == ["endpoint_enumeration_latency"]}
    if latencies != {(('endpoint_enumeration_latency', backend), 6) for backend in BACKENDS} or not any(
        len(row) == 5 and row[0] == "clock_floor" for row in rows[2:]
    ):
        raise ValueError("missing or incomplete latency rows")
    return summary


def update(summary, backend="link-cli"):
    row = summary[backend, "update_10000"]
    return float(row[5]), float(row[2]) * 100


def print_comparison(before, after, graph):
    for k, unit in enumerate(["instructions/update", "ns/update"]):
        x, y = [v[k] for v in before], [v[k] for v in after]
        diff = [round(u - v, 2) for u, v in zip(x, y)]
        print(f"  {unit}: {median(x):.2f} -> {median(y):.2f}; paired savings {diff}, median {median(diff):.2f}")
    gap = median(x[0] - g for x, g in zip(before, graph))
    print(f"  gap to graph before change: {gap:.2f} instructions/update")


def main(root):
    paths = {path.name: path for path in root.glob("*.csv")}
    failed = False
    found = False

    def load(name, dataset):
        nonlocal failed
        try:
            return read_summary(root / name, dataset)
        except FileNotFoundError:
            error = "missing file"
        except (OSError, ValueError, csv.Error) as exc:
            error = str(exc)
        print(f"{root / name}: {error}", file=sys.stderr)
        failed = True
        return None

    for a, b in PAIRS:
        names = [(f"ab-{rep}-{a}.csv", f"ab-{rep}-{b}.csv") for rep in REPS]
        if not any(name in paths for pair in names for name in pair):
            continue
        found = True
        complete = []
        for rep, (left, right) in zip(REPS, names):
            before, after = load(left, "wiki-Vote"), load(right, "wiki-Vote")
            if before is not None and after is not None:
                complete.append((rep, before, after))
        print(f"{a} -> {b} ({len(complete)}/{len(REPS)} complete pairs)")
        if complete:
            print("  repeats:", ", ".join(str(rep) for rep, _, _ in complete))
            print_comparison(
                [update(before) for _, before, _ in complete],
                [update(after) for _, _, after in complete],
                [update(before, "indexed-graph3")[0] for _, before, _ in complete],
            )

    benchmarks = sorted(
        (f"{arch}-{mode}-{dataset}.csv", dataset)
        for arch in ("aarch64", "x86_64")
        for mode in ("stock", "compat", "direct", "hinted")
        for dataset in DATASETS
    )
    if any(name in paths for name, _ in benchmarks):
        found = True
        for name, dataset in benchmarks:
            summary = load(name, dataset)
            if summary is not None:
                print(Path(name).stem, *(f"{r[0]}:{r[1]}={r[2]}ms/{r[5]}ins" for r in summary.values()))

    if not found:
        print(f"{root}: no benchmark CSV files found", file=sys.stderr)
    return int(failed or not found)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(f"Usage: {Path(sys.argv[0]).name} RESULTS_DIR")
    sys.exit(main(Path(sys.argv[1])))
