//! Fewer new poses for people far away: the rates and the blending of `fnv_actor::pose_rate`
//! on the actors of [`crate::locomotion::drive`] (an NVForever design feature, not a parity
//! item; off unless `NVF_ACTOR_POSE_RATE=1`).
//!
//! Most of what an animated person costs is sampling its clips. [`pace`] sorts everybody into
//! bands by distance, a frame's work ahead of `drive`, and leaves on each actor how often it
//! is posed ([`Paced`]). `drive` goes on choosing the clips and moving their clocks on every
//! frame (their sounds, events and hits keep their time); only the sampling waits for the
//! actor's turn, and on the frames between the bones are blended from pose to pose. What
//! runs after `drive` and adds to the pose (feet on the ground, turned heads, lips) finds
//! every bone written on every frame, as without this.
//!
//! - **Who matters** ([`matters`]) is posed as if it stood close: whoever speaks or listens,
//!   fights, or is being hit. There are only so many places near
//!   (`fnv_actor::pose_rate::Rates::most`), which the nearest of them get.
//! - **The dead** and the knocked out are posed as before: their pose is held anyway.
//! - **A weapon that changes the bone it hangs from** (drawn, put away) has its place told
//!   anew: that pose is drawn at once ([`Paced::sample_into`]).
//!
//! An actor without [`Paced`] is posed on every frame, straight from its clips. With both
//! switches off no actor has one.
//!
//! **Whom nobody sees** (a second switch, `NVF_ACTOR_UNSEEN_POSES=1`): an actor out of the view
//! and out of every shadow map gets a new pose twice a second ([`UNSEEN`]), and its bones stay
//! as they are in between. They hang from the actor's root, which goes on moving. The clocks
//! of its clips run on, so do its sounds. The pose now and then is for those that read a bone
//! of somebody behind the player: the hit shapes (`limbs.rs`), the eyes others look at
//! (`head_look.rs`), the chest others shoot at (`use_weapon.rs`). Posed as if seen, wherever
//! it is ([`Views::sees`]): who matters, as above (so a shot leaves the muzzle where the gun
//! is); who stands close to the eye; who carries a light, for that shows in the view; who is
//! about to come into the view ([`MARGIN`]). Whether a shape was drawn, in any view or shadow
//! map, is Bevy's own answer of the last frame (`ViewVisibility`).

use crate::attack_anims::CombatPose;
use crate::limbs::ActorRig;
use crate::locomotion::{Flinch, Locomotion};
use bevy::ecs::entity::EntityHashSet;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use fnv_actor::locomotion::Move;
use fnv_actor::pose_rate::{choose, due, Band, Bone, Candidate, Rates, Steps};
use nvf_assets::anim_play::BlendPlayer;
use nvf_play::script::ScriptState;
use std::collections::HashSet;

/// Whether a switch's value asks for it.
fn asked_for(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}

/// What is switched on.
#[derive(Resource, Clone, Copy)]
struct Switches {
    /// `NVF_ACTOR_POSE_RATE`: fewer poses far away.
    rate: bool,
    /// `NVF_ACTOR_UNSEEN_POSES`: hardly any for whom nobody sees.
    unseen: bool,
}

/// Seconds from one pose to the next of an actor nobody sees [design].
const UNSEEN: f32 = 0.5;

/// Up to this far from the eye an actor counts as seen, game units (5 m): it may be hit or
/// looked at in the next moment.
const CLOSE: f32 = 350.0;

/// How far outside the view an actor still counts as seen, radians: the view turns by less
/// than that in a frame, unless it is torn round or cut to another place (then the first
/// frame shows the last pose).
const MARGIN: f32 = 0.26;

/// Seconds over which the length of a frame is averaged: a rate should not follow a hiccup.
const STEADY: f32 = 0.5;

/// Height of a person, game units, before the scale of its reference: of two actors at one
/// distance the larger keeps its place near [design: creatures count as people].
const PERSON: f32 = 128.0;

pub struct PosePacePlugin;

