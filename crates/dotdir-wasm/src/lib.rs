//! WebAssembly backends selected by capability, independent of package source.
//! A grammar never receives the worker's command surface.
#[cfg(feature = "worker")]
mod worker;
#[cfg(feature = "worker")]
pub use worker::*;

#[cfg(feature = "grammars")]
pub mod grammar;
