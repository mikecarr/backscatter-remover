//! The whole job on the open photo.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::{Value, json};

use crate::app::App;
use crate::args::Options;
use crate::heal::{self, Outline};
use crate::image::{Plane, Rgb};

/// Long edge of the render the specks are looked for in: their usual sizes are a few pixels here. (A
/// smaller photo is enlarged to it.)
const SEARCH_EDGE: &str = "2000";
/// What the AI model looks for ("animal" alone misses an octopus).
const ANIMALS: &str = "animal, sea creature";
const DIVER: &str = "person";
/// What is never touched on a diver.
const DIVER_PARTS: [&str; 2] = ["face, hand, diving mask", "text, logo"];
/// Water with nothing behind it (plain "water" finds nothing in an underwater photo).
const OPEN_WATER: &str = "blue water background";
/// Protected when there is no animal, unless less than this part of the photo would be left to clean.
const PLANTS: &str = "coral, plant";
const LEAST_LEFT: f32 = 0.2;
/// The name of the mask that smooths the haze, and how strongly it does (0..100).
const HAZE_MASK: &str = "Open water (backscatter)";
const SMOOTHING: f64 = 80.0;

/// What a run did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Done {
    pub healed: usize,
    pub kept_off: KeptOff,
}

/// What a run left alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KeptOff {
    Animals,
    /// A diver's face, hands and lettering, and any animals; the rest of the diver was cleaned carefully.
    PartsOfDiver,
    Plants,
    Nothing,
}

impl Done {
    /// For the person who ran it.
    pub fn message(self) -> String {
        let how = match self.kept_off {
            KeptOff::Animals => "The animal was left alone.",
            KeptOff::PartsOfDiver => {
                "Only small specks were healed on the diver: the face, hands and lettering were left alone, and so were any animals."
            }
            KeptOff::Plants => "No animal was found, so the coral and plants were left alone.",
            KeptOff::Nothing => "Nothing was protected: the whole photo was cleaned.",
        };
        match self.healed {
            0 => format!("No backscatter found to heal. {how}"),
            n => format!("Healed {n} specks. {how} Undo in LightCraft takes everything away again in one step."),
        }
    }
}

/// What to keep off, and where that leaves to heal: the animals and the diver (whose suit is cleaned on its own);
/// without any, the coral and plants, unless they fill the photo.
fn keep_off(animals: Option<Plane>, diver: Option<Plane>, plants: Option<Plane>, w: usize, h: usize) -> (KeptOff, Plane) {
    match (animals, diver) {
        (Some(a), Some(d)) => return (KeptOff::PartsOfDiver, a.zip_map(&d, f32::min)),
        (None, Some(d)) => return (KeptOff::PartsOfDiver, d),
        (Some(a), None) => return (KeptOff::Animals, a),
        (None, None) => {}
    }
    let left = |p: &Plane| p.data.iter().sum::<f32>() / p.data.len().max(1) as f32;
    match plants.filter(|p| left(p) >= LEAST_LEFT) {
        Some(rest) => (KeptOff::Plants, rest),
        None => (KeptOff::Nothing, Plane::from_fn(w, h, |_, _| 1.0)),
    }
}

/// The settings the specks are looked for with: the photo's own, uncropped and unflipped, so that
/// positions are the spots' own coordinates.
pub fn search_settings(develop: &Value) -> Value {
    let mut s = develop.clone();
    if let Some(all) = s.as_object_mut() {
        let whole = json!({"angle": 0.0, "rect": {"x0": 0.0, "y0": 0.0, "x1": 1.0, "y1": 1.0}});
        all.insert("crop".into(), json!({"aspect": null, "flip_h": false, "flip_v": false, "geometry": whole}));
    }
    s
}

/// Adds the heals to the active photo as one undo step. `say` gets progress messages.
pub fn remove_backscatter(app: &mut App, cli: &Path, options: &Options, say: &mut dyn FnMut(&str)) -> Result<Done, String> {
    remove_backscatter_with(app, cli, options, say, &mut |_| ())
}

