//! The sprint's clip on the player's third-person body (docs/design/player-body.md
//! §1.4a.8) [design]. The data has no sprint clip, so a sprint played the run clip faster:
//! the same short steps, the same upright chest, the arms hardly moving. This makes one out
//! of the character's own run clip, once: every turn of the legs and the arms goes further
//! the way it already goes, so it stays that person's run (a woman's, a mod's), only harder.
//!
//! - **The legs** swing [`THIGH`] times as far about where they are on average, and a knee
//!   bent more than on average bends [`KNEE`] times as far past it (the heel comes up
//!   higher; the straight leg stays as straight as it was).
//! - **The feet** keep the run's height over the ground: the body is moved up or down by what
//!   its lowest foot would be off ([`MOST_SHIFT`] at most), so a longer step neither floats
//!   nor sinks.
//! - **The step's length** is measured from the feet ([`Sprint::stride`]: how far the lowest
//!   foot goes back under the body, against the run's), and the clip's speed taken by it, so
//!   the feet stay on the ground at any speed (`player_body::movement_rate`).
//! - **The chest** leans [`CHEST`] ahead and the neck takes [`NECK`] of it back.
//! - **The arms**, with no weapon drawn, bend to [`ELBOW`] at the elbow on average and swing
//!   [`ARM`] times as far. With one drawn they keep the clip's own tracks: they hold it.

use super::mirror_legs::{continuous, index, key, quat, RESAMPLE_RATE};
use bevy::math::{Quat, Vec3};
use fnv_nif::anim::{Channel, KeyKind, Keys};
use nvf_assets::actor::PreparedSkeleton;
use nvf_assets::anim_play::Clip;
use std::sync::Arc;

/// How many times as far as in the run each thigh swings.
const THIGH: f32 = 1.22;
/// How many times as far a knee bends past its average bend.
const KNEE: f32 = 1.25;
/// The chest's lean ahead, and the share of it the neck takes back.
const CHEST: f32 = 6.0 * std::f32::consts::PI / 180.0;
const NECK: f32 = 0.8;
/// How many times as far each upper arm swings, and the elbow's average bend (reached by at
/// most [`MOST_ELBOW`] more than the run's).
const ARM: f32 = 1.5;
const ELBOW: f32 = 88.0 * std::f32::consts::PI / 180.0;
const MOST_ELBOW: f32 = 45.0 * std::f32::consts::PI / 180.0;
/// The most the body is moved up or down for the feet (units).
const MOST_SHIFT: f32 = 7.0;
/// The bounds of a step's length against the run's.
const STRIDE: std::ops::RangeInclusive<f32> = 1.0..=1.4;

/// A sprint's clip, and how much longer its step is than the run's.
pub(super) struct Sprint {
    pub clip: Clip,
    pub stride: f32,
}

/// The turns and places of a clip's bones over one cycle.
struct Pose<'a> {
    skel: &'a PreparedSkeleton,
    /// For each bone, its turn at each time.
    turns: Vec<Vec<Quat>>,
    /// For each bone, its place at each time.
    places: Vec<Vec<Vec3>>,
}

impl Pose<'_> {
    /// The turn and the place of bone `i` at step `k` against the skeleton's root, the travel
    /// of `still` (the accumulation root) over the ground left out.
    fn world(&self, i: usize, k: usize, still: Option<usize>) -> (Quat, Vec3) {
        let (mut turn, mut place, mut at) = (Quat::IDENTITY, Vec3::ZERO, Some(i));
        for _ in 0..self.skel.names.len() {
            let Some(b) = at else { break };
            let mut t = self.places[b][k];
            if Some(b) == still {
                (t.x, t.y) = (0.0, 0.0);
            }
            (turn, place) = (self.turns[b][k] * turn, self.turns[b][k] * place + t);
            at = self.skel.parents.get(b).copied().flatten();
        }
        (turn.normalize(), place)
    }

    /// The lowest of `feet` at step `k`.
    fn lowest(&self, feet: &[usize], k: usize, still: Option<usize>) -> Option<(usize, Vec3)> {
        feet.iter().map(|&f| (f, self.world(f, k, still).1)).min_by(|a, b| a.1.z.total_cmp(&b.1.z))
    }

    /// How far the lowest foot goes back under the body in a cycle.
    fn swept(&self, feet: &[usize], still: Option<usize>) -> f32 {
        let steps = self.turns[0].len();
        (1..steps)
            .filter_map(|k| {
                let (foot, now) = self.lowest(feet, k, still)?;
                Some((self.world(foot, k - 1, still).1.y - now.y).max(0.0))
            })
            .sum()
    }
}

