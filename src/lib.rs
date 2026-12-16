//! Renders rustdoc JSON into markdown API reference pages.
//!
//! The binary (`main.rs`) reads a [`config::Config`], documents each crate it names with the
//! pinned nightly rustdoc, and renders one page for each [`config::Page`] with
//! [`render::render_page`]. The rendering is in this library so that `tests/` can exercise it
//! against hand-built [`rustdoc_types`] crates without a toolchain.

// unhandled rustdoc shapes and mistakes in the config panic on purpose, so that they stop the
// generation instead of producing a broken page
#![expect(
    clippy::must_use_candidate,
    clippy::missing_panics_doc,
    clippy::implicit_hasher,
    reason = "panics on unhandled rustdoc shapes and bad config are the intended failure mode"
)]

pub mod config;
pub mod docs_md;
pub mod render;
pub mod sig;
pub mod symbols;

/// Nightly toolchain whose rustdoc JSON format matches the exact-pinned `rustdoc-types` in
/// Cargo.toml ([`rustdoc_types::FORMAT_VERSION`]). Bump the two together.
pub const NIGHTLY: &str = "nightly-2026-08-31";
