import argparse
import os
from pathlib import Path
import re
import statistics
import subprocess


RESULT = re.compile(
    r"^RESULT acss (\S+) (\S+) n=(\d+) (?:change\+style )?"
    r"med=([\d.]+) p10=([\d.]+) p90=([\d.]+)"
    r"(?: style med=([\d.]+) p10=([\d.]+) p90=([\d.]+))?$"
)


def observations(output):
    rows = {}
    for line in output.splitlines():
        if not line.startswith("RESULT "):
            continue
        row = RESULT.fullmatch(line.split(" restyled=")[0].split(" elements=")[0])
        if row is None:
            raise ValueError(f"Unexpected benchmark output: {line}")
        page, op, count, *measurements = row.groups()
        rows[(page, op, "total")] = (int(count), *(float(value) for value in measurements[:3]))
        if op == "first-cascade":
            rows[(page, op, "style")] = (int(count), *(float(value) for value in measurements[3:]))
    if not rows:
        raise ValueError("Benchmark reported no timings")
    return rows


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--ua", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=6)
    parser.add_argument("--runs", type=int, default=101)
    parser.add_argument("--ops", default="first selectors idle class attribute rule-nothing rule-600 full-unchanged")
    parser.add_argument("pages", type=Path, nargs="+")
    args = parser.parse_args()
    if args.rounds < 1 or args.runs < 1:
        parser.error("--rounds and --runs must be positive")
    args.out.mkdir(parents=True, exist_ok=True)
    samples = {"baseline": {}, "candidate": {}}
    builds = (("baseline", args.baseline.resolve()), ("candidate", args.candidate.resolve()))
    env = dict(os.environ, UA_SHEET=str(args.ua.resolve()), BENCH_RUNS=str(args.runs), BENCH_OPS=args.ops)
    for round_index in range(args.rounds):
        order = builds if round_index % 2 == 0 else builds[::-1]
        for page in args.pages:
            env["BENCH_PAGES"] = str(page.resolve())
            for label, binary in order:
                process = subprocess.run(
                    [binary, "--ignored", "--exact", "--nocapture", "--test-threads", "1", "restyle_bench"],
                    env=env, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT
                )
                (args.out / f"{round_index:02d}-{page.stem}-{label}.txt").write_text(process.stdout)
                process.check_returncode()
                for key, measurement in observations(process.stdout).items():
                    samples[label].setdefault(key, []).append(measurement)

    print("page,op,phase,rounds,n_per_build,base_ms,base_p10_ms,base_p90_ms,candidate_ms,candidate_p10_ms,candidate_p90_ms,delta_pct")
    for (page, op, phase), base in sorted(samples["baseline"].items()):
        candidate = samples["candidate"][(page, op, phase)]
        base_summary = [statistics.median(column) for column in list(zip(*base))[1:]]
        candidate_summary = [statistics.median(column) for column in list(zip(*candidate))[1:]]
        delta = f"{(candidate_summary[0] / base_summary[0] - 1) * 100:.1f}" if base_summary[0] else ""
        times = ",".join(f"{value:.5f}" for value in base_summary + candidate_summary)
        print(f"{page},{op},{phase},{len(base)},{sum(row[0] for row in base)},{times},{delta}")


if __name__ == "__main__":
    main()
