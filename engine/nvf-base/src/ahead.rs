//! What a start reads from the plugins alone, begun on threads of its own as soon as the load
//! order stands, long before the systems that use it are built [design].
//!
//! With a large map every one of these tables takes a second or more, and a start made them
//! one after the other: first the ones `main` needs, then the ones of the Startup schedule.
//! Beside each other they are done before the window opens. [`offer`] begins one, and whoever
//! needs the table asks [`taken`] for it first, and builds it as before when nobody began it
//! (the tests, the tools, a benchmark).
//!
//! Fit for this only: a table made from the `'static` plugins and nothing that the start
//! still decides.

use bevy::log::tracing;
use bevy::prelude::*;
use fnv_esm::{LoadOrder, Schema};
use fnv_sim::{FormStore, RefTable};
use fnv_world::WorldIndex;
use std::any::{Any, TypeId};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::JoinHandle;
use std::time::Instant;

/// Work on a thread of its own, and what it gives.
pub enum Ahead<T> {
    Thread(JoinHandle<T>),
    /// No thread could be started: made on the spot.
    Made(T),
}

impl<T: Send + 'static> Ahead<T> {
    /// Begin `work` on a thread named `name`. Its log lines go where the caller's go, also
    /// before the log plugin is up.
    pub fn begin(name: &'static str, work: impl FnOnce() -> T + Send + 'static) -> Ahead<T> {
        let log = tracing::dispatcher::get_default(Clone::clone);
        // The work comes back when the thread cannot be started.
        let work = Arc::new(Mutex::new(Some(work)));
        let its = work.clone();
        let thread = std::thread::Builder::new().name(format!("nvf-ahead-{name}")).spawn(move || {
            tracing::dispatcher::with_default(&log, || {
                let begun = Instant::now();
                let work = its.lock().unwrap_or_else(PoisonError::into_inner).take().expect("begun once");
                let made = work();
                info!("read ahead: {name} in {:.0} ms", begun.elapsed().as_secs_f64() * 1e3);
                made
            })
        });
        match thread {
            Ok(t) => Ahead::Thread(t),
            Err(e) => {
                warn!("read ahead: {name}: no thread for it ({e}), so it is read now");
                let work = work.lock().unwrap_or_else(PoisonError::into_inner).take().expect("no thread took it");
                Ahead::Made(work())
            }
        }
    }

    /// Wait for it. A panic of the work goes on here, as if it had been done here.
    pub fn join(self) -> T {
        match self {
            Ahead::Thread(t) => t.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            Ahead::Made(v) => v,
        }
    }
}

/// The work begun for whoever asks for its kind of table.
static OFFERED: Mutex<Vec<(TypeId, Box<dyn Any + Send>)>> = Mutex::new(Vec::new());

/// Begin `work`, whose table [`taken`] gives to the first who asks for it.
pub fn offer<T: Send + 'static>(name: &'static str, work: impl FnOnce() -> T + Send + 'static) {
    let begun = Ahead::begin(name, work);
    OFFERED.lock().unwrap_or_else(PoisonError::into_inner).push((TypeId::of::<T>(), Box::new(begun)));
}

/// The table begun ahead, waited for; `None` when nobody began one or it was taken already.
pub fn taken<T: Send + 'static>() -> Option<T> {
    let mut offered = OFFERED.lock().unwrap_or_else(PoisonError::into_inner);
    let at = offered.iter().position(|(kind, _)| *kind == TypeId::of::<T>())?;
    let (_, begun) = offered.swap_remove(at);
    drop(offered);
    Some(begun.downcast::<Ahead<T>>().expect("kept under its own type").join())
}

/// The base forms of the run's plugins, as they stand there (no mod's INI on top): made once,
/// by the first who asks, and read by all: the actors' looks and the simulation each made
/// one of their own [design]. Another load order's (a test's second one) is made for it alone.
pub fn forms_of(lo: &'static LoadOrder<'static>, schema: &'static Schema) -> &'static FormStore {
    static RUN: OnceLock<(usize, &'static FormStore)> = OnceLock::new();
    let make = || -> &'static FormStore { Box::leak(Box::new(FormStore::build(lo, schema))) };
    let key = std::ptr::from_ref(lo) as usize;
    let &(whose, forms) = RUN.get_or_init(|| (key, make()));
    if whose == key { forms } else { make() }
}

/// The placed references of the run's plugins, made once as [`forms_of`] is.
pub fn refs_of(lo: &'static LoadOrder<'static>, schema: &'static Schema, index: &'static WorldIndex) -> &'static RefTable {
    static RUN: OnceLock<(usize, &'static RefTable)> = OnceLock::new();
    let make = || -> &'static RefTable { Box::leak(Box::new(RefTable::from_index(lo, schema, index))) };
    let key = std::ptr::from_ref(index) as usize;
    let &(whose, refs) = RUN.get_or_init(|| (key, make()));
    if whose == key { refs } else { make() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_is_given_once_and_only_to_its_kind() {
        struct One(u32);
        struct Other;
        assert!(taken::<One>().is_none(), "nobody began one");
        offer("a test's table", || {
            std::thread::sleep(std::time::Duration::from_millis(30));
            One(7)
        });
        assert!(taken::<Other>().is_none());
        assert_eq!(taken::<One>().map(|o| o.0), Some(7), "waited for");
        assert!(taken::<One>().is_none(), "taken already");
    }

    #[test]
    fn a_panic_of_the_work_goes_on_where_it_is_waited_for() {
        let begun: Ahead<u32> = Ahead::begin("a test's panic", || panic!("this read stops here on purpose"));
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| begun.join())).is_err());
    }
}
