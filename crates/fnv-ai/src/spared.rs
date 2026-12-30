//! Actors of the loaded area that are updated less often: a setting for crowds
//! ([`Ai::spared`]), off unless somebody turns it on.
//!
//! An NVForever design feature, not a parity target: the original processes everybody in the
//! loaded area in every frame ([`crate::process`]), and without the setting so does this.
//! Every number here is a design choice [design].
//!
//! - **Who**: whoever `fnv_game::importance` does not give everything to. Companions,
//!   fighters, speakers, and those a quest or a script has its hand on are never spared, nor
//!   is anybody near the player.
//! - **What**: only the updates of one that stands, sits or lies with nothing under way
//!   ([`Ai::idles`]). It gets one every [`Sparing::every`] seconds, each actor at its own
//!   moment, so that a crowd's do not fall into one frame. Whoever walks, turns, talks,
//!   searches, has an errand or has just been given another package is updated in every
//!   frame as ever.
//!
//! So no place and no way differs; what one can see is that somebody far off begins the next
//! thing it does up to [`Sparing::every`] seconds later.

use crate::carry::{Activity, Ai, Talking};
use crate::goal::{self, Goal};
use fnv_game::game::Game;
use fnv_game::importance::{Candidate, Limits, Ranks};
use fnv_sim::FormId;
use std::collections::BTreeMap;

/// The environment variable that turns it on ([`Sparing::asked`]).
pub const SETTING: &str = "NVF_SPARE_PEOPLE";
/// Seconds between two updates of one that is spared.
pub const SPARED_SECONDS: f32 = 0.2;
/// Seconds between two choices of who is spared.
const CHOOSE_SECONDS: f64 = 0.25;

/// The camera, for who is in view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Eye {
    pub at: [f32; 3],
    /// Where it looks: a horizontal unit vector, game space.
    pub forward: [f32; 2],
    /// Half its field of view, degrees.
    pub half_field: f32,
}

/// Who is spared, and how much ([`Ai::spared`]).
#[derive(Debug, Clone)]
pub struct Sparing {
    pub limits: Limits,
    pub every: f32,
    /// Without it everybody counts as in view.
    pub eye: Option<Eye>,
    ranks: Ranks,
    clock: f64,
    next_choice: f64,
    /// The spared, with the seconds left until the next update of each.
    left: BTreeMap<FormId, f32>,
}

impl Sparing {
    pub fn new(limits: Limits) -> Self {
        Sparing { limits, every: SPARED_SECONDS, eye: None, ranks: Ranks::default(), clock: 0.0, next_choice: 0.0, left: BTreeMap::new() }
    }

    /// What the variable [`SETTING`] says: `1` for [`Limits::CROWD`], a larger number for so
    /// many who get everything, anything else (and nothing) for off.
    pub fn asked(value: Option<&str>) -> Option<Self> {
        match value?.trim().parse::<usize>().ok()? {
            0 => None,
            1 => Some(Self::new(Limits::CROWD)),
            most => Some(Self::new(Limits { most, keep: most.saturating_add(most.div_ceil(6)), ..Limits::CROWD })),
        }
    }

    /// How many are spared now.
    pub fn count(&self) -> usize {
        self.left.len()
    }

    pub(crate) fn forget(&mut self, actor: FormId) {
        self.left.remove(&actor);
    }

    /// `dt` seconds pass for `actor`; whether its update waits when nothing is under way.
    fn waits(&mut self, actor: FormId, dt: f32) -> bool {
        let Some(left) = self.left.get_mut(&actor) else { return false };
        *left -= dt;
        if *left > 0.0 {
            return true;
        }
        // Its own moment stays its own; in frames longer than that it gets every one.
        *left = (*left + self.every).max(0.0);
        false
    }
}

/// `actor`'s own part of a period, 0 to 1.
fn part(actor: FormId) -> f32 {
    actor.0.wrapping_mul(0x9E37_79B9) as f32 / u32::MAX as f32
}

impl Ai {
    /// Choose who is spared, now and then. Without the setting nothing is done.
    pub(crate) fn choose_spared(&mut self, game: &Game, dt: f32) {
        let Some(mut s) = self.spared.take() else { return };
        s.clock += f64::from(dt);
        if s.clock >= s.next_choice {
            s.next_choice = s.clock + CHOOSE_SECONDS;
            let people = self.candidates(game, s.eye);
            let full = s.ranks.choose(&s.limits, s.clock, &people);
            let before = std::mem::take(&mut s.left);
            let every = s.every;
            s.left.extend(people.iter().zip(full).filter(|(_, full)| !full).map(|(p, _)| (p.id, before.get(&p.id).copied().unwrap_or(every * part(p.id)))));
        }
        self.spared = Some(s);
    }

