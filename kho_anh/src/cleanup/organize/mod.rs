//! Sorting the library into dated folders: a plan computed from the index, applied through `czkawka_core`'s
//! journaled mover, with every index row following its file.

mod apply;
mod plan;

pub(crate) use plan::Planned;
