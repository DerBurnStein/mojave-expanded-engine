//! How much an actor matters to the player now: the one answer for everything that spares
//! work on a crowd (how often an actor thinks, how often it is posed).
//!
//! An NVForever design feature, not a parity target: every number here is a design choice
//! [design]. Nothing is spared unless asked for: [`Limits::default`] is [`Limits::OFF`],
//! and then everybody gets everything.
//!
//! - [`Game::need`]: who must get everything wherever it stands, and why: companions, whoever
//!   fights, searches or is fought, whoever talks, whoever a quest or a script has its hand
//!   on. No number of others takes that away.
//! - [`Ranks::choose`]: who of the rest gets it too: those near the player, then the nearest
//!   up to a number, those in view before the others. Whoever has it keeps it a little
//!   further down the list, and for a moment after that, so that nobody on the border goes
//!   back and forth.

use crate::game::Game;
use fnv_sim::FormId;
use std::collections::{BTreeSet, HashMap};

/// Why an actor gets everything, wherever it stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Need {
    /// The player, or a co-op player's stand-in.
    Player,
    /// A teammate, or one whose package follows the player.
    Companion,
    /// It is in Alert, Combat or Lost, or on the target list of one that is.
    Fight,
    /// It says a line, hears one said to it, or is in a conversation with the player.
    Talk,
    /// A script gave it its package, or its package must be completed.
    Script,
    /// An objective shown and not done points at it.
    Quest,
}

/// Whom others have their hand on ([`Game::named_now`]): asked once for all actors.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Named {
    fought: BTreeSet<FormId>,
    talking: BTreeSet<FormId>,
    quests: BTreeSet<FormId>,
}

impl Game<'_> {
    /// Those a fighter has on its target list, those who say a line or hear it, and those the
    /// open objectives point at. Goes once over the awarenesses, the lines being said and the
    /// quests, never over pairs of actors: cheap enough to be asked every frame.
    pub fn named_now(&self) -> Named {
        let fought = self.awareness.actors.values().filter(|a| a.state.in_combat()).flat_map(|a| a.targets.keys().copied()).collect();
        let quests = self
            .quests
            .iter()
            .flat_map(|(quest, state)| state.objectives.iter().filter(|(_, o)| o.displayed && !o.completed).map(|(i, _)| (*quest, *i)))
            .flat_map(|(quest, objective)| self.objective_targets(quest, objective))
            .collect();
        let mut talking: BTreeSet<FormId> = self.speech.iter().flat_map(|s| [Some(s.speaker), s.target, s.through]).flatten().collect();
        talking.extend(self.dialogue.as_ref().map(|c| c.actor));
        Named { fought, talking, quests }
    }

    /// Why `actor` gets everything wherever it stands; `None` when only its place counts.
    pub fn need(&self, actor: FormId, named: &Named) -> Option<Need> {
        if self.as_player(actor) == FormId::PLAYER_REF {
            Some(Need::Player)
        } else if self.with_player(actor) {
            Some(Need::Companion)
        } else if self.awareness.state(actor).in_combat() || named.fought.contains(&actor) {
            Some(Need::Fight)
        } else if named.talking.contains(&actor) {
            Some(Need::Talk)
        } else if self.extra.get(&actor).is_some_and(|e| e.script_package.is_some()) || self.package_has(actor, crate::package::flags::MUST_COMPLETE) {
            Some(Need::Script)
        } else if named.quests.contains(&actor) {
            Some(Need::Quest)
        } else {
            None
        }
    }
}

/// How many get everything.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Everybody so near the player, game units.
    pub near: f32,
    /// The most, those with a [`Need`] and those near counted in; they get it beyond that
    /// number too.
    pub most: usize,
    /// Whoever has it loses it only below this place in the list...
    pub keep: usize,
    /// ...and only after so many seconds there.
    pub hold: f64,
}

impl Limits {
    pub const OFF: Self = Self { near: f32::INFINITY, most: usize::MAX, keep: usize::MAX, hold: 0.0 };
    /// For crowds: everybody within 12 m (70 units a metre), 48 in all.
    pub const CROWD: Self = Self { near: 840.0, most: 48, keep: 56, hold: 2.0 };
}

impl Default for Limits {
    fn default() -> Self {
        Self::OFF
    }
}

/// An actor to be ranked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candidate {
    pub id: FormId,
    /// From the player, game units. One that is no number counts as near: better too much
    /// for an actor than an actor standing still.
    pub distance: f32,
    pub in_view: bool,
    pub need: Option<Need>,
}