/// [`remove_backscatter`], with a hook that runs just before the photo is checked and written.
pub fn remove_backscatter_with(
    app: &mut App,
    cli: &Path,
    options: &Options,
    say: &mut dyn FnMut(&str),
    before_write: &mut dyn FnMut(&mut App),
) -> Result<Done, String> {
    let (id, photo) = active_photo(app)?;
    let develop = photo.get("develop").filter(|d| d.is_object()).ok_or("LightCraft didn't send the photo's settings")?;
    if photo.get("kind").and_then(Value::as_str) != Some("image") {
        return Err("this works on photos, not videos".into());
    }
    let file = photo.pointer("/source/path").and_then(Value::as_str).map(PathBuf::from).ok_or("this photo has no file to read")?;
    if !file.is_file() {
        return Err(format!("the photo's file isn't there: {}", file.display()));
    }

    if let Some(asked) = &options.photo {
        let same = asked.canonicalize().ok().zip(file.canonicalize().ok()).is_some_and(|(a, b)| a == b);
        if !same {
            let name = asked.file_name().unwrap_or_default().to_string_lossy();
            return Err(format!("{name} isn't the photo that is open in LightCraft: open it first, on its own"));
        }
    }

    let work = WorkDir::new()?;
    let (settings, render) = (work.0.join("settings.json"), work.0.join("photo.png"));
    say("Looking at the photo…");
    std::fs::write(&settings, search_settings(develop).to_string()).map_err(|e| e.to_string())?;
    tool(
        cli,
        &[
            "render".as_ref(),
            &file,
            "-o".as_ref(),
            &render,
            "--settings".as_ref(),
            &settings,
            "--size".as_ref(),
            SEARCH_EDGE.as_ref(),
            "--opt".as_ref(),
            "dontEnlarge=false".as_ref(),
        ],
    )?;
    let img = Rgb::from_png(&std::fs::read(&render).map_err(|e| e.to_string())?)?;

    let mut look_for = Vec::new();
    if options.protect {
        look_for.extend([ANIMALS, DIVER, PLANTS]);
        look_for.extend(DIVER_PARTS);
    }
    if options.open_water {
        look_for.push(OPEN_WATER);
    }
    if !look_for.is_empty() {
        say("Finding animals, divers, plants and the open water (about 40 seconds)…");
    }
    let found = outlines(cli, &render, &look_for)?;
    let seg = |what: &str| look_for.iter().zip(&found).find(|(k, _)| **k == what).and_then(|(_, seg)| seg.as_ref());
    let (w, h) = (img.width, img.height);
    let beside = |what: &str| seg(what).map(|s| Ok::<_, String>(Outline::from_json(s)?.outside(w, h))).transpose();
    let (kept_off, mut reef) = keep_off(beside(ANIMALS)?, beside(DIVER)?, beside(PLANTS)?, w, h);
    let water = seg(OPEN_WATER);
    let mut heals = Vec::new();
    if let Some(diver) = seg(DIVER) {
        // (first, so that the limit on heals never costs the diver theirs)
        let mut suit = Outline::from_json(diver)?.inside(w, h);
        for keep in [beside(ANIMALS)?, beside(DIVER_PARTS[0])?, beside(DIVER_PARTS[1])?].into_iter().flatten() {
            suit = suit.zip_map(&keep, f32::min);
        }
        heals = heal::find_on_diver(&img, &suit, options.sensitivity);
    }
    if let Some(seg) = water {
        // each heal stays on its own side of the line between water and reef
        let outline = Outline::from_json(seg)?;
        let open = outline.inside(w, h).zip_map(&reef, f32::min);
        reef = outline.outside(w, h).zip_map(&reef, f32::min);
        heals.extend(heal::find(&img, &open, options.sensitivity, true));
    }
    heals.extend(heal::find(&img, &reef, options.sensitivity, false));
    heals.truncate(heal::MAX_HEALS);
    if heals.is_empty() && water.is_none() {
        return Ok(Done { healed: 0, kept_off });
    }

    before_write(app);
    let (now, current) = active_photo(app)?;
    if now != id {
        return Err("another photo was opened meanwhile, so nothing was healed: open the photo and run it again".into());
    }
    let edited = changed(develop, current.get("develop").unwrap_or(&Value::Null));
    if !edited.is_empty() {
        return Err(format!("the photo was edited meanwhile ({}), so nothing was healed: run it again", edited.join(", ")));
    }
    let list = |k: &str| develop.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
    let mut spots = list("spots");
    spots.extend(heals.iter().map(|h| h.to_json()));
    let mut settings = json!({"spots": spots});
    if let (Some(seg), Some(all)) = (water, settings.as_object_mut()) {
        all.insert("masks".into(), with_haze_mask(&list("masks"), seg).into());
    }
    app.command("develop.merge", json!({"label": "Remove Backscatter", "settings": settings}))?;
    Ok(Done { healed: heals.len(), kept_off })
}

