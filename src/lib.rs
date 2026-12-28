//! Unofficial LightCraft add-on that removes backscatter: the bright specks a strobe lights up on
//! particles in the water. It finds the specks on a render of the photo and adds ordinary heal spots.
#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::todo, clippy::unreachable)]

pub mod app;
pub mod args;
pub mod heal;
pub mod image;
pub mod run;
pub mod specks;
