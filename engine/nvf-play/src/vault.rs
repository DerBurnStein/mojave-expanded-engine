//! Vaulting: NVF Features › Gameplay's `vaulting` switch [design: `docs/design/player-body.md`
//! §1.4a.6], off by default; the original has no such movement.
//!
//! Jump pressed while going ahead on the ground, with a wall, a fence, a car's bonnet or a
//! ledge up to the chest in front, carries the player over it or up onto it instead of
//! hopping against it. [`fnv_phys::PhysWorld::find_vault`] finds the way and answers for
//! the room; with none found the jump is the game's own. The jump's own rules come first
//! (a script's locks, the menus, the tweaks), since only a jump that would happen asks.
//!
//! The way is walked by the player's step as a code mod's pass-through is
//! (`crate::codemod_hooks::RootMotionOverride::player_pass`): the capsule goes along the
//! path in the frame's own time, with no fall and no gravity, and the game's movement takes
//! over where it ends, at the pace the keys ask for. Meanwhile the body is in the air (the
//! jump's own clip in third person) and the weapon is lowered in first person
//! ([`Vaulting::arms`]). Nothing is searched for but on the press.

use crate::phys::PhysState;
use crate::player::MoveIntent;
use bevy::prelude::*;
use fnv_phys::{VaultRules, VaultWay};

/// Seconds the weapon takes down at the start and up again at the end [design].
const ARMS_SECONDS: f32 = 0.14;
/// The share of the movement after which the weapon comes up again.
const ARMS_UNTIL: f32 = 0.7;
/// The obstacle is looked for as far ahead as the player gets in this time [design: a
/// press a little early still counts].
const EARLY_SECONDS: f32 = 0.14;
/// Moved this far by something else, the player is no longer on the way.
const MOVED_AWAY: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Run {
    way: VaultWay,
    /// Seconds since the start.
    at: f32,
    /// Where the last frame left the feet.
    feet: [f32; 3],
}

/// The switch and the vault under way.
#[derive(Resource, Debug, Clone, Default)]
pub struct Vaulting {
    pub on: bool,
    run: Option<Run>,
    arms: f32,
    /// The ground velocity it leaves the player with, on the frame it ends.
    left_at: Option<[f32; 2]>,
}

/// What a frame of the player's step starts from.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Frame {
    pub heading: f32,
    pub dt: f32,
    /// The player may start a vault (playing, not held by V.A.T.S.).
    pub may_start: bool,
}

/// The ground direction the keys or the stick ask for, if it goes ahead rather than aside.
fn ahead(intent: &MoveIntent, heading: f32) -> Option<[f32; 2]> {
    let (f, r) = (intent.forward, intent.right);
    if !(f > 0.0 && f >= r.abs()) {
        return None;
    }
    let (s, c) = heading.sin_cos();
    let v = [s * f + c * r, c * f - s * r];
    let len = v[0].hypot(v[1]);
    (len > 1e-3).then(|| [v[0] / len, v[1] / len])
}

impl Vaulting {
    /// A vault is under way.
    pub fn active(&self) -> bool {
        self.run.is_some()
    }

    /// How far the weapon is down for it, 0 to 1, eased.
    pub fn arms(&self) -> f32 {
        let a = self.arms.clamp(0.0, 1.0);
        a * a * (3.0 - 2.0 * a)
    }

    /// The ground velocity to go on with, on the frame a vault ended.
    pub(crate) fn left_at(&self) -> Option<[f32; 2]> {
        self.left_at
    }

    /// The displacement of the player's feet this frame, or `None` while there is no vault.
    /// Takes the jump that starts one.
    pub(crate) fn frame(&mut self, phys: &mut PhysState, intent: &mut MoveIntent, f: Frame) -> Option<[f32; 3]> {
        self.left_at = None;
        let step = f.dt.max(0.0) / ARMS_SECONDS;
        let d = self.step(phys, intent, f);
        let down = self.run.is_some_and(|r| r.at < r.way.secs() * ARMS_UNTIL);
        self.arms = if down { (self.arms + step).min(1.0) } else { (self.arms - step).max(0.0) };
        d
    }

