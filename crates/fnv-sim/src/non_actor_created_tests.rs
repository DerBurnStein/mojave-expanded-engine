use super::*;

#[test]
fn non_actor_created_index_tracks_non_actors_and_ignores_dynamic_actors() {
    let mut forms = FormStore::default();
    let item_base = FormId(0x0001_0001);
    let npc_base = FormId(0x0001_0002);
    forms.sigs.insert(item_base, *b"MISC");
    forms.sigs.insert(npc_base, *b"NPC_");
    let placed = RefTable::default();
    let mut w = World::new(&forms, &placed, SimConfig::default());

    let epoch1 = w.created_epoch();
    let gen0 = w.non_actor_created_gen();
    assert_eq!(w.non_actor_created().count(), 0);

    // Placing an NPC dynamic ref must not enter non_actor_created or bump non_actor_created_gen.
    let npc_ref = w.place(npc_base, None, [0.0; 3], [0.0; 3], 1).unwrap();
    assert_eq!(w.non_actor_created_gen(), gen0);
    assert_eq!(w.non_actor_created().count(), 0);
    // Mutating the dynamic NPC via get() also leaves non_actor_created_gen unchanged.
    w.get(npc_ref).unwrap().pos[0] = 5.0;
    assert_eq!(w.non_actor_created_gen(), gen0);

    // Placing a non-actor dynamic ref enters non_actor_created and bumps non_actor_created_gen.
    let drop_ref = w.place(item_base, None, [1.0, 2.0, 3.0], [0.0; 3], 1).unwrap();
    let gen1 = w.non_actor_created_gen();
    assert!(gen1 > gen0);
    assert_eq!(w.non_actor_created().map(|(id, _)| id).collect::<Vec<_>>(), vec![drop_ref]);

    // Mutating the non-actor dynamic ref via get() bumps non_actor_created_gen.
    w.get(drop_ref).unwrap().pos[0] = 42.0;
    let gen2 = w.non_actor_created_gen();
    assert!(gen2 > gen1);

    // Snapshot & restore rebuilds non_actor_created (excluding actors) and assigns a fresh created_epoch.
    let snap = w.snapshot();
    let w2 = World::restore(&forms, &placed, &snap).unwrap();
    assert_ne!(w2.created_epoch(), epoch1);
    assert_eq!(w2.non_actor_created().map(|(id, _)| id).collect::<Vec<_>>(), vec![drop_ref]);
}

/// A created reference taken out whole leaves nothing in the indices, and its number can be
/// given to another; a placed reference's number and one never given are left alone.
#[test]
fn a_removed_created_reference_frees_its_number() {
    let mut forms = FormStore::default();
    let (item, other, cell) = (FormId(0x0001_0001), FormId(0x0001_0003), FormId(0x200));
    forms.sigs.insert(item, *b"MISC");
    forms.sigs.insert(other, *b"ACTI");
    let placed = RefTable::default();
    let mut w = World::new(&forms, &placed, SimConfig::default());
    let id = w.place(item, Some(cell), [1.0; 3], [0.0; 3], 3).unwrap();
    w.set_default_open(id, true).unwrap();
    let in_cell = |w: &World| {
        let mut out = Vec::new();
        w.changed_in_cell(cell, &mut out);
        out
    };
    assert_eq!(in_cell(&w), [id]);
    let (drawn, serial) = (w.non_actor_created_gen(), w.presence_serial());

    assert!(w.remove_created(id));
    assert!(w.peek(id).is_none() && w.get(id).is_err());
    assert_eq!((w.created().count(), w.non_actor_created().count()), (0, 0));
    assert!(in_cell(&w).is_empty());
    assert!(w.non_actor_created_gen() != drawn && w.presence_serial() > serial, "the drawing and presence readers see it go");
    assert!(!w.remove_created(id), "once");
    assert!(!w.remove_created(FormId::PLAYER_REF));

    w.place_as(id, other, None, [2.0; 3], [0.0; 3]).unwrap();
    let s = w.peek(id).unwrap();
    assert_eq!((s.base, s.count, s.pos), (other, 1, [2.0; 3]));
    assert!(!w.default_open(id), "nothing of the old one is left");
}

