//! What a start of the play mode begins ahead (`nvf_base::ahead`): its tables made from the
//! plugins alone, before the window opens.

use crate::PlayData;
use fnv_esm::{LoadOrder, Schema};
pub use nvf_base::ahead::{forms_of, offer, refs_of, taken, Ahead};

/// Only to have the shared table made: whoever needs it asks [`forms_of`].
struct BaseForms(#[allow(dead_code)] &'static fnv_sim::FormStore);

/// Begin what the play mode reads from the records alone.
pub fn read_records(lo: &'static LoadOrder<'static>, schema: &'static Schema) {
    // The first who asks makes it, and several do: here, beside the index.
    offer("base forms", move || BaseForms(forms_of(lo, schema)));
    offer("sounds of effects", move || fnv_combat::fx::FxForms::build(lo, schema));
    offer("weapons", move || fnv_combat::CombatForms::build(lo, schema));
    offer("sounds of things", move || crate::world_sounds::SoundForms::build(lo));
}

/// Begin what it reads once the world's index stands (`d`: its plugins, its index
/// and the worldspace the game starts in).
pub fn read_places(d: PlayData) {
    offer("music", move || crate::music::read_places(d));
    offer("radio", move || crate::radio::read_places(d));
    crate::phys::read_reach_ahead(d);
    crate::script::build_ahead(d);
}
