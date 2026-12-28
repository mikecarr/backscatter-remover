//! The command line.

use std::path::PathBuf;

/// What to do, as asked on the command line.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// 0..100: higher finds fainter specks.
    pub sensitivity: f32,
    /// Keep off the animals and divers (found with LightCraft's AI model).
    pub protect: bool,
    /// Find the open water, clean it harder and smooth its haze.
    pub open_water: bool,
    /// Only go ahead when this file is the photo that is open.
    pub photo: Option<PathBuf>,
    /// The port LightCraft was opened with (`--control`).
    pub port: u16,
}

impl Default for Options {
    fn default() -> Self {
        Options { sensitivity: 50.0, protect: true, open_water: true, photo: None, port: 7980 }
    }
}

pub const HELP: &str = "\
Removes backscatter from the photo that is open in LightCraft. (Unofficial add-on.)

USAGE: backscatter [OPTIONS]

  --sensitivity N   0 to 100: higher also finds fainter specks (default 50)
  --no-subject      don't protect an animal, diver or plants: heal specks everywhere
  --specks-only     only heal specks: no smoothing of the haze in open water
  --photo FILE      only go ahead when this file is the photo that is open
  --port N          the port LightCraft was opened with (default 7980)
  --help            this text

Open LightCraft so that it listens, then open a photo and run `backscatter`:
  open -a LightCraft --args --control 7980

Not happy with the result? Undo in LightCraft takes everything away in one step.";

/// `None` asks for the help text.
pub fn parse(args: &[String]) -> Result<Option<Options>, String> {
    let mut o = Options::default();
    let mut args = args.iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--help" | "-h" => return Ok(None),
            "--no-subject" => o.protect = false,
            "--specks-only" => o.open_water = false,
            "--sensitivity" => {
                let v = args.next().and_then(|v| v.parse().ok()).filter(|v| (0.0..=100.0).contains(v));
                o.sensitivity = v.ok_or("--sensitivity takes a number from 0 to 100")?;
            }
            "--photo" => o.photo = Some(args.next().ok_or("--photo takes a file")?.into()),
            "--port" => {
                let v = args.next().and_then(|v| v.parse().ok()).filter(|v| *v > 0);
                o.port = v.ok_or("--port takes a number from 1 to 65535")?;
            }
            other => return Err(format!("unknown option `{other}` (see --help)")),
        }
    }
    Ok(Some(o))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> Result<Option<Options>, String> {
        parse(&s.split_whitespace().map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn options_and_their_defaults() {
        assert_eq!(p(""), Ok(Some(Options::default())));
        assert_eq!(
            p("--sensitivity 70 --no-subject --specks-only --photo /a/b.tif --port 18000"),
            Ok(Some(Options { sensitivity: 70.0, protect: false, open_water: false, photo: Some("/a/b.tif".into()), port: 18000 }))
        );
        assert_eq!(p("--help"), Ok(None));
    }

    #[test]
    fn mistakes_are_refused() {
        for bad in [
            "--sensitivity",
            "--sensitivity 101",
            "--sensitivity -1",
            "--sensitivity NaN",
            "--sensitivity x",
            "--photo",
            "--port 0",
            "--port 99999",
            "--sensitivty 5",
            "photo.jpg",
        ] {
            assert!(p(bad).is_err(), "{bad}");
        }
    }
}
