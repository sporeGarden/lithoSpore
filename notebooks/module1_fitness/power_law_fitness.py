#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""
Module 1: fitness trajectories of the long-term evolution experiment.
Tier 1 baseline (Python, standard library only).

Repeats the model comparison of Wiser, Ribeck & Lenski (2013), Science
342:1364, on the data the authors deposited at Dryad (CC0,
doi:10.5061/dryad.0hc2m): the colony counts of 928 competition assays for
twelve populations over 50,000 generations.

Two curves are fitted by least squares to each population's mean fitness at
each time point (441 points), as in the paper:

    hyperbolic   w(t) = 1 + a t / (t + b)      levels off at 1 + a
    power law    w(t) = (b t + 1)^a            never levels off

Nothing here is generated from a model. If the deposited file is missing the
script exits with code 2 (skip); it never falls back to stand-in data.

Data:     artifact/data/wiser_2013/Concatenated.LTEE.data.all.csv
Expected: validation/expected/module1_fitness.json
Tier 2:   crates/ltee-fitness (the same steps in Rust)
"""

import csv
import hashlib
import io
import json
import math
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
DATA_FILE = ROOT / "artifact" / "data" / "wiser_2013" / "Concatenated.LTEE.data.all.csv"
EXPECTED_PATH = ROOT / "validation" / "expected" / "module1_fitness.json"
FIGURES_DIR = ROOT / "figures"


# ── the two curves ───────────────────────────────────────────────────────

def hyperbolic(t, a, b):
    return 1.0 + a * t / (t + b)


def power_law(t, a, b):
    return (b * t + 1.0) ** a


MODELS = {
    "hyperbolic": (hyperbolic, [(0.5, 2000.0), (1.0, 5000.0), (0.7, 500.0), (2.0, 50000.0), (0.3, 200.0)]),
    "power_law": (power_law, [(0.1, 0.005), (0.2, 0.001), (0.05, 0.05), (0.5, 0.0001), (0.1, 0.0005)]),
}


# ── the deposited file ───────────────────────────────────────────────────

def num(s):
    try:
        return float(s)
    except (TypeError, ValueError):
        return float("nan")


def parse(text):
    rows = []
    for r in csv.DictReader(io.StringIO(text)):
        pop = r["Population"].strip()
        rows.append({
            "gen": int(float(r["Generation"])),
            "pop": pop,
            "evolved_is_red": r["Red.Pop"].strip() == pop,
            "red0": num(r["Red.0"]), "white0": num(r["White.0"]), "d0": num(r["D.0"]),
            "red1": num(r["Red.1"]), "white1": num(r["White.1"]), "d1": num(r["D.1"]),
            "fitness": num(r["Fitness"]),
        })
    return rows


def fitness_from_counts(r):
    """Each competitor's realised growth rate is ln(final x dilution / initial x
    dilution); fitness is the evolved population's rate over its ancestor's."""
    try:
        red = math.log((r["red1"] * r["d1"]) / (r["red0"] * r["d0"]))
        white = math.log((r["white1"] * r["d1"]) / (r["white0"] * r["d0"]))
    except (ValueError, ZeroDivisionError):
        return float("nan")
    return red / white if r["evolved_is_red"] else white / red


def population_means(rows):
    """Replicates averaged within each population at each time point."""
    acc = {}
    for r in rows:
        if math.isfinite(r["fitness"]):
            acc.setdefault((r["pop"], r["gen"]), []).append(r["fitness"])
    return [(float(g), sum(v) / len(v)) for (_, g), v in sorted(acc.items())]


def grand_means(points):
    acc = {}
    for t, w in points:
        acc.setdefault(t, []).append(w)
    return [(t, sum(v) / len(v)) for t, v in sorted(acc.items())]


# ── least squares by Nelder-Mead on the logarithms of the parameters ─────

def rss(f, pts, a, b):
    return sum((w - f(t, a, b)) ** 2 for t, w in pts)


def nelder_mead(fn, x0, iters=4000):
    sim = [list(x0), [x0[0] + 0.4, x0[1]], [x0[0], x0[1] + 0.4]]
    val = [fn(x) for x in sim]
    for it in range(iters):
        order = sorted(range(3), key=lambda k: val[k])
        sim = [sim[k] for k in order]
        val = [val[k] for k in order]
        if it > 50 and abs(val[2] - val[0]) <= 1e-15 * (abs(val[0]) + 1e-300):
            break
        cen = [(sim[0][0] + sim[1][0]) / 2, (sim[0][1] + sim[1][1]) / 2]
        worst = sim[2]
        refl = [2 * cen[0] - worst[0], 2 * cen[1] - worst[1]]
        fr = fn(refl)
        if fr < val[0]:
            exp = [3 * cen[0] - 2 * worst[0], 3 * cen[1] - 2 * worst[1]]
            fe = fn(exp)
            sim[2], val[2] = (exp, fe) if fe < fr else (refl, fr)
        elif fr < val[1]:
            sim[2], val[2] = refl, fr
        else:
            con = [(cen[0] + worst[0]) / 2, (cen[1] + worst[1]) / 2]
            fc = fn(con)
            if fc < val[2]:
                sim[2], val[2] = con, fc
            else:
                for i in (1, 2):
                    sim[i] = [(sim[0][0] + sim[i][0]) / 2, (sim[0][1] + sim[i][1]) / 2]
                    val[i] = fn(sim[i])
    k = min(range(3), key=lambda i: val[i])
    return sim[k], val[k]


def fit(model, pts):
    f, starts = MODELS[model]

    def fn(x):
        try:
            v = rss(f, pts, math.exp(x[0]), math.exp(x[1]))
        except (OverflowError, ValueError, ZeroDivisionError):
            return 1e300
        return v if math.isfinite(v) else 1e300

    best = None
    for a0, b0 in starts:
        x, _ = nelder_mead(fn, [math.log(a0), math.log(b0)])
        x, v = nelder_mead(fn, x)                     # restart from the answer to tighten it
        if best is None or v < best[1]:
            best = (x, v)
    (la, lb), v = best
    n = len(pts)
    return {"a": math.exp(la), "b": math.exp(lb), "rss": v, "n": n,
            "bic": n * math.log(v / n) + 2 * math.log(n)}


def forecast_bias(model, pts, grand, up_to):
    """Mean of (forecast - measured) over the averages after `up_to`, for a
    curve fitted only to the points at or before `up_to`."""
    f = MODELS[model][0]
    r = fit(model, [p for p in pts if p[0] <= up_to])
    late = [p for p in grand if p[0] > up_to]
    return sum(f(t, r["a"], r["b"]) - w for t, w in late) / len(late)


# ── the checks ───────────────────────────────────────────────────────────

def main():
    t0 = time.monotonic()
    print("=" * 72)
    print("  lithoSpore Module 1: LTEE fitness trajectories")
    print("  Wiser, Ribeck & Lenski 2013 | deposited data, doi:10.5061/dryad.0hc2m")
    print("=" * 72)

    if not EXPECTED_PATH.exists():
        print(f"\n  SKIP: expected values not found at {EXPECTED_PATH}")
        return 2
    if not DATA_FILE.exists():
        print(f"\n  SKIP: deposited data file not present: {DATA_FILE.name}")
        print("        no stand-in data is generated")
        return 2
    expected = json.loads(EXPECTED_PATH.read_text(encoding="utf-8"))

    passed = total = 0

    def check(ok, what):
        nonlocal passed, total
        total += 1
        passed += 1 if ok else 0
        print(f"  [{'PASS' if ok else 'FAIL'}] {what}")

    raw = DATA_FILE.read_bytes()
    md5 = hashlib.md5(raw).hexdigest()
    d = expected["data"]
    check(len(raw) == d["bytes"] and md5 == d["md5"],
          f"Data file is the deposited one: {len(raw)} bytes, md5 {md5} (Dryad lists {d['md5']})")

    rows = parse(raw.decode("latin-1"))
    measured = [r for r in rows if math.isfinite(r["fitness"])]
    pts = population_means(rows)
    grand = grand_means(pts)
    pops = sorted({r["pop"] for r in rows})
    s = expected["shape"]
    check(len(rows) == s["assays"] and len(measured) == s["assays_with_result"] and len(pops) == s["populations"]
          and len(grand) == s["time_points"] and len(pts) == s["population_means"] and grand[-1][0] == s["last_generation"],
          f"Shape: {len(rows)} assays ({len(measured)} with a result), {len(pops)} populations, "
          f"{len(grand)} time points to generation {grand[-1][0]:.0f}, {len(pts)} population means")

    worst = max(abs(fitness_from_counts(r) - r["fitness"]) for r in measured)
    check(worst < 1e-8, f"Fitness recomputed from colony counts for {len(measured)} assays: largest difference {worst:.1e}")

    hyp, pow_ = fit("hyperbolic", pts), fit("power_law", pts)
    print(f"  hyperbolic  w = 1 + {hyp['a']:.4f} t / (t + {hyp['b']:.0f})   rss {hyp['rss']:.4f}  BIC {hyp['bic']:.2f}")
    print(f"  power law   w = ({pow_['b']:.5f} t + 1)^{pow_['a']:.4f}          rss {pow_['rss']:.4f}  BIC {pow_['bic']:.2f}")

    pc = expected["printed_curves"]
    ok = (f"{hyp['a']:.4f}" == pc["hyperbolic"]["a"] and f"{hyp['b']:.0f}" == pc["hyperbolic"]["b"]
          and f"{pow_['a']:.4f}" == pc["power_law"]["a"] and f"{pow_['b']:.5f}" == pc["power_law"]["b"])
    check(ok, f"Fits round to the printed curves: hyperbolic a={hyp['a']:.4f} b={hyp['b']:.0f}, "
              f"power law a={pow_['a']:.4f} b={pow_['b']:.5f}")

    off = 0.0
    for g, hv, pv in zip(pc["at_generations"], pc["hyperbolic"]["values"], pc["power_law"]["values"]):
        off = max(off, abs(hyperbolic(g, hyp["a"], hyp["b"]) - hv), abs(power_law(g, pow_["a"], pow_["b"]) - pv))
    check(off < 5e-4, f"Quoted values at 40,000, 50,000 and 60,000 generations matched within {off:.4f}")

    gap = hyp["bic"] - pow_["bic"]
    check(gap > 10.0, f"Power law preferred: BIC gap {gap:.2f} (hyperbolic minus power law; > 10 is decisive)")

    ok, detail = True, ""
    for up_to in (5000.0, 10000.0, 20000.0):
        h = forecast_bias("hyperbolic", pts, grand, up_to)
        p = forecast_bias("power_law", pts, grand, up_to)
        ok = ok and h < 0.0 and abs(p) < abs(h)
        detail += f" to {up_to:.0f}: {h:+.3f} / {p:+.3f};"
    check(ok, f"Forecast bias (hyperbolic / power law), fitted{detail} hyperbolic low, power law closer")

    ref = expected["reference_fits"]

    def rel(x, y):
        return abs((x - y) / y)

    worst = max(rel(hyp["a"], ref["hyperbolic"]["a"]), rel(hyp["b"], ref["hyperbolic"]["b"]),
                rel(pow_["a"], ref["power_law"]["a"]), rel(pow_["b"], ref["power_law"]["b"]))
    check(worst < 1e-5 and abs(gap - ref["bic_gap"]) < 1e-3,
          f"Matches the reference run: largest relative difference {worst:.1e}; BIC gap {gap:.4f} vs {ref['bic_gap']:.4f}")

    elapsed_ms = int((time.monotonic() - t0) * 1000)
    overall = "PASS" if passed == total else "FAIL"
    print(f"\n{'=' * 72}")
    print(f"  RESULT: {overall} - {passed}/{total} checks ({elapsed_ms}ms)")
    print(f"{'=' * 72}")
    print(json.dumps({"module": "power_law_fitness", "status": overall, "tier": 1, "checks": total,
                      "checks_passed": passed, "runtime_ms": elapsed_ms,
                      "model_fits": {"hyperbolic": hyp, "power_law": pow_}, "bic_gap": gap}, indent=2))

    write_figure(pts, grand, hyp, pow_, FIGURES_DIR / "m1_fitness_trajectory.svg")
    return 0 if passed == total else 1


# ── the figure (plain SVG, no plotting library needed) ───────────────────

def write_figure(pts, grand, hyp, pow_, path):
    W, H, ml, mr, mt, mb = 900, 550, 70, 30, 50, 60
    x1, ylo, yhi = 50000.0, 0.8, 2.2

    def X(t):
        return ml + t / x1 * (W - ml - mr)

    def Y(w):
        return mt + (yhi - w) / (yhi - ylo) * (H - mt - mb)

    def curve(f, r):
        return " ".join(f"{X(t):.1f},{Y(f(t, r['a'], r['b'])):.1f}" for t in (x1 * i / 200 for i in range(201)))

    o = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {W} {H}" font-family="sans-serif" font-size="13">',
         f'<rect width="{W}" height="{H}" fill="white"/>',
         f'<text x="{W / 2}" y="26" text-anchor="middle" font-size="16">LTEE fitness, generations 0 to 50,000: deposited data of Wiser, Ribeck &amp; Lenski (2013)</text>']
    for g in range(0, 50001, 10000):
        o.append(f'<line x1="{X(g):.1f}" x2="{X(g):.1f}" y1="{mt}" y2="{H - mb}" stroke="#e3e3e3"/>')
        o.append(f'<text x="{X(g):.1f}" y="{H - mb + 20}" text-anchor="middle">{g:,}</text>')
    for k in range(8):
        w = 0.8 + 0.2 * k
        o.append(f'<line x1="{ml}" x2="{W - mr}" y1="{Y(w):.1f}" y2="{Y(w):.1f}" stroke="#e3e3e3"/>')
        o.append(f'<text x="{ml - 8}" y="{Y(w) + 4:.1f}" text-anchor="end">{w:.1f}</text>')
    o.append(f'<text x="{(ml + W - mr) / 2}" y="{H - 14}" text-anchor="middle">generation</text>')
    o.append(f'<text x="20" y="{(mt + H - mb) / 2}" text-anchor="middle" transform="rotate(-90 20 {(mt + H - mb) / 2})">fitness relative to the ancestor</text>')
    for t, w in pts:
        if ylo <= w <= yhi:
            o.append(f'<circle cx="{X(t):.1f}" cy="{Y(w):.1f}" r="2" fill="#9a9a9a" opacity="0.45"/>')
    o.append(f'<polyline points="{curve(hyperbolic, hyp)}" fill="none" stroke="#c9792b" stroke-width="2.2" stroke-dasharray="7 5"/>')
    o.append(f'<polyline points="{curve(power_law, pow_)}" fill="none" stroke="#2f8f4e" stroke-width="2.2"/>')
    for t, w in grand:
        o.append(f'<circle cx="{X(t):.1f}" cy="{Y(w):.1f}" r="4" fill="#1b1b1b"/>')
    lx, ly = ml + 330, H - mb - 92
    o.append(f'<rect x="{lx - 12}" y="{ly - 20}" width="480" height="92" fill="white" stroke="#cccccc"/>')
    o.append(f'<circle cx="{lx + 6}" cy="{ly - 4}" r="4" fill="#1b1b1b"/><text x="{lx + 22}" y="{ly}">mean over populations (grey: each population)</text>')
    o.append(f'<line x1="{lx - 4}" x2="{lx + 16}" y1="{ly + 18}" y2="{ly + 18}" stroke="#2f8f4e" stroke-width="2.2"/>'
             f'<text x="{lx + 22}" y="{ly + 22}">power law  w = ({pow_["b"]:.5f} t + 1)^{pow_["a"]:.4f}</text>')
    o.append(f'<line x1="{lx - 4}" x2="{lx + 16}" y1="{ly + 40}" y2="{ly + 40}" stroke="#c9792b" stroke-width="2.2" stroke-dasharray="7 5"/>'
             f'<text x="{lx + 22}" y="{ly + 44}">hyperbolic  w = 1 + {hyp["a"]:.4f} t / (t + {hyp["b"]:.0f})</text>')
    o.append(f'<text x="{lx + 22}" y="{ly + 64}" fill="#555555">BIC gap {hyp["bic"] - pow_["bic"]:.1f} in favour of the power law; 441 points</text>')
    o.append("</svg>")
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("\n".join(o) + "\n", encoding="utf-8", newline="\n")
        print(f"  figure written: {path.name}")
    except OSError as e:
        print(f"  (figure not written: {e})")


if __name__ == "__main__":
    sys.exit(main())
