//! The napi host. During the rebuild it re-exports the legacy compiler; exports move to the
//! new pipeline one at a time (see DESIGN.md).

pub use solid_legacy::*;
