//! Which loose items the passes of a frame look at (`fnv_phys::stirred`).
//!
//! Placed clutter and dropped items have a body each, and three passes a frame went over
//! all of them: the two settle write-backs ([`PhysState::settle_placed`],
//! [`PhysState::settle_created`]) and the knocks (`crate::world_sounds`). Nearly all of
//! them lie still, so nearly all of that found nothing. With [`STIRRED_VAR`] they look at
//! the references the physics world names instead.
//!
//! - **What the world does not know of** is added here: a pose a script or a co-op host
//!   wrote ([`PhysState::repose_ref`]), a followed reference until this game writes it
//!   back again (`PhysState::follow_only`), a dropped item until it has come to rest and
//!   its marks are logged.
//! - **Everything is walked** the first time, and after the place changed.
//! - **A net:** each frame a few of the others are looked at in turn ([`NET`]), so that one
//!   that was missed is put right within seconds, and counted ([`Walks::missed`]).

use super::{CreatedBody, PhysState, CREATED_MARKS};
use bevy::prelude::{info, warn};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Bound::{Excluded, Unbounded};

/// Off when unset, empty or `0`: every loose item is looked at every frame, as before.
/// `1`: only those that may have moved, and the net's. `check`: those first and then all
/// others, with a warning for each the list had missed (dearer than off; for test runs).
/// For comparing; not a test aid: it does not make the run unattended.
pub const STIRRED_VAR: &str = "NVF_PHYS_STIRRED";

/// How many of the items not named are looked at each frame [design: 20,000 items are
/// gone round in about ten seconds at 60 frames a second, for a few microseconds a frame].
pub const NET: usize = 32;

/// So many missed items get a line of their own; the exit report counts them all.
const MISSED_LINES: u64 = 20;

/// The names these passes ask the physics world under.
const PLACED: &str = "settle_placed";
const CREATED: &str = "settle_created";
const KNOCKS: &str = "knocks";

/// Which items the passes look at ([`STIRRED_VAR`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    All,
    Stirred,
    Check,
}

impl Mode {
    pub(crate) fn parse(v: &str) -> Mode {
        match v.trim() {
            "" | "0" => Mode::All,
            v if v.eq_ignore_ascii_case("check") => Mode::Check,
            _ => Mode::Stirred,
        }
    }

    fn from_env() -> Mode {
        std::env::var(STIRRED_VAR).map_or(Mode::All, |v| Mode::parse(&v))
    }
}

/// The items a pass looks at now, ascending, and those the net or the check adds.
pub(super) struct Look {
    pub(super) named: Vec<u32>,
    pub(super) others: Vec<u32>,
}

/// What a loaded place keeps for its passes ([module notes](self)).
#[derive(Debug)]
pub struct Walks {
    pub(crate) mode: Mode,
    /// To be looked at by the next pass though no body stirred.
    placed: BTreeSet<u32>,
    created: BTreeSet<u32>,
    /// Where the net goes on.
    placed_net: u32,
    created_net: u32,
    piles_net: u32,
    /// The loose bodies that stirred, for the knocks: how many lists there have been, and
    /// the last one (`None`: listen to them all).
    knocks: (u64, Option<Vec<u32>>),
    /// The dropped items the last frame's write-back moved, for `crate::dropped`, and how
    /// many such lists there have been.
    moved: (u64, Vec<u32>),
    /// `PhysState::ref_cell_or_created_rev` when all dropped items were last looked at for
    /// ash piles.
    piles_rev: Option<u64>,
    /// Items found changed though no list named them.
    pub missed: u64,
    /// Frames looked at, and the items named in them, for the exit report.
    frames: u64,
    named: u64,
}

impl Default for Walks {
    fn default() -> Self {
        Walks { mode: Mode::from_env(), placed: BTreeSet::new(), created: BTreeSet::new(), placed_net: 0, created_net: 0, piles_net: 0, knocks: (0, None), moved: (0, Vec::new()), piles_rev: None, missed: 0, frames: 0, named: 0 }
    }
}

