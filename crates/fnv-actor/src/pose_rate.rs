//! How often an actor gets a new pose, and what is drawn in between: far actors are
//! posed on every second, third or fourth frame and blended on the others. Pure and
//! deterministic: the engine measures distances, samples the clips and moves the bones.
//!
//! This is an NVForever design feature, not a parity target: every number here is a
//! design choice [design]. It is off unless asked for ([`Rates::default`] is
//! [`Rates::OFF`]): then every actor is posed on every frame, and what is drawn is what
//! was sampled, bit for bit.
//!
//! How it works:
//! - [`choose`] sorts the actors into bands by distance, by how many a band may hold and by
//!   importance. A band ends a little later for an actor already in it, so that nobody on a
//!   limit goes back and forth.
//! - [`due`] says whose turn it is on a frame. The turns are spread by the actor's id, so
//!   each frame has about the same work.
//! - [`Steps`] keeps an actor's last two poses. A pose sampled on frame `f` for `n` frames
//!   is reached on frame `f + n - 1`: what is drawn runs `n - 1` frames late, always by the
//!   same, and no clip has to be sampled ahead of its clock. With `n` = 1 nothing is late.
//!
//! The poses are the bones' own (relative to their parents), as the clips give them.

/// A bone's transform relative to its parent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bone {
    pub translation: [f32; 3],
    /// A unit quaternion, x y z w.
    pub rotation: [f32; 4],
    pub scale: f32,
}

impl Bone {
    pub const IDENTITY: Self = Self { translation: [0.0; 3], rotation: [0.0, 0.0, 0.0, 1.0], scale: 1.0 };

    /// The way from `self` to `to` at `f` (0 to 1): straight for the place and the size, the
    /// shorter way round for the turn. At 0 and 1 it is exactly the one or the other.
    pub fn blend(&self, to: &Self, f: f32) -> Self {
        if f <= 0.0 || self == to {
            return *self;
        }
        if f >= 1.0 {
            return *to;
        }
        let mix = |a: f32, b: f32| a + (b - a) * f;
        let (a, b) = (&self.rotation, &to.rotation);
        // q and -q are the same turn: the nearer of the two.
        let side = if a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>() < 0.0 { -1.0 } else { 1.0 };
        let q: [f32; 4] = std::array::from_fn(|i| mix(a[i], b[i] * side));
        let len = q.iter().map(|x| x * x).sum::<f32>().sqrt();
        Self {
            translation: std::array::from_fn(|i| mix(self.translation[i], to.translation[i])),
            // Two half turns apart from each other there is no shorter way and no length.
            rotation: if len > 1e-4 { q.map(|x| x / len) } else { *b },
            scale: mix(self.scale, to.scale),
        }
    }
}

/// How an actor is posed, nearest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Band {
    Near,
    Middle,
    Far,
    Farther,
    Farthest,
}

impl Band {
    pub const ALL: [Self; 5] = [Self::Near, Self::Middle, Self::Far, Self::Farther, Self::Farthest];

    fn nearer(self) -> Self {
        Self::ALL[(self as usize).saturating_sub(1)]
    }
}

/// The bands' limits and rates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rates {
    /// Where each band but the last ends, game units from the camera.
    pub limits: [f32; 4],
    /// The most actors each band but the last holds; the others go one band further.
    pub most: [usize; 4],
    /// A new pose on every how manieth frame, for each band, at 60 frames a second
    /// ([`Rates::for_frame`] for others).
    pub every: [u32; 5],
    /// How much later a band ends for an actor that is in it or nearer, as a share.
    pub hold: f32,
}

