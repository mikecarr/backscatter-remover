//! Backscatter detection: the bright, soft specks a strobe lights up on particles in the water.
//! Classical: small round peaks at several sizes, well above the texture around them, inside an area
//! known to be water. That area is what protects a patterned subject: a fish's own spots look the same.
//! (The same search as in the LightCraft branch `backscatter-remove`.)

use std::collections::HashMap;

use crate::image::{Plane, Rgb, blur};

/// A found speck: its centre and width in pixels, and its strength in luma steps (0..255).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Speck {
    pub x: f32,
    pub y: f32,
    pub extent: usize,
    pub strength: f32,
}

/// Blur radii (sigma, pixels) searched on a photo with a [`BASE_LONG`] px long edge; they scale with
/// the photo. A disc of radius r answers most strongly near sigma = r / √2.
const SIGMAS: [f32; 6] = [0.8, 1.3, 2.1, 3.4, 5.5, 8.8];
/// More sizes for open water: blobs close to the lens. On a reef they would find rocks.
const LARGE_SIGMAS: [f32; 3] = [14.0, 22.0, 35.0];
const BASE_LONG: f32 = 2000.0;
/// Each scale's surroundings are this much wider than its centre.
const SURROUND: f32 = 1.6;
/// Largest ratio between a speck's curvatures; lines and edges are far above it.
const MAX_ELONGATION: f32 = 3.0;

/// Bright specks in a rendered image whose centre lies where `area` is above 0.5, strongest first.
/// `sensitivity` 0..100 (higher finds fainter specks). `open_water` says there is nothing but water in
/// the area: large blobs are looked for too. None when the sizes don't match.
///
/// Each scale compares a small blur with a slightly wider one, on luma. A speck is a local peak of
/// that difference that is round, strong enough to see, and well above the photo's own texture nearby.
pub fn detect(img: &Rgb, area: &Plane, sensitivity: f32, open_water: bool) -> Vec<Speck> {
    let (w, h) = (img.width, img.height);
    let n = w.checked_mul(h);
    if n != Some(img.data.len()) || n != Some(area.data.len()) || w != area.width || !sensitivity.is_finite() {
        return Vec::new();
    }
    let t = (sensitivity / 100.0).clamp(0.0, 1.0);
    let min_contrast = 6.0 * 0.1f32.powf(t);
    let min_over_texture = 8.0 - 5.0 * t;

    let data = img.data.iter().map(|p| 0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2])).collect();
    let luma = Plane { width: w, height: h, data };
    let luma = &luma;
    let scale = (w.max(h) as f32 / BASE_LONG).max(1.0);
    let at_size = |sigma: f32| {
        let mut peaks = Vec::new();
        let diff = blur(luma, sigma).zip_map(&blur(luma, sigma * SURROUND), |a, b| a - b);
        let texture = if open_water { texture_inside(&diff, area, sigma * 12.0) } else { blur(&diff.map(f32::abs), sigma * 12.0) };
        let radius = sigma * std::f32::consts::SQRT_2;
        for y in 1..h.saturating_sub(1) {
            for x in 1..w.saturating_sub(1) {
                let at = |dx: usize, dy: usize| diff.data.get((y + dy - 1) * w + x + dx - 1).copied().unwrap_or(0.0);
                let c = at(1, 1);
                let i = y * w + x;
                if c < min_contrast
                    || c < min_over_texture * texture.data.get(i).copied().unwrap_or(f32::MAX)
                    || area.data.get(i).is_none_or(|v| *v <= 0.5)
                {
                    continue;
                }
                // Ties go to the first pixel in reading order, so a flat top counts once.
                let first = [at(0, 0), at(1, 0), at(2, 0), at(0, 1)];
                let rest = [at(2, 1), at(0, 2), at(1, 2), at(2, 2)];
                if first.iter().any(|v| *v >= c) || rest.iter().any(|v| *v > c) {
                    continue;
                }
                let (dxx, dyy) = (at(0, 1) + at(2, 1) - 2.0 * c, at(1, 0) + at(1, 2) - 2.0 * c);
                let dxy = (at(2, 2) + at(0, 0) - at(2, 0) - at(0, 2)) / 4.0;
                let (trace, det) = (dxx + dyy, dxx * dyy - dxy * dxy);
                if det <= 0.0 || trace * trace * MAX_ELONGATION > det * (MAX_ELONGATION + 1.0).powi(2) {
                    continue;
                }
                peaks.push(Speck { x: x as f32, y: y as f32, extent: (radius * 2.0).round() as usize, strength: c });
            }
        }
        peaks
    };
    let large = if open_water { &LARGE_SIGMAS[..] } else { &[] };
    let sigmas = SIGMAS.iter().chain(large).map(|s| s * scale);
    let peaks = std::thread::scope(|t| {
        let at_size = &at_size;
        let searches: Vec<_> = sigmas.map(|s| t.spawn(move || at_size(s))).collect();
        searches.into_iter().flat_map(|s| s.join().unwrap_or_default()).collect()
    });
    strongest_only(peaks)
}

