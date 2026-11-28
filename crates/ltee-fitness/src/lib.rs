// SPDX-License-Identifier: AGPL-3.0-or-later

//! Module 1: fitness trajectories of the long-term evolution experiment
//!
//! Repeats the model comparison of Wiser, Ribeck & Lenski (2013), *Science*
//! 342:1364, on the data the authors deposited (Dryad, CC0,
//! doi:10.5061/dryad.0hc2m): the colony counts of 928 competition assays for
//! twelve populations over 50,000 generations.
//!
//! Two curves are fitted by least squares to each population's mean fitness at
//! each time point (441 points), as in the paper:
//!
//! ```text
//! hyperbolic   w(t) = 1 + a t / (t + b)      levels off at 1 + a
//! power law    w(t) = (b t + 1)^a            never levels off
//! ```
//!
//! Nothing in this module is generated from a model. If the deposited file is
//! not present the module is skipped; it never falls back to stand-in data.
//!
//! Tier 1: dispatches to the Python baseline.
//! Tier 2: pure Rust (parsing, checksum, Nelder-Mead fits, BIC comparison).

use litho_core::harness;
use litho_core::{ModuleResult, ValidationStatus};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::time::Instant;

/// Name of the deposited data file, kept byte for byte.
pub const DATA_FILE: &str = "Concatenated.LTEE.data.all.csv";
/// MD5 of the deposited file as listed by Dryad.
pub const DATA_MD5: &str = "295cae6114ea687b2b140935c71ccebc";
/// Size of the deposited file in bytes.
pub const DATA_BYTES: usize = 68_275;

const NAME: &str = "power_law_fitness";

/// Run module 1 validation with the given paths and tier.
#[must_use]
pub fn run_validation(data_dir: &str, expected: &str, max_tier: u8) -> ModuleResult {
    let start = Instant::now();

    if !Path::new(expected).exists() {
        return harness::skip(NAME, 1, start, "Expected values not found");
    }

    if !Path::new(data_dir).exists() {
        return harness::skip(
            NAME,
            1,
            start,
            "Data not present — the deposited Dryad file is required",
        );
    }

    if max_tier >= 2 {
        return run_tier2_rust(data_dir, expected, start);
    }
    if max_tier >= 1 {
        return harness::dispatch_python(
            NAME,
            Path::new("notebooks/module1_fitness/power_law_fitness.py"),
            Path::new("."),
        );
    }

    harness::tier0_structural(NAME, expected, start)
}

// ── The deposited file ───────────────────────────────────────────────

/// One competition assay: an evolved population against its marked ancestor.
#[derive(Debug, Clone)]
pub struct Assay {
    pub generation: u32,
    pub population: String,
    /// True when the evolved population is the red (Ara−) competitor.
    pub evolved_is_red: bool,
    pub red0: f64,
    pub white0: f64,
    pub d0: f64,
    pub red1: f64,
    pub white1: f64,
    pub d1: f64,
    /// The fitness value given in the file (NaN when the assay has none).
    pub fitness: f64,
}

/// A mean fitness at one time: of one population, or over populations.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub t: f64,
    pub w: f64,
}

fn num(s: &str) -> f64 {
    s.trim().parse::<f64>().unwrap_or(f64::NAN)
}

/// Parse the deposited CSV. Columns are found by name.
#[must_use]
pub fn parse(text: &str) -> Vec<Assay> {
    let mut lines = text.lines();
    let Some(header) = lines.next() else {
        return Vec::new();
    };
    let cols: Vec<&str> = header.split(',').map(str::trim).collect();
    let find = |name: &str| cols.iter().position(|c| *c == name);
    let (
        Some(i_gen),
        Some(i_red),
        Some(i_pop),
        Some(i_r0),
        Some(i_w0),
        Some(i_d0),
        Some(i_r1),
        Some(i_w1),
        Some(i_d1),
        Some(i_fit),
    ) = (
        find("Generation"),
        find("Red.Pop"),
        find("Population"),
        find("Red.0"),
        find("White.0"),
        find("D.0"),
        find("Red.1"),
        find("White.1"),
        find("D.1"),
        find("Fitness"),
    )
    else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let c: Vec<&str> = line.split(',').collect();
        if c.len() < cols.len() {
            continue;
        }
        let generation = num(c[i_gen]);
        if !generation.is_finite() || generation < 0.0 {
            continue;
        }
        let population = c[i_pop].trim().to_string();
        out.push(Assay {
            // checked just above: finite and not negative
            #[allow(clippy::cast_sign_loss)]
            generation: generation as u32,
            evolved_is_red: c[i_red].trim() == population,
            population,
            red0: num(c[i_r0]),
            white0: num(c[i_w0]),
            d0: num(c[i_d0]),
            red1: num(c[i_r1]),
            white1: num(c[i_w1]),
            d1: num(c[i_d1]),
            fitness: num(c[i_fit]),
        });
    }
    out
}

