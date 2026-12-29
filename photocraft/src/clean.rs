//! Takes the light of backscatter off a photo: at every brightness level, bright islands below a size are flattened to
//! the level where they join something larger. Gear, lettering and edges are larger or hang together, so they stay. Only the
//! light above that level is taken, so the grain stays too. Nothing gets brighter but the dark rim of a speck.

use std::ops::Range;

/// Where a band's pixels are, and how they are laid out (interleaved, colours first).
pub struct Band {
    pub width: usize,
    pub height: usize,
    pub channels: usize,
    pub colours: usize,
    /// Canvas position of the first pixel.
    pub x: i64,
    pub y: i64,
    pub canvas: (i64, i64),
    /// How many pixels on every side are only there to be looked at: they need not be cleaned.
    pub margin: usize,
}

pub struct Settings {
    /// 0 to 100: higher takes fainter specks.
    pub strength: f32,
    /// Diameter of the largest speck in pixels.
    pub largest: f32,
    /// 0 to 100: higher keeps further away from sharp edges.
    pub protect: f32,
}

/// Largest area of a fine speck, in pixels.
const FINE: u32 = 150;
/// The least light a fine or a soft speck adds at normal strength.
const LEAST: (f32, f32) = (2.0 / 255.0, 0.6 / 255.0);
/// The step in brightness from which an edge is kept clear of, at normal protection: fine and soft specks.
const EDGE: (f32, f32) = (30.0 / 255.0, 12.0 / 255.0);
/// The least light of a larger speck at normal strength, and how far from others it has to be (in cells of 4 pixels).
const LARGE: f32 = 6.0 / 255.0;
const ALONE: usize = 4;
/// The light below which a larger speck may be ragged.
const DIM: f32 = 0.15;
/// How much larger in area a speck far out of focus may be, and how bright: at twice this it is left alone.
const SOFTER: f32 = 1.75;
const PALE: f32 = 0.03;
/// The same for the widest ones, which go only in open water.
const WIDEST: f32 = 7.0;
/// How far from an edge open water starts (in cells of 8 pixels).
const OPEN: usize = 9;
/// How much around it is needed to clean a pixel of fine specks.
const NEAR: usize = 64;
/// How far grain may stand out where a speck was.
const GRAIN: f32 = 0.012;
/// The same at a smaller size, where most of it is averaged away.
const SMALL_GRAIN: f32 = 0.005;
const LEVELS: usize = 8192;

#[derive(Clone)]
struct Plane {
    w: usize,
    h: usize,
    data: Vec<f32>,
}

/// Which sides of a plane are cut out of the photo, not its real edge: left, right, top, bottom.
type Cut = [bool; 4];

