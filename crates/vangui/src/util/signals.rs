//! Signals, undo / redo and deferred tasks (port of `src/util/vg_signals.vg`
//! and `include/vangui/util/vg_signals.h`): the 1.x signals / undo / thread
//! modules as one small per-context utility layer.
//!
//! C++ → Rust: handlers, undo / redo callbacks and tasks receive the
//! `&mut Context` they run on (C++ reaches it through the current context).
//! Worker threads post through a [`TaskQueue`] handle taken on the UI thread:
//!
//! ```
//! # use vangui::Context;
//! let mut ctx = Context::new();
//! let queue = ctx.thread_queue();
//! std::thread::spawn(move || queue.post(Box::new(|ctx: &mut Context| ctx.debug_log("done".into()))))
//!     .join().unwrap();
//! assert_eq!(ctx.thread_drain(), 1);
//! ```

use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use crate::core::context::Context;

/// Signal handler id.
pub type SignalId = u64;
/// A signal handler: the context and the payload.
pub type SignalHandler = Rc<dyn Fn(&mut Context, &str)>;
/// An undo / redo callback.
pub type UndoFn = Box<dyn FnMut(&mut Context)>;
/// Work queued for the UI thread.
pub type TaskFn = Box<dyn FnOnce(&mut Context) + Send>;

/// Pending tasks are capped; beyond this, posting drops the task.
pub const THREAD_MAX_PENDING: usize = 65536;
/// Maximum nesting of `signal_emit` (a handler re-emitting its own signal).
const MAX_EMIT_DEPTH: i32 = 32;

#[derive(Default)]
pub(crate) struct SignalState {
    handlers: HashMap<String, Vec<(SignalId, SignalHandler)>>,
    next_id: u64,
    /// Guards handler -> emit -> handler recursion.
    emit_depth: i32,
}

struct UndoRecord {
    name: String,
    undo: Option<UndoFn>,
    redo: Option<UndoFn>,
}

pub(crate) struct UndoState {
    stack: Vec<UndoRecord>,
    /// Number of applied commands.
    index: usize,
    limit: usize,
}

impl Default for UndoState {
    fn default() -> Self { UndoState { stack: Vec::new(), index: 0, limit: 256 } }
}

/// A handle to a context's task queue (`VgTaskQueue`). Reference-counted and
/// locked: posting stays safe from any thread, even after the context is gone
/// (the task is then simply never run).
#[derive(Clone, Default)]
pub struct TaskQueue(Arc<Mutex<VecDeque<TaskFn>>>);

impl TaskQueue {
    /// A new, empty queue.
    pub fn new() -> TaskQueue { TaskQueue::default() }
    /// Queues work for the UI thread (dropped when THREAD_MAX_PENDING are waiting).
    pub fn post(&self, task: TaskFn) {
        let mut q = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if q.len() >= THREAD_MAX_PENDING { return; } // bounded: never grow without limit
        q.push_back(task);
    }
    /// Tasks waiting.
    pub fn pending(&self) -> i32 { self.0.lock().unwrap_or_else(|e| e.into_inner()).len() as i32 }
    fn take(&self, max_tasks: i32) -> VecDeque<TaskFn> {
        let mut q = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if max_tasks < 0 || max_tasks as usize >= q.len() { return core::mem::take(&mut *q); }
        q.drain(..max_tasks as usize).collect()
    }
}

/// Signals, undo and the task queue of one context.
#[derive(Default)]
pub(crate) struct UtilState {
    pub signals: SignalState,
    pub undo: UndoState,
    pub tasks: TaskQueue,
}

impl Context {
    fn util(&mut self) -> &mut UtilState { self.enh().modules.get::<UtilState>("util") }
    fn util_ref(&self) -> Option<&UtilState> { self.enhancements.as_deref()?.modules.try_get::<UtilState>("util") }

    // -- Signals --

    /// Connect to a named signal. Emitting copies the handler list first, so a
    /// handler may disconnect itself or connect others safely.
    pub fn signal_connect(&mut self, name: &str, handler: SignalHandler) -> SignalId {
        let st = &mut self.util().signals;
        st.next_id += 1;
        let id = st.next_id;
        st.handlers.entry(name.to_string()).or_default().push((id, handler));
        id
    }