impl Rates {
    /// Every actor on every frame.
    pub const OFF: Self = Self { limits: [f32::INFINITY; 4], most: [usize::MAX; 4], every: [1; 5], hold: 0.0 };
    /// For crowds: at 60 frames a second every frame to about 10 m, then 30, 20 and 15 poses a
    /// second from about 10, 25 and 40 m (70 units a metre). Chosen so that the foot of a
    /// made-up walk or run is drawn less than two pixels from its place on a screen of 1440
    /// lines (`the_foot_stays_within_two_pixels`).
    pub const CROWD: Self = Self { limits: [700.0, 1750.0, 2800.0, 4200.0], most: [16, 64, 100, 200], every: [1, 2, 3, 4, 4], hold: 0.1 };

    /// The rates for frames of `seconds` (smoothed: a rate should not follow every hiccup):
    /// about as many poses a second as at 60 frames a second. A band posed on every frame
    /// stays so. The quarter keeps the rates of 60 from 57 to 63 frames a second.
    pub fn for_frame(&self, seconds: f32) -> Self {
        if !seconds.is_finite() || seconds <= 0.0 {
            return *self;
        }
        Self { every: self.every.map(|n| if n <= 1 { n } else { (n as f32 / (60.0 * seconds) + 0.25).clamp(1.0, 64.0) as u32 }), ..*self }
    }

    /// Frames from one pose to the next in `band`. A running actor's limbs move faster: it
    /// gets the rate of the next nearer band.
    pub fn interval(&self, band: Band, running: bool) -> u32 {
        self.every[if running { band.nearer() } else { band } as usize].max(1)
    }

    /// The band by distance alone. A distance that is no number counts as near: better a
    /// pose too many than an actor standing still.
    fn wanted(&self, distance: f32, before: Option<Band>) -> Band {
        if distance.is_nan() {
            return Band::Near;
        }
        let ends = |b: Band| self.limits[b as usize] * if before.is_some_and(|p| p <= b) { 1.0 + self.hold } else { 1.0 };
        Band::ALL[..4].iter().copied().find(|&b| distance <= ends(b)).unwrap_or(Band::Farthest)
    }
}

impl Default for Rates {
    fn default() -> Self {
        Self::OFF
    }
}

/// An actor to be sorted into a band.
#[derive(Clone, Copy, Debug)]
pub struct Candidate {
    /// Its reference: decides between equals and spreads the turns.
    pub id: u32,
    /// From the camera, game units.
    pub distance: f32,
    /// As drawn, game units: the larger of two actors at one distance goes first.
    pub height: f32,
    /// It talks, fights or is aimed at: near, wherever it stands.
    pub important: bool,
    pub before: Option<Band>,
}

/// The bands of `actors`, in their order. A full band keeps its important actors, then those
/// that look largest, and hands the others on. The order of `actors` does not matter.
pub fn choose(rates: &Rates, actors: &[Candidate]) -> Vec<Band> {
    let mut order: Vec<usize> = (0..actors.len()).collect();
    let small = |a: &Candidate| a.distance / a.height.max(1.0);
    order.sort_by(|&i, &j| {
        let (a, b) = (&actors[i], &actors[j]);
        b.important.cmp(&a.important).then(small(a).total_cmp(&small(b))).then(a.id.cmp(&b.id))
    });
    let mut held = [0usize; 4];
    let mut out = vec![Band::Farthest; actors.len()];
    for i in order {
        let a = &actors[i];
        let wanted = if a.important { Band::Near } else { rates.wanted(a.distance, a.before) };
        let band = Band::ALL[wanted as usize..].iter().copied().find(|&b| b == Band::Farthest || held[b as usize] < rates.most[b as usize]).unwrap_or(Band::Farthest);
        if let Some(n) = held.get_mut(band as usize) {
            *n += 1;
        }
        out[i] = band;
    }
    out
}

/// Whether the actor `id` gets a new pose on this frame, with one on every `interval`th.
pub fn due(frame: u64, id: u32, interval: u32) -> bool {
    interval <= 1 || (frame + u64::from(id)).is_multiple_of(u64::from(interval))
}

