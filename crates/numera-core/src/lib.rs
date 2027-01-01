//! # numera-core
//!
//! The Numera language: an m-script-like matrix language with friendlier errors.
//!
//! ```
//! let mut it = numera_core::Interpreter::new();
//! let out = it.eval("A = [2 1; 1 3]; x = A \\ [3; 5]").unwrap();
//! assert!(out.contains("x ="));
//! ```

mod arity;
pub mod alloc;
pub mod ast;
pub mod builtins;
pub mod complex;
pub mod cow;
pub mod containers;
pub mod control;
pub mod data;
pub mod stats;
pub mod strings;
mod string_order;
pub mod time;
pub mod calendar;
pub mod units;
pub mod tz;
pub mod error;
mod everyday;
mod everyday_numeric;
mod everyday_data;
mod everyday_more;
mod everyday_text;
mod everyday_lang;
mod cleanup;
pub mod dict;
pub mod pattern;
pub mod delaunay3;
mod deltri;
mod scattered;
mod scattered3;
mod int64;
mod classes;
pub mod unparse;
pub mod fileio;
pub mod interp;
pub mod interrupt;
pub mod lexer;
pub mod locations;
pub mod linalg;
mod linalg_cmds;
mod linalg_more;
mod linalg_qz;
pub mod matrix;
mod fxhash;
pub mod nd;
pub mod numtype;
pub mod handles;
pub mod notebook;
pub mod numeric;
pub mod options;
pub mod packages;
pub mod optim;
pub mod parser;
pub mod pde;
pub mod plot;
pub mod search_path;
pub mod signal;
pub mod sparse;
mod plot_annot;
mod plot_patch;
mod plot_shapes;
pub mod plot_clicks;
mod plot_frames;
mod plot_cbar;
mod plot_cmds;
mod plot_handles;
pub mod imaging;
pub mod geo_cmds;
pub mod symbolic;
pub mod tex;
mod textfmt;
pub mod types;
pub mod value;
pub mod workspace;

pub use error::{Error, Result};
pub use interp::Interpreter;
pub use matrix::Matrix;
pub use value::Value;
