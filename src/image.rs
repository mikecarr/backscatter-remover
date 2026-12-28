//! The two kinds of picture the search needs, and its blur.

/// One number per pixel.
#[derive(Clone, Debug)]
pub struct Plane {
    pub width: usize,
    pub height: usize,
    pub data: Vec<f32>,
}

/// An 8-bit sRGB picture.
#[derive(Clone, Debug)]
pub struct Rgb {
    pub width: usize,
    pub height: usize,
    pub data: Vec<[u8; 3]>,
}

impl Plane {
    pub fn from_fn(width: usize, height: usize, f: impl Fn(usize, usize) -> f32) -> Plane {
        Plane { width, height, data: (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).map(|(x, y)| f(x, y)).collect() }
    }

    pub fn map(&self, f: impl Fn(f32) -> f32) -> Plane {
        Plane { width: self.width, height: self.height, data: self.data.iter().map(|v| f(*v)).collect() }
    }

    /// Combines two planes of the same size.
    pub fn zip_map(&self, other: &Plane, f: impl Fn(f32, f32) -> f32) -> Plane {
        Plane { width: self.width, height: self.height, data: self.data.iter().zip(&other.data).map(|(a, b)| f(*a, *b)).collect() }
    }
}

impl Rgb {
    pub fn from_fn(width: usize, height: usize, f: impl Fn(usize, usize) -> [u8; 3]) -> Rgb {
        Rgb { width, height, data: (0..height).flat_map(|y| (0..width).map(move |x| (x, y))).map(|(x, y)| f(x, y)).collect() }
    }

    /// Decodes an 8-bit PNG.
    pub fn from_png(bytes: &[u8]) -> Result<Rgb, String> {
        let mut d = png::Decoder::new(std::io::Cursor::new(bytes));
        d.set_transformations(png::Transformations::normalize_to_color8());
        let mut r = d.read_info().map_err(|e| e.to_string())?;
        let mut buf = vec![0; r.output_buffer_size().ok_or("the picture is too large")?];
        let info = r.next_frame(&mut buf).map_err(|e| e.to_string())?;
        buf.truncate(info.buffer_size());
        let data = match info.color_type {
            png::ColorType::Rgb | png::ColorType::Rgba => {
                buf.chunks_exact(info.color_type.samples()).filter_map(|p| p.first_chunk::<3>().copied()).collect()
            }
            _ => return Err("not a colour picture".into()),
        };
        Ok(Rgb { width: info.width as usize, height: info.height as usize, data })
    }

    /// Encodes as an 8-bit PNG.
    pub fn to_png(&self) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, self.width as u32, self.height as u32);
        e.set_color(png::ColorType::Rgb);
        let mut w = e.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(self.data.as_flattened()).map_err(|e| e.to_string())?;
        w.finish().map_err(|e| e.to_string())?;
        Ok(out)
    }
}

/// Blur with Gaussian `sigma` (pixels), as three box blurs with clamped edges.
pub fn blur(p: &Plane, sigma: f32) -> Plane {
    let mut out = p.clone();
    if p.width == 0 || p.height == 0 {
        return out;
    }
    for r in box_radii(sigma).into_iter().filter(|r| *r > 0) {
        for row in out.data.chunks_mut(p.width) {
            let line = row.to_vec();
            box_sum(
                line.len(),
                r,
                |i| line.get(i).copied().unwrap_or(0.0),
                |i, v| {
                    if let Some(o) = row.get_mut(i) {
                        *o = v;
                    }
                },
            );
        }
        out = box_down(&out, r);
    }
    out
}

/// Radii of three box blurs that together come close to a Gaussian of `sigma` (Kovesi / Wells).
fn box_radii(sigma: f32) -> [usize; 3] {
    let var = 12.0 * f64::from(sigma.clamp(0.0, 4096.0)).powi(2);
    let mut lo = (var / 3.0 + 1.0).sqrt().floor();
    if lo % 2.0 == 0.0 {
        lo -= 1.0;
    }
    let narrow = ((var - 3.0 * lo * lo - 12.0 * lo - 9.0) / (-4.0 * lo - 4.0)).round();
    let width = |i: f64| if i < narrow { lo } else { lo + 2.0 };
    [0.0, 1.0, 2.0].map(|i| ((width(i) - 1.0) / 2.0) as usize)
}

/// The mean of the `2r + 1` values around each of `n`, by a running sum.
fn box_sum(n: usize, r: usize, get: impl Fn(usize) -> f32, mut set: impl FnMut(usize, f32)) {
    let last = n.saturating_sub(1);
    let at = |i: usize| f64::from(get(i.min(last)));
    let mut sum = at(0) * r as f64 + (0..=r).map(at).sum::<f64>();
    for i in 0..n {
        set(i, (sum / (2 * r + 1) as f64) as f32);
        sum += at(i + r + 1) - at(i.saturating_sub(r));
    }
}

/// [`box_sum`] down every column, a whole row at a time.
fn box_down(p: &Plane, r: usize) -> Plane {
    let last = p.height - 1;
    let row = |y: usize| p.data.chunks(p.width).nth(y.min(last)).unwrap_or(&[]);
    let mut sum: Vec<f64> = row(0).iter().map(|v| f64::from(*v) * r as f64).collect();
    for y in 0..=r {
        sum.iter_mut().zip(row(y)).for_each(|(s, v)| *s += f64::from(*v));
    }
    let mut data = Vec::with_capacity(p.data.len());
    for y in 0..p.height {
        data.extend(sum.iter().map(|s| (s / (2 * r + 1) as f64) as f32));
        for ((s, a), b) in sum.iter_mut().zip(row(y + r + 1)).zip(row(y.saturating_sub(r))) {
            *s += f64::from(*a) - f64::from(*b);
        }
    }
    Plane { data, ..*p }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_round_trip() {
        let img = Rgb::from_fn(7, 5, |x, y| [x as u8 * 30, y as u8 * 40, 9]);
        let back = Rgb::from_png(&img.to_png().unwrap()).unwrap();
        assert_eq!((back.width, back.height, back.data), (7, 5, img.data));
        assert!(Rgb::from_png(b"not a png").is_err());
    }

    #[test]
    fn blur_spreads_a_dot_evenly_and_keeps_its_light() {
        let dot = Plane::from_fn(61, 41, |x, y| if (x, y) == (30, 20) { 1000.0 } else { 0.0 });
        let b = blur(&dot, 3.0);
        let at = |x: usize, y: usize| b.data[y * 61 + x];
        assert!((b.data.iter().sum::<f32>() - 1000.0).abs() < 1.0);
        assert!(at(30, 20) < 30.0 && at(30, 20) > at(33, 20) && at(33, 20) > at(36, 20));
        assert!((at(27, 20) - at(33, 20)).abs() < 1e-3 && (at(30, 17) - at(33, 20)).abs() < 1e-3);
    }

    #[test]
    fn blur_leaves_a_flat_picture_flat_up_to_its_edges() {
        let b = blur(&Plane::from_fn(20, 10, |_, _| 50.0), 15.0);
        assert!(b.data.iter().all(|v| (v - 50.0).abs() < 1e-2));
    }
}