/// Relative fitness from the colony counts of one assay.
///
/// Each competitor's realised growth rate is ln(final count × dilution /
/// initial count × dilution); fitness is the evolved population's rate over
/// its ancestor's.
#[must_use]
pub fn fitness_from_counts(a: &Assay) -> f64 {
    let red = ((a.red1 * a.d1) / (a.red0 * a.d0)).ln();
    let white = ((a.white1 * a.d1) / (a.white0 * a.d0)).ln();
    if a.evolved_is_red {
        red / white
    } else {
        white / red
    }
}

/// Each population's mean fitness at each time point (replicates averaged
/// within the population). These are the points the published fit was made to.
#[must_use]
pub fn population_means(assays: &[Assay]) -> Vec<Point> {
    let mut acc: BTreeMap<(String, u32), (f64, u32)> = BTreeMap::new();
    for a in assays {
        if !a.fitness.is_finite() {
            continue;
        }
        let e = acc
            .entry((a.population.clone(), a.generation))
            .or_insert((0.0, 0));
        e.0 += a.fitness;
        e.1 += 1;
    }
    acc.into_iter()
        .map(|((_, g), (s, n))| Point {
            t: f64::from(g),
            w: s / f64::from(n),
        })
        .collect()
}

/// The mean over populations at each time point (of the population means).
#[must_use]
#[allow(clippy::cast_sign_loss)] // generations are whole and not negative
pub fn grand_means(points: &[Point]) -> Vec<Point> {
    let mut acc: BTreeMap<u32, (f64, u32)> = BTreeMap::new();
    for p in points {
        let e = acc.entry(p.t as u32).or_insert((0.0, 0));
        e.0 += p.w;
        e.1 += 1;
    }
    acc.into_iter()
        .map(|(g, (s, n))| Point {
            t: f64::from(g),
            w: s / f64::from(n),
        })
        .collect()
}

// ── MD5 (RFC 1321), to confirm the file is the deposited one ─────────

