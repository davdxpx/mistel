//! Structured terminal and JSON output engine for `mistel-cli`.

pub mod model;
pub mod render;

pub use model::{Block, Cell, ColorMode, Column, OutputContext, OutputFormat, Terminal, Tone};
pub use render::{paint, print_blocks, print_error, print_json_value};
