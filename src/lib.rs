//! Float: a floating dynamic notch for Windows desktops. See `BRIEF.md`.

pub mod access;
pub mod app;
mod art;
pub mod audio;
mod counter;
mod draw;
pub mod drop;
mod fps;
pub mod layout;
mod load;
pub mod media;
pub mod model;
pub mod motion;
mod path;
mod policy;
mod prefs;
mod render;
pub mod settings;
// Float only writes. Reading is for the layer.
#[allow(dead_code)]
#[path = "../layer/src/shared.rs"]
mod shared;
mod startup;
mod theme;
