use super::*;
use crate::Reservation;
use nvf_rtgi::{prepare, solve, Cull, Instance, Material, Mesh, SceneInput, SceneLimits};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

fn config() -> EntryConfig {
    EntryConfig {
        gather: GatherConfig { rays: 32, spacing: 1.0, emission: 0.375, ..Default::default() },
        offset: 0.3,
        ..EntryConfig::new(Instant::now() + Duration::from_secs(120))
    }
}

/// Closed boxes half a spacing beyond the named grid planes. The second box can be one cell.
fn scene(boxes: &[(Place, Place)]) -> PreparedScene {
    let mut input = SceneInput::default();
    for &(lo, hi) in boxes {
        let positions = (0..8).map(|i| std::array::from_fn(|k| {
            if i & (1 << k) == 0 { lo[k] as f32 - 0.5 } else { hi[k] as f32 + 0.5 }
        })).collect();
        let sides = [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]];
        let indices = sides.iter().flat_map(|[a, b, c, d]| [*a, *b, *c, *a, *c, *d]).collect();
        let mesh = input.meshes.len();
        input.instances.push(Instance { mesh, material: mesh, world_from_local: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] });
        input.meshes.push(Mesh { positions, indices, ..Default::default() });
        input.materials.push(Material { base: [0.6, 0.25, 0.8, 1.0], double_sided: true, cull: Cull::None, unlit: mesh == 0, ..Default::default() });
    }
    prepare(input, &SceneLimits::default(), 1, &|| false).unwrap()
}

#[test]
fn cpu_waves_pack_the_reference_bytes_and_counts() {
    let cfg = config();
    let boxes = [([-2, -1, 0], [1, 1, 2]), ([4, 0, 0], [5, 1, 1])];
    let light = LightState { ambient: V3([0.2; 3]), lamps: vec![nvf_rtgi::Lamp { position: V3::new(5.0, 1.0, 0.0), range: 8.0, display: V3([0.8; 3]), cone: None }], ..Default::default() };
    for n in 1..=2 {
        let world = scene(&boxes[..n]);
        let seeds = Seeds::at(boxes[..n].iter().map(|(p, _)| V3(p.map(|k| k as f32))).collect());
        let budget = Budget::default();
        let entry = enter(&world, &light, &seeds, &cfg, &mut CpuWaves::default(), &budget, &|| false).unwrap();
        let reference = solve(&world, &light, &seeds, &cfg.solve(), &|| false).unwrap();
        let v = entry.volume;
        assert_eq!(v.rgba16f_le, reference.rgba16f_le);
        assert_eq!((v.low, v.dimensions, v.atlas, v.counts, v.coverage), (reference.low, reference.dimensions, reference.atlas, reference.counts, reference.coverage));
        assert_eq!(entry.reached.reached, reference.points().unwrap().iter().map(|p| p.place).collect::<BTreeSet<_>>());
        assert!(entry.peak_bytes >= v.rgba16f_le.len() as u64);
        assert_eq!(budget.usage().held, v.rgba16f_le.len() as u64);
        drop(entry.atlas_reservation);
        assert_eq!(budget.usage().held, 0);

        let fit_cfg = FitConfig { emission: reference.emission, offset: reference.offset, share: 0.4, groups: 32, ..Default::default() };
        let cfg = EntryConfig { fit: Some(fit_cfg), ..cfg };
        let (_, fitted) = enter_and_fit(&world, &light, &seeds, &cfg, &mut CpuWaves::default(), &budget, &|| false).unwrap();
        assert_eq!(fitted, fit(&world, &light, &reference, &seeds, &fit_cfg, &|| false).unwrap());
    }
}

