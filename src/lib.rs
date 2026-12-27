//! `sdcheck` checks the JSON-LD structured data on one HTML page.

mod entities;
pub mod json;
mod page;

pub use page::{scan, Meta, Page, Script};
