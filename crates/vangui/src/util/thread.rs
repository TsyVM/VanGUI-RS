//! Worker pool with results delivered on the UI thread (port of
//! `src/util/vg_thread.vg` and `include/vangui/util/vg_thread.h`, the 1.x
//! vangui_thread module as an object instead of process-wide state).
//!
//! ```
//! # use vangui::Context;
//! # use vangui::util::thread::ThreadPool;
//! let mut ctx = Context::new();
//! let pool = ThreadPool::new(2, Some(ctx.thread_queue()));
//! pool.async_with(|| 6 * 7, |ctx: &mut Context, v: i32| ctx.debug_log(format!("{v}")));
//! let job = pool.async_future(|| 2 + 2);
//! assert_eq!(job.wait(), Ok(4));
//! pool.shutdown();
//! assert_eq!(ctx.thread_drain(), 1);
//! ```
//!
//! Completion callbacks go through a context's task queue, which
//! `new_frame()` drains, so they get the `&mut Context`. Work that panics
//! never takes the process down: fire-and-forget jobs swallow the panic,
//! futures report it as an error.

use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use crate::core::context::Context;
use crate::util::signals::TaskQueue;

type Job = Box<dyn FnOnce() + Send>;

struct PoolInner {
    jobs: Mutex<(VecDeque<Job>, bool)>,
    wake: Condvar,
    /// Queued + running.
    active: AtomicI32,
}

impl PoolInner {
    fn run(&self) {
        loop {
            let job = {
                let mut g = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if let Some(j) = g.0.pop_front() { break j; }
                    if g.1 { return; } // stopping and nothing left
                    g = self.wake.wait(g).unwrap_or_else(|e| e.into_inner());
                }
            };
            // A job that panics must not end the thread or leave the count wrong.
            let _ = catch_unwind(AssertUnwindSafe(job));
            self.active.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

/// Why a future has no value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobError {
    /// The pool refused the job (shut down, or too many pending).
    NotAccepted,
    /// The work panicked.
    Panicked,
}

struct FutureSlot<T> {
    value: Mutex<Option<Result<T, JobError>>>,
    ready: Condvar,
}

/// Non-blocking future (`VgFuture`): poll `ready()` from the UI thread, then `get()`.
pub struct Future<T> {
    slot: Option<Arc<FutureSlot<T>>>,
    pool: Option<Arc<PoolInner>>,
    queue: Option<TaskQueue>,
}

impl<T> Clone for Future<T> {
    fn clone(&self) -> Self { Future { slot: self.slot.clone(), pool: self.pool.clone(), queue: self.queue.clone() } }
}

impl<T> Default for Future<T> {
    fn default() -> Self { Future { slot: None, pool: None, queue: None } }
}

impl<T: Send + 'static> Future<T> {
    /// True when the worker has produced a result or failed. Never blocks.
    pub fn ready(&self) -> bool {
        self.slot.as_ref().is_some_and(|s| s.value.lock().unwrap_or_else(|e| e.into_inner()).is_some())
    }
    pub fn valid(&self) -> bool { self.slot.is_some() }
    /// The result (a clone; blocks if called before ready()).
    pub fn get(&self) -> Result<T, JobError>
    where
        T: Clone,
    {
        self.wait()
    }
    /// Blocks until the result is there and returns a clone of it.
    pub fn wait(&self) -> Result<T, JobError>
    where
        T: Clone,
    {
        let Some(s) = self.slot.as_ref() else { return Err(JobError::NotAccepted) };
        let mut g = s.value.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(v) = g.as_ref() { return v.clone(); }
            g = s.ready.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }
    /// Runs `on_complete` on the UI thread once the work has finished (not
    /// when it failed).
    pub fn then(&self, on_complete: impl FnOnce(&mut Context, T) + Send + 'static)
    where
        T: Clone,
    {
        let (Some(pool), Some(slot), Some(queue)) = (self.pool.clone(), self.slot.clone(), self.queue.clone()) else { return };
        let f = Future { slot: Some(slot), pool: None, queue: None };
        let _ = push_job(&pool, Box::new(move || {
            // On a worker: waiting here is fine.
            if let Ok(v) = f.wait() { queue.post(Box::new(move |ctx: &mut Context| on_complete(ctx, v))); }
        }));
    }
}

fn push_job(inner: &Arc<PoolInner>, job: Job) -> bool {
    {
        let mut g = inner.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if g.1 || g.0.len() >= ThreadPool::MAX_PENDING { return false; }
        g.0.push_back(job);
        inner.active.fetch_add(1, Ordering::AcqRel);
    }
    inner.wake.notify_one();
    true
}

/// A worker pool (`VgThreadPool`): belongs to whoever creates it and joins its
/// workers when dropped.
pub struct ThreadPool {
    inner: Arc<PoolInner>,
    workers: Mutex<Vec<JoinHandle<()>>>,
    main_queue: Option<TaskQueue>,
}

impl ThreadPool {
    /// Pending jobs are capped at this.
    pub const MAX_PENDING: usize = 65536;

