//! Backscatter filter for PhotoCraft (plug-in ABI v1, PhotoCraft's docs/plugins.md). The work is in [`clean`].
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

pub mod clean;

use clean::{clean, Band, Settings};
use serde_json::Value;

const MANIFEST: &str = r#"{
  "id": "local.backscatter",
  "name": "Remove Backscatter…",
  "version": "0.2.1",
  "kind": "filter",
  "description": "Takes the light of backscatter off an underwater photo and keeps what is below it.",
  "params": {
    "strength": {"type": "number", "min": 0, "max": 100, "default": 50},
    "largest_speck": {"type": "number", "min": 4, "max": 48, "default": 48, "unit": "px"},
    "protect_details": {"type": "number", "min": 0, "max": 100, "default": 50}
  },
  "overlap": 128,
  "area": "content"
}"#;

/// Filters one band; the error is the code the host reports.
pub fn filter(buf: &mut [f32], width: usize, height: usize, channels: usize, format: u32, params: &[u8]) -> Result<(), i32> {
    if width.checked_mul(height).and_then(|n| n.checked_mul(channels)) != Some(buf.len()) || buf.is_empty() {
        return Err(2);
    }
    let alpha = (format >> 8) & 1 == 1;
    let colours = channels - usize::from(alpha);
    // grayscale, duotone and RGB: the modes where more light is a higher number in every channel
    if !matches!(((format >> 16) & 0xff, colours), (1 | 8, 1) | (2 | 3, 3)) {
        return Err(3);
    }
    let p: Value = serde_json::from_slice(params).map_err(|_| 4)?;
    let n = |k: &str, or: f64| p.get(k).and_then(Value::as_f64).unwrap_or(or);
    let at = |k: &str, or: i64| p.pointer(&format!("/_image/{k}")).and_then(Value::as_i64).unwrap_or(or);
    let settings = Settings {
        strength: n("strength", 50.0) as f32,
        largest: n("largest_speck", 48.0) as f32,
        protect: n("protect_details", 50.0) as f32,
    };
    let band = Band {
        width,
        height,
        channels,
        colours,
        x: at("x", 0),
        y: at("y", 0),
        canvas: (at("canvasWidth", width as i64), at("canvasHeight", height as i64)),
        margin: usize::try_from(at("overlap", 0)).unwrap_or(0),
    };
    clean(buf, &band, &settings);
    Ok(())
}

#[no_mangle]
pub extern "C" fn pc_abi_version() -> i32 {
    1
}

#[no_mangle]
pub extern "C" fn pc_manifest() -> i64 {
    ((MANIFEST.len() as i64) << 32) | (MANIFEST.as_ptr() as usize as i64 & 0xffff_ffff)
}

#[no_mangle]
pub extern "C" fn pc_alloc(size: i32) -> *mut u8 {
    // (u64 blocks: aligned for the samples)
    let Ok(size) = usize::try_from(size) else { return std::ptr::null_mut() };
    let mut block: Vec<u64> = Vec::new();
    if block.try_reserve_exact(size / 8 + 1).is_err() {
        return std::ptr::null_mut();
    }
    let ptr = block.as_mut_ptr();
    std::mem::forget(block);
    ptr.cast()
}

/// # Safety
/// `buf` and `params` are blocks from [`pc_alloc`] that the host filled, with their lengths in bytes.
#[no_mangle]
pub unsafe extern "C" fn pc_filter(
    buf: *mut f32,
    buf_len: i32,
    width: i32,
    height: i32,
    channels: i32,
    format: i32,
    params: *const u8,
    params_len: i32,
) -> i32 {
    let size = |v: i32| usize::try_from(v).unwrap_or(0);
    if buf.is_null() || params.is_null() || !buf.is_aligned() {
        return 1;
    }
    // SAFETY: the caller's contract; both are checked for null and alignment above
    let (buf, params) =
        unsafe { (std::slice::from_raw_parts_mut(buf, size(buf_len) / 4), std::slice::from_raw_parts(params, size(params_len))) };
    match filter(buf, size(width), size(height), size(channels), format as u32, params) {
        Ok(()) => 0,
        Err(code) => code,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_manifest_is_valid_json_with_defaults_in_range() {
        let m: Value = serde_json::from_str(MANIFEST).unwrap();
        for (k, p) in m["params"].as_object().unwrap() {
            let v = |n: &str| p[n].as_f64().unwrap();
            assert!(v("min") <= v("default") && v("default") <= v("max"), "{k}");
        }
        assert!(m["overlap"].as_u64().unwrap() <= 256);
    }

    #[test]
    fn wrong_sizes_modes_and_parameters_are_errors() {
        let mut buf = vec![0.5; 4 * 4 * 3];
        let rgb = 8 | 3 << 16;
        assert_eq!(filter(&mut buf, 4, 4, 3, rgb, b"{}"), Ok(()));
        assert_eq!(filter(&mut buf, 5, 4, 3, rgb, b"{}"), Err(2));
        assert_eq!(filter(&mut buf, usize::MAX, 4, 3, rgb, b"{}"), Err(2));
        assert_eq!(filter(&mut [], 0, 0, 0, rgb | 1 << 8, b"{}"), Err(2));
        assert_eq!(filter(&mut buf, 4, 4, 3, 8 | 9 << 16, b"{}"), Err(3), "Lab");
        assert_eq!(filter(&mut buf, 4, 4, 3, rgb, b"{"), Err(4));
    }
}
