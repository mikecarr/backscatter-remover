//! `backscatter`: heals the backscatter in the photo that is open in LightCraft.
#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::todo, clippy::unreachable)]

use std::process::ExitCode;

use backscatter::app::{App, find_cli};
use backscatter::args::{HELP, parse};
use backscatter::run::remove_backscatter;

fn main() -> ExitCode {
    match run() {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("backscatter: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<String, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(options) = parse(&args)? else {
        return Ok(HELP.into());
    };
    let cli = find_cli()?;
    let mut app = App::start(&cli, &["--connect", &format!("127.0.0.1:{}", options.port)])?;
    Ok(remove_backscatter(&mut app, &cli, &options, &mut |m| eprintln!("{m}"))?.message())
}
