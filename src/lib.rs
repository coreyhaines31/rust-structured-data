//! `sdcheck` checks the JSON-LD structured data on one HTML page.

mod check;
mod entities;
pub mod json;
mod page;

pub use check::{check_block, Block, Entity, Finding, Level};
pub use page::{scan, Meta, Page, Script};