/// `masks` with one that smooths the haze in the open water (`seg`); it takes the place of an earlier run's.
fn with_haze_mask(masks: &[Value], seg: &Value) -> Vec<Value> {
    let id = |m: &Value| m.get("id").and_then(Value::as_u64).unwrap_or(0);
    let mut all: Vec<Value> = masks.iter().filter(|m| m.get("name").and_then(Value::as_str) != Some(HAZE_MASK)).cloned().collect();
    all.push(json!({
        "id": masks.iter().map(id).max().unwrap_or(0) + 1,
        "name": HAZE_MASK,
        // the outline was drawn on the photo as corrected, not as shot
        "on_photo": false,
        "adjust": {"noise": SMOOTHING, "texture": -SMOOTHING, "clarity": -SMOOTHING},
        "components": [{"op": "add", "invert": false, "shape": {"kind": "prompt", "text": OPEN_WATER, "seg": seg}}],
    }));
    all
}

/// The names of the settings groups that differ.
fn changed(before: &Value, now: &Value) -> Vec<String> {
    let names = |v: &Value| v.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();
    let mut all = [names(before), names(now)].concat();
    all.sort();
    all.dedup();
    all.retain(|k| before.get(k) != now.get(k));
    all
}

/// The id and details of the photo that is open.
fn active_photo(app: &mut App) -> Result<(u64, Value), String> {
    let state = app.command("library.state", json!({})).map_err(|e| {
        if e.contains("not reachable") || e.contains("refused") {
            "LightCraft isn't listening. Quit it, then open it with:\n  open -a LightCraft --args --control 7980".to_string()
        } else {
            e
        }
    })?;
    let id = state.pointer("/selection/active").and_then(Value::as_u64).ok_or("open a photo in LightCraft first")?;
    Ok((id, app.command("photo.inspect", json!({"id": id}))?))
}

/// What the AI model finds in `picture` for each of `look_for` (`None`: nothing), in a throwaway session.
fn outlines(cli: &Path, picture: &Path, look_for: &[&str]) -> Result<Vec<Option<Value>>, String> {
    if look_for.is_empty() {
        return Ok(Vec::new());
    }
    let asks: Vec<String> = look_for.iter().map(|t| json!({"kind": "prompt", "text": t, "name": t}).to_string()).collect();
    let mut args: Vec<&Path> = vec!["run".as_ref(), "--keep-going".as_ref(), "--import".as_ref(), picture];
    asks.iter().for_each(|a| args.extend([Path::new("mask.add"), Path::new(a)]));
    args.push("develop.get".as_ref());
    // (the exit status says a command failed, and finding nothing is one way to)
    let out =
        Command::new(cli).args(&args).stdin(Stdio::null()).output().map_err(|e| format!("{} can't be started: {e}", cli.display()))?;
    let replies: Vec<Value> = String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    let errors = replies.iter().filter_map(|r| r.get("error")?.as_str());
    if let Some(e) = errors.into_iter().find(|e| !e.contains("nothing matching")) {
        return Err(e.to_string());
    }
    let masks = replies.last().and_then(|r| r.pointer("/result/masks")?.as_array()).ok_or("LightCraft's AI model didn't answer")?;
    let of = |text: &&str| {
        masks.iter().find(|m| m.get("name").and_then(Value::as_str) == Some(text))?.pointer("/components/0/shape/seg").cloned()
    };
    Ok(look_for.iter().map(of).collect())
}

/// Runs `lightcraft-cli` and returns what it printed; its own error message when it fails.
fn tool(cli: &Path, args: &[&Path]) -> Result<String, String> {
    let out = Command::new(cli).args(args).stdin(Stdio::null()).output().map_err(|e| format!("{} can't be started: {e}", cli.display()))?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        return Ok(text);
    }
    let said = text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).find_map(|v| Some(v.get("error")?.as_str()?.to_string()));
    Err(said.unwrap_or_else(|| String::from_utf8_lossy(&out.stderr).trim().to_string()))
}

