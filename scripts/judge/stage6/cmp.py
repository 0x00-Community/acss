import os, sys, re, collections
root = sys.argv[1]
frames = collections.defaultdict(list)
for f in os.listdir(f"{root}/stylo-1"):
    m = re.match(r"(.+)-(\d+)\.rgba$", f)
    if m: frames[m.group(1)].append(int(m.group(2)))
def load(r, n, k):
    p = f"{root}/{r}/{n}-{k}.rgba"
    return open(p, "rb").read() if os.path.exists(p) else None
def diff(x, y):
    if x is None or y is None: return None
    n = 0
    for i in range(0, len(x), 4):
        if x[i:i+4] != y[i:i+4]: n += 1
    return n
tot = collections.Counter()
for n in sorted(frames):
    row = []
    for k in sorted(frames[n]):
        s1, s2, a1, a2 = (load(r, n, k) for r in ("stylo-1", "stylo-2", "acss-1", "acss-2"))
        ss, aa, sa = diff(s1, s2), diff(a1, a2), diff(s1, a1)
        row.append(f"{k}:{ss}/{aa}/{sa}")
        tot["frames"] += 1
        for key, v in (("ss", ss), ("aa", aa), ("sa", sa)):
            if v: tot[key] += v; tot[key + "_frames"] += 1
            if v is None: tot[key + "_missing"] += 1
    print(f"{n:14s} " + " ".join(row))
print("TOTAL", dict(tot))
