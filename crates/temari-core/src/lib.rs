//! Shared file organization logic for Temari.
//!
//! Terms follow `GLOSSARY.md`; decisions are recorded in `docs/adr/`.

pub mod automatic;
pub mod catalog;
pub mod classify;
pub mod content;
pub mod drift;
pub mod held_list;
pub mod identity;
pub mod jev;
pub mod plan;
pub mod questions;
pub mod run;
pub mod shell;
pub mod split;
pub mod store;
pub mod structure;
pub mod workspace;

mod rename;
mod time;
