//! CLI command modules

pub mod ask;
pub mod check;
pub mod drop_table;
pub mod embed;
pub mod import;
pub mod llm;
pub mod profile;
pub mod project;
pub mod relation;
pub mod report;
pub mod semantic;
pub mod tui_cmd;

pub(crate) use ask::*;
pub(crate) use check::*;
pub(crate) use drop_table::*;
pub(crate) use embed::*;
pub(crate) use import::*;
pub(crate) use profile::*;
pub(crate) use project::*;
pub(crate) use relation::*;
pub(crate) use report::*;
pub(crate) use semantic::*;
pub(crate) use tui_cmd::*;
