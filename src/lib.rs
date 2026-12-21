//! Query Microsoft's Pragmatic Rust Guidelines from the command line.
//!
//! The crate embeds Microsoft's combined guidelines file in the binary and
//! parses it into section and guideline records. Commands read the embedded
//! corpus without network access or external files.

mod agents;
pub mod cli;
pub mod corpus;
pub mod error;
pub mod output;
pub mod route;
pub mod runner;
pub mod search;
