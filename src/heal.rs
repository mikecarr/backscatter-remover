//! From specks to heal spots: where the water is, and where each heal copies from.

use base64::Engine;
use serde_json::{Value, json};

use crate::image::{Plane, Rgb};
use crate::specks;

/// Most heals one run adds, strongest specks first: each one costs time in every render.
pub const MAX_HEALS: usize = 2000;
/// How far around the animals nothing is healed (fraction of the long edge).
const MARGIN: f64 = 0.006;
/// Smallest and largest radius LightCraft gives a spot.
const SIZES: (f64, f64) = (0.001, 0.25);
/// Specks wider than this (pixels) are blurred blobs, wider than they measure.
const LARGE: usize = 30;
/// Largest heal on a diver (radius, fraction of the long edge): dials and lamps are larger.
const DIVER_SIZE: f64 = 0.007;
/// How rough the surroundings of a dot on a diver may be, as a part of its brightness above them.
const LONE: f32 = 0.4;
/// Largest outline grid read.
const MAX_SIDE: usize = 1024;

/// An outline the AI model drew, as LightCraft stores a selection: a square grid of logits stretched over the photo.
#[derive(Debug)]
pub struct Outline {
    logits: Vec<f32>,
    side: usize,
}

/// A heal spot: positions are fractions of the photo's width and height, the radius of its long edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heal {
    pub x: f64,
    pub y: f64,
    pub size: f64,
    pub source: (f64, f64),
}

impl Outline {
    /// From a stored selection, `{side, data}`: `side`² signed bytes in eighths, deflated and base64 encoded.
    pub fn from_json(seg: &Value) -> Result<Outline, String> {
        let read = || {
            let side = seg.get("side")?.as_u64().and_then(|s| usize::try_from(s).ok()).filter(|s| (1..=MAX_SIDE).contains(s))?;
            // a selection of only a part of the photo is one this add-on never asks for
            if seg.get("rect").is_some_and(|r| !r.is_null()) {
                return None;
            }
            let z = base64::engine::general_purpose::STANDARD.decode(seg.get("data")?.as_str()?).ok()?;
            let q = miniz_oxide::inflate::decompress_to_vec_with_limit(&z, side * side).ok()?;
            (q.len() == side * side).then(|| Outline { logits: q.iter().map(|b| f32::from(*b as i8) / 8.0).collect(), side })
        };
        read().ok_or_else(|| "LightCraft's outline can't be read".to_string())
    }

    /// Whether the outline covers the point (fractions of the photo).
    fn on(&self, x: f64, y: f64) -> bool {
        let last = self.side - 1;
        // The model's outlines are frayed along the photo's edge: the last cells repeat the ones further in.
        let fray = 3.min(last / 2) as f64;
        let cell = |v: f64| (v * self.side as f64 - 0.5).clamp(fray, last as f64 - fray);
        let (fx, fy) = (cell(x), cell(y));
        let (x0, y0) = (fx as usize, fy as usize);
        let (tx, ty) = ((fx - x0 as f64) as f32, (fy - y0 as f64) as f32);
        let at = |x: usize, y: usize| self.logits.get(y.min(last) * self.side + x.min(last)).copied().unwrap_or(-16.0);
        let row = |y: usize| at(x0, y) * (1.0 - tx) + at(x0 + 1, y) * tx;
        row(y0) * (1.0 - ty) + row(y0 + 1) * ty > 0.0
    }

    /// 1 well outside the outline (a small margin away), 0 elsewhere.
    pub fn outside(&self, w: usize, h: usize) -> Plane {
        self.where_all(w, h, false)
    }

    /// 1 well inside the outline, 0 elsewhere.
    pub fn inside(&self, w: usize, h: usize) -> Plane {
        self.where_all(w, h, true)
    }

    /// 1 where the point and everything within the margin is covered (or isn't), 0 elsewhere.
    fn where_all(&self, w: usize, h: usize, covered: bool) -> Plane {
        // in cells: the outline is far coarser than a pixel
        const CELL: usize = 4;
        let (fw, fh) = (w as f64, h as f64);
        let reach = MARGIN * fw.max(fh);
        let cells = Plane::from_fn(w.div_ceil(CELL), h.div_ceil(CELL), |cx, cy| {
            let (x, y) = ((cx * CELL) as f64 + 2.0, (cy * CELL) as f64 + 2.0);
            let around = (0..8).map(|k| f64::from(k) * std::f64::consts::FRAC_PI_4).map(|a| (x + reach * a.cos(), y + reach * a.sin()));
            let all = std::iter::once((x, y)).chain(around).all(|(x, y)| self.on(x / fw, y / fh) == covered);
            if all { 1.0 } else { 0.0 }
        });
        Plane::from_fn(w, h, |x, y| cells.data.get(y / CELL * cells.width + x / CELL).copied().unwrap_or(0.0))
    }
}