/// One node of [`Steps`].
#[derive(Clone, Copy, Debug)]
struct Node {
    /// What was drawn when the newest pose came.
    from: Bone,
    /// Where it goes: its place in the newest pose that names it.
    to: Bone,
    /// Whether it is drawn: named by the newest pose, or still on its way.
    drawn: bool,
}

/// An actor's last two poses, and what is drawn between them.
#[derive(Clone, Debug, Default)]
pub struct Steps {
    /// By node. None: a node no pose has named yet.
    nodes: Vec<Option<Node>>,
    /// The frame the newest pose came, and the frames it is reached in.
    at: Option<(u64, u32)>,
}

impl Steps {
    /// Whether a pose has to be sampled on this frame: on the actor's turn, and when the
    /// newest pose was reached on the frame before (its turns have moved with its rate) or
    /// there is none. So an actor in view never stands still between two poses.
    pub fn wants(&self, frame: u64, id: u32, interval: u32) -> bool {
        due(frame, id, interval) || self.at.is_none_or(|(at, n)| frame.saturating_sub(at) >= u64::from(n))
    }

    /// Whether frames went by without the pose [`Steps::wants`] asked for: the actor was out
    /// of view.
    fn missed(&self, frame: u64) -> bool {
        self.at.is_none_or(|(at, n)| frame.saturating_sub(at) > u64::from(n))
    }

    /// Take the pose sampled on `frame`, the next one being due in `interval` frames. A node it
    /// does not name goes to the end of its way and is then left alone, for whoever else moves
    /// it. After a gap there is nothing to blend from: the pose is drawn at once, and the next
    /// one is wanted on the next frame, to have a way to go.
    pub fn push(&mut self, frame: u64, interval: u32, pose: &[(usize, Bone)]) {
        let gap = self.missed(frame);
        // What was drawn last is where the way to the new pose begins, also when the rate
        // has just changed: so nothing jumps.
        let f = self.share(frame.saturating_sub(1));
        for n in self.nodes.iter_mut().flatten() {
            n.from = n.from.blend(&n.to, f);
            // After a gap the end of its way was perhaps never drawn: once more, then.
            n.drawn &= gap || n.from != n.to;
        }
        for &(i, bone) in pose {
            if i >= self.nodes.len() {
                self.nodes.resize(i + 1, None);
            }
            let from = self.nodes[i].filter(|_| !gap).map_or(bone, |n| n.from);
            self.nodes[i] = Some(Node { from, to: bone, drawn: true });
        }
        self.at = Some((frame, if gap { 1 } else { interval.max(1) }));
    }

    /// How far on the way to the newest pose `frame` is.
    fn share(&self, frame: u64) -> f32 {
        self.at.map_or(1.0, |(at, n)| ((frame.saturating_sub(at) + 1) as f32 / n as f32).min(1.0))
    }

    /// The bones to draw on `frame`, by node, added to `out`.
    pub fn drawn(&self, frame: u64, out: &mut Vec<(usize, Bone)>) {
        let f = self.share(frame);
        out.extend(self.nodes.iter().enumerate().filter_map(|(i, n)| n.as_ref().filter(|n| n.drawn).map(|n| (i, n.from.blend(&n.to, f)))));
    }

    /// Have the next pose drawn at once, as after a gap: there is no way from the last one to it
    /// (a node hangs from another one now).
    pub fn leap(&mut self) {
        self.at = None;
    }