pub fn clean(buf: &mut [f32], band: &Band, settings: &Settings) {
    let (n, stride) = (band.channels, band.width * band.channels);
    if band.colours == 0 || band.colours > n || buf.len() != stride * band.height {
        return;
    }
    // the part on the canvas: outside it the host repeats the edge, which would draw specks out into lines
    let on_canvas = |at: i64, len: usize, canvas: i64| {
        let from = at.saturating_neg().clamp(0, len as i64) as usize;
        let to = canvas.saturating_sub(at).clamp(0, len as i64) as usize;
        if from < to {
            (from, to)
        } else {
            (0, len)
        }
    };
    let (x0, x1) = on_canvas(band.x, band.width, band.canvas.0);
    let (y0, y1) = on_canvas(band.y, band.height, band.canvas.1);
    let (w, h) = (x1 - x0, y1 - y0);
    let (x, y) = (band.x.saturating_add(x0 as i64), band.y.saturating_add(y0 as i64));
    let cut = [x > 0, x.saturating_add(w as i64) < band.canvas.0, y > 0, y.saturating_add(h as i64) < band.canvas.1];

    // twice the reach for each 25 points
    let scale = |v: f32| ((50.0 - v.clamp(0.0, 100.0)) / 25.0).exp2();
    let (faint, near) = (scale(settings.strength), scale(settings.protect));
    let area = settings.largest.clamp(4.0, 48.0).powi(2) * std::f32::consts::FRAC_PI_4;

    // Specks are found at half the size, on the canvas's own grid so that bands agree: the host interprets a plug-in step by
    // step, so work on every pixel is what takes the time. Only where there is a speck are the full-size pixels changed.
    let grid = Grid { by: 2, x: x.rem_euclid(2) as usize, y: y.rem_euclid(2) as usize };
    let part = Part { x0, y0, w, h, stride, n };
    let before = halves(buf, &part, band.colours, &grid);
    let mut half = before.clone();

    // fine specks need no more than `NEAR` pixels around what is kept; the rest of the margin is for the widest ones
    let trim = |from: usize, len: usize, whole: usize, offset: usize| {
        let spare = band.margin.saturating_sub(NEAR);
        let first = (spare.saturating_sub(from) + offset) / 2;
        let last = (whole.saturating_sub(spare).saturating_sub(from).min(len) + offset).div_ceil(2);
        first.min(last)..last
    };
    let (across, down) = (trim(x0, w, band.width, grid.x), trim(y0, h, band.height, grid.y));
    let mut inner: Vec<Plane> = half.iter().map(|p| crop(p, &across, &down)).collect();
    let (wide, high) = half.first().map_or((0, 0), |p| (p.w, p.h));
    let inner_cut = [cut[0] || across.start > 0, cut[1] || across.end < wide, cut[2] || down.start > 0, cut[3] || down.end < high];
    let smooth: Vec<Plane> = inner.iter().map(soften).collect();
    let (light, below) = islands(&smooth, &inner, (FINE.min(area as u32) / 4).max(1), &inner_cut);
    let gated = gate(&strobe(&light), 1, LEAST.0 * faint, &edges(&below, 3), EDGE.0 * near);
    take(&mut inner, &light, &gated);
    let mut fine = Plane { w: wide, h: high, data: vec![0.0; wide * high] };
    put(&mut fine, &gated, &across, &down);
    half.iter_mut().zip(&inner).for_each(|(p, inner)| put(p, inner, &across, &down));

    // larger specks, at a quarter of the size: a sharp one is an edge itself, so only the edges of what is larger still count,
    // and it has to be round and on its own, as lettering and buckles are small and bright too
    let grid4 = Grid { by: 2, x: x.rem_euclid(4) as usize / 2, y: y.rem_euclid(4) as usize / 2 };
    let large = (area / 16.0) as u32;
    let sizes: Vec<Plane> = half.iter().map(|p| shrink(p, &grid4)).collect();
    let mut quarter = sizes.clone();
    let (light, below) = islands(&quarter, &quarter, large, &cut);
    let lone = lone_dots(&strobe(&light), LARGE * faint, &edges(&below, ALONE), EDGE.0 * near);
    let lone = soften(&highest(&lone, 2));
    take(&mut quarter, &light, &lone);

    // soft specks, then those too far out of focus to be small: only pale ones, as anything brighter of that size is gear
    take_soft(&mut quarter, large, LEAST.1 * faint, EDGE.1 * near, f32::MAX, &cut);
    let grid8 = Grid { by: 2, x: x.rem_euclid(8) as usize / 4, y: y.rem_euclid(8) as usize / 4 };
    let whole: Vec<Plane> = quarter.iter().map(|p| shrink(p, &grid8)).collect();
    let mut eighth = whole.clone();
    take_soft(&mut eighth, (area * SOFTER / 64.0) as u32, LEAST.1 * faint, EDGE.1 * near, PALE, &cut);
    take_widest(&mut eighth, (area * WIDEST / 64.0) as u32, LEAST.1 * faint, EDGE.1 * near, &cut);
    lower(&mut quarter, whole, &eighth, &grid8);
    lower(&mut half, sizes, &quarter, &grid4);

    let mut sharp = enlarge(&lone, &grid4, fine.w, fine.h);
    sharp.data.iter_mut().zip(&fine.data).for_each(|(a, b)| *a = a.max(*b));
    let keep = |from: usize, len: usize, whole: usize| {
        let last = whole.saturating_sub(band.margin).clamp(from, from + len) - from;
        (band.margin.clamp(from, from + len) - from).min(last)..last
    };
    change(buf, &part, &before, &half, &sharp, &grid, (keep(x0, w, band.width), keep(y0, h, band.height)));
}

/// Where the part of a band that is on the canvas lies in its buffer.
struct Part {
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
    stride: usize,
    n: usize,
}

/// Each colour at half the size.
fn halves(buf: &[f32], part: &Part, colours: usize, grid: &Grid) -> Vec<Plane> {
    let (w, h) = ((part.w + grid.x).div_ceil(2), (part.h + grid.y).div_ceil(2));
    let mut planes = vec![Plane { w, h, data: Vec::with_capacity(w * h) }; colours];
    let row = |y: usize| {
        let from = (part.y0 + y) * part.stride + part.x0 * part.n;
        &buf[from..from + part.w * part.n]
    };
    let one = |v: f32| {
        if v > 0.0 {
            if v < 1.0 {
                v
            } else {
                1.0
            }
        } else {
            0.0
        }
    };
    for y in 0..h {
        // (a cell cut by the side of the band has the one row or column it does have twice)
        let (a, b) = (row((2 * y).saturating_sub(grid.y)), row((2 * y + 1 - grid.y).min(part.h - 1)));
        for (c, plane) in planes.iter_mut().enumerate() {
            let two = |x: usize| one(a[x * part.n + c]) + one(b[x * part.n + c]);
            if grid.x == 1 {
                plane.data.push(two(0) * 0.5);
            }
            let pairs = a[grid.x * part.n..].chunks_exact(2 * part.n).zip(b[grid.x * part.n..].chunks_exact(2 * part.n));
            plane.data.extend(pairs.map(|(a, b)| (one(a[c]) + one(a[c + part.n]) + one(b[c]) + one(b[c + part.n])) * 0.25));
            if (part.w - grid.x) % 2 == 1 {
                plane.data.push(two(part.w - 1) * 0.5);
            }
        }
    }
    planes
}