impl Plugin for PosePacePlugin {
    fn build(&self, app: &mut App) {
        let on = |name: &str| asked_for(std::env::var(name).ok().as_deref());
        let switches = Switches { rate: on("NVF_ACTOR_POSE_RATE"), unseen: on("NVF_ACTOR_UNSEEN_POSES") };
        if switches.rate {
            info!("pose rate: people far away get fewer new poses, blended in between (NVF_ACTOR_POSE_RATE)");
        }
        if switches.unseen {
            info!("pose rate: people nobody sees get a new pose every {UNSEEN} s (NVF_ACTOR_UNSEEN_POSES)");
        }
        if switches.rate || switches.unseen {
            app.insert_resource(switches).init_resource::<Clock>().add_systems(Update, pace.after(nvf_play::PlaySet::Scripts).before(crate::locomotion::drive));
        }
    }
}

/// The frames counted, and how long they take on average (seconds, by the wall clock: in slow
/// motion as many pictures are drawn).
#[derive(Resource)]
struct Clock {
    frame: u64,
    seconds: f32,
}

impl Default for Clock {
    fn default() -> Self {
        Self { frame: 0, seconds: 1.0 / 60.0 }
    }
}

impl Clock {
    fn tick(&mut self, seconds: f32) {
        self.frame += 1;
        // A long stall counts as a tenth of a second.
        let s = seconds.clamp(0.0, 0.1);
        self.seconds += (s - self.seconds) * (s / STEADY);
    }
}

/// What [`Paced::sample_into`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Posed {
    /// Sampled this many tracks.
    Sampled(usize),
    /// Blended between two poses.
    Between,
    /// Nothing: nobody sees it.
    Unseen,
}

/// On an actor's root: how often it is posed, and its last two poses.
#[derive(Component)]
pub struct Paced {
    /// Its reference, which spreads the turns.
    id: u32,
    band: Option<Band>,
    /// This frame, and the frames from one new pose to the next ([`pace`]).
    frame: u64,
    interval: u32,
    /// Nobody sees it: posed on its turns only, and nothing is written in between.
    unseen: bool,
    /// Whether it has a rate of its own while it is seen ([`Switches::rate`]); if not, its
    /// clips are drawn as they are sampled.
    blended: bool,
    steps: Steps,
    /// What the poses are of: the body's first node, and the node its weapon hangs from.
    of: (Option<Entity>, Option<usize>),
    /// Kept for its memory.
    bones: Vec<(usize, Bone)>,
}

impl Paced {
    fn new(id: u32, frame: u64, blended: bool) -> Self {
        Self { id, band: None, frame, interval: 1, unseen: false, blended, steps: Steps::default(), of: (None, None), bones: Vec::new() }
    }

    /// Whether nobody sees the actor on this frame.
    pub fn unseen(&self) -> bool {
        self.unseen
    }

    /// [`BlendPlayer::sample_into`] when it is the actor's turn, and on every frame its bones
    /// between its last two poses added to `out`, unless nobody sees it. `hangs` is the node
    /// its weapon hangs from now: when that changes, or the body does, there is nothing to
    /// blend from, and a new pose is due at once.
    pub fn sample_into(&mut self, player: &mut BlendPlayer, hangs: Option<usize>, scratch: &mut Vec<(usize, Transform)>, out: &mut Vec<(Entity, Transform)>) -> Posed {
        let of = (player.nodes.first().copied(), hangs);
        let other = of != self.of;
        if self.unseen && !other && !due(self.frame, self.id, self.interval) {
            return Posed::Unseen;
        }
        if !self.blended {
            self.of = of;
            return Posed::Sampled(player.sample_into(scratch, out));
        }
        if of.0 != self.of.0 {
            self.steps.forget();
        } else if other || self.unseen {
            self.steps.leap();
        }
        self.of = of;
        let sampled = self.steps.wants(self.frame, self.id, self.interval).then(|| {
            let n = player.sample(scratch);
            self.bones.clear();
            self.bones.extend(scratch.iter().map(|(i, t)| (*i, bone(t))));
            self.steps.push(self.frame, self.interval, &self.bones);
            n
        });
        self.bones.clear();
        self.steps.drawn(self.frame, &mut self.bones);
        out.extend(self.bones.iter().filter_map(|(i, b)| player.nodes.get(*i).map(|e| (*e, transform(b)))));
        sampled.map_or(Posed::Between, Posed::Sampled)
    }
}

