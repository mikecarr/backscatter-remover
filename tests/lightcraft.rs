//! Against the real LightCraft command-line tool, in throwaway sessions without a window.

use std::path::{Path, PathBuf};

use backscatter::app::App;
use backscatter::args::Options;
use backscatter::image::Rgb;
use backscatter::run::{KeptOff, remove_backscatter, remove_backscatter_with};
use serde_json::{Value, json};

fn cli() -> Option<PathBuf> {
    let p = backscatter::app::find_cli().ok();
    if p.is_none() {
        eprintln!("SKIPPED: LightCraft is not installed here");
    }
    p
}

const SPECKS: [(f32, f32); 3] = [(150.0, 100.0), (450.0, 80.0), (300.0, 330.0)];

/// A picture made for one test, removed also when the test fails.
struct TestFile(PathBuf);

impl TestFile {
    fn new(name: &str, img: &Rgb) -> TestFile {
        let file = format!("backscatter-test-{}-{name}.png", std::process::id());
        let path = std::env::temp_dir().join(file);
        std::fs::write(&path, img.to_png().unwrap()).unwrap();
        TestFile(path)
    }
}

impl Drop for TestFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A session with one photo of blue water with [`SPECKS`] in it.
fn water(cli: &Path, name: &str) -> (App, TestFile) {
    let img = Rgb::from_fn(600, 400, |x, y| {
        let add: f32 = SPECKS.iter().map(|&(sx, sy)| 120.0 * (1.0 - ((x as f32 - sx).hypot(y as f32 - sy) / 4.0).powi(2)).max(0.0)).sum();
        [30.0, 80.0, 100.0].map(|c| (c + add) as u8)
    });
    let file = TestFile::new(name, &img);
    let app = App::start(cli, &["--headless", file.0.to_str().unwrap()]).unwrap();
    (app, file)
}

fn spots(app: &mut App) -> Vec<Value> {
    app.command("develop.get", json!({})).unwrap()["spots"].as_array().unwrap().clone()
}

fn everywhere() -> Options {
    Options { protect: false, open_water: false, ..Options::default() }
}

#[test]
fn heals_every_speck_in_one_undo_step_and_keeps_earlier_spots() {
    let Some(cli) = cli() else { return };
    let (mut app, _file) = water(&cli, "heals");
    app.command("spot.add", json!({"mode": "heal", "points": [[0.9, 0.9]], "size": 0.01})).unwrap();
    let before = spots(&mut app);
    assert_eq!(remove_backscatter(&mut app, &cli, &everywhere(), &mut |_| ()).map(|d| d.healed), Ok(3));
    let after = spots(&mut app);
    assert_eq!((after.len(), &after[0]), (4, &before[0]));
    for (x, y) in SPECKS {
        let near = |s: &&Value| {
            (s["points"][0]["x"].as_f64().unwrap() * 600.0 - f64::from(x))
                .hypot(s["points"][0]["y"].as_f64().unwrap() * 400.0 - f64::from(y))
                < 2.0
        };
        assert_eq!(after[1..].iter().filter(near).count(), 1, "speck at {x},{y}: {after:?}");
    }
    app.command("edit.undo", json!({})).unwrap();
    assert_eq!(spots(&mut app), before);
}

#[test]
fn finds_the_same_places_on_a_cropped_and_flipped_photo() {
    let Some(cli) = cli() else { return };
    let (mut app, _file) = water(&cli, "crop");
    let crop = json!({"flip_h": true, "geometry": {"rect": {"x0": 0.5, "y0": 0.0, "x1": 1.0, "y1": 0.5}}});
    app.command("develop.merge", json!({"settings": {"crop": crop}})).unwrap();
    let cropped = app.command("develop.get", json!({})).unwrap()["crop"].clone();
    assert_eq!(remove_backscatter(&mut app, &cli, &everywhere(), &mut |_| ()).map(|d| d.healed), Ok(3));
    let at = |s: &Value| (s["points"][0]["x"].as_f64().unwrap() * 600.0, s["points"][0]["y"].as_f64().unwrap() * 400.0);
    assert!(spots(&mut app).iter().map(at).any(|(x, y)| (x - 150.0).hypot(y - 100.0) < 2.0));
    assert_eq!(app.command("develop.get", json!({})).unwrap()["crop"], cropped);
}