/// Changes the full-size pixels where the half-size ones went from `before` to `after`. Where a `sharp` speck was, they are
/// kept within the grain of what is around it: a fringe of colour or a dark rim goes with its speck.
fn change(buf: &mut [f32], part: &Part, before: &[Plane], after: &[Plane], sharp: &Plane, grid: &Grid, keep: (Range<usize>, Range<usize>)) {
    let w = sharp.w;
    let mut changed = vec![false; w];
    let (mut taken, mut left, mut gate) = (vec![0.0f32; w], vec![0.0f32; w], vec![0.0f32; w]);
    // the two cells a pixel lies between, the nearer one first
    let pair = |at: usize, len: usize| (at / 2, if at & 1 == 0 { (at / 2).saturating_sub(1) } else { (at / 2 + 1).min(len - 1) });
    let mix = |near: f32, far: f32| near * 0.75 + far * 0.25;
    for y in keep.1 {
        let (a, b) = pair(y + grid.y, sharp.h);
        let (a, b) = (a * w..(a + 1) * w, b * w..(b + 1) * w);
        let blend = |out: &mut [f32], p: &Plane| {
            for ((o, near), far) in out.iter_mut().zip(&p.data[a.clone()]).zip(&p.data[b.clone()]) {
                *o = mix(*near, *far);
            }
        };
        blend(&mut gate, sharp);
        for (c, (before, after)) in before.iter().zip(after).enumerate() {
            blend(&mut taken, before);
            blend(&mut left, after);
            let mut any = false;
            for ((t, l), changed) in taken.iter_mut().zip(&left).zip(&mut changed) {
                *t -= l;
                // (a tenth of what can be seen)
                *changed = t.abs() > 0.0004;
                any |= *changed;
            }
            if !any {
                continue;
            }
            let from = (part.y0 + y) * part.stride + part.x0 * part.n;
            let row = &mut buf[from..from + part.w * part.n];
            for cell in (keep.0.start + grid.x) / 2..(keep.0.end + grid.x).div_ceil(2) {
                if !changed[cell] && !changed[cell.saturating_sub(1)] && !changed[(cell + 1).min(w - 1)] {
                    continue;
                }
                for x in (2 * cell).saturating_sub(grid.x)..(2 * cell + 2 - grid.x).min(part.w) {
                    let (near, far) = pair(x + grid.x, w);
                    let v = &mut row[x * part.n + c];
                    let was = v.clamp(0.0, 1.0);
                    let mut now = was - mix(taken[near], taken[far]);
                    let around = mix(left[near], left[far]);
                    now += (now.clamp(around - GRAIN, around + GRAIN) - now) * mix(gate[near], gate[far]);
                    *v += now.max(0.0) - was;
                }
            }
        }
    }
}

/// How a smaller plane lies on a band: the pixels to a cell, and where in its cell the band's first pixel is.
struct Grid {
    by: usize,
    x: usize,
    y: usize,
}

/// The light of bright islands smaller than `area`, and the brightness below it. The islands are found once, in the mean of
/// the colours; each colour is then lowered to what it is where the island joins something larger.
fn islands(smooth: &[Plane], planes: &[Plane], area: u32, cut: &Cut) -> (Vec<Plane>, Plane) {
    let mut below = mean(smooth);
    let base = flatten(&below, area, cut);
    let light = smooth
        .iter()
        .zip(planes)
        .map(|(p, sharp)| {
            let one = |((v, at), sharp): ((&f32, &u32), &f32)| {
                let under = p.data[*at as usize];
                // (less than none where a fringe of colour is darker than what is around the speck)
                let light = v - under;
                // smoothing lowers a speck's core: take that too, down to the grain
                if light > SMALL_GRAIN {
                    light.max(sharp - under - SMALL_GRAIN)
                } else {
                    light
                }
            };
            let data = p.data.iter().zip(&base).zip(&sharp.data).map(one).collect();
            Plane { w: p.w, h: p.h, data }
        })
        .collect();
    let level: Vec<f32> = base.iter().map(|at| below.data[*at as usize]).collect();
    below.data = level;
    (light, below)
}

/// Takes as much of `light` off the planes as `gate` says.
fn take(planes: &mut [Plane], light: &[Plane], gate: &Plane) {
    for (p, light) in planes.iter_mut().zip(light) {
        for ((v, d), g) in p.data.iter_mut().zip(&light.data).zip(&gate.data) {
            *v = (*v - d * g).max(0.0);
        }
    }
}

/// Takes soft specks smaller than `area` off the planes, except those brighter than `most`.
fn take_soft(planes: &mut [Plane], area: u32, least: f32, edge: f32, most: f32, cut: &Cut) {
    let smooth: Vec<Plane> = planes.iter().map(soften).collect();
    let (light, _) = islands(&smooth, planes, area, cut);
    let white = strobe(&light);
    let mut soft = gate(&white, 2, least, &edges(&mean(planes), 2), edge);
    if most < f32::MAX {
        for (g, peak) in soft.data.iter_mut().zip(&highest(&white, ALONE).data) {
            *g *= (2.0 - peak / most).clamp(0.0, 1.0);
        }
    }
    take(planes, &light, &soft);
}

/// Takes wide pale specks off the planes where there is open water: no edge anywhere near.
fn take_widest(planes: &mut [Plane], area: u32, least: f32, edge: f32, cut: &Cut) {
    let smooth: Vec<Plane> = planes.iter().map(|p| soften(&soften(p))).collect();
    let (light, below) = islands(&smooth, &smooth, area, cut);
    let white = strobe(&light);
    let mut open = gate(&white, 2, least, &edges(&below, OPEN), edge);
    for (g, peak) in open.data.iter_mut().zip(&highest(&white, OPEN).data) {
        *g *= (2.0 - peak / PALE).clamp(0.0, 1.0);
    }
    take(planes, &light, &open);
}