impl Heal {
    /// As a spot in LightCraft's develop settings.
    pub fn to_json(self) -> Value {
        json!({
            "mode": "heal",
            "points": [{"x": self.x, "y": self.y}],
            "size": self.size,
            "source_offset": {"x": self.source.0, "y": self.source.1},
        })
    }
}

/// Heals for the bright specks of `img` where `water` is above 0.5, strongest first. A heal never reaches
/// out of it. `open_water`: there is nothing else in that area, so large blobs are healed too.
pub fn find(img: &Rgb, water: &Plane, sensitivity: f32, open_water: bool) -> Vec<Heal> {
    let (fw, fh) = (img.width as f64, img.height as f64);
    let long = fw.max(fh);
    let mut found = specks::detect(img, water, sensitivity, open_water);
    found.truncate(MAX_HEALS);
    let heals = found.iter().filter_map(|s| {
        let (x, y) = (f64::from(s.x) + 0.5, f64::from(s.y) + 0.5);
        // well past the speck: a heal fades out towards its edge, so a tighter one leaves a ring
        let wider = if s.extent > LARGE { 2.0 } else { 1.5 };
        let size = ((s.extent as f64 * wider + 1.0) / long).clamp(SIZES.0, SIZES.1);
        let r = size * long;
        if !circle_inside(water, x, y, r) {
            return None;
        }
        let sources = ranked_sources(img, x, y, r);
        let source =
            sources.iter().find(|d| circle_inside(water, x + d.0, y + d.1, r)).or(if open_water { None } else { sources.first() })?;
        Some(Heal { x: x / fw, y: y / fh, size, source: (source.0 / fw, source.1 / fh) })
    });
    heals.collect()
}

/// Heals for the specks on a diver, where `suit` is above 0.5: only small dots with nothing else beside them, as
/// buckles, gauges and lettering are bright and small too.
pub fn find_on_diver(img: &Rgb, suit: &Plane, sensitivity: f32) -> Vec<Heal> {
    let long = img.width.max(img.height) as f64;
    let (w, h) = (img.width as f64, img.height as f64);
    let (mut heals, beside_others): (Vec<_>, Vec<_>) =
        find(img, suit, sensitivity, false).into_iter().partition(|s| stands_alone(img, s.x * w, s.y * h, s.size * long));
    // the first and last letter of a word have a neighbour on one side only
    let near = |a: &Heal, b: &Heal| ((a.x - b.x) * w).hypot((a.y - b.y) * h) <= 2.0 * a.size * long;
    heals.retain(|s| s.size <= DIVER_SIZE && !beside_others.iter().any(|o| near(s, o)));
    heals
}

/// Whether what is around the dot at (`x`, `y`) is plain, compared with how far the dot stands out from it.
fn stands_alone(img: &Rgb, x: f64, y: f64, r: f64) -> bool {
    let luma = |p: [f32; 3]| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len().max(1) as f32;
    let around: Vec<f32> = rings(img, x, y, [r, r * 1.4, r * 1.8]).into_iter().flatten().map(luma).collect();
    let dot: Vec<f32> = rings(img, x, y, [0.7, 1.0, 1.4]).into_iter().flatten().map(luma).collect();
    let usual = mean(&around);
    let rough = mean(&around.iter().map(|v| (v - usual).powi(2)).collect::<Vec<_>>()).sqrt();
    rough < LONE * (mean(&dot) - usual)
}

/// Whether the circle of radius `r` around (`x`, `y`) lies in the water (parts off the photo do).
fn circle_inside(water: &Plane, x: f64, y: f64, r: f64) -> bool {
    (0..24).all(|k| {
        let a = f64::from(k) / 24.0 * std::f64::consts::TAU;
        let (px, py) = (x + r * a.cos(), y + r * a.sin());
        let off = px < 0.0 || py < 0.0 || px >= water.width as f64 || py >= water.height as f64;
        off || water.data.get(py as usize * water.width + px as usize).is_some_and(|v| *v > 0.5)
    })
}

