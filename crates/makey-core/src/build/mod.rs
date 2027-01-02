//! Idea to build: turns a short `makey.build.json` into a wiring plan, working
//! firmware, a printable case, an optional carrier PCB and a build guide, then
//! has real tools check each one. See `docs/build-flow.md`.
pub mod carrier;
pub mod case;
pub mod design;
pub mod firmware;
pub mod fit;
pub mod guide;
pub mod library;
pub mod make;
pub mod render;
pub mod software;
pub mod toolchain;
pub mod tools;

pub const BUILD_FILENAME: &str = "makey.build.json";