fn crop(p: &Plane, across: &Range<usize>, down: &Range<usize>) -> Plane {
    let data = down.clone().flat_map(|y| &p.data[y * p.w + across.start..y * p.w + across.end]).copied().collect();
    Plane { w: across.len(), h: down.len(), data }
}

/// Puts back what [`crop`] took out.
fn put(p: &mut Plane, part: &Plane, across: &Range<usize>, down: &Range<usize>) {
    for (y, row) in down.clone().zip(part.data.chunks(part.w.max(1))) {
        p.data[y * p.w + across.start..y * p.w + across.end].copy_from_slice(row);
    }
}

/// Lowers the planes by what was taken at half their size: `before` less `after`.
fn lower(planes: &mut [Plane], before: Vec<Plane>, after: &[Plane], grid: &Grid) {
    for ((p, mut light), after) in planes.iter_mut().zip(before).zip(after) {
        light.data.iter_mut().zip(&after.data).for_each(|(d, after)| *d -= after);
        let light = enlarge(&light, grid, p.w, p.h);
        p.data.iter_mut().zip(&light.data).for_each(|(v, d)| *v = (*v - d).max(0.0));
    }
}

/// 1 where `light` has a round dot brighter than `least` with no other close by and no edge above `gear` at it, 0 elsewhere.
fn lone_dots(light: &Plane, least: f32, edge: &Plane, gear: f32) -> Plane {
    struct Dot {
        cells: Vec<usize>,
        peak: f32,
        x: (usize, usize),
        y: (usize, usize),
    }
    let (w, h) = (light.w, light.h);
    // each dot down to half its own light, so that letters don't run together
    let peak = highest(light, ALONE);
    let mut seen: Vec<bool> = light.data.iter().zip(&peak.data).map(|(v, p)| *v <= least || *v < p * 0.5).collect();
    let mut dots: Vec<Dot> = Vec::new();
    for first in 0..seen.len() {
        if std::mem::replace(&mut seen[first], true) {
            continue;
        }
        let mut dot = Dot { cells: vec![first], peak: 0.0, x: (first % w, first % w), y: (first / w, first / w) };
        let mut next = 0;
        while let Some(&i) = dot.cells.get(next) {
            next += 1;
            dot.peak = dot.peak.max(light.data[i]);
            let (x, y) = (i % w, i / w);
            dot.x = (dot.x.0.min(x), dot.x.1.max(x));
            dot.y = (dot.y.0.min(y), dot.y.1.max(y));
            for ny in y.saturating_sub(1)..(y + 2).min(h) {
                for nx in x.saturating_sub(1)..(x + 2).min(w) {
                    if !std::mem::replace(&mut seen[ny * w + nx], true) {
                        dot.cells.push(ny * w + nx);
                    }
                }
            }
        }
        // (a single cell is grain)
        if dot.cells.len() > 1 {
            dots.push(dot);
        }
    }
    let mut out = Plane { w, h, data: vec![0.0; w * h] };
    for (k, d) in dots.iter().enumerate() {
        let (across, down) = (d.x.1 - d.x.0 + 1, d.y.1 - d.y.0 + 1);
        // (a dim one may be more ragged: badges and buckles are bright)
        let fill = if d.peak < DIM { 3 } else { 5 };
        let round = across.max(down) * 5 <= across.min(down) * 11 && d.cells.len() * 9 >= across * down * fill;
        let gap = |a: (usize, usize), b: (usize, usize)| a.0.max(b.0).saturating_sub(a.1.min(b.1));
        let company = |o: &Dot| o.peak * 3.0 >= d.peak && o.cells.len() * 4 >= d.cells.len() && gap(o.x, d.x).max(gap(o.y, d.y)) < ALONE;
        let clear = d.cells.iter().all(|i| edge.data[*i] < gear);
        if round && clear && !dots.iter().enumerate().any(|(j, o)| j != k && company(o)) {
            d.cells.iter().for_each(|i| out.data[*i] = 1.0);
        }
    }
    out
}

/// How much of the light found is taken, 0 to 1: none where its peak nearby is faint or a sharp edge is close.
fn gate(light: &Plane, reach: usize, least: f32, edge: &Plane, edge_from: f32) -> Plane {
    let mut g = highest(light, reach);
    for (v, e) in g.data.iter_mut().zip(&edge.data) {
        *v = ((*v - least) / least).clamp(0.0, 1.0) * (1.0 - ((e - edge_from) / edge_from).clamp(0.0, 1.0));
    }
    soften(&g)
}

/// The mean of the light found, less where it has little red: a strobe's light is white, water that shows between branches
/// has hardly any.
fn strobe(light: &[Plane]) -> Plane {
    let mut all = mean(light);
    if let [red, _, _] = light {
        for (v, red) in all.data.iter_mut().zip(&red.data) {
            *v *= ((red - 0.15 * *v) / (0.25 * *v + f32::EPSILON)).clamp(0.0, 1.0);
        }
    }
    all
}

fn mean(planes: &[Plane]) -> Plane {
    let (w, h) = planes.first().map_or((0, 0), |p| (p.w, p.h));
    let part = 1.0 / planes.len().max(1) as f32;
    let mut data = vec![0.0; w * h];
    for p in planes {
        data.iter_mut().zip(&p.data).for_each(|(a, b)| *a += b * part);
    }
    Plane { w, h, data }
}