    fn step(&mut self, phys: &mut PhysState, intent: &mut MoveIntent, f: Frame) -> Option<[f32; 3]> {
        let c = phys.player.as_ref()?;
        if let Some(r) = self.run {
            let off = (0..3).map(|i| (c.feet[i] - r.feet[i]).abs()).fold(0.0, f32::max);
            if off > MOVED_AWAY || c.swimming {
                info!("vault: the player was moved, it ends at ({:.0}, {:.0}, {:.0})", c.feet[0], c.feet[1], c.feet[2]);
                self.run = None;
            }
        }
        if self.run.is_none() {
            if !(self.on && f.may_start && intent.jump && c.grounded && !c.swimming) {
                return None;
            }
            let dir = ahead(intent, f.heading)?;
            let speed = c.velocity[0] * dir[0] + c.velocity[1] * dir[1];
            let base = VaultRules::default();
            let rules = VaultRules { reach: base.reach + speed.clamp(0.0, 500.0) * EARLY_SECONDS, ..base };
            let way = match phys.world.find_vault_or_why(c, dir, &rules) {
                Ok(way) => way,
                Err(why) => {
                    info!("vault: a jump, no way ahead: {why}");
                    return None;
                }
            };
            info!(
                "vault: {:?} {:.0} units high, {:.0} far, {:.2} s, from ({:.0}, {:.0}, {:.0})",
                way.kind, way.height(), way.length(), way.secs(), way.from[0], way.from[1], way.from[2]
            );
            intent.jump = false;
            self.run = Some(Run { way, at: 0.0, feet: c.feet });
        }
        let r = self.run.as_mut()?;
        r.at += f.dt.max(0.0);
        let to = r.way.at(r.at / r.way.secs());
        r.feet = to;
        if r.at >= r.way.secs() {
            self.left_at = Some(r.way.leaves_at());
            self.run = None;
        }
        Some([to[0] - c.feet[0], to[1] - c.feet[1], to[2] - c.feet[2]])
    }
}

/// The `vaulting` row (NVF Features › Gameplay, after the sprint's).
pub(crate) fn add_vault_setting(app: &mut App) {
    use crate::settings::{add_setting, Setting};
    app.init_resource::<Vaulting>();
    add_setting(
        app,
        Setting {
            key: "vaulting",
            group: crate::pause::GROUP_MENUS,
            label: "Vaulting",
            note: VAULT_NOTE,
            switches: "",
            get: |w| w.resource::<Vaulting>().on,
            set: |w, on| w.resource_mut::<Vaulting>().on = on,
            slider: None,
        },
    );
}

/// The row's note.
pub const VAULT_NOTE: &str = "On: Jump while walking into a wall, a fence or a ledge up to your chest climbs over it or onto it, where there is room. Off: Jump only jumps, as in the original.";

#[cfg(test)]
mod tests {
    use super::*;

    fn intent(forward: f32, right: f32) -> MoveIntent {
        MoveIntent { forward, right, jump: true, ..MoveIntent::default() }
    }

    /// A player on flat ground with a box ahead (north): its face `at` away.
    fn scene(at: f32, depth: f32, height: f32) -> PhysState {
        use crate::phys::{cells::PhysCell, LoadedCell};
        use fnv_collide::{CollisionObject, Iso, Motion, Shape};
        let mut phys = PhysState::default();
        phys.cells.insert(PhysCell::Exterior(0, 0), LoadedCell { refs: Vec::new(), surface: None });
        phys.world.add_terrain((0, 0), &vec![0.0; fnv_world::land::SIDE.pow(2)]);
        let wall = CollisionObject {
            node: None,
            node_block: 0,
            node_transform: Iso::IDENTITY,
            body_transform: Iso::IDENTITY,
            motion: Motion::Static,
            layer: 1,
            mass: 0.0,
            friction: 0.5,
            restitution: 0.0,
            shape: Shape::Box { half_extents: [300.0, depth / 2.0, height / 2.0] }.into(),
            shell: 0.0,
            material: None,
            wind: false,
        };
        let pose = fnv_phys::RefPose {
            form_id: 77,
            position: [2048.0, 2048.0 + at + depth / 2.0, height / 2.0],
            rotation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
            scale: 1.0,
        };
        phys.world.add_ref(&pose, &[wall]);
        phys.arrive_player([2048.0, 2048.0, 0.0]);
        phys.player.as_mut().expect("placed").grounded = true;
        phys
    }

