//! Long path searches beside the game, on threads of their own [design].
//!
//! A search over a large worldspace takes tenths of a second [observed, 2026-12-31, on a map five
//! times as large as the original's: 0.2 to 0.6 s for ways of 14,000 to 517,000 units; nearly
//! every long picture while playing ended with one]. Asked for by [`Ways`], a search has a small
//! budget on the spot ([`ON_THE_SPOT`]); most end within it and nothing is different for them.
//! One that does not is asked again beside the game, and whoever wants the way stands until the
//! answer is there. The same way asked for again soon is answered from memory.
//!
//! **The graph.** A thread that searches holds the graph (`Arc`), so nothing changes in it
//! meanwhile. Searches start together, a few at a time, and the next ones not before a frame in
//! which none ran: whoever changes the graph once a frame gets his turn between them. One who
//! cannot wait stops them ([`let_go`]); they are begun anew. An answer holds as long as the graph
//! is the one it was found in ([`NavGraph::ways_stamp`]).

use crate::graph::NavGraph;
use crate::path::{Path, PathError, PathParams, Place};
use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::{Acquire, Relaxed, Release}};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Triangles a search may look at on the game's own thread, all its parts together: about 1 ms
/// [design; 0.24 microseconds each, docs/design/navmesh.md].
pub const ON_THE_SPOT: usize = 4_000;
/// Searches beside the game at a time [design].
const THREADS: usize = 3;
/// How long and how many answers are kept [design: an actor out of sight comes to its next update
/// only after some 18 s].
const KEPT_FOR: Duration = Duration::from_secs(60);
const KEPT: usize = 128;
/// Two ways are the same if they start this near to each other and end in the same place, game
/// units [design: about a body's width; the walker goes to the start of the way first].
const SAME_START: f32 = 64.0;
/// An answer that took this long is told in the log.
const TOLD_FROM: Duration = Duration::from_millis(100);

/// Searches under way beside the game, and whether they are to stop.
static RUNNING: AtomicUsize = AtomicUsize::new(0);
static STOP: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// What is left of the budget of the search on this thread; `None`: no budget.
    static LEFT: Cell<Option<usize>> = const { Cell::new(None) };
    /// The search was cut short, by its budget or by [`STOP`]: its result means nothing.
    static CUT: Cell<bool> = const { Cell::new(false) };
    /// This thread searches beside the game.
    static BESIDE: Cell<bool> = const { Cell::new(false) };
}

/// Asked by a search for every triangle it looks at: whether it is to end here.
pub(crate) fn halted() -> bool {
    let over = match LEFT.get() {
        Some(0) => true,
        Some(n) => {
            LEFT.set(Some(n - 1));
            false
        }
        None => BESIDE.get() && STOP.load(Relaxed),
    };
    if over {
        CUT.set(true);
    }
    over
}

/// `search` with a budget of `triangles`; `None` where that was not enough.
pub fn within<T>(triangles: usize, search: impl FnOnce() -> T) -> Option<T> {
    CUT.set(false);
    LEFT.set(Some(triangles));
    let found = search();
    LEFT.set(None);
    (!CUT.take()).then_some(found)
}

/// Before `graph` is changed out of turn: the searches beside the game end and let go of it.
/// Nothing where none runs.
pub fn let_go(graph: &Arc<NavGraph>) {
    if RUNNING.load(Acquire) == 0 || Arc::strong_count(graph) == 1 {
        return;
    }
    STOP.store(true, Relaxed);
    let since = Instant::now();
    while RUNNING.load(Acquire) > 0 && since.elapsed() < Duration::from_secs(2) {
        std::thread::yield_now();
    }
    STOP.store(false, Relaxed);
}

/// A way asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    pub from: Place,
    pub to: Place,
    pub params: PathParams,
}

impl Ask {
    fn same(&self, o: &Ask) -> bool {
        starts_at(self.from, o.from) && self.to == o.to && self.params == o.params
    }
}