/// The largest difference in brightness within `reach` of each pixel.
fn edges(p: &Plane, reach: usize) -> Plane {
    let mut high = highest(p, reach);
    let negative = Plane { w: p.w, h: p.h, data: p.data.iter().map(|v| -v).collect() };
    high.data.iter_mut().zip(&highest(&negative, reach).data).for_each(|(a, b)| *a += b);
    high
}

fn highest(p: &Plane, reach: usize) -> Plane {
    let (w, h) = (p.w, p.h);
    // the highest of 1, 2, 4… in a row, then of two such runs that together cover the reach
    let mut runs = Vec::new();
    let mut run = 1;
    while run * 2 <= 2 * reach + 1 {
        runs.push(run);
        run *= 2;
    }
    let second = 2 * reach + 1 - run;
    let mut across = Vec::with_capacity(w * h);
    let mut padded = vec![f32::MIN; w + 2 * reach];
    for row in p.data.chunks(w.max(1)) {
        padded.fill(f32::MIN);
        padded[reach..reach + w].copy_from_slice(row);
        for step in &runs {
            for x in 0..padded.len() - step {
                padded[x] = padded[x].max(padded[x + step]);
            }
        }
        across.extend(padded.iter().zip(&padded[second..]).take(w).map(|(a, b)| a.max(*b)));
    }
    let mut rows = vec![f32::MIN; (h + 2 * reach) * w];
    rows[reach * w..(reach + h) * w].copy_from_slice(&across);
    for step in &runs {
        for y in 0..h + 2 * reach - step {
            let (above, below) = rows.split_at_mut((y + step) * w);
            above[y * w..(y + 1) * w].iter_mut().zip(&below[..w]).for_each(|(a, b)| *a = a.max(*b));
        }
    }
    let data = rows.iter().zip(&rows[second * w..]).take(w * h).map(|(a, b)| a.max(*b)).collect();
    Plane { w, h, data }
}

fn cells(p: &Plane, grid: &Grid, start: f32, join: impl Fn(f32, f32) -> f32) -> (Plane, Vec<f32>) {
    let (w, h) = ((p.w + grid.x).div_ceil(grid.by), (p.h + grid.y).div_ceil(grid.by));
    let (mut data, mut count) = (vec![start; w * h], vec![0.0; w * h]);
    for (y, row) in p.data.chunks(p.w.max(1)).enumerate() {
        let at = (y + grid.y) / grid.by * w;
        for (x, v) in row.iter().enumerate() {
            let i = at + (x + grid.x) / grid.by;
            data[i] = join(data[i], *v);
            count[i] += 1.0;
        }
    }
    (Plane { w, h, data }, count)
}

/// The mean of each cell.
fn shrink(p: &Plane, grid: &Grid) -> Plane {
    let (mut small, count) = cells(p, grid, 0.0, |a, b| a + b);
    small.data.iter_mut().zip(&count).for_each(|(v, n)| *v /= n);
    small
}

/// `small` at the size of the band, blended between the middles of its cells.
fn enlarge(small: &Plane, grid: &Grid, w: usize, h: usize) -> Plane {
    let between = |at: usize, offset: usize, len: usize| {
        let v = ((at + offset) as f32 + 0.5) / grid.by as f32 - 0.5;
        let first = v.max(0.0) as usize;
        (first.min(len - 1), (first + 1).min(len - 1), (v - first as f32).clamp(0.0, 1.0))
    };
    let across: Vec<_> = (0..w).map(|x| between(x, grid.x, small.w)).collect();
    let mut data = Vec::with_capacity(w * h);
    for y in 0..h {
        let (a, b, t) = between(y, grid.y, small.h);
        let (a, b) = (&small.data[a * small.w..(a + 1) * small.w], &small.data[b * small.w..(b + 1) * small.w]);
        let row: Vec<f32> = a.iter().zip(b).map(|(a, b)| a + (b - a) * t).collect();
        data.extend(across.iter().map(|(a, b, t)| row[*a] + (row[*b] - row[*a]) * t));
    }
    Plane { w, h, data }
}

/// A 1-4-6-4-1 blur each way.
fn soften(p: &Plane) -> Plane {
    let (w, h) = (p.w, p.h);
    let five = |a: f32, b: f32, c: f32, d: f32, e: f32| (a + e + 4.0 * (b + d) + 6.0 * c) * (1.0 / 16.0);
    let mut across = Vec::with_capacity(w * h);
    for row in p.data.chunks(w.max(1)) {
        let at = |x: usize| row[x.min(w - 1)];
        let slow = |x: usize| five(at(x.saturating_sub(2)), at(x.saturating_sub(1)), at(x), at(x + 1), at(x + 2));
        across.extend((0..w.min(2)).map(slow));
        across.extend(row.windows(5).map(|v| five(v[0], v[1], v[2], v[3], v[4])));
        across.extend((w.saturating_sub(2).max(2)..w).map(slow));
    }
    let mut data = Vec::with_capacity(w * h);
    let row = |y: usize| &across[y.min(h - 1) * w..(y.min(h - 1) + 1) * w];
    for y in 0..h {
        let (a, b, c, d, e) = (row(y.saturating_sub(2)), row(y.saturating_sub(1)), row(y), row(y + 1), row(y + 2));
        data.extend(a.iter().zip(b).zip(c).zip(d).zip(e).map(|((((a, b), c), d), e)| five(*a, *b, *c, *d, *e)));
    }
    Plane { w, h, data }
}