    /// Forget the poses, the nodes too (another body).
    pub fn forget(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn actor(id: u32, distance: f32) -> Candidate {
        Candidate { id, distance, height: 128.0, important: false, before: None }
    }

    fn turn_x(angle: f32) -> [f32; 4] {
        [(angle / 2.0).sin(), 0.0, 0.0, (angle / 2.0).cos()]
    }

    fn at(x: f32) -> Bone {
        Bone { translation: [x, 0.0, 0.0], ..Bone::IDENTITY }
    }

    fn drawn(s: &Steps, frame: u64) -> Vec<(usize, Bone)> {
        let mut out = Vec::new();
        s.drawn(frame, &mut out);
        out
    }

    #[test]
    fn off_by_default_everyone_is_posed_on_every_frame() {
        let rates = Rates::default();
        assert_eq!(rates, Rates::OFF);
        let actors: Vec<_> = (0..300).map(|i| actor(i, 100.0 * i as f32)).collect();
        for (a, band) in actors.iter().zip(choose(&rates, &actors)) {
            assert!((0..8).all(|frame| due(frame, a.id, rates.interval(band, false))));
        }
    }

    #[test]
    fn a_pose_on_every_frame_is_drawn_as_it_was_sampled() {
        let mut s = Steps::default();
        for frame in 0..50u64 {
            let a = frame as f32 * 0.37;
            let pose = [(3, Bone { translation: [a.sin(), a, -a], rotation: turn_x(a), scale: 1.0 + a * 0.01 }), (0, at(a))];
            assert!(s.wants(frame, 7, 1));
            s.push(frame, 1, &pose);
            // Not nearly: the same bits.
            assert_eq!(drawn(&s, frame), [(0, pose[1].1), (3, pose[0].1)]);
        }
    }

    #[test]
    fn bands_end_where_they_say() {
        let r = Rates::CROWD;
        let band = |d| choose(&r, &[actor(1, d)])[0];
        assert_eq!([0.0, 700.0, 701.0, 1750.0, 2800.0, 4200.0, 4201.0].map(band), [Band::Near, Band::Near, Band::Middle, Band::Middle, Band::Far, Band::Farther, Band::Farthest]);
        assert_eq!(band(f32::INFINITY), Band::Farthest);
        assert_eq!(band(f32::NAN), Band::Near);
    }

    #[test]
    fn an_actor_on_a_limit_changes_its_band_once() {
        let (mut before, mut changes) = (Some(Band::Middle), 0);
        for k in 0..200 {
            let a = Candidate { before, ..actor(1, 700.0 + if k % 2 == 0 { -30.0 } else { 30.0 }) };
            let now = Some(choose(&Rates::CROWD, &[a])[0]);
            changes += u32::from(now != before);
            before = now;
        }
        assert_eq!((before, changes), (Some(Band::Near), 1));
    }

    #[test]
    fn a_full_band_keeps_those_that_look_largest() {
        let mut actors: Vec<_> = (0..60).map(|i| actor(i, 100.0 + 5.0 * i as f32)).collect();
        // Twice as far and three times as tall as the nearest.
        actors.push(Candidate { height: 384.0, ..actor(90, 200.0) });
        let bands = choose(&Rates::CROWD, &actors);
        assert_eq!(bands.iter().filter(|&&b| b == Band::Near).count(), 16);
        assert_eq!(bands[60], Band::Near);
        assert!(bands[..15].iter().all(|&b| b == Band::Near) && bands[15..60].iter().all(|&b| b == Band::Middle));
    }

    #[test]
    fn an_important_actor_is_near_wherever_it_stands() {
        let mut actors: Vec<_> = (0..40).map(|i| actor(i, 50.0)).collect();
        actors.push(Candidate { important: true, ..actor(99, 9000.0) });
        assert_eq!(choose(&Rates::CROWD, &actors)[40], Band::Near);
    }

    #[test]
    fn the_order_of_the_actors_does_not_matter() {
        let actors: Vec<_> = (0..500).map(|i| actor(i, (i * 37 % 90) as f32 * 70.0)).collect();
        let mut back = actors.clone();
        back.reverse();
        let mut bands = choose(&Rates::CROWD, &back);
        bands.reverse();
        assert_eq!(choose(&Rates::CROWD, &actors), bands);
    }

    #[test]
    fn the_work_is_even_over_the_frames() {
        let actors: Vec<_> = (0..500).map(|i| actor(0x10_0000 + i, 9.0 * i as f32)).collect();
        let bands = choose(&Rates::CROWD, &actors);
        let load: Vec<usize> = (0..48).map(|f| actors.iter().zip(&bands).filter(|(a, &b)| due(f, a.id, Rates::CROWD.interval(b, false))).count()).collect();
        let (least, most) = (load.iter().min().unwrap(), load.iter().max().unwrap());
        assert!(*most < 200, "{most} of 500 on one frame");
        assert!((most - least) * 10 <= *most, "{least} to {most}");
    }

    #[test]
    fn the_poses_a_second_do_not_follow_the_frame_rate() {
        let every = |rate: f32| Rates::CROWD.for_frame(1.0 / rate).every;
        assert_eq!([30.0, 57.0, 60.0, 63.0, 120.0].map(every), [[1, 1, 1, 2, 2], [1, 2, 3, 4, 4], [1, 2, 3, 4, 4], [1, 2, 3, 4, 4], [1, 4, 6, 8, 8]]);
        for rate in 30..=240u16 {
            for (now, n) in every(f32::from(rate)).iter().zip(Rates::CROWD.every).skip(1) {
                let share = f32::from(rate) / *now as f32 / (60.0 / n as f32);
                assert!(share > 0.85 && (share < 1.5 || *now == 1), "{rate}: {share} times the poses");
            }
            assert_eq!(Rates::OFF.for_frame(1.0 / f32::from(rate)), Rates::OFF);
        }
        assert!([0.0, -1.0, f32::NAN, f32::INFINITY].iter().all(|&s| Rates::CROWD.for_frame(s) == Rates::CROWD));
    }

    #[test]
    fn a_runner_gets_the_rate_of_the_nearer_band() {
        assert_eq!(Band::ALL.map(|b| Rates::CROWD.interval(b, true)), [1, 1, 2, 3, 4]);
        assert_eq!(Band::ALL.map(|b| Rates::CROWD.interval(b, false)), [1, 2, 3, 4, 4]);
    }

    /// Poses pushed on the actor's turns of a node that goes one unit a frame.
    #[test]
    fn what_is_drawn_is_late_by_the_same_on_every_frame() {
        for n in 1..=4u32 {
            let mut s = Steps::default();
            for frame in 0..40u64 {
                if s.wants(frame, 5, n) {
                    s.push(frame, n, &[(0, at(frame as f32))]);
                }
                if frame >= 2 * u64::from(n) {
                    let late = frame as f32 - drawn(&s, frame)[0].1.translation[0];
                    assert!((late - (n - 1) as f32).abs() < 1e-3, "{n}: {late} frames late on {frame}");
                }
            }
        }
    }

    #[test]
    fn a_change_of_rate_makes_no_jump() {
        // Every change of rate, on every frame of a turn.
        for (before, after, change) in (1..=4u32).flat_map(|a| (1..=4u32).flat_map(move |b| (20..32u64).map(move |c| (a, b, c)))) {
            let (mut s, mut last, mut poses) = (Steps::default(), None, 0);
            for frame in 0..60u64 {
                let n = if frame < change { before } else { after };
                if s.wants(frame, 0, n) {
                    s.push(frame, n, &[(0, at(frame as f32))]);
                    poses += u64::from(frame >= change);
                }
                let x = drawn(&s, frame)[0].1.translation[0];
                if let Some(last) = last {
                    // One a frame, and the lateness made up or fallen into at the change: it
                    // never stands still, and never leaps by more than the slower rate's turn.
                    let most = before.max(after) as f32;
                    assert!((0.249..=most + 1e-3).contains(&(x - last)), "{before} to {after} on {change}: {last} to {x} on {frame}");
                }
                last = Some(x);
            }
            // The turns are the actor's own again after one pose more.
            assert!(poses <= (60 - change).div_ceil(u64::from(after)) + 1, "{before} to {after} on {change}: {poses} poses");
            assert!((last.unwrap() - (59 - (after - 1)) as f32).abs() < 1e-3, "{before} to {after} on {change}: ends at {last:?}");
        }
    }

    #[test]
    fn an_actor_back_in_view_is_drawn_as_it_is_now() {
        let mut s = Steps::default();
        s.push(0, 4, &[(0, at(0.0))]);
        // One pose more at the start, then on its turns.
        assert!(s.wants(1, 0, 4));
        s.push(1, 4, &[(0, at(1.0))]);
        assert_eq!([2, 3, 4].map(|frame| s.wants(frame, 0, 4)), [false, false, true]);
        // Frames 2 to 49 out of view: nothing was sampled.
        assert!(!due(50, 1, 4) && s.wants(50, 1, 4), "not its turn, but it missed some");
        s.push(50, 4, &[(0, at(50.0))]);
        assert_eq!(drawn(&s, 50), [(0, at(50.0))]);
    }

    /// The nodes themselves: what is drawn on `frame` written to them.
    fn write(s: &Steps, frame: u64, nodes: &mut [f32]) {
        for (i, b) in drawn(s, frame) {
            nodes[i] = b.translation[0];
        }
    }

    #[test]
    fn a_node_a_pose_does_not_name_stays() {
        let (mut s, mut nodes) = (Steps::default(), [0.0; 3]);
        s.push(0, 2, &[(0, at(1.0)), (2, at(5.0))]);
        write(&s, 0, &mut nodes);
        s.push(1, 2, &[(0, at(3.0))]);
        write(&s, 1, &mut nodes);
        assert_eq!(nodes, [2.0, 0.0, 5.0]);
        // Something else moves it from now on: that is not written over.
        nodes[2] = 9.0;
        write(&s, 2, &mut nodes);
        assert_eq!(nodes, [3.0, 0.0, 9.0]);
        // Named again it sets off from where the poses left it.
        s.push(3, 2, &[(0, at(3.0)), (2, at(7.0))]);
        write(&s, 3, &mut nodes);
        assert_eq!(nodes, [3.0, 0.0, 6.0]);
        s.forget();
        assert!(drawn(&s, 4).is_empty() && s.wants(5, 0, 4));
    }

    #[test]
    fn a_node_left_on_its_way_gets_to_the_end_of_it() {
        let (mut s, mut nodes) = (Steps::default(), [0.0; 2]);
        s.push(0, 4, &[(0, at(0.0)), (1, at(0.0))]);
        s.push(1, 4, &[(0, at(4.0)), (1, at(8.0))]);
        write(&s, 1, &mut nodes);
        assert_eq!(nodes, [1.0, 2.0]);
        // The rate changes on the way, and the new pose does not name node 1 any more.
        s.push(2, 2, &[(0, at(5.0))]);
        write(&s, 2, &mut nodes);
        assert_eq!(nodes, [3.0, 5.0]);
        write(&s, 3, &mut nodes);
        assert_eq!(nodes, [5.0, 8.0]);
        s.push(4, 2, &[(0, at(5.0))]);
        assert_eq!(drawn(&s, 4), [(0, at(5.0))], "there, and left alone");
    }

    #[test]
    fn a_node_left_on_its_way_gets_to_the_end_of_it_over_a_gap_and_a_leap() {
        for leap in [false, true] {
            let (mut s, mut nodes) = (Steps::default(), [0.0; 2]);
            s.push(0, 4, &[(0, at(0.0)), (1, at(0.0))]);
            s.push(1, 4, &[(0, at(4.0)), (1, at(8.0))]);
            write(&s, 1, &mut nodes);
            assert_eq!(nodes, [1.0, 2.0]);
            // Nothing is drawn for a while, or the actor leaps on the next frame.
            let next = if leap { 2 } else { 50 };
            if leap {
                s.leap();
            }
            assert!(s.wants(next, 1, 4));
            s.push(next, 4, &[(0, at(9.0))]);
            write(&s, next, &mut nodes);
            assert_eq!(nodes, [9.0, 8.0], "leap {leap}");
            s.push(next + 1, 4, &[(0, at(9.0))]);
            assert_eq!(drawn(&s, next + 1).len(), 1);
        }
    }

    #[test]
    fn a_turn_goes_the_shorter_way_and_stays_a_turn() {
        let a = Bone { rotation: turn_x(0.1), ..Bone::IDENTITY };
        let b = Bone { rotation: turn_x(0.5).map(|x| -x), ..Bone::IDENTITY };
        let half = a.blend(&b, 0.5).rotation;
        for (x, want) in half.iter().zip(turn_x(0.3)) {
            assert!((x - want).abs() < 1e-3, "{half:?}");
        }
        assert!((half.iter().map(|x| x * x).sum::<f32>() - 1.0).abs() < 1e-5);
        let across = Bone::IDENTITY.blend(&Bone { rotation: [1.0, 0.0, 0.0, 0.0], ..Bone::IDENTITY }, 0.5).rotation;
        assert!(across.iter().all(|x| x.is_finite()));
    }

    /// Hip and knee of a made-up gait at `phase` (0 to 1), radians.
    fn gait(phase: f32, running: bool) -> [f32; 2] {
        let bump = |centre: f32, width: f32| (-(((phase - centre + 1.5).fract() - 0.5) / width).powi(2)).exp();
        let c = (TAU * phase).cos();
        let deg = if running { [10.0 + 38.0 * c, 15.0 + 25.0 * bump(0.12, 0.08) + 90.0 * bump(0.68, 0.13)] } else { [25.0 * c, 5.0 + 15.0 * bump(0.15, 0.08) + 58.0 * bump(0.73, 0.11)] };
        deg.map(f32::to_radians)
    }

    /// Where the foot hangs from the hip, metres, by the two bones' turns.
    fn foot(hip: &Bone, knee: &Bone) -> [f32; 2] {
        let angle = |b: &Bone| 2.0 * b.rotation[0].atan2(b.rotation[3]);
        let (h, k) = (angle(hip), angle(knee));
        [0.43 * (h.sin() + (h - k).sin()), -0.43 * (h.cos() + (h - k).cos())]
    }

    #[test]
    fn the_foot_stays_within_two_pixels() {
        // A pixel of 1440 lines at a vertical field of view of 59.8 degrees is 0.8 mm for
        // each metre of distance.
        let pixel = |units: f32| units / 70.0 * 0.0008;
        for running in [false, true] {
            let stride = if running { 0.7 } else { 1.1 };
            for band in [Band::Middle, Band::Far, Band::Farther, Band::Farthest] {
                let n = Rates::CROWD.interval(band, running);
                // The turns fall elsewhere in the stride for each start.
                let worst = (0..20).flat_map(|start| {
                    let pose = move |frame: f32| gait(((frame / 60.0 + start as f32 * 0.0037) / stride).fract(), running).map(|a| Bone { rotation: turn_x(a), ..Bone::IDENTITY });
                    let mut s = Steps::default();
                    (0..400u64).filter_map(move |frame| {
                        if s.wants(frame, 0, n) {
                            let [hip, knee] = pose(frame as f32);
                            s.push(frame, n, &[(0, hip), (1, knee)]);
                        }
                        let d = drawn(&s, frame);
                        // Against the pose of the moment that is drawn, `n - 1` frames ago.
                        let [hip, knee] = pose(frame.checked_sub(u64::from(n) - 1)? as f32);
                        let (a, b) = (foot(&d[0].1, &d[1].1), foot(&hip, &knee));
                        (frame > 8).then(|| (a[0] - b[0]).hypot(a[1] - b[1]))
                    })
                }).fold(0.0, f32::max);
                let px = worst / pixel(Rates::CROWD.limits[band as usize - 1]);
                assert!(px < 2.0, "{band:?}, running {running}: {px} pixels");
                assert!(n == 1 || px > 0.05, "{band:?}, running {running}: {px} pixels, is anything blended?");
            }
        }
    }
}