fn starts_at(a: Place, b: Place) -> bool {
    a.space == b.space && (0..3).map(|i| (a.pos[i] - b.pos[i]).powi(2)).sum::<f32>() <= SAME_START * SAME_START
}

/// What [`Ways::find`] says.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Found(Result<Path, PathError>),
    /// Searched beside the game: ask [`Ways::answer`] with this number.
    Wait(u64),
}

type Found = Option<Result<Path, PathError>>;

#[derive(Debug)]
struct Known {
    id: u64,
    ask: Ask,
    found: Result<Path, PathError>,
    stamp: u64,
    at: Instant,
}

#[derive(Debug)]
struct Threads {
    ask: Vec<Sender<(Arc<NavGraph>, u64, Ask)>>,
    /// The number, and what was found; `None` where it was stopped.
    found: Mutex<Receiver<(u64, Found)>>,
}

/// What was done so far, for the log.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    /// Asked for; answered on the spot; from memory; searched beside the game; stopped there.
    pub asked: u64,
    pub on_the_spot: u64,
    pub remembered: u64,
    pub beside: u64,
    pub stopped: u64,
}

/// The ways asked for, those searched beside the game and those found.
#[derive(Debug, Default)]
pub struct Ways {
    on: bool,
    on_the_spot: usize,
    held: bool,
    last: u64,
    asked: VecDeque<(u64, Ask)>,
    running: Vec<(u64, Ask, Instant)>,
    known: Vec<Known>,
    threads: Option<Threads>,
    pub counts: Counts,
}