/// The average of turns that lie near each other.
fn average(turns: &[Quat]) -> Option<Quat> {
    let first = *turns.first()?;
    let sum = turns.iter().fold(Quat::from_xyzw(0.0, 0.0, 0.0, 0.0), |s, &q| if q.dot(first) < 0.0 { s - q } else { s + q });
    (sum.length_squared() > 1e-6).then(|| sum.normalize())
}

/// `q`, `times` as far from `mean` the way it already is.
fn further(mean: Quat, q: Quat, times: f32) -> Quat {
    let (axis, angle) = (mean.conjugate() * if q.dot(mean) < 0.0 { -q } else { q }).normalize().to_axis_angle();
    (mean * Quat::from_axis_angle(axis, angle * times)).normalize()
}

/// The bend of a limb's second bone against its first: the biped's bones lie along their own X.
fn bend(q: Quat) -> f32 {
    Vec3::X.angle_between(q * Vec3::X)
}

/// `q` with `more` bend, in the plane it bends in.
fn bent(q: Quat, more: f32) -> Quat {
    match Vec3::X.cross(q * Vec3::X).try_normalize() {
        Some(axis) => (Quat::from_axis_angle(axis, more) * q).normalize(),
        None => q,
    }
}

/// The sprint made of the run `clip` (`None`: no legs in it, or no time). `armed`: a weapon
/// is drawn, so the arms stay the clip's own.
pub(super) fn sprint_clip(clip: &Clip, skel: &PreparedSkeleton, armed: bool) -> Option<Sprint> {
    let (start, len) = (clip.start, clip.length());
    if len <= 0.0 {
        return None;
    }
    let steps = ((len * RESAMPLE_RATE).ceil() as usize).max(2);
    let times: Vec<f32> = (0..=steps).map(|k| start + len * k as f32 / steps as f32).collect();
    let track_of = |b: usize| clip.tracks.iter().find(|(n, _)| index(skel, n) == Some(b)).map(|(_, t)| t);
    let n = skel.names.len();
    let mut pose = Pose { skel, turns: Vec::with_capacity(n), places: Vec::with_capacity(n) };
    for b in 0..n {
        let (rest, track) = (skel.locals.get(b)?, track_of(b));
        pose.turns.push(times.iter().map(|&t| track.and_then(|tr| tr.rotation_at(t)).map_or(rest.rotation, quat)).collect());
        pose.places.push(times.iter().map(|&t| track.and_then(|tr| tr.translation.sample(t)).map_or(rest.translation, Vec3::from_array)).collect());
    }
    let bone = |name: &str| index(skel, name);
    let sides = |part: &str| [bone(&format!("Bip01 L {part}")), bone(&format!("Bip01 R {part}"))];
    let moves = |b: usize| track_of(b).is_some();
    let still = clip.accum_root.as_deref().and_then(bone);
    let feet: Vec<usize> = [sides("Foot"), sides("Toe0")].into_iter().flatten().flatten().collect();
    let body = bone("Bip01 NonAccum").filter(|&b| moves(b)).or_else(|| bone("Bip01 Pelvis").filter(|&b| moves(b)))?;
    let [Some(left), Some(right)] = sides("Thigh").map(|b| b.filter(|&b| moves(b))) else { return None };
    let run_low: Vec<Option<f32>> = (0..=steps).map(|k| pose.lowest(&feet, k, still).map(|f| f.1.z)).collect();
    let run_swept = pose.swept(&feet, still);

    let mut changed = vec![false; n];
    for b in [left, right] {
        let mean = average(&pose.turns[b])?;
        pose.turns[b].iter_mut().for_each(|q| *q = further(mean, *q, THIGH));
        changed[b] = true;
    }
    for b in sides("Calf").into_iter().flatten().filter(|&b| moves(b)) {
        let mean = pose.turns[b].iter().map(|&q| bend(q)).sum::<f32>() / (steps + 1) as f32;
        pose.turns[b].iter_mut().for_each(|q| *q = bent(*q, (bend(*q) - mean).max(0.0) * (KNEE - 1.0)));
        changed[b] = true;
    }
    if !armed {
        for b in sides("UpperArm").into_iter().flatten().filter(|&b| moves(b)) {
            let mean = average(&pose.turns[b])?;
            pose.turns[b].iter_mut().for_each(|q| *q = further(mean, *q, ARM));
            changed[b] = true;
        }
        for b in sides("Forearm").into_iter().flatten().filter(|&b| moves(b)) {
            let mean = pose.turns[b].iter().map(|&q| bend(q)).sum::<f32>() / (steps + 1) as f32;
            let more = (ELBOW - mean).clamp(0.0, MOST_ELBOW);
            pose.turns[b].iter_mut().for_each(|q| *q = bent(*q, more));
            changed[b] = true;
        }
    }
    // The chest ahead, about the body's own right, and the neck back.
    for (b, lean) in [(bone("Bip01 Spine"), -CHEST), (bone("Bip01 Neck1").or_else(|| bone("Bip01 Neck")), CHEST * NECK)] {
        let Some((b, parent)) = b.filter(|&b| moves(b)).and_then(|b| Some((b, skel.parents.get(b).copied().flatten()?))) else { continue };
        for k in 0..=steps {
            let over = pose.world(parent, k, still).0;
            pose.turns[b][k] = (over.conjugate() * Quat::from_rotation_x(lean) * over * pose.turns[b][k]).normalize();
        }
        changed[b] = true;
    }
    // The feet as low as the run's.
    let over = skel.parents.get(body).copied().flatten();
    for k in 0..=steps {
        let (Some(run), Some((_, now))) = (run_low[k], pose.lowest(&feet, k, still)) else { continue };
        let up = Vec3::Z * (run - now.z).clamp(-MOST_SHIFT, MOST_SHIFT);
        let turned = over.map_or(Quat::IDENTITY, |p| pose.world(p, k, still).0);
        pose.places[body][k] += turned.conjugate() * up;
    }
    let swept = pose.swept(&feet, still);
    let stride = if run_swept > 1.0 { (swept / run_swept).clamp(*STRIDE.start(), *STRIDE.end()) } else { 1.0 };

    let keys = |b: usize| Channel::Keys(Keys { kind: KeyKind::Linear, keys: continuous(times.iter().copied().zip(pose.turns[b].iter().copied())) });
    let tracks = clip
        .tracks
        .iter()
        .map(|(name, track)| {
            let Some(b) = index(skel, name).filter(|&b| changed[b] || b == body) else { return (name.clone(), track.clone()) };
            let mut t = (**track).clone();
            if changed[b] {
                (t.rotation, t.euler) = (keys(b), None);
            }
            if b == body {
                t.translation = Channel::Keys(Keys { kind: KeyKind::Linear, keys: times.iter().zip(&pose.places[b]).map(|(&at, p)| key(at, p.to_array())).collect() });
            }
            (name.clone(), Arc::new(t))
        })
        .collect();
    Some(Sprint { clip: Clip { tracks, ..clip.clone() }, stride })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fnv_nif::anim::TransformTrack;
    use bevy::prelude::Transform;
    use std::f32::consts::{FRAC_PI_2, TAU};

    const LEN: f32 = 0.7;
    /// The legs' and the arms' bones lie along X, turned down from the hips and the shoulders.
    const BONES: [(&str, Option<usize>); 15] = [
        ("Scene Root", None),
        ("Bip01", Some(0)),
        ("Bip01 NonAccum", Some(1)),
        ("Bip01 L Thigh", Some(2)),
        ("Bip01 L Calf", Some(3)),
        ("Bip01 L Foot", Some(4)),
        ("Bip01 R Thigh", Some(2)),
        ("Bip01 R Calf", Some(6)),
        ("Bip01 R Foot", Some(7)),
        ("Bip01 Spine", Some(2)),
        ("Bip01 Neck1", Some(9)),
        ("Bip01 L UpperArm", Some(9)),
        ("Bip01 L Forearm", Some(11)),
        ("Bip01 R UpperArm", Some(9)),
        ("Bip01 R Forearm", Some(13)),
    ];

    /// A turn from along X to straight down, swung `ahead` toward +Y.
    fn hanging(ahead: f32) -> Quat {
        Quat::from_rotation_x(ahead) * Quat::from_rotation_y(FRAC_PI_2)
    }

    /// A bend of the knee (back) or of the elbow (ahead) about the limb's own side.
    fn hinge(a: f32) -> Quat {
        Quat::from_rotation_z(a)
    }

    fn skeleton() -> PreparedSkeleton {
        let place = |i: usize| match BONES[i].0 {
            "Bip01 NonAccum" => Vec3::new(0.0, 0.0, 70.0),
            "Bip01 L Thigh" => Vec3::new(-7.0, 0.0, 0.0),
            "Bip01 R Thigh" => Vec3::new(7.0, 0.0, 0.0),
            n if n.ends_with("Calf") || n.ends_with("Foot") => Vec3::new(33.0, 0.0, 0.0),
            "Bip01 Spine" => Vec3::new(0.0, 0.0, 10.0),
            "Bip01 Neck1" => Vec3::new(0.0, 0.0, 30.0),
            n if n.ends_with("Forearm") => Vec3::new(18.0, 0.0, 0.0),
            n if n.ends_with("UpperArm") => Vec3::new(if n.contains(" L ") { -12.0 } else { 12.0 }, 0.0, 25.0),
            _ => Vec3::ZERO,
        };
        PreparedSkeleton {
            names: BONES.iter().map(|b| Some(b.0.to_string())).collect(),
            parents: BONES.iter().map(|b| b.1).collect(),
            locals: (0..BONES.len()).map(|i| Transform::from_translation(place(i))).collect(),
            by_name: BONES.iter().enumerate().map(|(i, b)| (b.0.to_string(), i)).collect(),
            ..Default::default()
        }
    }

    /// A run: each leg swings `swing` about straight down, the knees bend 0.2 to 1.2, the arms
    /// swing against the legs with the elbows at 0.9.
    fn run(swing: f32) -> Clip {
        let turning = |f: &dyn Fn(f32) -> Quat| {
            let keys = (0..=42).map(|k| (LEN * k as f32 / 42.0, f(TAU * k as f32 / 42.0)));
            Arc::new(TransformTrack { translation: Channel::Static(None), rotation: Channel::Keys(Keys { kind: KeyKind::Linear, keys: continuous(keys) }), euler: None, scale: Channel::Static(None), per_cycle: None })
        };
        let held = Arc::new(TransformTrack { translation: Channel::Static(Some([0.0, 0.0, 70.0])), rotation: Channel::Static(Some([1.0, 0.0, 0.0, 0.0])), euler: None, scale: Channel::Static(None), per_cycle: None });
        let mut tracks = vec![("Bip01 NonAccum".to_string(), held)];
        for (side, off) in [("L", 0.0), ("R", TAU / 2.0)] {
            tracks.push((format!("Bip01 {side} Thigh"), turning(&|a| hanging(swing * (a + off).sin()))));
            tracks.push((format!("Bip01 {side} Calf"), turning(&|a| hinge(-0.7 - 0.5 * (a + off).cos()))));
            tracks.push((format!("Bip01 {side} UpperArm"), turning(&|a| hanging(-0.3 * (a + off).sin()))));
            tracks.push((format!("Bip01 {side} Forearm"), turning(&|_| hinge(0.9))));
        }
        for b in ["Bip01 Spine", "Bip01 Neck1"] {
            tracks.push((b.to_string(), turning(&|_| Quat::IDENTITY)));
        }
        Clip {
            name: "run".into(),
            start: 0.0,
            stop: LEN,
            frequency: 1.0,
            cycle_type: 0,
            priorities: vec![0; tracks.len()],
            tracks,
            skipped: 0,
            accum_root: Some("Bip01".into()),
            text_keys: Vec::new(),
            visibility: Vec::new(),
            emitters: Vec::new(),
            materials: Vec::new(),
            free: Vec::new(),
            free_visibility: Vec::new(),
            lights: Vec::new(),
            head_track: None,
        }
    }

    fn posed<'a>(clip: &Clip, skel: &'a PreparedSkeleton) -> Pose<'a> {
        let at: Vec<f32> = (0..=42).map(|k| LEN * k as f32 / 42.0).collect();
        let track = |b: usize| clip.tracks.iter().find(|(n, _)| index(skel, n) == Some(b)).map(|(_, t)| t);
        Pose {
            skel,
            turns: (0..BONES.len()).map(|b| at.iter().map(|&t| track(b).and_then(|tr| tr.rotation_at(t)).map_or(Quat::IDENTITY, quat)).collect()).collect(),
            places: (0..BONES.len()).map(|b| at.iter().map(|&t| track(b).and_then(|tr| tr.translation.sample(t)).map_or(skel.locals[b].translation, Vec3::from_array)).collect()).collect(),
        }
    }

    const FEET: [usize; 2] = [5, 8];

    #[test]
    fn the_legs_swing_further_and_the_feet_stay_as_low_as_in_the_run() {
        let (skel, run) = (skeleton(), run(0.5));
        let made = sprint_clip(&run, &skel, false).unwrap();
        let (a, b) = (posed(&run, &skel), posed(&made.clip, &skel));
        let widest = |p: &Pose, bone: usize| p.turns[bone].iter().map(|&q| (q * Vec3::X).y.asin()).fold(0.0f32, f32::max);
        for thigh in [3, 6] {
            assert!((widest(&b, thigh) / widest(&a, thigh) - THIGH).abs() < 0.03, "{} to {}", widest(&a, thigh), widest(&b, thigh));
        }
        for k in 0..=42 {
            let (run, sprint) = (a.lowest(&FEET, k, Some(1)).unwrap().1.z, b.lowest(&FEET, k, Some(1)).unwrap().1.z);
            assert!((run - sprint).abs() < 0.3, "at step {k} the lowest foot is at {sprint}, not {run}");
        }
        // The step is as much longer as the feet say, and the cycle closes.
        let measured = b.swept(&FEET, Some(1)) / a.swept(&FEET, Some(1));
        assert!(made.stride > 1.1 && (made.stride - measured).abs() < 0.02, "stride {} against {measured}", made.stride);
        for (name, t) in &made.clip.tracks {
            let (first, last) = (quat(t.rotation_at(0.0).unwrap()), quat(t.rotation_at(LEN).unwrap()));
            assert!(first.angle_between(last) < 0.01, "{name} does not close");
        }
    }

    #[test]
    fn a_straight_leg_stays_as_straight_and_a_bent_knee_bends_further() {
        let (skel, run) = (skeleton(), run(0.5));
        let made = sprint_clip(&run, &skel, false).unwrap();
        let (a, b) = (posed(&run, &skel), posed(&made.clip, &skel));
        let bends = |p: &Pose| (p.turns[4].iter().map(|&q| bend(q)).fold(f32::MAX, f32::min), p.turns[4].iter().map(|&q| bend(q)).fold(0.0, f32::max));
        let ((low, high), (low_now, high_now)) = (bends(&a), bends(&b));
        assert!((low - low_now).abs() < 0.01, "the straight knee went from {low} to {low_now}");
        assert!(high_now > high + 0.1 && high_now < high + 0.15, "the bent knee went from {high} to {high_now}");
    }

    #[test]
    fn empty_hands_bend_at_the_elbow_and_a_drawn_weapon_keeps_its_arms() {
        let (skel, run) = (skeleton(), run(0.5));
        let free = sprint_clip(&run, &skel, false).unwrap();
        for forearm in [12, 14] {
            assert!(posed(&free.clip, &skel).turns[forearm].iter().all(|&q| (bend(q) - ELBOW).abs() < 0.02));
        }
        let armed = sprint_clip(&run, &skel, true).unwrap();
        for ((name, was), (_, now)) in run.tracks.iter().zip(&armed.clip.tracks) {
            let arm = name.contains("UpperArm") || name.contains("Forearm");
            assert_eq!(Arc::ptr_eq(was, now), arm, "{name}");
        }
    }

    #[test]
    fn the_chest_leans_ahead_and_the_head_looks_up_again() {
        let (skel, run) = (skeleton(), run(0.5));
        let p = posed(&sprint_clip(&run, &skel, true).unwrap().clip, &skel);
        let ahead = |b: usize| { let up = p.world(b, 7, Some(1)).0 * Vec3::Z; up.y.atan2(up.z) };
        assert!((ahead(9) - CHEST).abs() < 0.01, "the chest leans {}", ahead(9));
        assert!((ahead(10) - CHEST * (1.0 - NECK)).abs() < 0.01, "the neck leans {}", ahead(10));
    }

    #[test]
    fn a_clip_without_legs_makes_none_and_a_still_one_keeps_its_step() {
        let skel = skeleton();
        let mut none = run(0.5);
        none.tracks.retain(|(n, _)| !n.ends_with("Thigh"));
        none.priorities.truncate(none.tracks.len());
        assert!(sprint_clip(&none, &skel, false).is_none());
        let still = run(0.0);
        let stride = sprint_clip(&still, &skel, false).unwrap().stride;
        assert!(STRIDE.contains(&stride));
        assert!(sprint_clip(&Clip { stop: 0.0, ..run(0.5) }, &skel, false).is_none());
    }
}