/// The usual size of `diff` around each pixel of `area`, from the area alone (a reef beside the water is far
/// rougher) and with the specks themselves held down.
fn texture_inside(diff: &Plane, area: &Plane, reach: f32) -> Plane {
    let inside = area.map(|v| if v > 0.5 { 1.0 } else { 0.0 });
    let weight = blur(&inside, reach);
    let mean = |p: &Plane| blur(&p.zip_map(&inside, |v, i| v * i), reach).zip_map(&weight, |v, w| v / w.max(0.02));
    let first = mean(&diff.map(f32::abs));
    mean(&diff.zip_map(&first, |d, t| d.abs().min(2.0 * t)))
}

/// Keeps the strongest of any peaks that overlap: one speck answers at several scales.
fn strongest_only(mut peaks: Vec<Speck>) -> Vec<Speck> {
    const CELL: f32 = 32.0;
    peaks.sort_by(|a, b| b.strength.total_cmp(&a.strength));
    let reach = peaks.iter().map(|p| p.extent).max().unwrap_or(0) as f32 / 2.0;
    let span = (reach / CELL).ceil() as i64;
    let cell = |v: f32| (v / CELL).floor() as i64;
    let mut kept: HashMap<(i64, i64), Vec<Speck>> = HashMap::new();
    let mut out = Vec::new();
    for p in peaks {
        let (cx, cy) = (cell(p.x), cell(p.y));
        let taken = (cx - span..=cx + span).any(|gx| {
            (cy - span..=cy + span).any(|gy| {
                kept.get(&(gx, gy)).into_iter().flatten().any(|k| (k.x - p.x).hypot(k.y - p.y) <= k.extent.max(p.extent) as f32 / 2.0)
            })
        });
        if !taken {
            kept.entry((cx, cy)).or_default().push(p);
            out.push(p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Water with soft round specks: (x, y, radius, added luma steps).
    fn water_with(specks: &[(f32, f32, f32, f32)]) -> Rgb {
        Rgb::from_fn(600, 400, |x, y| {
            let add: f32 =
                specks.iter().map(|&(sx, sy, r, s)| s * (1.0 - ((x as f32 - sx).hypot(y as f32 - sy) / r).powi(2)).max(0.0)).sum();
            let [r, g, b] = [40.0, 80.0, 90.0].map(|c: f32| (c + add).clamp(0.0, 255.0) as u8);
            [r, g, b]
        })
    }

    fn all() -> Plane {
        Plane::from_fn(600, 400, |_, _| 1.0)
    }

    fn near(found: &[Speck], x: f32, y: f32) -> bool {
        found.iter().any(|b| (b.x - x).hypot(b.y - y) < 2.0)
    }

    #[test]
    fn finds_bright_specks_of_different_sizes_and_no_dark_ones() {
        let specks = [(100.0, 100.0, 2.0, 90.0), (300.0, 200.0, 5.0, 90.0), (500.0, 300.0, 10.0, 90.0)];
        let found = detect(&water_with(&[&specks[..], &[(450.0, 80.0, 4.0, -35.0)]].concat()), &all(), 50.0, false);
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(specks.iter().all(|&(x, y, ..)| near(&found, x, y)), "{found:?}");
    }

    #[test]
    fn stays_inside_the_marked_area() {
        let img = water_with(&[(100.0, 100.0, 4.0, 90.0), (500.0, 100.0, 4.0, 90.0)]);
        let left = Plane::from_fn(600, 400, |x, _| if x < 300 { 1.0 } else { 0.0 });
        let found = detect(&img, &left, 50.0, false);
        assert!(found.len() == 1 && near(&found, 100.0, 100.0), "{found:?}");
    }

    #[test]
    fn ignores_lines_and_edges() {
        let img = Rgb::from_fn(600, 400, |x, y| if x > 400 || (200..203).contains(&y) { [120, 150, 160] } else { [40, 80, 90] });
        let found = detect(&img, &all(), 50.0, false);
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn higher_sensitivity_finds_fainter_specks() {
        let img = water_with(&[(100.0, 100.0, 4.0, 90.0), (300.0, 200.0, 4.0, 8.0)]);
        assert!(detect(&img, &all(), 90.0, false).len() > detect(&img, &all(), 10.0, false).len());
    }

    #[test]
    fn noise_alone_is_not_specks() {
        let mut img = water_with(&[]);
        let mut seed = 7u32;
        for p in &mut img.data {
            let mut unit = || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 16) as f32 / 65_536.0
            };
            let n = (unit() + unit() - 1.0) * 10.0;
            *p = [(40.0 + n) as u8, (80.0 + n) as u8, (90.0 + n) as u8];
        }
        let found = detect(&img, &all(), 50.0, false);
        assert!(found.len() <= 2, "{} false specks", found.len());
    }

    #[test]
    fn mismatched_or_tiny_input_finds_nothing() {
        let img = water_with(&[(100.0, 100.0, 4.0, 90.0)]);
        assert!(detect(&img, &Plane::from_fn(5, 5, |_, _| 0.0), 50.0, false).is_empty());
        assert!(detect(&img, &all(), f32::NAN, false).is_empty());
        assert!(detect(&Rgb { width: usize::MAX, height: 9, data: vec![] }, &Plane::from_fn(0, 0, |_, _| 0.0), 50.0, false,).is_empty());
        assert!(detect(&Rgb::from_fn(1, 1, |_, _| [0; 3]), &Plane::from_fn(1, 1, |_, _| 0.0), 100.0, false,).is_empty());
    }

    #[test]
    fn open_water_is_searched_for_large_blobs_too() {
        let img = water_with(&[(300.0, 200.0, 45.0, 90.0)]);
        let found = detect(&img, &all(), 50.0, true);
        assert!(near(&found, 300.0, 200.0), "{found:?}");
        assert!(found.iter().any(|s| s.extent > 30), "{found:?}");
        assert!(detect(&img, &all(), 50.0, false).iter().all(|s| s.extent < 30));
    }

    #[test]
    fn rough_reef_beside_open_water_does_not_hide_its_faint_specks() {
        // left: water with a faint speck; right, close by: reef, as rough as can be
        let speck = water_with(&[(270.0, 200.0, 9.0, 8.0)]);
        let img = Rgb::from_fn(600, 400, |x, y| if x < 300 { speck.data[y * 600 + x] } else { [((x / 24 + y / 24) % 2 * 200) as u8; 3] });
        let water = Plane::from_fn(600, 400, |x, _| if x < 296 { 1.0 } else { 0.0 });
        assert!(!near(&detect(&img, &water, 50.0, false), 270.0, 200.0));
        assert!(near(&detect(&img, &water, 50.0, true), 270.0, 200.0));
    }
}