impl Ways {
    /// Search beside the game from now on what is not found within `on_the_spot` triangles
    /// ([`ON_THE_SPOT`]). Whoever owns the graph has to call [`Ways::run`] each frame then. Off,
    /// [`Ways::find`] is [`NavGraph::find_path`].
    pub fn switch_on(&mut self, on_the_spot: usize) {
        (self.on, self.on_the_spot) = (true, on_the_spot);
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    /// While `held` (hours pass in one frame, nobody calls [`Ways::run`]) every way is searched on
    /// the spot, however long that takes.
    pub fn hold(&mut self, held: bool) {
        self.held = held;
    }

    /// The way of `ask`, or the number to ask [`Ways::answer`] with.
    pub fn find(&mut self, nav: &NavGraph, ask: Ask) -> Answer {
        if !self.on || self.held {
            return Answer::Found(nav.find_path(ask.from, ask.to, &ask.params));
        }
        self.counts.asked += 1;
        let stamp = nav.ways_stamp();
        if let Some(k) = self.known.iter().find(|k| k.stamp == stamp && k.ask.same(&ask)) {
            self.counts.remembered += 1;
            return Answer::Found(k.found.clone());
        }
        let under_way = self.asked.iter().map(|(id, a)| (id, a)).chain(self.running.iter().map(|(id, a, _)| (id, a))).find(|(_, a)| a.same(&ask));
        if let Some((id, _)) = under_way {
            self.counts.remembered += 1;
            return Answer::Wait(*id);
        }
        if let Some(found) = within(self.on_the_spot, || nav.find_path(ask.from, ask.to, &ask.params)) {
            self.counts.on_the_spot += 1;
            return Answer::Found(found);
        }
        self.last += 1;
        self.asked.push_back((self.last, ask));
        Answer::Wait(self.last)
    }

    /// The answer to number `id` for one who stands at `from` now; `None` where there is none and
    /// none will come: the ground has changed since, it was put somewhere else, or it asked too
    /// long ago. It has to ask anew then.
    pub fn answer(&self, nav: &NavGraph, id: u64, from: Place) -> Option<Answer> {
        if let Some(k) = self.known.iter().find(|k| k.id == id) {
            return (k.stamp == nav.ways_stamp() && starts_at(k.ask.from, from)).then(|| Answer::Found(k.found.clone()));
        }
        self.still_waits(id, from).then_some(Answer::Wait(id))
    }

    /// Whether number `id` is still being searched for one who stands at `from`: he goes on waiting.
    pub fn still_waits(&self, id: u64, from: Place) -> bool {
        let here = |i: u64, ask: &Ask| i == id && starts_at(ask.from, from);
        !self.held && (self.asked.iter().any(|(i, a)| here(*i, a)) || self.running.iter().any(|(i, a, _)| here(*i, a)))
    }

    /// Once a frame, by the owner of the graph: take the answers, and start the next searches if
    /// none ran since the last call.
    pub fn run(&mut self, graph: &Arc<NavGraph>) {
        if !self.on {
            return;
        }
        let ran = !self.running.is_empty();
        let mut came = Vec::new();
        if let Some(t) = &mut self.threads {
            came.extend(t.found.get_mut().unwrap_or_else(PoisonError::into_inner).try_iter());
        }
        for (id, found) in came {
            let Some(i) = self.running.iter().position(|(r, ..)| *r == id) else { continue };
            let (id, ask, since) = self.running.swap_remove(i);
            let Some(found) = found else {
                self.counts.stopped += 1;
                self.asked.push_front((id, ask));
                continue;
            };
            self.counts.beside += 1;
            let took = since.elapsed();
            if took >= TOLD_FROM {
                let what = match &found {
                    Ok(path) => format!("found, {:.0} units, {} triangles searched", path.length, path.expanded),
                    Err(e) => e.to_string(),
                };
                tracing::info!("nav: a way from {:?} {:.0?} to {:?} {:.0?} was searched beside the game in {:.0} ms: {what}", ask.from.space, ask.from.pos, ask.to.space, ask.to.pos, took.as_secs_f64() * 1e3);
            }
            self.known.push(Known { id, ask, found, stamp: graph.ways_stamp(), at: Instant::now() });
        }
        self.known.retain(|k| k.at.elapsed() < KEPT_FOR);
        let over = self.known.len().saturating_sub(KEPT);
        self.known.drain(..over);
        if ran || self.asked.is_empty() {
            return;
        }
        let threads = self.threads.get_or_insert_with(Threads::start);
        for ask_thread in &threads.ask {
            let Some((id, ask)) = self.asked.pop_front() else { break };
            RUNNING.fetch_add(1, Relaxed);
            if ask_thread.send((graph.clone(), id, ask.clone())).is_err() {
                // The thread is gone (it cannot end while its sender lives): nobody searches.
                RUNNING.fetch_sub(1, Release);
                self.asked.push_front((id, ask));
                break;
            }
            self.running.push((id, ask, Instant::now()));
        }
    }

    /// Whether a search is asked for or under way.
    pub fn busy(&self) -> bool {
        !self.asked.is_empty() || !self.running.is_empty()
    }
}

impl Threads {
    fn start() -> Threads {
        let (say, found) = std::sync::mpsc::channel();
        let ask = (0..THREADS).filter_map(|i| {
            let (ask, asked) = std::sync::mpsc::channel();
            let say = say.clone();
            let thread = std::thread::Builder::new().name(format!("ways {i}")).spawn(move || search(&asked, &say));
            thread.map_err(|e| tracing::warn!("nav: no thread for ways beside the game: {e}")).ok().map(|_| ask)
        });
        Threads { ask: ask.collect(), found: Mutex::new(found) }
    }
}

/// A thread's work, until the game ends.
fn search(asked: &Receiver<(Arc<NavGraph>, u64, Ask)>, say: &Sender<(u64, Found)>) {
    BESIDE.set(true);
    while let Ok((graph, id, ask)) = asked.recv() {
        CUT.set(false);
        let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| graph.find_path(ask.from, ask.to, &ask.params)));
        // A search that broke is one that found nothing: nobody waits for it for ever.
        let found = found.unwrap_or(Err(PathError::TooFar { expanded: 0 }));
        let found = (!CUT.take()).then_some(found);
        // The graph is let go before anybody hears of it.
        drop(graph);
        RUNNING.fetch_sub(1, Release);
        if say.send((id, found)).is_err() {
            return;
        }
    }
}