    pub fn signal_disconnect(&mut self, name: &str, id: SignalId) {
        let st = &mut self.util().signals;
        let Some(list) = st.handlers.get_mut(name) else { return };
        if let Some(i) = list.iter().position(|(h, _)| *h == id) { list.remove(i); }
        if list.is_empty() { st.handlers.remove(name); }
    }

    /// Disconnects every handler of `name` (empty: of every signal).
    ///
    /// Uses `name = ""`; [`signal_disconnect_all_with`](Self::signal_disconnect_all_with) takes every argument.
    pub fn signal_disconnect_all(&mut self) { self.signal_disconnect_all_with("") }
    /// [`signal_disconnect_all`](Self::signal_disconnect_all) with every argument.
    ///
    /// Disconnects every handler of `name` (empty: of every signal).
    pub fn signal_disconnect_all_with(&mut self, name: &str) {
        let st = &mut self.util().signals;
        if name.is_empty() { st.handlers.clear(); } else { st.handlers.remove(name); }
    }

    /// Calls every handler of `name` with `payload`.
    ///
    /// Uses `payload = ""`; [`signal_emit_with`](Self::signal_emit_with) takes every argument.
    pub fn signal_emit(&mut self, name: &str) { self.signal_emit_with(name, "") }
    /// [`signal_emit`](Self::signal_emit) with every argument.
    ///
    /// Calls every handler of `name` with `payload`.
    pub fn signal_emit_with(&mut self, name: &str, payload: &str) {
        let st = &mut self.util().signals;
        let Some(list) = st.handlers.get(name) else { return };
        // Self-protection: a handler that re-emits its own signal would otherwise recurse forever.
        if st.emit_depth >= MAX_EMIT_DEPTH {
            self.debug_log(format!("signal_emit: recursion limit reached for '{name}'"));
            return;
        }
        // Copy first: handlers may connect/disconnect while we iterate.
        let snapshot: Vec<SignalHandler> = list.iter().map(|(_, h)| h.clone()).collect();
        st.emit_depth += 1;
        for h in snapshot { h(self, payload); }
        self.util().signals.emit_depth -= 1;
    }

    pub fn signal_handler_count(&self, name: &str) -> i32 {
        self.util_ref().and_then(|u| u.signals.handlers.get(name)).map_or(0, |l| l.len() as i32)
    }

    // -- Undo / redo --

    /// Push a reversible command (drops the redo branch). Callbacks must not push new commands.
    pub fn undo_push(&mut self, name: &str, undo: UndoFn, redo: UndoFn) {
        let u = &mut self.util().undo;
        if u.index < u.stack.len() { u.stack.truncate(u.index); } // drop the redo branch
        u.stack.push(UndoRecord { name: name.to_string(), undo: Some(undo), redo: Some(redo) });
        if u.stack.len() > u.limit {
            let drop = u.stack.len() - u.limit;
            u.stack.drain(..drop);
        }
        u.index = u.stack.len();
    }

    /// Reverts the last command; false when there is none.
    pub fn undo_step(&mut self) -> bool {
        let u = &mut self.util().undo;
        if u.index == 0 { return false; }
        u.index -= 1;
        let i = u.index;
        let mut f = u.stack[i].undo.take();
        if let Some(f) = f.as_mut() { f(self); }
        if let Some(rec) = self.util().undo.stack.get_mut(i) {
            if rec.undo.is_none() { rec.undo = f; }
        }
        true
    }

    /// Re-applies the next command; false when there is none.
    pub fn redo_step(&mut self) -> bool {
        let u = &mut self.util().undo;
        if u.index >= u.stack.len() { return false; }
        let i = u.index;
        u.index += 1;
        let mut f = u.stack[i].redo.take();
        if let Some(f) = f.as_mut() { f(self); }
        if let Some(rec) = self.util().undo.stack.get_mut(i) {
            if rec.redo.is_none() { rec.redo = f; }
        }
        true
    }