/// MD5 of `bytes` as lowercase hex. Used only to compare the data file with
/// the checksum its archive lists; not used for security.
#[must_use]
// written as the standard states it: its letters, its 64-byte blocks, its table of floor(|sin(i+1)| * 2^32)
#[allow(
    clippy::many_single_char_names,
    clippy::cast_sign_loss,
    clippy::chunks_exact_to_as_chunks
)]
pub fn md5_hex(bytes: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5,
        9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10,
        15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    let k: Vec<u32> = (0..64)
        .map(|i| (f64::from(i + 1).sin().abs() * 4_294_967_296.0).floor() as u32)
        .collect();

    let mut msg = bytes.to_vec();
    let bit_len = (bytes.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());

    let (mut a0, mut b0, mut c0, mut d0) = (
        0x6745_2301_u32,
        0xefcd_ab89_u32,
        0x98ba_dcfe_u32,
        0x1032_5476_u32,
    );
    for chunk in msg.chunks_exact(64) {
        let mut m = [0_u32; 16];
        for (i, w) in chunk.chunks_exact(4).enumerate() {
            m[i] = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = String::with_capacity(32);
    for v in [a0, b0, c0, d0] {
        for byte in v.to_le_bytes() {
            let _ = write!(out, "{byte:02x}");
        }
    }
    out
}

// ── The two curves and the fit ───────────────────────────────────────

/// Which curve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Model {
    Hyperbolic,
    PowerLaw,
}

impl Model {
    /// Value of the curve at generation `t`.
    #[must_use]
    pub fn eval(self, t: f64, a: f64, b: f64) -> f64 {
        match self {
            Self::Hyperbolic => 1.0 + a * t / (t + b),
            Self::PowerLaw => b.mul_add(t, 1.0).powf(a),
        }
    }

    const fn starts(self) -> [[f64; 2]; 5] {
        match self {
            Self::Hyperbolic => [
                [0.5, 2000.0],
                [1.0, 5000.0],
                [0.7, 500.0],
                [2.0, 50000.0],
                [0.3, 200.0],
            ],
            Self::PowerLaw => [
                [0.1, 0.005],
                [0.2, 0.001],
                [0.05, 0.05],
                [0.5, 0.0001],
                [0.1, 0.0005],
            ],
        }
    }
}

/// A least-squares fit of one curve.
#[derive(Debug, Clone, Copy)]
pub struct Fit {
    pub a: f64,
    pub b: f64,
    pub rss: f64,
    pub n: usize,
    pub bic: f64,
}

fn rss(model: Model, pts: &[Point], a: f64, b: f64) -> f64 {
    pts.iter()
        .map(|p| {
            let d = p.w - model.eval(p.t, a, b);
            d * d
        })
        .sum()
}

/// Nelder-Mead in two dimensions; `f` is minimised from `x0`.
// plain arithmetic on purpose: the same steps, in the same order, as the browser and Python versions
#[allow(clippy::suboptimal_flops)]
fn nelder_mead(f: &dyn Fn([f64; 2]) -> f64, x0: [f64; 2]) -> ([f64; 2], f64) {
    let mut s = [
        (x0, f(x0)),
        ([x0[0] + 0.4, x0[1]], 0.0),
        ([x0[0], x0[1] + 0.4], 0.0),
    ];
    s[1].1 = f(s[1].0);
    s[2].1 = f(s[2].0);

    for it in 0..4000 {
        s.sort_by(|p, q| p.1.total_cmp(&q.1));
        if it > 50 && (s[2].1 - s[0].1).abs() <= 1e-15 * (s[0].1.abs() + 1e-300) {
            break;
        }
        let cen = [
            f64::midpoint(s[0].0[0], s[1].0[0]),
            f64::midpoint(s[0].0[1], s[1].0[1]),
        ];
        let worst = s[2].0;
        let refl = [2.0 * cen[0] - worst[0], 2.0 * cen[1] - worst[1]];
        let fr = f(refl);
        if fr < s[0].1 {
            let exp = [3.0 * cen[0] - 2.0 * worst[0], 3.0 * cen[1] - 2.0 * worst[1]];
            let fe = f(exp);
            s[2] = if fe < fr { (exp, fe) } else { (refl, fr) };
        } else if fr < s[1].1 {
            s[2] = (refl, fr);
        } else {
            let con = [
                f64::midpoint(cen[0], worst[0]),
                f64::midpoint(cen[1], worst[1]),
            ];
            let fc = f(con);
            if fc < s[2].1 {
                s[2] = (con, fc);
            } else {
                let best = s[0].0;
                for v in &mut s[1..] {
                    v.0 = [
                        f64::midpoint(best[0], v.0[0]),
                        f64::midpoint(best[1], v.0[1]),
                    ];
                    v.1 = f(v.0);
                }
            }
        }
    }
    s.sort_by(|p, q| p.1.total_cmp(&q.1));
    s[0]
}

/// Least-squares fit of `model` to `pts`. Both parameters are positive, so
/// the search runs on their logarithms, from several starting points, and
/// each search is restarted once from its own answer.
#[must_use]
pub fn fit(model: Model, pts: &[Point]) -> Option<Fit> {
    if pts.len() < 3 {
        return None;
    }
    let obj = |x: [f64; 2]| -> f64 {
        let v = rss(model, pts, x[0].exp(), x[1].exp());
        if v.is_finite() { v } else { 1e300 }
    };
    let mut best: Option<([f64; 2], f64)> = None;
    for s in model.starts() {
        let first = nelder_mead(&obj, [s[0].ln(), s[1].ln()]);
        let again = nelder_mead(&obj, first.0);
        if best.is_none_or(|b| again.1 < b.1) {
            best = Some(again);
        }
    }
    let (x, val) = best?;
    if !val.is_finite() || val >= 1e300 {
        return None;
    }
    let n = pts.len();
    let nf = n as f64;
    Some(Fit {
        a: x[0].exp(),
        b: x[1].exp(),
        rss: val,
        n,
        bic: nf.mul_add((val.max(1e-300) / nf).ln(), 2.0 * nf.ln()),
    })
}

/// Mean of (forecast − measured) over the grand means after `up_to`, for a
/// curve fitted only to the points at or before `up_to`.
#[must_use]
pub fn forecast_bias(model: Model, pts: &[Point], grand: &[Point], up_to: f64) -> Option<f64> {
    let early: Vec<Point> = pts.iter().copied().filter(|p| p.t <= up_to).collect();
    let late: Vec<&Point> = grand.iter().filter(|p| p.t > up_to).collect();
    if late.is_empty() {
        return None;
    }
    let f = fit(model, &early)?;
    let sum: f64 = late.iter().map(|p| model.eval(p.t, f.a, f.b) - p.w).sum();
    Some(sum / late.len() as f64)
}

// ── Tier 2 ───────────────────────────────────────────────────────────

struct Tally {
    passed: u32,
    total: u32,
}

impl Tally {
    fn check(&mut self, ok: bool, what: &str) {
        self.total += 1;
        if ok {
            self.passed += 1;
        }
        eprintln!("  [{}] {what}", if ok { "PASS" } else { "FAIL" });
    }
}

fn rel(x: f64, y: f64) -> f64 {
    ((x - y) / y).abs()
}

fn run_tier2_rust(data_dir: &str, expected_path: &str, start: Instant) -> ModuleResult {
    let Some(expected) = harness::load_expected(expected_path) else {
        return harness::skip(NAME, 2, start, "Cannot parse expected values JSON");
    };

    let path = Path::new(data_dir).join(DATA_FILE);
    let Ok(bytes) = std::fs::read(&path) else {
        return harness::skip(
            NAME,
            2,
            start,
            "Deposited data file not present (Concatenated.LTEE.data.all.csv, doi:10.5061/dryad.0hc2m); no stand-in is generated",
        );
    };

    let mut t = Tally {
        passed: 0,
        total: 0,
    };

    // 1. The file is the deposited one.
    let sum = md5_hex(&bytes);
    t.check(
        bytes.len() == DATA_BYTES && sum == DATA_MD5,
        &format!(
            "Data file is the deposited one: {} bytes, md5 {sum} (Dryad lists {DATA_MD5})",
            bytes.len()
        ),
    );

    let text = String::from_utf8_lossy(&bytes);
    let assays = parse(&text);
    let measured: Vec<&Assay> = assays.iter().filter(|a| a.fitness.is_finite()).collect();
    let pts = population_means(&assays);
    let grand = grand_means(&pts);
    let n_pops = {
        let mut names: Vec<&str> = assays.iter().map(|a| a.population.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        names.len()
    };

    // 2. It holds what the paper describes.
    let last_gen = grand.last().map_or(0.0, |p| p.t);
    t.check(
        assays.len() == 928
            && measured.len() == 922
            && n_pops == 12
            && grand.len() == 41
            && pts.len() == 441
            && last_gen == 50_000.0,
        &format!(
            "Shape: {} assays ({} with a result), {n_pops} populations, {} time points to generation {last_gen:.0}, {} population means",
            assays.len(),
            measured.len(),
            grand.len(),
            pts.len()
        ),
    );

    // 3. Every fitness value follows from its own colony counts.
    let worst = measured
        .iter()
        .map(|a| (fitness_from_counts(a) - a.fitness).abs())
        .fold(0.0_f64, f64::max);
    t.check(
        worst < 1e-8,
        &format!(
            "Fitness recomputed from colony counts for {} assays: largest difference {worst:.1e}",
            measured.len()
        ),
    );

    let (Some(hyp), Some(pow)) = (fit(Model::Hyperbolic, &pts), fit(Model::PowerLaw, &pts)) else {
        t.check(false, "Both curves could be fitted");
        return finish(&t, start);
    };
    eprintln!(
        "  hyperbolic  w = 1 + {:.4} t / (t + {:.0})   rss {:.4}  BIC {:.2}",
        hyp.a, hyp.b, hyp.rss, hyp.bic
    );
    eprintln!(
        "  power law   w = ({:.5} t + 1)^{:.4}          rss {:.4}  BIC {:.2}",
        pow.b, pow.a, pow.rss, pow.bic
    );

    // 4. The fits land on the curves as printed (Lenski et al. 2015, sec. 3a).
    let printed = &expected["printed_curves"];
    let s = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
    let ok = format!("{:.4}", hyp.a) == s(&printed["hyperbolic"]["a"])
        && format!("{:.0}", hyp.b) == s(&printed["hyperbolic"]["b"])
        && format!("{:.4}", pow.a) == s(&printed["power_law"]["a"])
        && format!("{:.5}", pow.b) == s(&printed["power_law"]["b"]);
    t.check(
        ok,
        &format!(
            "Fits round to the printed curves: hyperbolic a={:.4} b={:.0}, power law a={:.4} b={:.5}",
            hyp.a, hyp.b, pow.a, pow.b
        ),
    );

    // 5. The values the authors quote for those curves at later generations.
    let mut off = f64::INFINITY;
    if let (Some(ts), Some(hv), Some(pv)) = (
        printed["at_generations"].as_array(),
        printed["hyperbolic"]["values"].as_array(),
        printed["power_law"]["values"].as_array(),
    ) && !ts.is_empty()
        && ts.len() == hv.len()
        && ts.len() == pv.len()
    {
        off = 0.0;
        for i in 0..ts.len() {
            let g = ts[i].as_f64().unwrap_or(f64::NAN);
            let dh = Model::Hyperbolic.eval(g, hyp.a, hyp.b) - hv[i].as_f64().unwrap_or(f64::NAN);
            let dp = Model::PowerLaw.eval(g, pow.a, pow.b) - pv[i].as_f64().unwrap_or(f64::NAN);
            off = off.max(dh.abs()).max(dp.abs());
        }
    }
    t.check(
        off < 5e-4,
        &format!("Quoted values at 40,000, 50,000 and 60,000 generations matched within {off:.4}"),
    );

    // 6. The power law is the better fit.
    let gap = hyp.bic - pow.bic;
    t.check(
        gap > 10.0,
        &format!(
            "Power law preferred: BIC gap {gap:.2} (hyperbolic minus power law; > 10 is decisive)"
        ),
    );

    // 7. Fitted to the early record only, the hyperbolic curve forecasts too
    //    little later fitness and the power law comes closer.
    let mut ok = true;
    let mut detail = String::new();
    for up_to in [5_000.0, 10_000.0, 20_000.0] {
        match (
            forecast_bias(Model::Hyperbolic, &pts, &grand, up_to),
            forecast_bias(Model::PowerLaw, &pts, &grand, up_to),
        ) {
            (Some(h), Some(p)) => {
                ok &= h < 0.0 && p.abs() < h.abs();
                let _ = write!(detail, " to {up_to:.0}: {h:+.3} / {p:+.3};");
            }
            _ => ok = false,
        }
    }
    t.check(
        ok,
        &format!("Forecast bias (hyperbolic / power law), fitted{detail} hyperbolic low, power law closer"),
    );

    // 8. Same numbers as the reference run recorded in the expected values.
    let r = &expected["reference_fits"];
    let get = |v: &serde_json::Value| v.as_f64().unwrap_or(f64::NAN);
    let worst = rel(hyp.a, get(&r["hyperbolic"]["a"]))
        .max(rel(hyp.b, get(&r["hyperbolic"]["b"])))
        .max(rel(pow.a, get(&r["power_law"]["a"])))
        .max(rel(pow.b, get(&r["power_law"]["b"])));
    let gap_ref = get(&r["bic_gap"]);
    t.check(
        worst < 1e-5 && (gap - gap_ref).abs() < 1e-3,
        &format!(
            "Matches the reference run: largest relative difference {worst:.1e}; BIC gap {gap:.4} vs {gap_ref:.4}"
        ),
    );

    finish(&t, start)
}

fn finish(t: &Tally, start: Instant) -> ModuleResult {
    ModuleResult {
        name: NAME.to_string(),
        status: if t.passed == t.total {
            ValidationStatus::Pass
        } else {
            ValidationStatus::Fail
        },
        tier: 2,
        checks: t.total,
        checks_passed: t.passed,
        runtime_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        error: if t.passed < t.total {
            Some(format!("{} check(s) failed", t.total - t.passed))
        } else {
            None
        },
    }
}

/// There is no stand-in for this module's data.
///
/// Earlier versions wrote a fitness table generated from the expected values
/// when the archive could not be reached, and the checks then compared the
/// module with itself. The deposited file is small (68 kB, CC0) and ships with
/// the artifact, so this now refuses.
///
/// # Errors
/// Always returns an error naming the file that is required.
pub fn synthesize_from_expected(
    _target_dir: &Path,
    _expected: &serde_json::Value,
) -> Result<(), String> {
    Err(format!(
        "ltee-fitness reads the deposited file {DATA_FILE} (doi:10.5061/dryad.0hc2m, md5 {DATA_MD5}); no stand-in data is generated"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo_file(rel: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel)
    }

    fn deposited() -> Vec<Assay> {
        let bytes = std::fs::read(repo_file("artifact/data/wiser_2013").join(DATA_FILE))
            .expect("the deposited data file ships with the repository");
        parse(&String::from_utf8_lossy(&bytes))
    }

    #[test]
    fn md5_textbook_values() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            md5_hex(b"The quick brown fox jumps over the lazy dog"),
            "9e107d9d372bb6826bd81d3542a419d6"
        );
    }

    #[test]
    fn data_file_is_the_deposited_one() {
        let bytes = std::fs::read(repo_file("artifact/data/wiser_2013").join(DATA_FILE)).unwrap();
        assert_eq!(bytes.len(), DATA_BYTES);
        assert_eq!(md5_hex(&bytes), DATA_MD5);
    }

    #[test]
    fn curves_start_at_the_ancestor() {
        assert!((Model::Hyperbolic.eval(0.0, 0.7, 4000.0) - 1.0).abs() < 1e-15);
        assert!((Model::PowerLaw.eval(0.0, 0.1, 0.005) - 1.0).abs() < 1e-15);
        // the hyperbolic curve approaches 1 + a; the power law passes it
        assert!(Model::Hyperbolic.eval(1e12, 0.7, 4000.0) < 1.7);
        assert!(Model::PowerLaw.eval(1e12, 0.1, 0.005) > 1.7);
    }

    #[test]
    fn fit_recovers_a_known_curve() {
        let ts: Vec<f64> = (0..=40).map(|i| f64::from(i) * 1250.0).collect();
        let h: Vec<Point> = ts
            .iter()
            .map(|&t| Point {
                t,
                w: Model::Hyperbolic.eval(t, 0.6, 3000.0),
            })
            .collect();
        let f = fit(Model::Hyperbolic, &h).unwrap();
        assert!(rel(f.a, 0.6) < 1e-6 && rel(f.b, 3000.0) < 1e-6, "{f:?}");
        let p: Vec<Point> = ts
            .iter()
            .map(|&t| Point {
                t,
                w: Model::PowerLaw.eval(t, 0.12, 0.002),
            })
            .collect();
        let f = fit(Model::PowerLaw, &p).unwrap();
        assert!(rel(f.a, 0.12) < 1e-6 && rel(f.b, 0.002) < 1e-6, "{f:?}");
    }

    #[test]
    fn fitness_follows_from_counts() {
        let assays = deposited();
        assert_eq!(assays.len(), 928);
        let mut n = 0;
        for a in assays.iter().filter(|a| a.fitness.is_finite()) {
            assert!((fitness_from_counts(a) - a.fitness).abs() < 1e-8);
            n += 1;
        }
        assert_eq!(n, 922);
    }

    #[test]
    fn fits_land_on_the_printed_curves() {
        let pts = population_means(&deposited());
        assert_eq!(pts.len(), 441);
        let h = fit(Model::Hyperbolic, &pts).unwrap();
        let p = fit(Model::PowerLaw, &pts).unwrap();
        // Lenski et al. 2015, Proc. R. Soc. B 282:20152292, section 3(a)
        assert_eq!(format!("{:.4}", h.a), "0.7007");
        assert_eq!(format!("{:.0}", h.b), "4431");
        assert_eq!(format!("{:.4}", p.a), "0.0950");
        assert_eq!(format!("{:.5}", p.b), "0.00515");
        assert!(h.bic - p.bic > 10.0);
    }

    #[test]
    fn full_validation_passes_on_the_shipped_files() {
        let data = repo_file("artifact/data/wiser_2013");
        let expected = repo_file("validation/expected/module1_fitness.json");
        let r = run_validation(data.to_str().unwrap(), expected.to_str().unwrap(), 2);
        assert_eq!(r.status, ValidationStatus::Pass, "{:?}", r.error);
        assert_eq!((r.checks, r.checks_passed), (8, 8));
    }

    #[test]
    fn missing_data_file_is_a_skip_not_a_pass() {
        let dir = std::env::temp_dir().join("litho_fitness_no_data");
        std::fs::create_dir_all(&dir).unwrap();
        // an old-style stand-in table must not be accepted
        std::fs::write(
            dir.join("fitness_data.csv"),
            "generation,mean_fitness\n0,1.0\n",
        )
        .unwrap();
        let expected = repo_file("validation/expected/module1_fitness.json");
        let r = run_validation(dir.to_str().unwrap(), expected.to_str().unwrap(), 2);
        assert_eq!(r.status, ValidationStatus::Skip);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn altered_data_fails() {
        let dir = std::env::temp_dir().join("litho_fitness_altered");
        std::fs::create_dir_all(&dir).unwrap();
        let mut bytes =
            std::fs::read(repo_file("artifact/data/wiser_2013").join(DATA_FILE)).unwrap();
        let n = bytes.len();
        bytes[n - 20] = b'9';
        std::fs::write(dir.join(DATA_FILE), &bytes).unwrap();
        let expected = repo_file("validation/expected/module1_fitness.json");
        let r = run_validation(dir.to_str().unwrap(), expected.to_str().unwrap(), 2);
        assert_eq!(r.status, ValidationStatus::Fail);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn run_validation_missing_expected_skips() {
        let result = run_validation("/nonexistent/data", "/nonexistent/expected.json", 2);
        assert_eq!(result.status, ValidationStatus::Skip);
        assert_eq!(result.name, "power_law_fitness");
    }

    #[test]
    fn run_validation_max_tier_zero_structural_pass() {
        let dir = std::env::temp_dir().join("litho_test_fitness_tier0");
        let _ = std::fs::create_dir_all(&dir);
        let expected = dir.join("expected.json");
        std::fs::write(&expected, r#"{"printed_curves":{}}"#).unwrap();
        let data = dir.join("data");
        let _ = std::fs::create_dir_all(&data);
        let result = run_validation(data.to_str().unwrap(), expected.to_str().unwrap(), 0);
        assert_eq!(result.status, ValidationStatus::Pass);
        assert_eq!(result.tier, 0);
    }

    #[test]
    fn no_stand_in_data_is_generated() {
        let dir = std::env::temp_dir().join("litho_fitness_synth_test");
        std::fs::create_dir_all(&dir).unwrap();
        let result = synthesize_from_expected(&dir, &serde_json::json!({}));
        assert!(result.is_err());
        assert!(!dir.join("fitness_data.csv").exists());
        std::fs::remove_dir_all(&dir).ok();
    }
}
