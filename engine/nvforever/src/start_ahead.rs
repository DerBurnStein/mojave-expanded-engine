//! What `main()` begins as soon as the plugins are open, each on a thread of its own
//! (`nvf_base::ahead`) [design]: while the world's index is built, and after it, and while
//! the window and the graphics device come up. With a large map (112,000 navmeshes, 30
//! million triangles) these tables took 20 s and more one after the other.
//!
//! A table is waited for where it is needed: the navigation graph only when everything else
//! of the app stands ([`crate::nav::Later`]).

use crate::furniture::FurnitureRecords;
use crate::nav::GraphBuilt;
use crate::world::WorldData;
use crate::GameData;
use fnv_actor::{ActorForms, RaceHairEyeMerge};
use fnv_esm::{LoadOrder, Schema};
use fnv_nav::NavRecords;
use nvf_play::ahead::Ahead;

/// What this run will need.
pub struct Wants {
    /// The play mode's own tables.
    pub play: bool,
    /// The actors' looks, merged this way.
    pub actors: Option<RaceHairEyeMerge>,
    /// People who walk: the navigation graph.
    pub walkers: bool,
}

/// What was begun, for `main()` to take where it needs it.
#[derive(Default)]
pub struct Begun {
    play: bool,
    pub actors: Option<Ahead<ActorForms>>,
    pub furniture: Option<Ahead<FurnitureRecords>>,
    records: Option<Ahead<NavRecords>>,
    pub graph: Option<Ahead<GraphBuilt>>,
}

impl Begun {
    /// What needs the plugins only.
    pub fn with_plugins(wants: Wants, lo: &'static LoadOrder<'static>, schema: &'static Schema) -> Begun {
        if wants.play {
            nvf_play::ahead::read_records(lo, schema);
        }
        Begun {
            play: wants.play,
            actors: wants.actors.map(|merge| Ahead::begin("actors", move || ActorForms::build_with_race_merge(lo, schema, merge))),
            furniture: wants.play.then(|| Ahead::begin("furniture", move || FurnitureRecords::read(lo, schema))),
            records: wants.walkers.then(|| Ahead::begin("navmeshes", move || NavRecords::read_for_graph(lo))),
            graph: None,
        }
    }

    /// What needs the world's index too.
    pub fn with_index(&mut self, world: &WorldData, game: &GameData) {
        let (lo, schema, index) = (world.lo, world.schema, world.index);
        if let Some(records) = self.records.take() {
            let game = game.clone();
            self.graph = Some(Ahead::begin("navigation", move || {
                let records = records.join();
                let built = GraphBuilt::of(lo, schema, index, &records, Some(&game));
                // Some hundred megabytes in many small pieces: given back beside the start.
                let _ = std::thread::Builder::new().name("nvf-ahead-free".into()).spawn(move || drop(records));
                built
            }));
        }
    }

    /// What the play mode needs once the place the game starts in is known.
    pub fn with_start(&self, play: Option<&nvf_play::PlayData>) {
        if let (true, Some(&d)) = (self.play, play) {
            nvf_play::ahead::read_places(d);
        }
    }
}