/// A closed room with a lamp near one end, its walls reflecting `a`, and what an entry of `further` bounces after the
/// first leaves there.
fn bounced(a: f32, further: u32) -> Entered {
    let mut input = SceneInput::default();
    let (lo, hi) = ([-0.5, -0.5, -0.5], [6.5, 2.5, 2.5]);
    let positions = (0..8).map(|i| std::array::from_fn(|k| if i & (1 << k) == 0 { lo[k] } else { hi[k] })).collect();
    let sides = [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]];
    let indices = sides.iter().flat_map(|[a, b, c, d]| [*a, *b, *c, *a, *c, *d]).collect();
    input.instances.push(Instance { mesh: 0, material: 0, world_from_local: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] });
    input.meshes.push(Mesh { positions, indices, ..Default::default() });
    input.materials.push(Material { base: [a, a, a, 1.0], double_sided: true, cull: Cull::None, ..Default::default() });
    let world = prepare(input, &SceneLimits::default(), 1, &|| false).unwrap();
    let light = LightState { source: nvf_rtgi::Source::Physical, lamps: vec![nvf_rtgi::Lamp { position: V3::new(1.0, 1.0, 1.0), range: 8.0, display: V3([1.0; 3]), cone: None }], ..Default::default() };
    let base = config();
    let cfg = EntryConfig { gather: GatherConfig { rays: 128, ..base.gather }, further, ..base };
    enter(&world, &light, &Seeds::at(vec![V3::ZERO]), &cfg, &mut CpuWaves::default(), &Budget::default(), &|| false).unwrap()
}

/// The green light of each point: its mean over the directions, and its slope along x, y and z.
fn green(v: &SolvedVolume) -> Vec<[f32; 4]> {
    let half = |b: &[u8]| {
        let h = i32::from(u16::from_le_bytes([b[0], b[1]]));
        let (e, m) = (h >> 10 & 31, (h & 1023) as f32);
        assert!(e < 31, "a number");
        let size = if e == 0 { m * 2f32.powi(-24) } else { (1024.0 + m) * 2f32.powi(e - 25) };
        if h & 0x8000 == 0 { size } else { -size }
    };
    let [x, y, _] = v.atlas.map(|k| k as usize);
    let at = |t: [u32; 3], slab: u32| (((t[2] + slab * v.slab_step()) as usize * y + t[1] as usize) * x + t[0] as usize) * 8 + 2;
    v.points().unwrap().iter().map(|p| std::array::from_fn(|s| half(&v.rgba16f_le[at(p.texel, s as u32)..]))).collect()
}

/// Every bounce after the first adds light, and less than the walls let through of what the one before added, so that
/// the whole stays below the first over what the walls take: it can not blow up. 0 of them is the entry as it was.
#[test]
fn further_bounces_add_less_each_time() {
    let one = bounced(0.5, 0);
    assert_eq!((&one.further, one.timings.further < one.timings.moments), (&Further::default(), true));
    // The most a surface at the point may be lit, whichever way it faces.
    let facing = |c: [f32; 4]| c[0] + (c[1] * c[1] + c[2] * c[2] + c[3] * c[3]).sqrt();
    let most = |v: &[f32]| v.iter().copied().fold(0.0, f32::max);
    for a in [0.1f32, 0.5, 0.8] {
        let rounds: Vec<_> = (0..=6).map(|n| bounced(a, n)).collect();
        let light: Vec<_> = rounds.iter().map(|r| green(&r.volume)).collect();
        let first = most(&light[0].iter().map(|c| facing(*c)).collect::<Vec<_>>());
        // Half floats round a light of `first` by at most a 2,048th of it, on both sides of a difference.
        let rounding = first / 512.0;
        let mut before = first;
        for (n, pair) in light.windows(2).enumerate() {
            assert_eq!(rounds[n + 1].further, Further { bounces: n as u32 + 1, stopped: None });
            let adds: Vec<[f32; 4]> = pair[1].iter().zip(&pair[0]).map(|(b, a)| std::array::from_fn(|k| b[k] - a[k])).collect();
            assert!(adds.iter().all(|d| d[0] >= -rounding), "{a}, bounce {}: {adds:?}", n + 2);
            // Light of at most 1 from everywhere, kept as a mean and a slope, lights a surface with 9/8 at the most.
            let add = most(&adds.iter().map(|d| facing(*d)).collect::<Vec<_>>());
            assert!(add <= 1.125 * a * before + rounding, "{a}, bounce {}: {add} after {before}, the first {first}", n + 2);
            before = add;
        }
        let means = |n: usize| most(&light[n].iter().map(|c| c[0]).collect::<Vec<_>>());
        assert!(means(6) > means(0) && means(6) <= first / (1.0 - a), "{a}: {} becomes {}, the first {first}", means(0), means(6));
    }
    // Black walls send nothing on.
    assert_eq!(bounced(0.0, 3).volume.rgba16f_le, bounced(0.0, 0).volume.rgba16f_le);
}

