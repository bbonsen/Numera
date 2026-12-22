//! # numera-sym
//!
//! Numera's computer algebra system, in pure Rust with no dependencies.
//!
//! * [`Expr`]: a hash-consed expression DAG (numbers as exact rationals, symbols, constants,
//!   `+`, `*`, `^`, elementary functions) kept in a canonical, automatically simplified form.
//! * Algebra: [`expand`], [`simplify`], [`cancel`], [`factor`], [`collect`], [`subs`].
//! * Calculus: [`diff`], [`integrate`], [`taylor`].
//! * Solving: [`solve()`] (linear, polynomial up to degree 4 in radicals, numeric roots beyond)
//!   and [`solve_linear_system`].
//! * Matrices: [`SymMatrix`] with `jacobian`, `det`, `inv`.
//! * Limits by asymptotic series: [`limit()`] (one-sided, at infinity).
//! * Transforms: [`laplace`], [`ilaplace`], [`ztrans`], [`iztrans`], [`partfrac`].
//! * Differential equations: [`dsolve`].
//! * Assumptions on symbols ([`assume`]), used by [`simplify`] and [`solve()`].
//!
//! ```
//! use numera_sym::{Expr, diff, factor};
//! let x = Expr::sym("x");
//! let f = x.powi(3) - &x * Expr::int(4);
//! assert_eq!(diff(&f, &x).to_string(), "3*x^2 - 4");
//! assert_eq!(factor(&f).to_string(), "x*(x - 2)*(x + 2)");
//! ```

pub mod algebra;
pub mod assume;
pub mod bigfloat;
pub mod bigint;
pub mod calculus;
pub mod check;
pub mod conditions;
pub mod eval;
pub mod expr;
pub mod gbasis;
mod hensel;
mod integrate;
pub mod limit;
pub mod matrix;
pub mod mpoly;
pub mod num;
pub mod ode;
pub mod pde;
pub mod poly;
pub mod print;
pub mod rewrite;
pub mod risch;
pub mod solve;
pub mod special;
pub mod sum;
pub mod transform;
mod zassenhaus;

pub use algebra::{cancel, coeffs, collect, expand, expand_poly, numden, simplify, subs, subs_many};
pub use calculus::{diff, integrate, taylor};
pub use eval::{eval_complex, vpa, Complex};
pub use expr::{Cmp, Const, Expr, Func, Node};
pub use limit::{limit, Dir};
pub use matrix::SymMatrix;
pub use num::Num;
pub use ode::{dsolve, OdeSolution};
pub use poly::factor;
pub use solve::{solve, solve_linear_system};
pub use transform::{ilaplace, iztrans, laplace, partfrac, ztrans};