    pub fn undo_available(&self) -> bool { self.util_ref().is_some_and(|u| u.undo.index > 0) }
    pub fn redo_available(&self) -> bool { self.util_ref().is_some_and(|u| u.undo.index < u.undo.stack.len()) }

    pub fn undo_clear(&mut self) {
        let u = &mut self.util().undo;
        u.stack.clear();
        u.index = 0;
    }

    pub fn undo_depth(&self) -> i32 { self.util_ref().map_or(0, |u| u.undo.index as i32) }
    pub fn redo_depth(&self) -> i32 { self.util_ref().map_or(0, |u| (u.undo.stack.len() - u.undo.index) as i32) }

    /// Name of the command that undo_step() would revert ("" when empty).
    pub fn undo_next_name(&mut self) -> String {
        let u = &self.util().undo;
        if u.index > 0 { u.stack[u.index - 1].name.clone() } else { String::new() }
    }

    // -- Deferred tasks --

    /// A handle worker threads post through.
    pub fn thread_queue(&mut self) -> TaskQueue { self.util().tasks.clone() }

    /// Posts to this context's queue.
    pub fn thread_post(&mut self, task: TaskFn) { self.util().tasks.post(task); }

    /// Runs queued tasks on the calling thread (`max_tasks < 0`: all). Returns how many ran.
    ///
    /// Uses `max_tasks = -1`; [`thread_drain_with`](Self::thread_drain_with) takes every argument.
    pub fn thread_drain(&mut self) -> i32 { self.thread_drain_with(-1) }
    /// [`thread_drain`](Self::thread_drain) with every argument.
    ///
    /// Runs queued tasks on the calling thread (`max_tasks < 0`: all). Returns how many ran.
    pub fn thread_drain_with(&mut self, max_tasks: i32) -> i32 {
        let batch = self.util().tasks.take(max_tasks);
        let n = batch.len() as i32;
        for f in batch { f(self); }
        n
    }

    pub fn thread_pending(&self) -> i32 { self.util_ref().map_or(0, |u| u.tasks.pending()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn signals_and_undo() {
        let mut ctx = Context::new();
        let hits = Rc::new(Cell::new(0));
        let h = hits.clone();
        let id = ctx.signal_connect("save", Rc::new(move |_c: &mut Context, p: &str| {
            assert_eq!(p, "doc");
            h.set(h.get() + 1);
        }));
        // A handler that re-emits stops at the depth limit.
        ctx.signal_connect("loop", Rc::new(|c: &mut Context, _p: &str| c.signal_emit("loop")));
        ctx.signal_emit_with("save", "doc");
        ctx.signal_emit("loop");
        assert_eq!(hits.get(), 1);
        assert_eq!(ctx.signal_handler_count("save"), 1);
        ctx.signal_disconnect("save", id);
        assert_eq!(ctx.signal_handler_count("save"), 0);

        let v = Rc::new(Cell::new(0));
        let (a, b) = (v.clone(), v.clone());
        v.set(1);
        ctx.undo_push("set 1", Box::new(move |_| a.set(0)), Box::new(move |_| b.set(1)));
        assert_eq!(ctx.undo_next_name(), "set 1");
        assert!(ctx.undo_step());
        assert_eq!(v.get(), 0);
        assert!(ctx.redo_available());
        assert!(ctx.redo_step());
        assert_eq!(v.get(), 1);
        assert_eq!((ctx.undo_depth(), ctx.redo_depth()), (1, 0));
    }

    #[test]
    fn tasks_from_threads() {
        let mut ctx = Context::new();
        let q = ctx.thread_queue();
        let handles: Vec<_> = (0..4)
            .map(|i| {
                let q = q.clone();
                std::thread::spawn(move || q.post(Box::new(move |c: &mut Context| c.debug_log(format!("task {i}")))))
            })
            .collect();
        for h in handles { h.join().unwrap(); }
        assert_eq!(ctx.thread_pending(), 4);
        assert_eq!(ctx.thread_drain_with(2), 2);
        assert_eq!(ctx.thread_drain(), 2);
    }
}