/// The driver's bounces are the solver's: each is `fed_gathered` in the volume of the one before.
#[test]
fn further_bounces_are_the_solvers() {
    let boxes = [([-2, -1, 0], [1, 1, 2]), ([4, 0, 0], [5, 1, 1])];
    let light = LightState { ambient: V3([0.2; 3]), lamps: vec![nvf_rtgi::Lamp { position: V3::new(5.0, 1.0, 0.0), range: 8.0, display: V3([0.8; 3]), cone: None }], ..Default::default() };
    let world = scene(&boxes);
    let seeds = Seeds::at(boxes.iter().map(|(p, _)| V3(p.map(|k| k as f32))).collect());
    let cfg = EntryConfig { further: 2, ..config() };
    let entry = enter(&world, &light, &seeds, &cfg, &mut CpuWaves::default(), &Budget::default(), &|| false).unwrap();
    let mut volume = solve(&world, &light, &seeds, &cfg.solve(), &|| false).unwrap();
    let first = volume.rgba16f_le.clone();
    let points: Vec<_> = volume.points().unwrap();
    let at: Vec<_> = points.iter().map(|p| p.position).collect();
    for _ in 0..2 {
        let probes = fed_gathered(&world, &light, &Reader::new(&volume).unwrap(), &at, &directions(cfg.gather.rays), &cfg.gather, false, &|| false).unwrap();
        let lit = points.iter().map(|p| p.place).zip(probes.into_iter().map(|p| p.moments)).collect();
        volume = SolvedVolume::of_points(&lit, volume.coverage, &cfg.solve()).unwrap();
    }
    assert_eq!(entry.volume.rgba16f_le, volume.rgba16f_le);
    assert_ne!(entry.volume.rgba16f_le, first);
    assert_eq!((entry.further, entry.volume.counts), (Further { bounces: 2, stopped: None }, volume.counts));
}

/// The CPU's waves, whose bounce number `at` fails as `how` says.
struct Fails {
    cpu: CpuWaves,
    left: u32,
    how: Cause,
}

impl Waves for Fails {
    fn prepare(&mut self, room: &EntryRoom<'_>) -> Result<(), Refusal> {
        self.cpu.prepare(room)
    }

    fn reach(&mut self, room: &mut EntryRoom<'_>, places: &[Place], points: &[V3]) -> Result<Vec<[u32; 2]>, Failed> {
        self.cpu.reach(room, places, points)
    }

    fn moments(&mut self, room: &mut EntryRoom<'_>, points: &[V3]) -> Result<Vec<Moments>, Failed> {
        self.cpu.moments(room, points)
    }

    fn again(&mut self, room: &mut EntryRoom<'_>, points: &[V3], last: &SolvedVolume) -> Result<Vec<Moments>, Failed> {
        if self.left == 0 {
            return Err(room.refuse(Refusal { stage: "further", reason: self.how.clone() }));
        }
        self.left -= 1;
        self.cpu.again(room, points, last)
    }
}

/// A bounce that cannot be made leaves the volume of the one before; only a visit that is over is refused.
#[test]
fn a_bounce_that_fails_leaves_the_volume_before_it() {
    let world = scene(&[([0; 3], [2; 3])]);
    let (seeds, light) = (Seeds::at(vec![V3::ZERO]), LightState { ambient: V3([0.5; 3]), ..Default::default() });
    let go = |further, left, how: Cause| enter(&world, &light, &seeds, &EntryConfig { further, ..config() }, &mut Fails { cpu: CpuWaves::default(), left, how }, &Budget::default(), &|| false);
    let full = Cause::Budget { what: "last volume", held: 1, bytes: 2, ceiling: 2 };
    for (how, said) in [(full.clone(), "further: 1 bytes held plus 2 for last volume exceeds 2"), (Cause::Device("lost".into()), "further: lost")] {
        for left in 0..2 {
            let cut = go(3, left, how.clone()).unwrap();
            assert_eq!(cut.further, Further { bounces: left, stopped: Some(said.into()) });
            assert_eq!(cut.volume.rgba16f_le, go(left, left, how.clone()).unwrap().volume.rgba16f_le);
        }
    }
    for how in [Cause::Deadline, Cause::Solver(Failed::Cancelled)] {
        assert_eq!(go(3, 1, how.clone()).unwrap_err(), Refusal { stage: "further", reason: how });
    }
    // Waves that know no further bounce: the one there is, and why.
    let entry = enter(&world, &light, &seeds, &EntryConfig { further: 2, ..config() }, &mut Count::default(), &Budget::default(), &|| false).unwrap();
    assert_eq!((entry.further.bounces, entry.further.stopped.is_some()), (0, true));
}