/// For each pixel, the one whose brightness it gets when every bright island of fewer than `area` pixels is lowered to the
/// level where it joins something larger. One that reaches a cut side counts as large: its other part isn't here.
fn flatten(p: &Plane, area: u32, cut: &Cut) -> Vec<u32> {
    let (w, h) = (p.w, p.h);
    let level: Vec<u16> = p.data.iter().map(|v| (v * (LEVELS - 1) as f32 + 0.5) as u16).map(|v| v.min(LEVELS as u16 - 1)).collect();
    // the pixels from bright to dark
    let mut start = vec![0u32; LEVELS + 1];
    level.iter().for_each(|v| start[LEVELS - usize::from(*v)] += 1);
    for i in 1..=LEVELS {
        start[i] += start[i - 1];
    }
    let mut order = vec![0u32; level.len()];
    for (i, v) in level.iter().enumerate() {
        let at = &mut start[LEVELS - 1 - usize::from(*v)];
        order[*at as usize] = i as u32;
        *at += 1;
    }
    // with a border of one, so that every pixel has eight neighbours
    const NONE: u32 = u32::MAX;
    let across = w + 2;
    let mut parent = vec![NONE; across * (h + 2)];
    let mut size = vec![1u32; parent.len()];
    let mut grey = vec![0u16; parent.len()];
    for (row, from) in grey[across..].chunks_mut(across).zip(level.chunks(w.max(1))) {
        row[1..=w].copy_from_slice(from);
    }
    let mut side = |on: bool, first: usize, step: usize, n: usize| {
        if on {
            (0..n).for_each(|i| size[first + i * step] = area.max(1));
        }
    };
    side(cut[0], across + 1, across, h);
    side(cut[1], across + w, across, h);
    side(cut[2], across + 1, 1, w);
    side(cut[3], h * across + 1, 1, w);
    for at in &mut order {
        let i = *at as usize + across + 1 + 2 * (*at as usize / w);
        *at = i as u32;
        parent[i] = *at;
        let mut own = size[i];
        for near in [i - across - 1, i - across, i - across + 1, i - 1, i + 1, i + across - 1, i + across, i + across + 1] {
            let up = parent[near];
            if up == NONE || up == *at {
                continue;
            }
            let top = root(&mut parent, up) as usize;
            if top == i {
                continue;
            }
            if grey[top] == grey[i] || size[top] < area {
                own = own.saturating_add(size[top]);
                parent[top] = *at;
            } else {
                own = own.max(area);
            }
        }
        size[i] = own;
    }
    for &at in order.iter().rev() {
        // (darkest first: a parent already points at its own end)
        let up = parent[at as usize];
        parent[at as usize] = parent[up as usize];
    }
    let mut out = Vec::with_capacity(w * h);
    for (y, row) in parent[across..].chunks(across).take(h).enumerate() {
        // (back to the numbers without the border)
        out.extend(row[1..=w].iter().map(|at| at - across as u32 - 1 - 2 * (at / across as u32 - 1)));
        debug_assert!(out.len() == (y + 1) * w);
    }
    out
}