/// The created actors kept apart are those a walk over everything created finds, whatever
/// is made, touched, taken, retired, removed, numbered again or restored.
#[test]
fn the_actors_kept_apart_are_those_among_all_created() {
    let mut forms = FormStore::default();
    let bases = [(FormId(0x0001_0001), *b"MISC"), (FormId(0x0001_0002), *b"NPC_"), (FormId(0x0001_0003), *b"CREA"), (FormId(0x0001_0004), *b"LVLN"), (FormId(0x0001_0005), *b"WEAP")];
    for (id, sig) in bases {
        forms.sigs.insert(id, sig);
    }
    let placed = RefTable::default();
    let mut w = World::new(&forms, &placed, SimConfig::default());
    let same = |w: &World, step: u32| {
        let actor = |s: &RefState| matches!(forms.sig(s.base).as_ref(), Some(b"NPC_" | b"CREA" | b"LVLN" | b"LVLC"));
        let walked: Vec<_> = w.created().filter(|(_, s)| actor(s)).map(|(id, s)| (id, s.base, s.deleted())).collect();
        let kept: Vec<_> = w.actor_created().map(|(id, s)| (id, s.base, s.deleted())).collect();
        assert_eq!(kept, walked, "step {step}");
        assert_eq!(kept.len() + w.non_actor_created().count(), w.created().count(), "step {step}: each in one of the two");
        walked.len()
    };
    let mut seed = 7u32;
    let mut roll = |n: usize| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as usize % n
    };
    let (mut ids, mut most) = (Vec::new(), 0);
    for step in 0..2_000 {
        let some = |roll: &mut dyn FnMut(usize) -> usize, ids: &[FormId]| (!ids.is_empty()).then(|| ids[roll(ids.len())]);
        match roll(8) {
            0..=2 => ids.push(w.place(bases[roll(bases.len())].0, None, [0.0; 3], [0.0; 3], 1).unwrap()),
            3 => {
                if let Some(s) = some(&mut roll, &ids).and_then(|id| w.get(id).ok()) {
                    s.pos[0] += 1.0;
                }
            }
            4 => {
                if let Some(id) = some(&mut roll, &ids) {
                    let _ = w.set_deleted(id, true);
                }
            }
            5 => {
                if let Some(id) = some(&mut roll, &ids) {
                    w.retire_deleted(id);
                }
            }
            // Its number is another's afterwards, of any kind.
            6 => {
                if let Some(id) = some(&mut roll, &ids).filter(|&id| w.remove_created(id)) {
                    w.place_as(id, bases[roll(bases.len())].0, None, [1.0; 3], [0.0; 3]).unwrap();
                }
            }
            _ if step % 50 == 0 => w = World::restore(&forms, &placed, &w.snapshot()).unwrap(),
            _ => {}
        }
        most = most.max(same(&w, step));
    }
    assert!(most > 50, "{most} actors at most");
}

/// Physics' own write of a pose changes the state as a write through `get` does; only a move
/// into another cell is counted for those who plan by the count.
#[test]
fn a_pose_physics_writes_is_counted_only_when_the_cell_changes() {
    let mut forms = FormStore::default();
    let (item, a, b) = (FormId(0x0001_0001), FormId(0x200), FormId(0x201));
    forms.sigs.insert(item, *b"MISC");
    let placed = RefTable::default();
    let mut w = World::new(&forms, &placed, SimConfig::default());
    let id = w.place(item, Some(a), [1.0; 3], [0.0; 3], 1).unwrap();
    w.get(id).unwrap().dropped_from = Some([9.0; 3]);
    let gen = w.non_actor_created_gen();
    w.move_created(id, [2.0; 3], [0.5; 3], Some(a)).unwrap();
    assert_eq!(w.non_actor_created_gen(), gen);
    let s = w.peek(id).unwrap();
    assert_eq!((s.pos, s.rot, s.cell, s.dropped_from), ([2.0; 3], [0.5; 3], Some(a), None));
    w.move_created(id, [3.0; 3], [0.5; 3], Some(b)).unwrap();
    assert!(w.non_actor_created_gen() != gen);
    let mut there = Vec::new();
    w.changed_in_cell(b, &mut there);
    assert_eq!(there, [id], "filed under its new cell");
    assert!(w.move_created(FormId(0xFF12_3456), [0.0; 3], [0.0; 3], None).is_err());
}