#[test]
fn a_bounce_is_begun_only_with_time_for_it() {
    let ms = Duration::from_millis;
    assert!(time_for(ms(400), ms(100)) && !time_for(ms(399), ms(100)) && !time_for(ms(0), ms(1)));
    assert!(!time_for(Duration::from_secs(1), Duration::MAX));
}

#[derive(Default)]
struct Count {
    asked: usize,
    lit: usize,
    short: Option<&'static str>,
}

impl Waves for Count {
    fn reach(&mut self, _: &mut EntryRoom<'_>, places: &[Place], points: &[V3]) -> Result<Vec<[u32; 2]>, Failed> {
        assert_eq!(places.len(), points.len());
        self.asked += places.len();
        assert!(self.asked <= POINTS, "issued an over-limit wave");
        Ok(vec![[1, 0]; points.len() - usize::from(self.short == Some("reach"))])
    }

    fn moments(&mut self, _: &mut EntryRoom<'_>, points: &[V3]) -> Result<Vec<Moments>, Failed> {
        self.lit += points.len();
        Ok(vec![Moments::default(); points.len() - usize::from(self.short == Some("moments"))])
    }
}

#[test]
fn the_extra_candidate_is_refused_before_its_wave() {
    let world = scene(&[([0; 3], [63, 31, 31]), ([66, 0, 0], [66, 0, 0])]);
    let go = |seeds, waves: &mut Count| enter(&world, &LightState::default(), &Seeds::at(seeds), &config(), waves, &Budget::default(), &|| false);
    let mut exact = Count::default();
    let full = go(vec![V3::ZERO], &mut exact).unwrap();
    assert_eq!((exact.asked, exact.lit, full.reached.classified), (POINTS, POINTS, POINTS));
    // The extra seed reaches one point in its own closed box. The far corner of the large box
    // would now need classification number 65,537. The flood never calls the backend for it.
    let mut over = Count::default();
    let refused = go(vec![V3::ZERO, V3::new(66.0, 0.0, 0.0)], &mut over).unwrap_err();
    assert_eq!(refused, Refusal::solver("reach", Failed::Unavailable(Reason::TooManyPoints { limit: POINTS })));
    assert_eq!((over.asked, over.lit), (POINTS, 0));
}

/// The places asked for on each grid, by its spacing.
#[derive(Default)]
struct Grids(Vec<(f32, usize)>);

impl Waves for Grids {
    fn reach(&mut self, room: &mut EntryRoom<'_>, _: &[Place], points: &[V3]) -> Result<Vec<[u32; 2]>, Failed> {
        let spacing = room.config.gather.spacing;
        if self.0.last().is_none_or(|(s, _)| *s != spacing) {
            self.0.push((spacing, 0));
        }
        let asked = &mut self.0.last_mut().unwrap().1;
        *asked += points.len();
        assert!(*asked <= POINTS, "an over-limit wave on the grid of {spacing}");
        Ok(vec![[1, 0]; points.len()])
    }

    fn moments(&mut self, _: &mut EntryRoom<'_>, points: &[V3]) -> Result<Vec<Moments>, Failed> {
        Ok(vec![Moments::default(); points.len()])
    }
}