/// The clips scale a bone alike in all directions.
fn bone(t: &Transform) -> Bone {
    Bone { translation: t.translation.to_array(), rotation: t.rotation.to_array(), scale: t.scale.x }
}

fn transform(b: &Bone) -> Transform {
    Transform { translation: Vec3::from_array(b.translation), rotation: Quat::from_array(b.rotation), scale: Vec3::splat(b.scale) }
}

/// Whether an actor is posed as if it stood close, wherever it stands: it speaks or listens
/// (`talks`), fights, or a hit shows on it.
fn matters(talks: bool, pose: Option<&CombatPose>, flinch: Option<&Flinch>, now: f32) -> bool {
    let fights = pose.is_some_and(|p| p.fighting || p.attack.is_some());
    let hit = flinch.is_some_and(|f| now - f.at < f.clip.clip.length());
    talks || fights || hit
}

type Lamp = Or<(With<PointLight>, With<SpotLight>)>;

/// Who is seen.
#[derive(SystemParam)]
struct Views<'w, 's> {
    eye: Query<'w, 's, (&'static GlobalTransform, &'static Projection), crate::fly::WorldCamera>,
    children: Query<'w, 's, &'static Children>,
    shapes: Query<'w, 's, &'static ViewVisibility, With<Mesh3d>>,
    lights: Query<'w, 's, Entity, Lamp>,
    parents: Query<'w, 's, &'static ChildOf>,
}

impl Views<'_, '_> {
    /// Everything a light hangs from.
    fn lit(&self) -> EntityHashSet {
        self.lights.iter().flat_map(|l| self.parents.iter_ancestors(l)).collect()
    }

    /// Whether an actor is seen, or its shadow, or soon will be: its root, where that is, and
    /// its height; `lit` is [`Views::lit`].
    fn sees(&self, root: Entity, at: Vec3, height: f32, lit: &EntityHashSet) -> bool {
        let Ok((eye, projection)) = self.eye.single() else { return true };
        let to = at - eye.translation();
        let distance = to.length();
        if distance <= CLOSE || lit.contains(&root) {
            return true;
        }
        let Projection::Perspective(p) = projection else { return true };
        // The cone round the view's corners, wider by the actor's own size.
        let corner = ((p.fov * 0.5).tan() * p.aspect_ratio.hypot(1.0)).atan();
        let half = corner + MARGIN + (height / distance).atan();
        if to.dot(*eye.forward()) >= distance * half.min(std::f32::consts::PI).cos() {
            return true;
        }
        // Its shapes hang from its root; a body all of parts on its bones (a robot) has none
        // there, and is taken for seen.
        let mut shapes = self.children.get(root).into_iter().flatten().filter_map(|&c| self.shapes.get(c).ok()).peekable();
        shapes.peek().is_none() || shapes.any(|v| v.get())
    }
}

/// Whether the move is a run: its limbs go faster, so it is posed more often.
fn runs(mv: Move) -> bool {
    matches!(mv, Move::FastForward | Move::FastBackward | Move::FastLeft | Move::FastRight)
}

/// What [`pace`] reads and writes of an actor.
type PacedActor = (Entity, &'static ActorRig, &'static GlobalTransform, &'static Locomotion, Option<&'static CombatPose>, Option<&'static Flinch>, Option<&'static mut Paced>);