    const FRAME: Frame = Frame { heading: 0.0, dt: 1.0 / 60.0, may_start: true };

    /// Let the vault run to its end; the seconds it took.
    fn play(v: &mut Vaulting, phys: &mut PhysState) -> f32 {
        let mut i = intent(1.0, 0.0);
        let mut secs = 0.0;
        while let Some(d) = v.frame(phys, &mut i, FRAME) {
            assert!(!i.jump, "the jump is taken");
            let mut c = phys.player.take().expect("placed");
            let to = [c.feet[0] + d[0], c.feet[1] + d[1], c.feet[2] + d[2]];
            phys.world.place_character(&mut c, to);
            phys.player = Some(c);
            secs += FRAME.dt;
            assert!(secs < 2.0, "it ends");
            if !v.active() {
                break;
            }
        }
        secs
    }

    #[test]
    fn a_jump_at_a_low_wall_goes_over_it() {
        let mut phys = scene(40.0, 12.0, 60.0);
        let mut v = Vaulting { on: true, ..Vaulting::default() };
        let secs = play(&mut v, &mut phys);
        let feet = phys.player.as_ref().unwrap().feet;
        assert!((0.35..0.7).contains(&secs), "{secs}");
        assert!(feet[1] > 2048.0 + 52.0 + 22.0 && (60.0..70.0).contains(&feet[2]), "in the air behind the wall: {feet:?}");
        assert!(v.left_at().is_some_and(|v| v[0].abs() < 1.0 && v[1] > 100.0), "going on: {:?}", v.left_at());
        assert!(v.arms() < 1.0);
    }

    #[test]
    fn without_the_switch_or_a_way_the_jump_stays_a_jump() {
        for (on, at, height, i, may_start) in [
            (false, 40.0, 60.0, intent(1.0, 0.0), true),
            (true, 40.0, 200.0, intent(1.0, 0.0), true),
            (true, 400.0, 60.0, intent(1.0, 0.0), true),
            (true, 40.0, 60.0, intent(0.0, 0.0), true),
            (true, 40.0, 60.0, intent(-1.0, 0.0), true),
            (true, 40.0, 60.0, intent(1.0, 0.0), false),
        ] {
            let mut phys = scene(at, 12.0, height);
            let mut v = Vaulting { on, ..Vaulting::default() };
            let mut i = i;
            assert_eq!(v.frame(&mut phys, &mut i, Frame { may_start, ..FRAME }), None, "{on} {at} {height}");
            assert!(i.jump, "the jump is left alone");
        }
    }

    #[test]
    fn a_script_that_moves_the_player_ends_it() {
        let mut phys = scene(40.0, 12.0, 60.0);
        let mut v = Vaulting { on: true, ..Vaulting::default() };
        let mut i = intent(1.0, 0.0);
        assert!(v.frame(&mut phys, &mut i, FRAME).is_some());
        let mut c = phys.player.take().unwrap();
        phys.world.place_character(&mut c, [1000.0, 1000.0, 0.0]);
        phys.player = Some(c);
        assert_eq!(v.frame(&mut phys, &mut i, FRAME), None);
        assert!(!v.active());
    }

    #[test]
    fn the_way_ahead_is_the_keys_not_the_view() {
        let near = |a: Option<[f32; 2]>, b: [f32; 2]| a.is_some_and(|a| (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4);
        assert!(near(ahead(&intent(1.0, 0.0), 0.0), [0.0, 1.0]));
        assert!(near(ahead(&intent(1.0, 0.0), std::f32::consts::FRAC_PI_2), [1.0, 0.0]));
        let d = std::f32::consts::FRAC_1_SQRT_2;
        assert!(near(ahead(&intent(1.0, 1.0), 0.0), [d, d]));
        assert_eq!(ahead(&intent(0.2, 1.0), 0.0), None, "aside");
    }
}