/// A room of too many points is refused as ever where a wider grid is not asked for; asked for, it is entered on the
/// first that holds it, its points and its reads' offset that grid's.
#[test]
fn a_room_of_too_many_points_is_entered_on_a_wider_grid() {
    let world = scene(&[([0; 3], [159, 45, 40])]);
    let go = |wider, waves: &mut Grids| enter(&world, &LightState::default(), &Seeds::at(vec![V3::ZERO]), &EntryConfig { wider, ..config() }, waves, &Budget::default(), &|| false);
    let limit = Refusal::solver("reach", Failed::Unavailable(Reason::TooManyPoints { limit: POINTS }));
    assert_eq!(go(false, &mut Grids::default()).unwrap_err(), limit);
    let mut waves = Grids::default();
    let entry = go(true, &mut waves).unwrap();
    assert_eq!(entry.finer, [(1.0, limit.clone()), (1.5, limit)]);
    assert_eq!(waves.0.iter().map(|g| g.0).collect::<Vec<_>>(), [1.0, 1.5, 2.0]);
    let v = &entry.volume;
    assert_eq!((v.spacing, v.offset, v.dimensions, v.low, v.origin), (2.0, 0.6, [80, 23, 21], [0; 3], [0.0; 3]));
    assert_eq!((entry.reached.reached.len(), entry.reached.spacing, waves.0[2].1), (80 * 23 * 21, 2.0, 80 * 23 * 21));
}

/// Too large an atlas asks for a wider grid too; where none of them holds the room, the last one's reason is told.
#[test]
fn an_atlas_too_large_asks_for_a_wider_grid() {
    let go = |side: i32| {
        let world = scene(&[([0; 3], [0; 3]), ([side; 3], [side; 3])]);
        let budget = Budget::default();
        let done = enter(&world, &LightState::default(), &Seeds::at(vec![V3::ZERO, V3([side as f32; 3])]), &EntryConfig { wider: true, ..config() }, &mut Grids::default(), &budget, &|| false);
        (done.map(|e| (e.volume.spacing, e.finer.len(), e.reached.reached.len())), budget.usage().held)
    };
    assert_eq!(go(180), (Ok((2.0, 2, 2)), 0));
    let (refused, held) = go(600);
    assert!(matches!(refused, Err(Refusal { stage: "pack", reason: Cause::Solver(Failed::Unavailable(Reason::TooManyBytes { limit: ATLAS_BYTES, .. })) })), "{refused:?}");
    assert_eq!(held, 0);
}

/// A room its own grid holds is the same to the bit, asked for or not; and nothing else asks for a wider grid.
#[test]
fn a_room_that_fits_keeps_its_grid() {
    let world = scene(&[([0; 3], [4, 2, 2])]);
    let light = LightState { lamps: vec![nvf_rtgi::Lamp { position: V3::new(1.0, 1.0, 1.0), range: 8.0, display: V3([0.8; 3]), cone: None }], ..Default::default() };
    let go = |wider, seeds| enter(&world, &light, &seeds, &EntryConfig { wider, ..config() }, &mut CpuWaves::default(), &Budget::default(), &|| false);
    let (a, b) = (go(false, Seeds::at(vec![V3::ZERO])).unwrap(), go(true, Seeds::at(vec![V3::ZERO])).unwrap());
    assert_eq!((&a.volume.rgba16f_le, a.volume.spacing, a.volume.offset), (&b.volume.rgba16f_le, b.volume.spacing, b.volume.offset));
    assert!(a.finer.is_empty() && b.finer.is_empty());
    let outside = || Seeds::at(vec![V3::new(500.0, 0.0, 0.0)]);
    assert_eq!(go(true, outside()).unwrap_err(), go(false, outside()).unwrap_err());
}

/// On a wider grid the fit reads with that grid's offset, whatever the fit that was asked for says.
#[test]
fn the_fit_reads_with_the_wider_grids_offset() {
    let world = scene(&[([0; 3], [0; 3]), ([180; 3], [180; 3])]);
    let light = LightState { ambient: V3([0.2; 3]), lamps: vec![nvf_rtgi::Lamp { position: V3::ZERO, range: 8.0, display: V3([0.8; 3]), cone: None }], ..Default::default() };
    let seeds = Seeds::at(vec![V3::ZERO, V3([180.0; 3])]);
    let asked = FitConfig { emission: 0.375, offset: 0.3, groups: 8, ..Default::default() };
    let cfg = EntryConfig { wider: true, fit: Some(asked), ..config() };
    let (entry, fitted) = enter_and_fit(&world, &light, &seeds, &cfg, &mut CpuWaves::default(), &Budget::default(), &|| false).unwrap();
    assert_eq!((entry.volume.spacing, entry.volume.offset), (2.0, 0.6));
    assert_eq!(fitted, fit(&world, &light, &entry.volume, &seeds, &FitConfig { offset: 0.6, ..asked }, &|| false).unwrap());
}