fn root(parent: &mut [u32], of: u32) -> u32 {
    let mut i = of;
    while parent[i as usize] != i {
        // (shortens the way for the next time)
        parent[i as usize] = parent[parent[i as usize] as usize];
        i = parent[i as usize];
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    const NORMAL: Settings = Settings { strength: 50.0, largest: 48.0, protect: 50.0 };

    fn band(width: usize, height: usize) -> Band {
        Band { width, height, channels: 3, colours: 3, x: 0, y: 0, canvas: (width as i64, height as i64), margin: 0 }
    }

    /// A dark, slightly grainy suit with `add` on top.
    fn photo(w: usize, h: usize, add: impl Fn(f32, f32) -> f32) -> Vec<f32> {
        let grain = |i: usize| ((i as u32).wrapping_mul(2_654_435_761) >> 24) as f32 / 255.0 * 0.01;
        (0..w * h).flat_map(|i| [0.12, 0.14, 0.2].map(|c| c + grain(i) + add((i % w) as f32, (i / w) as f32))).collect()
    }

    fn dot(x: f32, y: f32, r: f32, light: f32) -> f32 {
        light * (1.0 - (x * x + y * y) / (r * r)).max(0.0)
    }

    #[test]
    fn small_and_soft_specks_go_the_grain_stays_and_nothing_gets_much_brighter() {
        let before = photo(300, 200, |x, y| dot(x - 60.0, y - 100.0, 4.0, 0.3) + dot(x - 200.0, y - 100.0, 18.0, 0.05));
        let clean_one = photo(300, 200, |_, _| 0.0);
        let mut after = before.clone();
        clean(&mut after, &band(300, 200), &NORMAL);
        let at = |p: &[f32], x: usize, y: usize| p[(y * 300 + x) * 3];
        assert!((at(&after, 60, 100) - at(&clean_one, 60, 100)).abs() < 0.03, "{}", at(&after, 60, 100));
        assert!((at(&after, 200, 100) - at(&clean_one, 200, 100)).abs() < 0.015, "{}", at(&after, 200, 100));
        assert!(after.iter().zip(&before).all(|(a, b)| *a <= b + GRAIN));
        let rough = |p: &[f32]| (0..80).map(|x| (at(p, x + 100, 20) - at(p, x + 101, 20)).abs()).sum::<f32>();
        assert!(rough(&after) > 0.85 * rough(&before), "grain {} of {}", rough(&after), rough(&before));
    }

    #[test]
    fn a_large_bright_speck_does_not_protect_itself_but_gear_beside_it_does() {
        let gear = |x: f32| if x >= 230.0 { 0.3 } else { 0.0 };
        let lit = |x: f32, y: f32| dot(x - 80.0, y - 100.0, 10.0, 0.5) + dot(x - 215.0, y - 100.0, 10.0, 0.5);
        let mut after = photo(300, 200, |x, y| gear(x) + lit(x, y));
        clean(&mut after, &band(300, 200), &NORMAL);
        let light = |x: usize| after[(100 * 300 + x) * 3] - 0.12;
        assert!(light(80) < 0.04, "in open water: {}", light(80));
        assert!(light(215) > 0.25, "on gear: {}", light(215));
    }

    #[test]
    fn a_bright_fingertip_at_the_edge_of_a_glove_stays() {
        // a dark finger 60 wide in brighter water, its pale tip 8 pixels from the water
        let glove = |x: f32| if (120.0..180.0).contains(&x) { 0.0 } else { 0.16 };
        let mut after = photo(300, 200, |x, y| glove(x) + dot(x - 142.0, y - 100.0, 14.0, 0.5));
        clean(&mut after, &band(300, 200), &NORMAL);
        let left = after[(100 * 300 + 142) * 3] - 0.12;
        assert!(left > 0.4, "{left}");
    }

    #[test]
    fn the_highest_nearby_is_found_for_every_reach() {
        let p = Plane { w: 13, h: 7, data: (0..91).map(|i| ((i * 37) % 91) as f32).collect() };
        for reach in 0..9 {
            let got = highest(&p, reach);
            for y in 0..7usize {
                for x in 0..13usize {
                    let near = |a: usize, b: usize| a.abs_diff(b) <= reach;
                    let want = (0..91).filter(|i| near(i % 13, x) && near(i / 13, y)).map(|i| p.data[i]).fold(f32::MIN, f32::max);
                    assert_eq!(got.data[y * 13 + x], want, "{reach} {x} {y}");
                }
            }
        }
    }

    #[test]
    fn water_that_shows_between_the_branches_of_a_sea_fan_stays() {
        let gap = |x: f32, y: f32| (x - 80.0).hypot(y - 100.0) < 12.0 || (x - 200.0).hypot(y - 100.0) < 4.0;
        let before: Vec<f32> = (0..300 * 200)
            .flat_map(|i| if gap((i % 300) as f32, (i / 300) as f32) { [0.02, 0.66, 0.95] } else { [0.33, 0.2, 0.24] })
            .collect();
        let mut after = before.clone();
        clean(&mut after, &band(300, 200), &Settings { strength: 100.0, ..NORMAL });
        let worst = after.iter().zip(&before).map(|(a, b)| b - a).fold(0.0, f32::max);
        assert!(worst < 0.03, "{worst}");
    }

    #[test]
    fn a_soft_pale_blob_goes_but_a_bright_piece_of_gear_as_large_stays() {
        let shape = |x: f32, y: f32| {
            let gear = if (x - 90.0).abs() < 28.0 && (y - 100.0).abs() < 28.0 { 0.45 - 0.001 * (x - 90.0).hypot(y - 100.0) } else { 0.0 };
            gear + dot(x - 220.0, y - 100.0, 28.0, 0.03)
        };
        let before = photo(300, 200, shape);
        let mut after = before.clone();
        clean(&mut after, &band(300, 200), &NORMAL);
        let taken = |x: usize| before[(100 * 300 + x) * 3] - after[(100 * 300 + x) * 3];
        assert!(taken(90) < 0.06, "gear lost {}", taken(90));
        assert!(taken(220) > 0.02, "the blob lost only {}", taken(220));
    }

    #[test]
    fn a_ragged_shape_goes_when_it_is_dim_but_stays_when_it_is_bright_as_a_badge() {
        let ragged = |x: f32, y: f32| x.abs().max(y.abs()) < 14.0 && x.abs().min(y.abs()) < 4.0;
        let left = |bright: f32| {
            let mut p = photo(300, 200, |x, y| if ragged(x - 150.0, y - 100.0) { bright } else { 0.0 });
            clean(&mut p, &band(300, 200), &NORMAL);
            p[(100 * 300 + 150) * 3] - 0.12
        };
        assert!(left(0.12) < 0.04, "dim: {}", left(0.12));
        assert!(left(0.5) > 0.3, "bright: {}", left(0.5));
    }

    #[test]
    fn a_wide_pale_blob_goes_in_open_water_but_not_a_sheen_on_gear() {
        let gear = |x: f32| if (335.0..455.0).contains(&x) { 0.4 } else { 0.0 };
        let add = |x: f32, y: f32| gear(x) + dot(x - 130.0, y - 150.0, 50.0, 0.025) + dot(x - 395.0, y - 150.0, 50.0, 0.025);
        let before = photo(500, 300, add);
        let mut after = before.clone();
        clean(&mut after, &band(500, 300), &NORMAL);
        // the mean of 100 pixels in the middle
        let taken = |x: usize| {
            let sum = |p: &[f32]| (0..100).map(|i| p[((145 + i / 10) * 500 + x + i % 10) * 3]).sum::<f32>() / 100.0;
            sum(&before) - sum(&after)
        };
        assert!(taken(125) > 0.02, "open water: {}", taken(125));
        // (the pass before takes the top of it)
        assert!(taken(390) < 0.013, "on gear: {}", taken(390));
    }

    #[test]
    fn a_row_of_letters_stays() {
        // a dark badge with five upright bars
        let letter = |x: f32, y: f32| (100.0..180.0).contains(&x) && (90.0..114.0).contains(&y) && (x - 100.0) % 16.0 < 8.0;
        let before = photo(300, 200, |x, y| if letter(x, y) { 0.5 } else { 0.0 });
        let mut after = before.clone();
        clean(&mut after, &band(300, 200), &NORMAL);
        let at = |p: &[f32]| p[(102 * 300 + 136) * 3];
        assert!(at(&after) > at(&before) - 0.05, "{} of {}", at(&after), at(&before));
    }

    #[test]
    fn a_higher_strength_never_leaves_more_of_a_large_speck() {
        let before = photo(300, 200, |x, y| dot(x - 150.0, y - 100.0, 14.0, 0.4) + dot(x - 122.0, y - 100.0, 13.0, 0.03));
        let left = |strength| {
            let mut p = before.clone();
            clean(&mut p, &band(300, 200), &Settings { strength, ..NORMAL });
            p[(100 * 300 + 150) * 3] - 0.12
        };
        assert!(left(50.0) < 0.05 && left(100.0) < 0.05, "{} {}", left(50.0), left(100.0));
    }

    #[test]
    fn large_shapes_and_bright_lines_stay() {
        let shape = |x: f32, y: f32| {
            if (100.0..190.0).contains(&x) && (60.0..140.0).contains(&y) || (20.0..280.0).contains(&x) && (170.0..174.0).contains(&y) {
                0.4
            } else {
                0.0
            }
        };
        let before = photo(300, 200, shape);
        let mut after = before.clone();
        clean(&mut after, &band(300, 200), &NORMAL);
        let worst = after.iter().zip(&before).map(|(a, b)| b - a).fold(0.0, f32::max);
        assert!(worst < 0.02, "{worst}");
    }

    #[test]
    fn bands_join_without_a_seam() {
        let add = |x: f32, y: f32| {
            (0..60).map(|k| dot(x - (k * 53 % 400) as f32, y - (k * 97 % 400) as f32, 3.0 + (k % 9) as f32, 0.15)).sum::<f32>()
        };
        let mut whole = photo(400, 400, add);
        let source = whole.clone();
        clean(&mut whole, &band(400, 400), &NORMAL);
        // rows 201..400 with 128 above them, starting on an odd row
        let mut part = source[73 * 400 * 3..].to_vec();
        clean(&mut part, &Band { y: 73, canvas: (400, 400), ..band(400, 327) }, &NORMAL);
        let with_margin = part.clone();
        part = source[73 * 400 * 3..].to_vec();
        clean(&mut part, &Band { y: 73, canvas: (400, 400), margin: 128, ..band(400, 327) }, &NORMAL);
        let inside = |i: &usize| (128..272).contains(&(i / 3 % 400)) && (128..199).contains(&(i / 1200));
        assert!((0..part.len()).filter(inside).all(|i| (part[i] - with_margin[i]).abs() < 0.002), "the margin changes what is kept");
        part = with_margin;
        let worst = part[128 * 400 * 3..].iter().zip(&whole[201 * 400 * 3..]).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(worst < 0.004, "{worst}");
    }

    #[test]
    fn a_speck_at_the_edge_of_the_photo_goes_too() {
        // 80 pixels of margin that repeat the first column, as the host makes them
        let mut p = photo(280, 200, |x, y| dot((x - 80.0).max(0.0) - 1.0, y - 100.0, 6.0, 0.3));
        clean(&mut p, &Band { x: -80, canvas: (200, 200), ..band(280, 200) }, &NORMAL);
        let light = p[(100 * 280 + 81) * 3];
        assert!(light < 0.16, "{light}");
    }

    #[test]
    fn strength_reaches_fainter_specks_and_alpha_is_left_alone() {
        let faint: Vec<f32> =
            photo(120, 120, |x, y| dot(x - 60.0, y - 60.0, 4.0, 0.02)).chunks(3).flat_map(|p| [p[0], p[1], p[2], 0.7]).collect();
        let run = |strength| {
            let mut p = faint.clone();
            clean(&mut p, &Band { channels: 4, ..band(120, 120) }, &Settings { strength, ..NORMAL });
            assert!(p.iter().skip(3).step_by(4).all(|a| *a == 0.7));
            p.iter().sum::<f32>()
        };
        assert!(run(100.0) < run(50.0) && run(50.0) <= run(0.0));
    }

    #[test]
    fn strange_pixels_and_tiny_bands_are_no_problem() {
        for (w, h) in [(1, 1), (2, 1), (1, 7), (5, 3)] {
            let mut p: Vec<f32> = (0..w * h * 3).map(|i| [f32::NAN, 9.0, -1.0, f32::INFINITY, 0.5][i % 5]).collect();
            clean(&mut p, &band(w, h), &Settings { strength: f32::NAN, largest: 1e9, protect: -5.0 });
        }
    }
}