/// The next `n` of `map` after `from`, which moves on; from the first again at the end.
fn next_few<V>(map: &BTreeMap<u32, V>, from: &mut u32, n: usize) -> Vec<u32> {
    let few: Vec<u32> = map.range((Excluded(*from), Unbounded)).take(n).map(|(&id, _)| id).collect();
    *from = if few.len() < n { 0 } else { few[n - 1] };
    few
}

/// `named` with `more`, ascending, each once.
fn join(mut named: Vec<u32>, more: BTreeSet<u32>) -> Vec<u32> {
    if !more.is_empty() {
        named.extend(more);
        named.sort_unstable();
        named.dedup();
    }
    named
}

/// The others a pass looks at: all in a check, else the net's.
fn others<V>(mode: Mode, map: &BTreeMap<u32, V>, net: &mut u32, named: &[u32]) -> Vec<u32> {
    let mut o = if mode == Mode::Check { map.keys().copied().collect() } else { next_few(map, net, NET) };
    o.retain(|id| named.binary_search(id).is_err());
    o
}

impl Walks {
    /// Look at `id` in the next pass whatever its body does.
    pub(super) fn touch(&mut self, id: u32) {
        if self.mode != Mode::All {
            self.placed.insert(id);
            self.created.insert(id);
        }
    }

    /// Placed reference `id` is another game's to move for now: looked at again until not.
    pub(super) fn keep_placed(&mut self, id: u32) {
        if self.mode != Mode::All {
            self.placed.insert(id);
        }
    }

    /// Dropped item `id` as this pass left it: looked at again until it lies still and its
    /// marks are logged ([`CREATED_MARKS`] go by time, not by its moves).
    pub(super) fn keep_created(&mut self, id: u32, cb: &CreatedBody) {
        let loose = cb.dynamic && cb.local.is_some();
        if self.mode != Mode::All && loose && (!cb.settled || cb.marks < CREATED_MARKS.len()) {
            self.created.insert(id);
        }
    }

    /// `id` changed though no list named it.
    pub(super) fn note_missed(&mut self, what: &str, id: u32) {
        self.missed += 1;
        if self.missed <= MISSED_LINES {
            warn!("{what} {id:08X} had changed and was not named as stirred ({} so far)", self.missed);
        }
    }

    /// The list for the knocks and its number; `None`: listen to every loose body.
    pub(crate) fn for_knocks(&self) -> (u64, Option<&[u32]>) {
        (self.knocks.0, self.knocks.1.as_deref())
    }

    /// Whether the dropped items moved are listed for those who draw them.
    pub(super) fn lists_moves(&self) -> bool {
        self.mode != Mode::All
    }

    /// This frame's dropped items moved.
    pub(super) fn list_moved(&mut self, moved: Vec<u32>) {
        if self.lists_moves() {
            self.moved = (self.moved.0 + 1, moved);
        }
    }

    /// The dropped items moved since a reader last asked, which had seen list `seen` then;
    /// `None` when it missed one and has to look at them all.
    pub(crate) fn moved_since(&self, seen: &mut u64) -> Option<&[u32]> {
        let (number, had) = (self.moved.0, std::mem::replace(seen, self.moved.0));
        if number == had {
            Some(&[])
        } else {
            (number == had + 1).then_some(&self.moved.1[..])
        }
    }

    /// The exit report's line; `None` when every item is looked at.
    pub(crate) fn line(&self) -> Option<String> {
        (self.mode != Mode::All && self.frames > 0)
            .then(|| format!("physics: loose items looked at because they may have moved: {:.1} a frame over {} frames; {} missed ({:?})", self.named as f64 / self.frames as f64, self.frames, self.missed, self.mode))
    }
}

impl PhysState {
    /// What [`PhysState::settle_placed`] looks at; `None`: all of them.
    pub(super) fn look_placed(&mut self) -> Option<Look> {
        if self.walks.mode == Mode::All {
            return None;
        }
        let more = std::mem::take(&mut self.walks.placed);
        let named = join(self.world.take_stirred(PLACED)?, more);
        let others = others(self.walks.mode, &self.placed_dynamic, &mut self.walks.placed_net, &named);
        Some(Look { named, others })
    }