#[test]
fn wrong_lengths_are_internal_and_expired_work_never_starts() {
    let world = scene(&[([0; 3], [2; 3])]);
    let budget = Budget::default();
    for stage in ["reach", "moments"] {
        let mut waves = Count { short: Some(stage), ..Default::default() };
        let failed = enter(&world, &LightState::default(), &Seeds::at(vec![V3::ZERO]), &config(), &mut waves, &budget, &|| false).unwrap_err();
        assert_eq!(failed, Refusal::solver(stage, Failed::Internal));
        assert_eq!(budget.usage().held, 0);
    }
    let mut waves = Count::default();
    let cfg = EntryConfig { deadline: Instant::now(), ..config() };
    let failed = enter(&world, &LightState::default(), &Seeds::default(), &cfg, &mut waves, &budget, &|| false).unwrap_err();
    assert_eq!(failed, Refusal { stage: "prepare", reason: Cause::Deadline });
    assert_eq!(waves.asked, 0);
}

#[test]
fn sparse_atlas_and_total_budget_are_independent_limits() {
    let input = |side| {
        (scene(&[([0; 3], [0; 3]), ([side; 3], [side; 3])]), Seeds::at(vec![V3::ZERO, V3([side as f32; 3])]))
    };
    let (world, seeds) = input(110);
    let budget = Budget::default();
    let mut waves = Count::default();
    let why = enter(&world, &LightState::default(), &seeds, &config(), &mut waves, &budget, &|| false).unwrap_err();
    assert!(matches!(why, Refusal { stage: "pack", reason: Cause::Solver(Failed::Unavailable(Reason::TooManyBytes { limit: ATLAS_BYTES, .. })) }));
    assert_eq!(budget.usage().held, 0);
    assert_eq!(waves.lit, 0);
    let (world, seeds) = input(2);
    let budget = Budget::new(100);
    let why = enter(&world, &LightState::default(), &seeds, &config(), &mut waves, &budget, &|| false).unwrap_err();
    assert!(matches!(why, Refusal { stage: "pack", reason: Cause::Budget { what: "atlas", .. } }));
    assert_eq!(waves.lit, 0);
    assert_eq!(budget.usage().held, 0);
}

struct Interrupted<'a> {
    stage: &'static str,
    cancelled: &'a AtomicBool,
    tables: Option<Reservation>,
}

impl Interrupted<'_> {
    fn at(&self, stage: &'static str) {
        if self.stage == stage {
            self.cancelled.store(true, Ordering::Relaxed);
        }
    }
}

impl Waves for Interrupted<'_> {
    fn prepare(&mut self, job: &EntryRoom<'_>) -> Result<(), Refusal> {
        self.tables = Some(job.budget.reserve("test tables", 128)?);
        self.at("prepare");
        Ok(())
    }

    fn reach(&mut self, _: &mut EntryRoom<'_>, _: &[Place], points: &[V3]) -> Result<Vec<[u32; 2]>, Failed> {
        self.at("reach");
        Ok(vec![[1, 0]; points.len()])
    }

    fn moments(&mut self, _: &mut EntryRoom<'_>, points: &[V3]) -> Result<Vec<Moments>, Failed> {
        self.at("moments");
        Ok(vec![Moments::default(); points.len()])
    }

    fn release(&mut self) { self.tables = None; }
}

