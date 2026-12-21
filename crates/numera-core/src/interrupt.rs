//! Stopping running code from another thread: the Stop button, Ctrl+C at the prompt, a
//! time limit.
//!
//! Each [`Interpreter`](crate::Interpreter) has a flag ([`Interpreter::interrupt_flag`](crate::Interpreter::interrupt_flag))
//! that any thread may set. The interpreter looks at it on entering every block (so at every
//! loop iteration) and at every function call, and long builtins (ODE solvers, optimisers,
//! simulations) look at it once per step through [`check`]. The run then ends with the
//! error [`error`], "Interrupted", and the workspace keeps what was assigned before; `try`
//! does not catch it.

use crate::error::{Error, Result};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// The identifier of the error an interrupted run ends with.
pub const IDENTIFIER: &str = "Numera:interrupted";

thread_local! {
    /// The flag of the interpreter running on this thread, for code that has no
    /// interpreter at hand (the simulator's step loop).
    static CURRENT: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

/// The error an interrupted run ends with.
pub fn error() -> Error {
    let mut e = Error::msg("Interrupted").hint("the workspace keeps the values assigned before the stop");
    e.info.identifier = Some(IDENTIFIER.into());
    e
}

/// True if `e` is the error of an interrupted run.
pub fn is_interrupt(e: &Error) -> bool {
    e.info.identifier.as_deref() == Some(IDENTIFIER)
}

/// Has the code running on this thread been asked to stop?
pub fn requested() -> bool {
    CURRENT.with(|c| c.borrow().as_ref().is_some_and(|f| f.load(Ordering::Relaxed)))
}

/// `Err(Interrupted)` if the code running on this thread has been asked to stop. Long loops
/// in builtins call this once per step.
pub fn check() -> Result<()> {
    if requested() {
        Err(error())
    } else {
        Ok(())
    }
}

/// While alive, [`check`] on this thread reads `flag`; dropping it restores the one before.
pub(crate) struct Installed(Option<Arc<AtomicBool>>);

pub(crate) fn install(flag: &Arc<AtomicBool>) -> Installed {
    Installed(CURRENT.with(|c| c.borrow_mut().replace(flag.clone())))
}

impl Drop for Installed {
    fn drop(&mut self) {
        let prev = self.0.take();
        CURRENT.with(|c| *c.borrow_mut() = prev);
    }
}
