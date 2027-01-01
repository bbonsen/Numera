//! `onCleanup`: a function run when an object goes away.
//!
//! `c = onCleanup(@() fclose(fid))` makes an object that holds the function. When the last
//! copy of the object goes, because the function that made it returns (normally or with an
//! error), the variable is cleared or it is given another value, the object's `Drop` puts
//! the function in a queue for this thread. The interpreter runs the queue at the next
//! safe point: after each statement and when a function's workspace is removed, so the
//! timing is MATLAB's. An error in a cleanup function is shown as a warning and the
//! program goes on. `cancel(c)` disarms the object.

use crate::error::Error;
use crate::handles::{object_of, object_val, Object};
use crate::interp::Interpreter;
use crate::value::{Function, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

thread_local! {
    /// Cleanup functions whose objects have gone, waiting to run.
    static QUEUE: RefCell<Vec<Rc<Function>>> = const { RefCell::new(Vec::new()) };
}

/// How many cleanup functions wait in the queues of all threads. The interpreter checks it
/// after every statement, and a relaxed load of a global is cheaper there than reaching a
/// thread-local (a call on macOS). A thread that sees another thread's count finds its own
/// queue empty and goes on.
static PENDING: AtomicUsize = AtomicUsize::new(0);

/// True when cleanup functions may be waiting to run.
#[inline]
pub(crate) fn pending() -> bool {
    PENDING.load(Ordering::Relaxed) != 0
}

/// Run every waiting cleanup function (and those their own objects queue).
pub(crate) fn run(it: &mut Interpreter) {
    loop {
        let tasks = QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()));
        PENDING.fetch_sub(tasks.len(), Ordering::Relaxed);
        if tasks.is_empty() {
            return;
        }
        for f in tasks {
            if let Err(e) = it.call_function(&f, vec![], 0) {
                it.print(&format!("Warning: the onCleanup function gave an error: {}\n", e.message));
            }
        }
    }
}

#[derive(Debug)]
struct CleanupObj {
    task: Rc<Function>,
    armed: Cell<bool>,
}

impl Drop for CleanupObj {
    fn drop(&mut self) {
        if self.armed.get() {
            let task = self.task.clone();
            // try_with: a thread that is ending has no queue left, and nothing to run it
            if QUEUE.try_with(|q| q.borrow_mut().push(task)).is_ok() {
                PENDING.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

impl Object for CleanupObj {
    fn class(&self) -> &'static str {
        "onCleanup"
    }
    fn display(&self, name: &str) -> String {
        let task = Value::Func(self.task.clone()).display("task");
        format!("{name} = \n  onCleanup with properties:\n\n    {}\n", task.trim_end().trim_start())
    }
    fn describe(&self) -> String {
        "1×1 onCleanup".into()
    }
    fn property(&self, name: &str) -> Option<Value> {
        (name == "task").then(|| Value::Func(self.task.clone()))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

pub(crate) fn register(it: &mut Interpreter) {
    it.register(
        "onCleanup",
        "c = onCleanup(f) — run the function f (with no arguments) when c goes away: when the function that made it returns\n  (also through an error), or when c is cleared or given another value. Keep c in a variable.\n  Example: fid = fopen(name); c = onCleanup(@() fclose(fid)); … the file is closed however the function ends.\n  cancel(c) disarms it; c.task is the function",
        |_, a, _| {
            let f = match a.as_slice() {
                [Value::Func(f)] => f.clone(),
                [other] => return Err(Error::msg(format!("onCleanup needs a function handle, got a {}", other.type_name())).hint("write onCleanup(@() disp(\"done\"))")),
                _ => return Err(Error::msg("onCleanup takes one function handle")),
            };
            Ok(vec![object_val(CleanupObj { task: f, armed: Cell::new(true) })])
        },
    );
    // cancel(c) disarms an onCleanup object; other arguments go to the symbolic cancel
    let old = it.builtin_fn("cancel");
    let help = it.builtin_help("cancel").unwrap_or("");
    it.register("cancel", help, move |it, a, nargout| {
        if let Some(o) = a.first().and_then(object_of) {
            if let Some(c) = o.0.as_any().downcast_ref::<CleanupObj>() {
                c.armed.set(false);
                return Ok(vec![]);
            }
        }
        match &old {
            Some(f) => f(it, a, nargout),
            None => Err(Error::msg("cancel needs an onCleanup object")),
        }
    });
}