#[test]
fn a_photo_changed_meanwhile_is_left_alone() {
    let Some(cli) = cli() else { return };
    let (mut app, _file) = water(&cli, "changed");
    let mut other = false;
    // someone moves a slider between the search and the write
    let r = remove_backscatter_with(&mut app, &cli, &everywhere(), &mut |_| (), &mut |app| {
        other = app.command("develop.set", json!({"values": {"light.exposure": 1.0}})).is_ok();
    });
    assert!(other && r.is_err_and(|e| e.contains("edited meanwhile (light)")));
    assert!(spots(&mut app).is_empty());
}

#[test]
fn a_session_without_a_photo_says_so() {
    let Some(cli) = cli() else { return };
    let mut app = App::start(&cli, &["--headless"]).unwrap();
    let e = remove_backscatter(&mut app, &cli, &everywhere(), &mut |_| ()).unwrap_err();
    assert!(e.contains("open a photo"), "{e}");
}

#[test]
fn a_closed_lightcraft_says_how_to_open_it() {
    let Some(cli) = cli() else { return };
    let mut app = App::start(&cli, &["--connect", "127.0.0.1:1"]).unwrap();
    let e = remove_backscatter(&mut app, &cli, &everywhere(), &mut |_| ()).unwrap_err();
    assert!(e.contains("--control"), "{e}");
}

#[test]
fn water_without_an_animal_or_plants_is_cleaned_all_the_same() {
    let Some(cli) = cli() else { return };
    let (mut app, _file) = water(&cli, "no-animal");
    match remove_backscatter(&mut app, &cli, &Options::default(), &mut |_| ()) {
        Err(e) if e.contains("not installed") => eprintln!("SKIPPED: no AI model here"),
        r => {
            let done = r.unwrap();
            assert_eq!(done.kept_off, KeptOff::Nothing);
            assert!(done.healed >= 3 && spots(&mut app).len() == done.healed, "{done:?}");
        }
    }
}

#[test]
fn another_photo_opened_meanwhile_is_left_alone() {
    let Some(cli) = cli() else { return };
    let (mut app, _file) = water(&cli, "first");
    let second = TestFile::new("second", &Rgb::from_fn(300, 200, |_, _| [20, 60, 90]));
    let import = json!({"paths": [second.0.to_str().unwrap()]});
    app.command("library.import", import).unwrap();
    app.command("library.select", json!({"ids": [1]})).unwrap();
    let r = remove_backscatter_with(&mut app, &cli, &everywhere(), &mut |_| (), &mut |app| {
        app.command("library.select", json!({"ids": [2]})).unwrap();
    });
    assert!(r.as_ref().is_err_and(|e| e.contains("another photo")), "{r:?}");
    assert!(spots(&mut app).is_empty());
}

#[test]
fn a_small_photo_is_enlarged_so_that_its_tiny_specks_are_found() {
    let Some(cli) = cli() else { return };
    let img = Rgb::from_fn(600, 400, |x, y| {
        let speck = (x, y) == (200, 200) || (x, y) == (400, 100);
        if speck { [150, 200, 220] } else { [30, 80, 100] }
    });
    let file = TestFile::new("tiny", &img);
    let mut app = App::start(&cli, &["--headless", file.0.to_str().unwrap()]).unwrap();
    assert_eq!(remove_backscatter(&mut app, &cli, &everywhere(), &mut |_| ()).map(|d| d.healed), Ok(2));
    let size = spots(&mut app)[0]["size"].as_f64().unwrap() * 600.0;
    assert!(size < 2.5, "a heal of {size} px for a speck of one pixel");
}

#[test]
fn only_the_photo_that_was_asked_for_is_healed() {
    let Some(cli) = cli() else { return };
    let (mut app, file) = water(&cli, "asked");
    let other = TestFile::new("not-open", &Rgb::from_fn(30, 20, |_, _| [20, 60, 90]));
    let asked = |f: &TestFile| Options { photo: Some(f.0.clone()), ..everywhere() };
    let e = remove_backscatter(&mut app, &cli, &asked(&other), &mut |_| ()).unwrap_err();
    assert!(e.contains("isn't the photo that is open"), "{e}");
    assert!(spots(&mut app).is_empty());
    assert_eq!(remove_backscatter(&mut app, &cli, &asked(&file), &mut |_| ()).map(|d| d.healed), Ok(3));
}
