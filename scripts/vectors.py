"""Exact weighted-pool outputs for the program's maths test. Writes programs/t1lt/tests/vectors.txt."""
import random
from decimal import ROUND_FLOOR, Decimal as D, getcontext
from pathlib import Path

getcontext().prec = 80
rng = random.Random(15100)
rows = []
for i in range(6000):
    bi = int(10 ** rng.uniform(0, 19.2))
    bo = int(10 ** rng.uniform(0, 19.2))
    duration = rng.choice([60, 3600, 172800, 1209600])
    elapsed = rng.randint(0, duration)
    start, end = rng.randint(100, 9900), rng.randint(100, 9900)
    wt = start * (duration - elapsed) + end * elapsed
    wc = 10000 * duration - wt
    wi, wo = (wt, wc) if rng.random() < 0.5 else (wc, wt)
    net = min(max(1, int(bi * 10 ** rng.uniform(-18, 1.5))), 2**64 - 1)
    power = (D(bi) / D(bi + net)) ** (D(wi) / D(wo))
    out = int((D(bo) * (1 - power)).to_integral_value(rounding=ROUND_FLOOR))
    rows.append(f"{bi} {wi} {bo} {wo} {net} {out}")
path = Path(__file__).parent.parent / "programs/t1lt/tests/vectors.txt"
path.write_text("# balance_in weight_in balance_out weight_out net_in exact_out\n" + "\n".join(rows) + "\n")
print(len(rows), "vectors")
