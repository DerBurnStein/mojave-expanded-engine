//! Forgiving jumps: NVF Features › Gameplay's `forgiving-jumps` switch [design:
//! `docs/design/player-body.md` §1.4a.7], off by default. In the original a jump pressed a
//! moment before the feet touch the ground, or a moment after they left an edge, is lost.
//! On, the first is kept until the landing ([`EARLY`]) and the second still jumps
//! ([`LATE`]). The jump itself, its height and its rules, is the game's.

use crate::player::MoveIntent;
use bevy::prelude::*;
use fnv_phys::Character;

/// Seconds a press before the landing is kept [design].
pub const EARLY: f32 = 0.13;
/// Seconds after walking off an edge in which a press still jumps [design].
pub const LATE: f32 = 0.10;

/// The switch and what it remembers.
#[derive(Resource, Debug, Clone, Copy, Default)]
pub struct ForgivingJumps {
    pub on: bool,
    /// Seconds a press in the air is still kept.
    kept: f32,
    /// Seconds in the air.
    air: f32,
    /// In the air by a jump or a throw, not by walking off an edge.
    rose: bool,
}

impl ForgivingJumps {
    /// Before the frame's steps: `intent.jump` is this frame's press.
    pub(crate) fn frame(&mut self, c: &mut Character, intent: &mut MoveIntent, dt: f32) {
        if !self.on || c.swimming {
            *self = ForgivingJumps { on: self.on, ..Default::default() };
            return;
        }
        let dt = dt.max(0.0);
        if c.grounded {
            if self.kept > 0.0 {
                intent.jump = true;
            }
            (self.kept, self.air, self.rose) = (0.0, 0.0, false);
            return;
        }
        self.air += dt;
        self.rose |= c.vertical_speed > 1.0;
        self.kept = (self.kept - dt).max(0.0);
        if intent.jump {
            if !self.rose && self.air <= LATE {
                // As if still on the edge: the controller's own jump takes it from here.
                c.grounded = true;
                c.vertical_speed = 0.0;
                self.rose = true;
            } else {
                self.kept = EARLY;
                intent.jump = false;
            }
        }
    }
}

/// The `forgiving-jumps` row (NVF Features › Gameplay, after Vaulting).
pub(crate) fn add_setting(app: &mut App) {
    use crate::settings::Setting;
    app.init_resource::<ForgivingJumps>();
    crate::settings::add_setting(
        app,
        Setting {
            key: "forgiving-jumps",
            group: crate::pause::GROUP_MENUS,
            label: "Forgiving Jumps",
            note: "On: Jump pressed a moment before landing, or just after walking off an edge, still jumps. Off: such a press is lost, as in the original.",
            switches: "",
            get: |w| w.resource::<ForgivingJumps>().on,
            set: |w, on| w.resource_mut::<ForgivingJumps>().on = on,
            slider: None,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use fnv_phys::{CharacterParams, PhysParams, PhysWorld};

    const DT: f32 = 1.0 / 60.0;

    fn character() -> Character {
        PhysWorld::new(PhysParams::default()).add_character(1, CharacterParams::default(), [0.0; 3])
    }

    fn press(jump: bool) -> MoveIntent {
        MoveIntent { jump, ..MoveIntent::default() }
    }

    /// In the air for `secs`, going at `speed` up.
    fn fly(j: &mut ForgivingJumps, c: &mut Character, secs: f32, speed: f32) {
        c.grounded = false;
        c.vertical_speed = speed;
        for _ in 0..(secs / DT).round() as usize {
            j.frame(c, &mut press(false), DT);
        }
    }

    #[test]
    fn a_press_just_before_the_landing_jumps_there() {
        for (wait, kept) in [(0.05, true), (0.3, false)] {
            let (mut j, mut c) = (ForgivingJumps { on: true, ..Default::default() }, character());
            fly(&mut j, &mut c, 0.5, 100.0);
            let mut i = press(true);
            j.frame(&mut c, &mut i, DT);
            assert!(!i.jump && !c.grounded, "no second jump in the air");
            fly(&mut j, &mut c, wait, -200.0);
            c.grounded = true;
            let mut i = press(false);
            j.frame(&mut c, &mut i, DT);
            assert_eq!(i.jump, kept, "pressed {wait} s before");
            let mut i = press(false);
            j.frame(&mut c, &mut i, DT);
            assert!(!i.jump, "once");
        }
    }

    #[test]
    fn a_press_just_after_the_edge_still_jumps_but_not_after_a_jump() {
        for (secs, speed, jumps) in [(0.05, -30.0, true), (0.3, -200.0, false), (0.05, 200.0, false)] {
            let (mut j, mut c) = (ForgivingJumps { on: true, ..Default::default() }, character());
            c.grounded = true;
            j.frame(&mut c, &mut press(false), DT);
            fly(&mut j, &mut c, secs, speed);
            let mut i = press(true);
            j.frame(&mut c, &mut i, DT);
            assert_eq!((i.jump, c.grounded), (jumps, jumps), "{secs} s at {speed}");
        }
    }

    #[test]
    fn switched_off_it_touches_nothing() {
        let (mut j, mut c) = (ForgivingJumps::default(), character());
        c.grounded = false;
        let mut i = press(true);
        j.frame(&mut c, &mut i, DT);
        assert!(i.jump && !c.grounded);
    }
}