/// Where a heal of radius `r` at (`x`, `y`) could copy from, as offsets in pixels, best match first
/// (LightCraft's own choice of sources: 16 directions on three rings, inside the photo).
fn ranked_sources(img: &Rgb, x: f64, y: f64, r: f64) -> Vec<(f64, f64)> {
    /// Fewest samples that say enough (a heal at the photo's edge sees only a part of its surroundings).
    const ENOUGH: usize = 12;
    let around = |x: f64, y: f64| rings(img, x, y, [r * 1.05, r * 1.325, r * 1.6]);
    let differs = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).map(|(u, v)| (u - v).powi(2)).sum::<f32>();
    let target = around(x, y);
    let seen: Vec<f32> = target.iter().flatten().map(|p| p[1]).collect();
    if seen.len() < ENOUGH {
        return Vec::new();
    }
    let mean = seen.iter().sum::<f32>() / seen.len() as f32;
    let score = |sx: f64, sy: f64| {
        let pairs: Vec<f32> = target.iter().zip(around(sx, sy)).filter_map(|(a, b)| Some(differs((*a)?, b?))).collect();
        // the inside of the source should look like the target's surroundings too, and be on the photo
        let inside = rings(img, sx, sy, [r * 0.2, r * 0.55, r * 0.9]).into_iter().collect::<Option<Vec<_>>>()?;
        let rough = inside.iter().map(|p| (p[1] - mean).powi(2)).sum::<f32>() / inside.len().max(1) as f32;
        (pairs.len() >= ENOUGH).then(|| pairs.iter().sum::<f32>() / pairs.len() as f32 + rough * 0.5)
    };
    let mut scored: Vec<(f32, (f64, f64))> = [2.4, 3.2, 4.2]
        .iter()
        .flat_map(|ring| (0..16).map(move |i| (ring, f64::from(i) / 16.0 * std::f64::consts::TAU)))
        .map(|(ring, a)| (a.cos() * r * ring, a.sin() * r * ring))
        .filter_map(|d| Some((score(x + d.0, y + d.1)?, d)))
        .collect();
    scored.sort_by(|a, b| a.0.total_cmp(&b.0));
    scored.into_iter().map(|(_, d)| d).collect()
}

/// Colours along 24 spokes at three radii; `None` for those off the photo.
fn rings(img: &Rgb, x: f64, y: f64, radii: [f64; 3]) -> Vec<Option<[f32; 3]>> {
    (0..24)
        .flat_map(|i| radii.map(|r| (r, f64::from(i) / 24.0 * std::f64::consts::TAU)))
        .map(|(r, a)| sample(img, x + a.cos() * r, y + a.sin() * r))
        .collect()
}