/// A folder for this run's files, private to the user and gone afterwards.
struct WorkDir(PathBuf);

impl WorkDir {
    fn new() -> Result<WorkDir, String> {
        use std::os::unix::fs::DirBuilderExt;
        // the clock alone can give two runs that start together the same name
        static RUNS: AtomicU32 = AtomicU32::new(0);
        let run = RUNS.fetch_add(1, Ordering::Relaxed);
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("lightcraft-backscatter-{}-{run}-{unique}", std::process::id()));
        // (fails when it exists, so what is removed later is always our own)
        std::fs::DirBuilder::new().mode(0o700).create(&dir).map_err(|e| format!("no temporary folder: {e}"))?;
        Ok(WorkDir(dir))
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_search_sees_the_whole_photo_with_its_other_edits() {
        let d = json!({"light": {"exposure": 0.5}, "spots": [{"size": 0.1}], "crop": {"aspect": "1:1", "flip_h": true, "flip_v": true,
            "geometry": {"angle": 3.0, "rect": {"x0": 0.2, "y0": 0.1, "x1": 0.7, "y1": 0.8}}}});
        let s = search_settings(&d);
        assert_eq!((&s["light"], &s["spots"]), (&d["light"], &d["spots"]));
        assert_eq!(
            s["crop"],
            json!({"aspect": null, "flip_h": false, "flip_v": false,
            "geometry": {"angle": 0.0, "rect": {"x0": 0.0, "y0": 0.0, "x1": 1.0, "y1": 1.0}}})
        );
    }

    #[test]
    fn the_haze_mask_joins_the_photos_masks_and_replaces_only_its_own() {
        let mine = json!({"id": 4, "name": "Sky", "adjust": {"exposure": 1.0}});
        let once = with_haze_mask(std::slice::from_ref(&mine), &json!({"side": 1, "data": "a"}));
        assert_eq!((once.len(), &once[0], &once[1]["id"]), (2, &mine, &json!(5)));
        assert_eq!(once[1]["components"][0]["shape"]["seg"]["data"], "a");
        assert!(once[1]["adjust"]["noise"].as_f64().unwrap() > 0.0 && once[1]["adjust"]["texture"].as_f64().unwrap() < 0.0);
        let twice = with_haze_mask(&once, &json!({"side": 1, "data": "b"}));
        assert_eq!((twice.len(), &twice[0]), (2, &mine));
        assert_eq!(twice[1]["components"][0]["shape"]["seg"]["data"], "b");
    }

    #[test]
    fn keeps_off_animals_first_then_plants_unless_they_fill_the_photo() {
        // the part of the photo that is left to heal
        let left = |part: f32| Some(Plane::from_fn(100, 10, |x, _| if (x as f32 + 0.5) < part * 100.0 { 1.0 } else { 0.0 }));
        let what = |a, d, p| {
            let (kept, rest) = keep_off(a, d, p, 100, 10);
            (kept, rest.data.iter().sum::<f32>() / 1000.0)
        };
        assert_eq!(what(left(0.7), None, left(0.5)), (KeptOff::Animals, 0.7));
        assert_eq!(what(left(0.1), None, None), (KeptOff::Animals, 0.1));
        assert_eq!(what(None, left(0.6), left(0.5)), (KeptOff::PartsOfDiver, 0.6));
        assert_eq!(what(left(0.4), left(0.6), None), (KeptOff::PartsOfDiver, 0.4));
        assert_eq!(what(None, None, left(0.5)), (KeptOff::Plants, 0.5));
        assert_eq!(what(None, None, left(0.1)), (KeptOff::Nothing, 1.0));
        assert_eq!(what(None, None, None), (KeptOff::Nothing, 1.0));
    }

    #[test]
    fn the_message_says_what_was_healed_and_kept_off() {
        let say = |healed, kept_off| Done { healed, kept_off }.message();
        assert!(say(12, KeptOff::Animals).contains("12 specks") && say(12, KeptOff::Animals).contains("animal"));
        assert!(say(12, KeptOff::PartsOfDiver).contains("face, hands"));
        assert!(say(12, KeptOff::Plants).contains("coral and plants"));
        assert!(say(12, KeptOff::Nothing).contains("whole photo"));
        assert!(say(0, KeptOff::Nothing).contains("No backscatter"));
    }
}
