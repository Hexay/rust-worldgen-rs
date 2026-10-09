//! The process-wide persistent worker pool behind [`super::Par`].

use std::any::Any;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::{Condvar, Mutex, OnceLock};
use std::thread;

/// The erased job: a data pointer plus a shim that knows the closure's type.
type Job = (usize, fn(usize, usize));

pub(super) struct Pool {
    pub(super) workers: usize,
    state: Mutex<State>,
    /// `State` holds one job, so concurrent callers (parallel tests) must take turns.
    caller: Mutex<()>,
    has_work: Condvar,
    done: Condvar,
}

#[derive(Default)]
struct State {
    job: Option<Job>,
    generation: u64,
    remaining: usize,
    panic: Option<Box<dyn Any + Send>>,
}

static POOL: OnceLock<&'static Pool> = OnceLock::new();

/// Workers are detached and park on `has_work` forever; there is nothing to join, and a parked
/// thread never keeps the process alive, so exiting the CLI cannot hang on the pool.
pub(super) fn pool() -> &'static Pool {
    POOL.get_or_init(|| {
        let workers = thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
        let leaked: &'static Pool = Box::leak(Box::new(Pool {
            workers,
            state: Mutex::new(State::default()),
            caller: Mutex::new(()),
            has_work: Condvar::new(),
            done: Condvar::new(),
        }));
        for index in 0..workers {
            thread::spawn(move || leaked.worker(index));
        }
        leaked
    })
}

impl Pool {
    /// Blocks until every worker has run `job` once. Not reentrant — a job must not call `run`.
    /// A job that panics is re-raised here, after the other workers have finished.
    pub(super) fn run(&self, job: &(dyn Fn(usize) + Sync)) {
        fn shim(data: usize, worker: usize) {
            let f = data as *const &(dyn Fn(usize) + Sync);
            // SAFETY: `data` is `run`'s `&job`, which outlives every call: `run` returns only once
            // `remaining == 0`, and `worker` catches a job's panic before counting down. The job is `Sync`.
            unsafe { (**f)(worker) };
        }

        let _turn = self.caller.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut state = self.state.lock().unwrap();
        state.job = Some((&job as *const _ as usize, shim));
        state.remaining = self.workers;
        state.generation += 1;
        self.has_work.notify_all();
        while state.remaining > 0 {
            state = self.done.wait(state).unwrap();
        }
        state.job = None;
        let panic = state.panic.take();
        drop(state);
        if let Some(payload) = panic {
            resume_unwind(payload);
        }
    }

    fn worker(&'static self, index: usize) {
        let mut seen = 0u64;
        loop {
            let (data, shim) = {
                let mut state = self.state.lock().unwrap();
                while state.generation == seen {
                    state = self.has_work.wait(state).unwrap();
                }
                seen = state.generation;
                state.job.expect("worker woke with no job")
            };
            let outcome = catch_unwind(AssertUnwindSafe(|| shim(data, index)));
            let mut state = self.state.lock().unwrap();
            if let Err(payload) = outcome {
                state.panic.get_or_insert(payload);
            }
            state.remaining -= 1;
            if state.remaining == 0 {
                self.done.notify_all();
            }
        }
    }
}