#[test]
fn cancellation_releases_every_stage() {
    let world = scene(&[([0; 3], [2; 3])]);
    let (seeds, cfg, light) = (Seeds::at(vec![V3::ZERO]), config(), LightState::default());
    for stage in ["prepare", "reach", "moments", "pack"] {
        let budget = Budget::default();
        let flag = AtomicBool::new(false);
        let mut waves = Interrupted { stage, cancelled: &flag, tables: None };
        let cancel = || flag.load(Ordering::Relaxed) || (stage == "pack" && budget.stages().contains_key("pack"));
        let refused = enter_and_fit(&world, &light, &seeds, &cfg, &mut waves, &budget, &cancel).unwrap_err();
        assert_eq!(refused, Refusal::solver(stage, Failed::Cancelled));
        assert!(budget.usage().peak >= 128);
        assert!(budget.stages().values().all(|u| u.held == 0));
    }
    // Measure the single-threaded prefix, then interrupt inside the fit's own checks.
    let budget = Budget::default();
    let calls = AtomicUsize::new(0);
    enter(&world, &light, &seeds, &cfg, &mut Count::default(), &budget, &|| { calls.fetch_add(1, Ordering::Relaxed); false }).unwrap();
    let before_fit = calls.swap(0, Ordering::Relaxed);
    let cancel = || calls.fetch_add(1, Ordering::Relaxed) > before_fit;
    let refused = enter_and_fit(&world, &light, &seeds, &cfg, &mut Count::default(), &budget, &cancel).unwrap_err();
    assert_eq!(refused, Refusal::solver("fit", Failed::Cancelled));
    assert_eq!(budget.usage().held, 0);
}

/// The CPU oracle, with what the driver asks of it at the end.
#[derive(Default)]
struct Watched {
    cpu: CpuWaves,
    ends: Vec<&'static str>,
    fail: bool,
    /// Set while keeping.
    cancel: Arc<AtomicBool>,
}

impl Waves for Watched {
    fn prepare(&mut self, room: &EntryRoom<'_>) -> Result<(), Refusal> {
        self.cpu.prepare(room)
    }

    fn reach(&mut self, room: &mut EntryRoom<'_>, places: &[Place], points: &[V3]) -> Result<Vec<[u32; 2]>, Failed> {
        self.cpu.reach(room, places, points)
    }

    fn moments(&mut self, room: &mut EntryRoom<'_>, points: &[V3]) -> Result<Vec<Moments>, Failed> {
        if self.fail { Err(Failed::Internal) } else { self.cpu.moments(room, points) }
    }

    fn release(&mut self) { self.ends.push("release"); }

    fn keep(&mut self, reached: &ReachedBy, volume: &SolvedVolume) -> Result<Kept, String> {
        self.ends.push("keep");
        self.cancel.store(true, Ordering::Relaxed);
        assert_eq!(volume.counts.reached, reached.reached.len());
        self.cpu.keep(reached, volume)
    }
}

#[test]
fn a_room_is_kept_on_success_and_released_on_refusal() {
    let world = scene(&[([0; 3], [2; 3])]);
    let (seeds, light) = (Seeds::at(vec![V3::ZERO]), LightState::default());
    let mut waves = Watched::default();
    let entry = enter(&world, &light, &seeds, &config(), &mut waves, &Budget::default(), &|| false).unwrap();
    assert_eq!((waves.ends.as_slice(), entry.kept.unwrap_err().as_str()), (&["keep"][..], "these waves keep nothing"));
    let mut waves = Watched { fail: true, ..Default::default() };
    let refused = enter(&world, &light, &seeds, &config(), &mut waves, &Budget::default(), &|| false).unwrap_err();
    assert_eq!((waves.ends.as_slice(), refused), (&["release"][..], Refusal::solver("moments", Failed::Internal)));
    // Cancelled once the atlas is reserved: released, never kept.
    let budget = Budget::default();
    let mut waves = Watched::default();
    let cancel = || budget.stages().contains_key("pack") && budget.usage().held > 0;
    let refused = enter(&world, &light, &seeds, &config(), &mut waves, &budget, &cancel).unwrap_err();
    assert_eq!((waves.ends.as_slice(), refused.stage), (&["release"][..], "pack"));
    // Cancelled while keeping: refused after it.
    let mut waves = Watched::default();
    let flag = waves.cancel.clone();
    let refused = enter(&world, &light, &seeds, &config(), &mut waves, &Budget::default(), &|| flag.load(Ordering::Relaxed)).unwrap_err();
    assert_eq!((waves.ends.as_slice(), refused), (&["keep"][..], Refusal::solver("pack", Failed::Cancelled)));
}