/// Tell every actor how often it is posed, by where it stood when the last frame was drawn.
#[allow(clippy::too_many_arguments)]
fn pace(
    mut commands: Commands,
    (time, real): (Res<Time>, Res<Time<Real>>),
    script: Option<Res<ScriptState>>,
    on: Res<Switches>,
    views: Views,
    cameras: Query<(&Camera, &Projection), With<Camera3d>>,
    mut clock: ResMut<Clock>,
    mut actors: Query<PacedActor, With<BlendPlayer>>,
) {
    clock.tick(real.delta_secs());
    // Without a view into the world everybody is posed on every frame.
    let (eye, rates) = match views.eye.single() {
        Ok((e, _)) if on.rate => (e.translation(), Rates::CROWD.for_frame(clock.seconds)),
        _ => (Vec3::ZERO, Rates::OFF),
    };
    let zoom = nvf_assets::far_detail::view_zoom(cameras.iter());
    let lit = if on.unseen { views.lit() } else { default() };
    let unseen_interval = (UNSEEN / clock.seconds).round().clamp(1.0, 1000.0) as u32;
    let game = script.as_ref().and_then(|s| s.rt.as_ref()).map(|rt| &rt.game);
    let talking: HashSet<u32> = game.map_or_else(HashSet::new, |g| g.facings().iter().map(|f| f.who.0).chain(g.dialogue_actor().map(|a| a.0)).collect());
    let now = time.elapsed_secs();
    let mut items: Vec<_> = actors.iter_mut().collect();
    let (candidates, unseen): (Vec<Candidate>, Vec<bool>) = items
        .iter()
        .map(|(root, rig, at, _, pose, flinch, paced)| {
            let height = PERSON * at.scale().y;
            let important = matters(talking.contains(&rig.reference), *pose, *flinch, now);
            let unseen = on.unseen && !important && !views.sees(*root, at.translation(), height, &lit);
            // Whom nobody sees takes no place near from another.
            let distance = if unseen { f32::INFINITY } else { eye.distance(at.translation()) / zoom };
            (Candidate { id: rig.reference, distance, height, important, before: paced.as_ref().and_then(|p| p.band) }, unseen)
        })
        .unzip();
    for (((entity, rig, _, lo, _, _, paced), band), unseen) in items.iter_mut().zip(choose(&rates, &candidates)).zip(unseen) {
        match paced {
            Some(p) => {
                p.id = rig.reference;
                p.band = Some(band);
                p.frame = clock.frame;
                p.unseen = unseen;
                p.interval = if unseen { unseen_interval } else { rates.interval(band, runs(lo.blend.cur.mv)) };
            }
            None => {
                commands.entity(*entity).try_insert(Paced::new(rig.reference, clock.frame, on.rate));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::system::RunSystemOnce;
    use nvf_assets::anim_play::{BoundClip, Clip, Layer};
    use std::sync::Arc;
    use std::time::Duration;

    /// A clip one second long that moves one node (`node` of the skeleton) by ten units.
    fn clip(node: usize) -> Arc<BoundClip> {
        use fnv_nif::anim::{Channel, TransformTrack};
        let track = Arc::new(TransformTrack { translation: Channel::Static(Some([10.0, 0.0, 0.0])), rotation: Channel::Static(None), euler: None, scale: Channel::Static(None), per_cycle: None });
        let clip = Clip {
            name: String::new(), start: 0.0, stop: 1.0, frequency: 1.0, cycle_type: 0, tracks: Vec::new(), priorities: Vec::new(), skipped: 0, accum_root: None, text_keys: Vec::new(), visibility: Vec::new(), emitters: Vec::new(), materials: Vec::new(), free: Vec::new(), head_track: None, free_visibility: Vec::new(), lights: Vec::new(),
        };
        Arc::new(BoundClip { clip: Arc::new(clip), tracks: vec![(node, track, 30)], root: None, root_track: None, carried: None, hold_xy: None, drifts: None, unbound: Default::default() })
    }

    /// A player of two nodes at the identity, and the nodes.
    fn body(world: &mut World) -> (BlendPlayer, Entity, Entity) {
        let (a, b) = (world.spawn_empty().id(), world.spawn_empty().id());
        (BlendPlayer::new(vec![a, b], Arc::new(vec![Transform::IDENTITY; 2])), a, b)
    }

    /// Where the clip of node 0 is laid on with `weight`, node 0 is drawn at ten times that.
    fn show(player: &mut BlendPlayer, clip: &Arc<BoundClip>, weight: f32) {
        player.layers = Default::default();
        player.layers[0] = Some(Layer { clip: clip.clone(), phase: 0.0, weight });
    }

    #[test]
    fn off_unless_asked_for() {
        assert_eq!([None, Some(""), Some("0"), Some("on"), Some("1"), Some(" 1 ")].map(asked_for), [false, false, false, false, true, true]);
    }

    #[test]
    fn on_every_frame_the_bones_are_those_of_the_clips() {
        let mut world = World::new();
        let ((mut plain, ..), clip) = (body(&mut world), clip(0));
        let mut player = BlendPlayer::new(plain.nodes.clone(), plain.bind.clone());
        let (mut p, mut scratch) = (Paced::new(3, 0, true), Vec::new());
        for frame in 0..30u64 {
            // Laid on more and more, then off: its node goes back to its bind place once.
            for player in [&mut plain, &mut player] {
                show(player, &clip, 0.05 * frame as f32);
                if frame > 20 {
                    player.layers[0] = None;
                }
            }
            let (mut want, mut got) = (Vec::new(), Vec::new());
            let n = plain.sample_into(&mut scratch, &mut want);
            p.frame = frame;
            assert_eq!(p.sample_into(&mut player, None, &mut scratch, &mut got), Posed::Sampled(n));
            assert_eq!(got, want, "frame {frame}");
        }
    }

    #[test]
    fn between_its_turns_an_actor_moves_and_nothing_is_sampled() {
        let mut world = World::new();
        let ((mut player, node, _), clip) = (body(&mut world), clip(0));
        let (mut p, mut scratch, mut last, mut sampled) = (Paced::new(0, 0, true), Vec::new(), 0.0, 0);
        p.interval = 4;
        for frame in 0..40u64 {
            show(&mut player, &clip, 0.025 * (frame + 1) as f32);
            let mut out = Vec::new();
            p.frame = frame;
            let n = p.sample_into(&mut player, None, &mut scratch, &mut out);
            let &[(e, t)] = out.as_slice() else { panic!("{out:?}") };
            assert_eq!(e, node);
            if frame >= 8 {
                assert_eq!(n != Posed::Between, frame % 4 == 0);
                sampled += u32::from(n != Posed::Between);
                assert!((t.translation.x - last - 0.25).abs() < 1e-3, "{last} to {} on {frame}", t.translation.x);
            }
            last = t.translation.x;
        }
        assert_eq!(sampled, 8);
    }

    #[test]
    fn an_actor_nobody_sees_is_left_as_it_is_but_now_and_then() {
        // With a rate of its own while it is seen, and without.
        for blended in [true, false] {
            unseen_now_and_then(blended);
        }
    }

    fn unseen_now_and_then(blended: bool) {
        let mut world = World::new();
        let ((mut player, ..), clip) = (body(&mut world), clip(0));
        let (mut p, mut scratch) = (Paced::new(0, 0, blended), Vec::new());
        let mut at = |p: &mut Paced, frame: u64, hangs: usize| {
            // On frame 25 at 2.5 units, and so on.
            show(&mut player, &clip, 0.01 * frame as f32);
            p.frame = frame;
            let mut out = Vec::new();
            let posed = p.sample_into(&mut player, Some(hangs), &mut scratch, &mut out);
            (posed, out.first().map(|(_, t)| (t.translation.x * 10.0).round() / 10.0))
        };
        let turns = if blended { 4 } else { 1 };
        p.interval = turns;
        for frame in 1..=9 {
            assert!(at(&mut p, frame, 0).1.is_some());
        }
        (p.unseen, p.interval) = (true, 30);
        for frame in 10..=70 {
            let want = if frame % 30 == 0 { (Posed::Sampled(1), Some(0.1 * frame as f32)) } else { (Posed::Unseen, None) };
            let (posed, x) = at(&mut p, frame, 0);
            assert_eq!(posed, want.0, "frame {frame}");
            assert!(x.zip(want.1).is_none_or(|(a, b)| (a - b).abs() < 0.051) && x.is_some() == want.1.is_some(), "{x:?} on {frame}");
        }
        assert_eq!(at(&mut p, 71, 1), (Posed::Sampled(1), Some(7.1)), "its weapon hangs elsewhere: at once");
        assert_eq!(at(&mut p, 72, 1), (Posed::Unseen, None));
        // Seen again: as it is now, and from then on its turns.
        (p.unseen, p.interval) = (false, turns);
        assert_eq!(at(&mut p, 75, 1), (Posed::Sampled(1), Some(7.5)));
        assert_eq!(at(&mut p, 76, 1).0, Posed::Sampled(1));
        assert_eq!(at(&mut p, 77, 1).0, if blended { Posed::Between } else { Posed::Sampled(1) });
    }

    #[test]
    fn a_weapon_in_another_place_and_another_body_are_drawn_at_once() {
        let mut world = World::new();
        let ((mut player, ..), clip) = (body(&mut world), clip(0));
        let (mut p, mut scratch) = (Paced::new(0, 0, true), Vec::new());
        p.interval = 4;
        let mut at = |p: &mut Paced, player: &mut BlendPlayer, frame: u64, hangs: usize, weight: f32| {
            show(player, &clip, weight);
            p.frame = frame;
            let mut out = Vec::new();
            p.sample_into(player, Some(hangs), &mut scratch, &mut out);
            out[0].1.translation.x
        };
        for frame in 0..=8 {
            assert_eq!(at(&mut p, &mut player, frame, 0, 0.5), 5.0);
        }
        // Not its turn: it stays, and the way to the new pose begins on the next one.
        assert_eq!(at(&mut p, &mut player, 9, 0, 1.0), 5.0);
        assert_eq!(at(&mut p, &mut player, 10, 1, 1.0), 10.0, "the weapon went to the hand");
        let (mut other, ..) = body(&mut world);
        assert_eq!(at(&mut p, &mut other, 11, 1, 0.25), 2.5, "another body");
    }

    /// The people at `distances` along the view, 60 frames a second for `frames`: each one's
    /// frames from pose to pose.
    fn paced(distances: &[f32], frames: u32, zoomed: bool, fighter: Option<usize>) -> Vec<u32> {
        let mut world = view(Switches { rate: true, unseen: false }, zoomed);
        for (i, &d) in distances.iter().enumerate() {
            person(&mut world, i as u32, Vec3::new(0.0, 0.0, -d), fighter == Some(i));
        }
        run(&mut world, frames);
        let mut seen: Vec<_> = world.query::<(&ActorRig, &Paced)>().iter(&world).map(|(r, p)| (r.reference, p.interval)).collect();
        seen.sort_unstable();
        seen.into_iter().map(|(_, n)| n).collect()
    }

    /// A world with an eye at the origin that looks along -z.
    fn view(on: Switches, zoomed: bool) -> World {
        let mut world = World::new();
        world.insert_resource(on);
        world.init_resource::<Clock>();
        world.init_resource::<Time>();
        world.init_resource::<Time<Real>>();
        let fov = if zoomed { 0.14 } else { 1.04 };
        world.spawn((
            Camera3d::default(),
            Camera::default(),
            Projection::Perspective(PerspectiveProjection { fov, ..default() }),
            GlobalTransform::IDENTITY,
            crate::fly::FlyCam { yaw: 0.0, pitch: 0.0, speed: 0.0 },
        ));
        world
    }

    fn person(world: &mut World, reference: u32, at: Vec3, fighting: bool) -> Entity {
        let (player, ..) = body(world);
        let rig = ActorRig { reference, base: 8, body: 8, skeleton: String::new(), skel: default(), nodes: vec![], base_scale: 1.0 };
        let lo = Locomotion::new(Arc::new(default()), 0.0);
        let pose = CombatPose { fighting, ..default() };
        world.spawn((player, rig, lo, pose, GlobalTransform::from_translation(at))).id()
    }

    fn run(world: &mut World, frames: u32) {
        for _ in 0..frames {
            world.resource_mut::<Time<Real>>().advance_by(Duration::from_secs_f64(1.0 / 60.0));
            world.run_system_once(pace).unwrap();
        }
    }

    #[test]
    fn nobody_sees_who_is_out_of_the_view_and_out_of_the_shadows() {
        let mut world = view(Switches { rate: false, unseen: true }, false);
        let behind = Vec3::new(0.0, 0.0, 1000.0);
        // Everybody but the last has a shape that nothing has drawn.
        let shape = |world: &mut World, root: Entity, drawn: ViewVisibility| {
            let e = world.spawn((Mesh3d::default(), drawn)).id();
            world.entity_mut(root).add_child(e);
        };
        let mut add = |id: u32, at: Vec3, fighting: bool, drawn: Option<ViewVisibility>| {
            let e = person(&mut world, id, at, fighting);
            if let Some(d) = drawn {
                shape(&mut world, e, ViewVisibility::default());
                shape(&mut world, e, d);
            }
            e
        };
        let hidden = Some(ViewVisibility::default());
        let expected = [
            ("behind", add(0, behind, false, hidden), true),
            ("ahead", add(1, -behind, false, hidden), false),
            // The corner of the view is 49 degrees off its middle, 64 with the margin.
            ("beside the view", add(2, Vec3::new(1500.0, 0.0, -1000.0), false, hidden), false),
            ("far to the side", add(3, Vec3::new(1500.0, 0.0, 0.0), false, hidden), true),
            ("its shadow is drawn", add(4, behind, false, Some(ViewVisibility::VISIBLE)), false),
            ("close behind", add(5, Vec3::new(0.0, 0.0, 300.0), false, hidden), false),
            ("in a fight", add(6, behind, true, hidden), false),
            ("with a lamp", add(7, behind, false, hidden), false),
            ("a robot of loose parts", add(8, behind, false, None), false),
        ];
        let lamp = world.spawn(PointLight::default()).id();
        let hand = world.spawn_empty().add_child(lamp).id();
        world.entity_mut(expected[7].1).add_child(hand);
        run(&mut world, 3);
        for (who, e, unseen) in expected {
            let p = world.get::<Paced>(e).unwrap();
            assert_eq!((p.unseen(), p.interval), (unseen, if unseen { 30 } else { 1 }), "{who}");
        }
    }

    #[test]
    fn the_far_get_fewer_poses_and_a_zoom_brings_them_near() {
        let far = [100.0, 1000.0, 2000.0, 3000.0, 9000.0];
        assert_eq!(paced(&far, 5, false, None), [1, 2, 3, 4, 4]);
        assert_eq!(paced(&far, 5, true, None), [1, 1, 1, 1, 2]);
    }

    #[test]
    fn a_fighter_is_posed_on_every_frame_wherever_it_stands() {
        assert_eq!(paced(&[3000.0, 3000.0], 5, false, Some(1)), [4, 1]);
    }

    #[test]
    fn a_stall_changes_the_average_only_a_little() {
        let mut c = Clock::default();
        for _ in 0..600 {
            c.tick(1.0 / 60.0);
        }
        assert!((c.seconds * 60.0 - 1.0).abs() < 1e-3);
        c.tick(3.0);
        assert!(c.seconds < 0.04, "{}", c.seconds);
        for _ in 0..600 {
            c.tick(1.0 / 120.0);
        }
        assert!((c.seconds * 120.0 - 1.0).abs() < 0.05, "{}", c.seconds);
        assert_eq!(c.frame, 1201);
    }
}