    /// What [`PhysState::settle_created`] looks at; `None`: all of them.
    pub(super) fn look_created(&mut self) -> Option<Look> {
        if self.walks.mode == Mode::All {
            return None;
        }
        let more = std::mem::take(&mut self.walks.created);
        let named = join(self.world.take_stirred(CREATED)?, more);
        let others = others(self.walks.mode, &self.created, &mut self.walks.created_net, &named);
        Some(Look { named, others })
    }

    /// The list for the knocks of this frame (`crate::world_sounds`), once a frame after
    /// the steps.
    pub(crate) fn list_for_knocks(&mut self) {
        if self.walks.mode == Mode::All {
            return;
        }
        let ids = self.world.take_stirred(KNOCKS);
        let w = &mut self.walks;
        w.frames += 1;
        w.named += ids.as_ref().map_or(0, Vec::len) as u64;
        w.knocks = (w.knocks.0 + 1, ids);
    }

    /// The place changed (a seamless crossing): every pass walks all once.
    pub(super) fn walk_all_again(&mut self) {
        for reader in [PLACED, CREATED, KNOCKS] {
            self.world.forget_stirred(reader);
        }
        self.walks.knocks.1 = None;
        self.walks.piles_rev = None;
    }

    /// Whether placed or dropped reference `id` is a loose body.
    pub(crate) fn is_loose(&self, id: u32) -> bool {
        self.placed_dynamic.contains_key(&id) || self.created.get(&id).is_some_and(|c| c.dynamic)
    }

    /// Changes whenever a loose body comes or goes, or its collision is built again.
    pub(crate) fn loose_key(&self) -> (u64, u64, usize, usize) {
        (self.ref_cell_or_created_rev, self.refs_built, self.placed_dynamic.len(), self.created.len())
    }

    /// The dropped items to ask for a corpse they pass through: all when one came or went
    /// (an ash pile's corpse is set in the script call that makes the pile, before its
    /// collision is added), else the net's.
    pub(super) fn maybe_piles(&mut self) -> Vec<u32> {
        let rev = Some(self.ref_cell_or_created_rev);
        if self.walks.mode == Mode::Stirred && self.walks.piles_rev == rev {
            return next_few(&self.created, &mut self.walks.piles_net, NET);
        }
        self.walks.piles_rev = rev;
        self.created.keys().copied().collect()
    }

    pub(super) fn report_walks(&self) {
        if let Some(line) = self.walks.line() {
            info!("{line}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_variable_is_off_unless_it_says_otherwise() {
        for off in ["", "0", " 0 "] {
            assert_eq!(Mode::parse(off), Mode::All, "{off:?}");
        }
        assert_eq!(Mode::parse("1"), Mode::Stirred);
        assert_eq!(Mode::parse("Check"), Mode::Check);
        assert_eq!(Mode::default(), Mode::All);
    }

    #[test]
    fn the_net_goes_round_everything() {
        let map: BTreeMap<u32, ()> = (1..=10).map(|i| (i * 7, ())).collect();
        let mut from = 0;
        let mut seen = Vec::new();
        for _ in 0..4 {
            seen.extend(next_few(&map, &mut from, 3));
        }
        assert_eq!(seen, map.keys().copied().collect::<Vec<_>>());
        assert_eq!(next_few(&map, &mut from, 3), [7, 14, 21], "and round again");
        // Empty: nothing, and it stays at the start.
        let mut none = 5;
        assert!(next_few(&BTreeMap::<u32, ()>::new(), &mut none, 3).is_empty());
        assert_eq!(none, 0);
    }

    #[test]
    fn a_check_looks_at_all_others_and_the_list_only_at_a_few() {
        let map: BTreeMap<u32, ()> = (1..=100).map(|i| (i, ())).collect();
        let named = [3, 4];
        assert_eq!(others(Mode::Check, &map, &mut 0, &named).len(), 98);
        let few = others(Mode::Stirred, &map, &mut 0, &named);
        assert_eq!(few.len(), NET - 2);
        assert!(!few.contains(&3));
    }
}