/// The colour at a point (0..1, evenly spaced to the eye), blended from the four pixels around it.
fn sample(img: &Rgb, x: f64, y: f64) -> Option<[f32; 3]> {
    if x < 0.0 || y < 0.0 || x >= img.width as f64 || y >= img.height as f64 {
        return None;
    }
    let (fx, fy) = ((x - 0.5).max(0.0), (y - 0.5).max(0.0));
    let (x0, y0) = (fx as usize, fy as usize);
    let (tx, ty) = ((fx - x0 as f64) as f32, (fy - y0 as f64) as f32);
    let at = |x: usize, y: usize| img.data.get(y.min(img.height - 1) * img.width + x.min(img.width - 1)).copied().unwrap_or_default();
    let (a, b, c, d) = (at(x0, y0), at(x0 + 1, y0), at(x0, y0 + 1), at(x0 + 1, y0 + 1));
    Some(std::array::from_fn(|i| {
        let mix = |p: [u8; 3], q: [u8; 3]| f32::from(p[i]) * (1.0 - tx) + f32::from(q[i]) * tx;
        (mix(a, b) * (1.0 - ty) + mix(c, d) * ty) / 255.0
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use serde_json::json;

    fn seg(side: usize, inside: impl Fn(usize, usize) -> bool) -> Value {
        let q: Vec<u8> = (0..side * side).map(|i| if inside(i % side, i / side) { 80i8 as u8 } else { -80i8 as u8 }).collect();
        let z = miniz_oxide::deflate::compress_to_vec(&q, 8);
        json!({"side": side, "data": base64::engine::general_purpose::STANDARD.encode(z)})
    }

    fn water_with(specks: &[(f32, f32)]) -> Rgb {
        Rgb::from_fn(600, 400, |x, y| {
            let add: f32 =
                specks.iter().map(|&(sx, sy)| 120.0 * (1.0 - ((x as f32 - sx).hypot(y as f32 - sy) / 4.0).powi(2)).max(0.0)).sum();
            [40.0, 80.0, 90.0].map(|c| (c + add) as u8)
        })
    }

    #[test]
    fn the_outline_keeps_the_animal_and_a_margin_out_of_the_water() {
        let water = Outline::from_json(&seg(64, |x, _| x < 32)).unwrap().outside(600, 400);
        let at = |x: usize| water.data[200 * 600 + x];
        assert_eq!((at(10), at(290), at(301), at(320), at(590)), (0.0, 0.0, 0.0, 1.0, 1.0));
    }

    #[test]
    fn a_damaged_outline_is_an_error() {
        let good = seg(64, |_, _| true);
        for bad in [
            json!(null),
            json!({"side": 64, "data": "@@"}),
            json!({"side": 65, "data": good["data"]}),
            json!({"side": 0, "data": ""}),
            json!({"side": 1u64 << 40, "data": ""}),
        ] {
            assert!(Outline::from_json(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn heals_the_specks_in_the_water_from_clean_water() {
        let img = water_with(&[(100.0, 100.0), (400.0, 300.0)]);
        let heals = find(&img, &Plane::from_fn(600, 400, |_, _| 1.0), 50.0, false);
        assert_eq!(heals.len(), 2, "{heals:?}");
        let h = heals.iter().find(|h| h.x < 0.5).unwrap();
        assert!((h.x * 600.0 - 100.5).abs() < 1.5 && (h.y * 400.0 - 100.5).abs() < 1.5, "{h:?}");
        let r = h.size * 600.0;
        let away = (h.source.0 * 600.0).hypot(h.source.1 * 400.0);
        assert!(r > 4.0 && r < 20.0 && away >= 2.0 * r, "radius {r}, source {away} px away");
    }

    #[test]
    fn a_heal_that_would_touch_the_animal_is_not_made() {
        let img = water_with(&[(100.0, 100.0), (400.0, 300.0)]);
        let water = Plane::from_fn(600, 400, |x, _| if x < 396 { 1.0 } else { 0.0 });
        assert_eq!(find(&img, &water, 50.0, false).len(), 1);
        let close = Plane::from_fn(600, 400, |x, _| if x < 402 { 1.0 } else { 0.0 });
        assert_eq!(find(&img, &close, 50.0, false).len(), 1);
    }

    #[test]
    fn a_heal_is_a_lightcraft_heal_spot() {
        let h = Heal { x: 0.25, y: 0.5, size: 0.01, source: (0.03, -0.02) };
        let want = json!({"mode": "heal", "points": [{"x": 0.25, "y": 0.5}], "size": 0.01, "source_offset": {"x": 0.03, "y": -0.02}});
        assert_eq!(h.to_json(), want);
    }

    #[test]
    fn the_inside_of_an_outline_keeps_a_margin_from_its_edge() {
        let water = Outline::from_json(&seg(64, |x, _| x < 32)).unwrap().inside(600, 400);
        let at = |x: usize| water.data[200 * 600 + x];
        assert_eq!((at(10), at(280), at(298), at(320), at(590)), (1.0, 1.0, 0.0, 0.0, 0.0));
    }

    /// The AI model's outlines are frayed along the photo's edge.
    #[test]
    fn a_frayed_outline_still_reaches_the_edge_of_the_photo() {
        let frayed = seg(288, |x, y| x > 1 && y > 1 && x < 286 && y < 286);
        assert!(Outline::from_json(&frayed).unwrap().inside(600, 400).data.iter().all(|v| *v == 1.0));
    }

    #[test]
    fn a_large_blob_at_the_edge_of_the_photo_is_healed_whole() {
        let img = Rgb::from_fn(2000, 1000, |x, y| {
            let d = (x as f32 - 1000.0).hypot(y as f32 - 30.0) / 45.0;
            [20.0, 50.0, 80.0].map(|c| (c + 90.0 * (1.0 - d.powi(4)).max(0.0)) as u8)
        });
        let heals = find(&img, &Plane::from_fn(2000, 1000, |_, _| 1.0), 50.0, true);
        let covers = |h: &&Heal| (h.x * 2000.0 - 1000.0).hypot(h.y * 1000.0 - 30.0) + 45.0 < h.size * 2000.0;
        assert!(heals.iter().any(|h| covers(&h)), "{heals:?}");
    }

    #[test]
    fn on_a_diver_only_small_lone_dots_are_healed() {
        // a dark suit with a speck, a lamp, and a row of short bars (lettering)
        let img = Rgb::from_fn(2000, 1000, |x, y| {
            let dot = |cx: f32, r: f32| 120.0 * (1.0 - ((x as f32 - cx).hypot(y as f32 - 500.0) / r).powi(2)).max(0.0);
            let bar = (1500..1560).contains(&x) && x % 12 < 5 && (490..502).contains(&y);
            let add = dot(400.0, 5.0) + dot(1000.0, 16.0) + if bar { 120.0 } else { 0.0 };
            [20.0, 30.0, 45.0].map(|c| (c + add) as u8)
        });
        let suit = Plane::from_fn(2000, 1000, |_, _| 1.0);
        assert!(find(&img, &suit, 50.0, false).len() > 2, "all of them look like specks at first");
        let heals = find_on_diver(&img, &suit, 50.0);
        assert!(heals.len() == 1 && (heals[0].x * 2000.0 - 400.0).abs() < 2.0, "{heals:?}");
    }
}