    /// The actors of the high process, to be ranked.
    fn candidates(&self, game: &Game, eye: Option<Eye>) -> Vec<Candidate> {
        let player = goal::place_of_ref(game, FormId::PLAYER_REF);
        let named = game.named_now();
        self.agents
            .iter()
            .filter(|(id, _)| self.is_high(**id))
            .map(|(&id, a)| Candidate {
                id,
                distance: match player {
                    Some(p) if p.space == a.walker.space => {
                        let f = a.walker.feet;
                        (f[0] - p.pos[0]).hypot(f[1] - p.pos[1]).hypot(f[2] - p.pos[2])
                    }
                    Some(_) => f32::INFINITY,
                    // Nobody knows where the player is: nobody is spared.
                    None => f32::NAN,
                },
                in_view: eye.is_none_or(|e| fnv_game::sight::in_view(e.at, e.forward, a.walker.feet, e.half_field)),
                need: game.need(id, &named),
            })
            .collect()
    }

    /// Whether `actor`'s update of this frame, `dt` seconds long, is left out.
    pub(crate) fn update_waits(&mut self, game: &Game, actor: FormId, dt: f32) -> bool {
        let waits = self.spared.as_mut().is_some_and(|s| s.waits(actor, dt)) && self.idles(game, actor);
        self.process_stats.spared += usize::from(waits);
        waits
    }

    /// Whether `actor` stands, sits or lies with nothing under way that an update would
    /// carry on or take up at once.
    fn idles(&self, game: &Game, actor: FormId) -> bool {
        let Some(a) = self.agents.get(&actor) else { return false };
        let still = !a.unstarted
            && a.activity != Activity::Travelling
            && a.face_to.is_none()
            && matches!(a.talk, None | Some(Talking::Done))
            && a.chat.is_none()
            && a.search.is_none()
            && a.errand.is_none()
            && a.backing.is_none()
            && a.walk_up.is_none()
            && a.pushed_at.is_none()
            && a.linger.is_none()
            && !a.was_in_combat
            && !matches!(a.goal, Some(Goal::Follow(_)));
        let extra = game.extra.get(&actor);
        still
            && a.package == extra.and_then(|e| e.current_package)
            && a.seat == extra.and_then(|e| e.seat_override)
            && !extra.is_some_and(|e| e.dead || e.out_cold())
            && !game.awareness.state(actor).in_combat()
            && game.active_weapon_use(actor).is_none()
            && !game.walk_up_greets.contains_key(&actor)
            && !self.codemod_directives.contains_key(&actor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spared_actor_gets_its_updates_at_its_own_moment() {
        let mut s = Sparing::new(Limits::CROWD);
        let (a, b) = (FormId(1), FormId(2));
        s.left.extend([(a, 0.05), (b, 0.15)]);
        let seen: Vec<(bool, bool)> = (0..12).map(|_| (!s.waits(a, 0.05), !s.waits(b, 0.05))).collect();
        let due = |of: fn(&(bool, bool)) -> bool| seen.iter().enumerate().filter(|(_, s)| of(s)).map(|(n, _)| n).collect::<Vec<_>>();
        let (first, second) = (due(|s| s.0), due(|s| s.1));
        assert_eq!((first.len(), second.len()), (3, 3), "{seen:?}");
        assert!(first.iter().all(|n| !second.contains(n)), "{seen:?}");
        // One that is not spared never waits; in long frames nobody does.
        assert!(!s.waits(FormId(3), 0.05));
        assert!((0..5).all(|_| !s.waits(a, 0.5)));
    }

    #[test]
    fn it_is_off_unless_a_number_asks_for_it() {
        let limits = |v| Sparing::asked(v).map(|s| s.limits);
        for off in [None, Some(""), Some("0"), Some("no"), Some("-3")] {
            assert_eq!(limits(off), None, "{off:?}");
        }
        assert_eq!(limits(Some("1")), Some(Limits::CROWD));
        assert_eq!(limits(Some(" 30 ")), Some(Limits { most: 30, keep: 35, ..Limits::CROWD }));
    }

    #[test]
    fn a_crowds_moments_are_spread() {
        let mut parts = [0; 4];
        for id in 0x100..0x200 {
            parts[((part(FormId(id)) * 4.0) as usize).min(3)] += 1;
        }
        assert!(parts.iter().all(|n| (48..=80).contains(n)), "{parts:?}");
    }
}