impl Candidate {
    /// Out of view one counts as twice as far.
    fn far(&self) -> f32 {
        if self.in_view { self.distance } else { 2.0 * self.distance }
    }
}

/// Who gets everything, from one choice to the next.
#[derive(Debug, Clone, Default)]
pub struct Ranks {
    /// Those that have it, and since when they stand too far down the list for it.
    full: HashMap<FormId, Option<f64>>,
}

impl Ranks {
    /// Whether each of `people` gets everything, in their order; whoever is not among them
    /// is forgotten. `now` is a clock in seconds. The order of `people` does not matter.
    pub fn choose(&mut self, limits: &Limits, now: f64, people: &[Candidate]) -> Vec<bool> {
        let must = |p: &Candidate| p.need.is_some() || p.distance.is_nan() || p.distance <= limits.near;
        let mut out: Vec<bool> = people.iter().map(must).collect();
        let always = out.iter().filter(|full| **full).count();
        let mut rest: Vec<usize> = (0..people.len()).filter(|&i| !out[i]).collect();
        rest.sort_unstable_by(|&i, &j| people[i].far().total_cmp(&people[j].far()).then(people[i].id.cmp(&people[j].id)));
        let before = std::mem::take(&mut self.full);
        self.full.extend(people.iter().zip(&out).filter(|(_, full)| **full).map(|(p, _)| (p.id, None)));
        for (n, i) in rest.into_iter().enumerate() {
            let (place, id) = (always.saturating_add(n), people[i].id);
            let low_since = match before.get(&id) {
                _ if place < limits.most => None,
                Some(_) if place < limits.keep => None,
                Some(since) => {
                    let since = since.unwrap_or(now);
                    if now - since >= limits.hold {
                        continue;
                    }
                    Some(since)
                }
                None => continue,
            };
            out[i] = true;
            self.full.insert(id, low_since);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(id: u32, distance: f32) -> Candidate {
        Candidate { id: FormId(id), distance, in_view: true, need: None }
    }

    const FEW: Limits = Limits { near: 100.0, most: 3, keep: 4, hold: 2.0 };

    #[test]
    fn whoever_others_have_their_hand_on_is_never_spared() {
        use crate::awareness::{State, Target};
        use crate::detection::Band;
        let (data, forms, table) = crate::measuring::tests::data();
        let world = fnv_sim::World::new(&forms, &table, fnv_sim::SimConfig::default());
        let mut g = Game::new(&data, world, crate::game::GameConfig::default());
        g.new_game();
        let people = crate::measuring::tests::refs();
        let needs = |g: &Game| {
            let named = g.named_now();
            people.iter().filter_map(|p| Some((*p, g.need(*p, &named)?))).collect::<Vec<_>>()
        };
        assert_eq!(needs(&g), []);
        assert_eq!(g.need(FormId::PLAYER_REF, &g.named_now()), Some(Need::Player));

        let known = Target { band: Band::Noticed, value: 5.0, at: [0.0; 3], detected: None, hidden_since: None };
        // A fighter and the one it fights, who knows nothing of it yet.
        g.awareness.actors.entry(people[3]).or_default().state = State::Combat;
        g.awareness.actors.entry(people[3]).or_default().targets.insert(people[1], known);
        // One at peace that remembers somebody names nobody.
        g.awareness.actors.entry(people[4]).or_default().targets.insert(people[2], known);
        let fight = [(people[1], Need::Fight), (people[3], Need::Fight)];
        assert_eq!(needs(&g), fight);

        // A line said by one to another.
        g.speech.push(serde_json::from_value(serde_json::json!({ "speaker": people[5], "target": people[6], "topic": FormId(1), "info": FormId(2), "remaining": 1.0 })).unwrap());
        // A companion, one with a package of a script, one an objective points at.
        g.extra.entry(people[7]).or_default().teammate = true;
        g.extra.entry(people[8]).or_default().script_package = Some(FormId(0xB00));
        let quest = FormId(0xA00);
        g.other.jip10.objective_targets.insert((quest, 10), vec![people[9]]);
        g.other.jip10.objective_targets.insert((quest, 20), vec![people[10]]);
        let shown = |completed| crate::quest::ObjectiveState { displayed: true, completed };
        g.quests.entry(quest).or_default().objectives.extend([(10, shown(false)), (20, shown(true))]);
        let rest = [(5, Need::Talk), (6, Need::Talk), (7, Need::Companion), (8, Need::Script), (9, Need::Quest)].map(|(n, need)| (people[n], need));
        assert_eq!(needs(&g), [&fight[..], &rest[..]].concat());

        // It ends with its reason.
        g.speech.clear();
        g.quests.get_mut(&quest).unwrap().objectives.insert(10, shown(true));
        assert_eq!(needs(&g), [&fight[..], &rest[2..4]].concat());
    }

    #[test]
    fn off_spares_nobody() {
        let people: Vec<Candidate> = (0..500).map(|i| at(i, i as f32 * 1000.0)).collect();
        assert!(Ranks::default().choose(&Limits::default(), 0.0, &people).iter().all(|full| *full));
    }

    #[test]
    fn the_nearest_get_it_and_whoever_is_needed_beyond_any_number() {
        let mut people = vec![at(1, 900.0), at(2, 500.0), at(3, 700.0), at(4, 50.0)];
        assert_eq!(Ranks::default().choose(&FEW, 0.0, &people), [false, true, true, true]);
        // Out of view counts as further away.
        people[1].in_view = false;
        assert_eq!(Ranks::default().choose(&FEW, 0.0, &people), [true, false, true, true]);
        // More that need it than there are places: all of them, and nobody else.
        let mut many: Vec<Candidate> = (0..6).map(|i| Candidate { need: Some(Need::Fight), ..at(i, 9000.0) }).collect();
        many.push(at(7, 200.0));
        assert_eq!(Ranks::default().choose(&FEW, 0.0, &many), [true, true, true, true, true, true, false]);
        // No distance: rather too much than nothing.
        assert_eq!(Ranks::default().choose(&Limits { most: 0, keep: 0, ..FEW }, 0.0, &[at(1, f32::NAN), at(2, 101.0)]), [true, false]);
    }

    #[test]
    fn nobody_on_the_border_goes_back_and_forth() {
        let mut ranks = Ranks::default();
        let scene = |a: f32, b: f32| vec![at(1, 200.0), at(2, 300.0), at(3, a), at(4, b)];
        assert_eq!(ranks.choose(&FEW, 0.0, &scene(400.0, 401.0)), [true, true, true, false]);
        // They change places again and again: the third keeps it, the fourth gets it once.
        for n in 1..20 {
            let (a, b) = if n % 2 == 0 { (400.0, 401.0) } else { (401.0, 400.0) };
            assert_eq!(ranks.choose(&FEW, f64::from(n) * 0.1, &scene(a, b)), [true; 4]);
        }
    }

    #[test]
    fn one_far_down_the_list_loses_it_after_a_moment_and_not_before() {
        let mut ranks = Ranks::default();
        let near = [at(1, 200.0), at(2, 300.0), at(3, 400.0)];
        assert_eq!(ranks.choose(&FEW, 0.0, &near), [true; 3]);
        let crowd = [at(1, 9000.0), at(2, 300.0), at(3, 400.0), at(5, 500.0), at(6, 600.0)];
        assert_eq!(ranks.choose(&FEW, 1.0, &crowd), [true, true, true, true, false]);
        assert_eq!(ranks.choose(&FEW, 2.9, &crowd), [true, true, true, true, false]);
        assert_eq!(ranks.choose(&FEW, 3.0, &crowd), [false, true, true, true, false]);
        // Back near for a moment: the time starts afresh.
        assert_eq!(ranks.choose(&FEW, 3.1, &near), [true; 3]);
        assert_eq!(ranks.choose(&FEW, 4.0, &crowd), [true, true, true, true, false]);
        assert_eq!(ranks.choose(&FEW, 5.9, &crowd), [true, true, true, true, false]);
        // One that was gone meanwhile has nothing to keep.
        assert_eq!(ranks.choose(&FEW, 6.0, &crowd[1..]), [true, true, true, false]);
        assert_eq!(ranks.choose(&FEW, 6.1, &crowd), [false, true, true, true, false]);
    }

    #[test]
    fn the_order_of_the_people_does_not_matter() {
        let people: Vec<Candidate> = (0..60).map(|i| at(i, ((i * 37) % 60 / 2) as f32 * 100.0)).collect();
        let mut turned = people.clone();
        turned.reverse();
        let a = Ranks::default().choose(&Limits::CROWD, 0.0, &people);
        let mut b = Ranks::default().choose(&Limits::CROWD, 0.0, &turned);
        b.reverse();
        assert_eq!(a, b);
        assert_eq!(a.iter().filter(|full| **full).count(), 48);
    }
}
