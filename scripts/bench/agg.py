# Medians across repetitions of scripts/bench/run.sh output: python3 agg.py <out-dir> <acss names, comma-separated>
import re, sys, glob, statistics, collections
d = sys.argv[1]; names = sys.argv[2].split(',')  # e.g. base,fix1
rows = collections.defaultdict(list)
pat = re.compile(r'RESULT (\w+) (\w+) (\S+) n=(\d+) change\+style med=([\d.]+) p10=([\d.]+) p90=([\d.]+) style med=([\d.]+) p10=([\d.]+) p90=([\d.]+) (\w+)=(\d+)')
for f in sorted(glob.glob(d + '/*.txt')):
    for line in open(f):
        m = pat.search(line)
        if m:
            rows[(m.group(1), m.group(2), m.group(3))].append((float(m.group(5)), float(m.group(8)), int(m.group(12))))
def med(k, i=0):
    r = rows.get(k)
    return (statistics.median(x[i] for x in r), min(x[i] for x in r), max(x[i] for x in r), sorted(x[2] for x in r)[len(r)//2]) if r else None
pages = ['synthetic', 'wikipedia', 'stripe', 'tailwind', 'mdn']
ops = [('class-remove','class-remove'),('class-restore','class-restore'),('hidden-class-remove','hidden-class-remove'),('hover-on','hover-on'),('hover-off','hover-off'),
 ('rule-nothing-insertRule','rule-nothing-insertRule'),('rule-600-insertRule','rule-600-insertRule'),
 ('rule-nothing-add_sheet','rule-nothing-insertRule'),('rule-nothing-append_sheet_text','rule-nothing-insertRule'),('rule-600-add_sheet','rule-600-insertRule'),('rule-600-append_sheet_text','rule-600-insertRule'),
 ('subtree100-insert','subtree100-insert'),('subtree100-remove','subtree100-remove'),('full','full'),
 ('tick-idle','tick-idle'),('anim-leaf-50','anim-leaf-50'),('anim-leaf-500','anim-leaf-500'),('anim-page-50','anim-page-50'),('anim-page-500','anim-page-500'),
 ('transition-start','transition-start'),('transition-frame','transition-frame')]
def f(v): return ('%.4f' % v) if v < 1 else ('%.3f' % v) if v < 10 else ('%.1f' % v)
for page in pages:
    print('##', page)
    for a, s in ops:
        S = med(('stylo', page, s))
        if not S: continue
        cells = []
        for n in names:
            A = med((n, page, a))
            if not A: cells.append(f'{n} -'); continue
            cells.append(f"{n} {f(A[0])} [{f(A[1])}-{f(A[2])}] w={A[3]} x{A[0]/S[0] if S[0] else float('inf'):.2f}")
        print(f"{a:32s} " + ' | '.join(cells) + f" | stylo {f(S[0])} [{f(S[1])}-{f(S[2])}] w={S[3]}")