    /// `threads == 0`: one per hardware thread (at least 2, at most 64).
    /// Completions go to `main_queue` (usually `ctx.thread_queue()`).
    pub fn new(threads: u32, main_queue: Option<TaskQueue>) -> ThreadPool {
        let hw = std::thread::available_parallelism().map_or(2, |n| n.get() as u32);
        let threads = if threads == 0 { hw.max(2) } else { threads }.clamp(1, 64);
        let inner = Arc::new(PoolInner { jobs: Mutex::new((VecDeque::new(), false)), wake: Condvar::new(), active: AtomicI32::new(0) });
        let mut workers = Vec::with_capacity(threads as usize);
        for i in 0..threads {
            let w = inner.clone();
            // The system may refuse more threads: run with the ones we got.
            match std::thread::Builder::new().name(format!("vangui-worker-{i}")).spawn(move || w.run()) {
                Ok(h) => workers.push(h),
                Err(_) => break,
            }
        }
        ThreadPool { inner, workers: Mutex::new(workers), main_queue }
    }

    /// Fire-and-forget work on a worker thread. False (and nothing runs) when
    /// the pool is shut down or MAX_PENDING jobs are already waiting.
    pub fn async_run(&self, work: impl FnOnce() + Send + 'static) -> bool {
        if self.workers.lock().unwrap_or_else(|e| e.into_inner()).is_empty() { return false; }
        push_job(&self.inner, Box::new(work))
    }

    /// Work, then a notification on the UI thread.
    pub fn async_then(&self, work: impl FnOnce() + Send + 'static, on_complete: impl FnOnce(&mut Context) + Send + 'static) -> bool {
        let q = self.main_queue.clone();
        self.async_run(move || {
            work();
            if let Some(q) = q { q.post(Box::new(on_complete)); }
        })
    }

    /// Work producing a T, delivered to `on_complete` on the UI thread (not
    /// called when the work panicked).
    pub fn async_with<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static,
                                         on_complete: impl FnOnce(&mut Context, T) + Send + 'static) -> bool {
        let q = self.main_queue.clone();
        self.async_run(move || {
            let result = work();
            if let Some(q) = q { q.post(Box::new(move |ctx: &mut Context| on_complete(ctx, result))); }
        })
    }

    /// Work whose result is polled through a [`Future`].
    pub fn async_future<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static) -> Future<T> {
        let slot = Arc::new(FutureSlot { value: Mutex::new(None), ready: Condvar::new() });
        let s2 = slot.clone();
        let queued = self.async_run(move || {
            let r = catch_unwind(AssertUnwindSafe(work)).map_err(|_| JobError::Panicked);
            *s2.value.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
            s2.ready.notify_all();
        });
        if !queued {
            *slot.value.lock().unwrap_or_else(|e| e.into_inner()) = Some(Err(JobError::NotAccepted));
        }
        Future { slot: Some(slot), pool: Some(self.inner.clone()), queue: self.main_queue.clone() }
    }

    /// Post to the UI thread through this pool's completion queue (any thread).
    pub fn post_to_main(&self, f: impl FnOnce(&mut Context) + Send + 'static) {
        if let Some(q) = &self.main_queue { q.post(Box::new(f)); }
    }

    /// Stops accepting work, finishes what is queued and joins. Idempotent.
    pub fn shutdown(&self) {
        {
            let mut g = self.inner.jobs.lock().unwrap_or_else(|e| e.into_inner());
            if g.1 { return; }
            g.1 = true;
        }
        self.inner.wake.notify_all();
        let workers = core::mem::take(&mut *self.workers.lock().unwrap_or_else(|e| e.into_inner()));
        let me = std::thread::current().id();
        for t in workers {
            if t.thread().id() == me { continue; } // shutdown() from inside a job: detach
            let _ = t.join();
        }
    }

    pub fn running(&self) -> bool {
        !self.inner.jobs.lock().unwrap_or_else(|e| e.into_inner()).1 && !self.workers.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    }
    /// Worker threads.
    pub fn size(&self) -> i32 { self.workers.lock().unwrap_or_else(|e| e.into_inner()).len() as i32 }
    /// Jobs waiting or running.
    pub fn pending(&self) -> i32 { self.inner.active.load(Ordering::Acquire).max(0) }
}

impl Drop for ThreadPool {
    fn drop(&mut self) { self.shutdown(); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_runs_work_and_delivers() {
        let mut ctx = Context::new();
        let pool = ThreadPool::new(3, Some(ctx.thread_queue()));
        assert_eq!(pool.size(), 3);
        for i in 0..10 { assert!(pool.async_with(move || i * 2, |c: &mut Context, v: i32| c.debug_log(format!("{v}")))); }
        let f = pool.async_future(|| 21 * 2);
        assert_eq!(f.wait(), Ok(42));
        let bad = pool.async_future(|| -> i32 { panic!("boom") });
        assert_eq!(bad.wait(), Err(JobError::Panicked));
        f.then(|c: &mut Context, v: i32| c.debug_log(format!("then {v}")));
        pool.shutdown();
        assert!(!pool.running());
        assert!(!pool.async_run(|| {}));
        assert_eq!(ctx.thread_drain(), 11);
        assert_eq!(pool.async_future(|| 1).wait(), Err(JobError::NotAccepted));
    }
}
