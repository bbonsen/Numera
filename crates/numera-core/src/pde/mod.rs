//! 2-D partial differential equations by finite elements (roadmap phase 8).
//!
//! The language interface follows MATLAB's PDE Toolbox: `model = createpde()`,
//! `geometryFromEdges(model, decsg(gd, sf, ns))`, `generateMesh(model, "Hmax", h)`,
//! `applyBoundaryCondition`, `specifyCoefficients`, `setInitialConditions`, then
//! `solvepde(model)` (static), `solvepde(model, tlist)` (transient) or
//! `solvepdeeig(model, [lo hi])`, and `pdeplot`, `pdemesh`, `pdegplot`,
//! `interpolateSolution`. The legacy functions `initmesh`, `refinemesh` and `assema` work on
//! `[p, e, t]` matrices.
//!
//! - [`geom`]: shapes, `decsg` set formulas, the decomposed geometry.
//! - [`mesh`]: Delaunay mesh generation with Ruppert refinement, uniform refinement,
//!   quadratic elements.
//! - [`fem`]: assembly, boundary conditions, static/transient solvers, interpolation.

pub mod fem;
pub mod fem3;
pub mod geom;
pub mod mesh;
pub mod mesh3;
mod overlay;
pub mod solid;
pub mod surface;
mod cmds;

/// Reducing a linear PDE model to a small state-space system (`pdeReduce`), for Rust callers such
/// as the simulator's `pde2d` block.
pub mod reduce {
    pub use super::cmds::reduce::{inline_model, picture, reduce_value, Inline, Input, Output, Reduced, Spec, MAX_STATES};
}

pub use cmds::{boundary_surface, geometry_surface, register, PdeModel, Surface3};
