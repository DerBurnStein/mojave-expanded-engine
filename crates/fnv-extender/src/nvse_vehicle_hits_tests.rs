//! The code mods' calls for hits by a vehicle, by name as `script.call` hands them on. Made-up
//! records only.
use super::*;
use fnv_esm::{LoadOrder, Plugin, Schema};
use fnv_game::common::*;
use fnv_game::{game::GameConfig, GameData};
use fnv_script::FunctionTable;
use fnv_sim::{FormStore, RefTable, SimConfig, World};

fn with_game(test: impl FnOnce(&mut Game)) {
    let plugins = [Plugin::parse(&tes4(), "Hits.esm".into()).unwrap()];
    let lo = LoadOrder::new(&plugins).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas");
    let schema = Schema::load_dir(root.join("fnv")).unwrap();
    let path = root.join("script/functions.json");
    let catalogue = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let forms = FormStore::build(&lo, &schema);
    let refs = RefTable::build(&lo, &schema);
    let data = GameData::build(&lo, &schema, FunctionTable::load(&path).unwrap(), &catalogue, &refs);
    test(&mut Game::new(&data, World::new(&forms, &refs, SimConfig::default()), GameConfig { strict: true, ..Default::default() }));
}

fn say(g: &mut Game, name: &str, on: Option<FormId>, args: &[XVal]) -> Result<XVal, String> {
    crate::nvse::gameplay_call(g, name, on, args).expect("a known name")
}

fn nums(n: &[f64]) -> Vec<XVal> {
    n.iter().map(|&n| XVal::Num(n)).collect()
}

const WHO: Option<FormId> = Some(FormId::PLAYER_REF);

#[test]
fn a_body_is_pushed_from_the_knock_down_on_and_not_while_it_stands() {
    with_game(|g| {
        let dv = nums(&[0.0, 300.0, 120.0]);
        assert_eq!(say(g, "nvfpushbody", WHO, &dv), Ok(XVal::Num(0.0)), "it stands");
        assert!(g.take_body_pushes().is_empty());
        assert!(g.knock_down(FormId::PLAYER_REF, None, [0.0, 100.0, 0.0]));
        assert_eq!(say(g, "nvfpushbody", WHO, &dv), Ok(XVal::Num(1.0)));
        assert_eq!(say(g, "nvfpushbody", WHO, &nums(&[0.0, 400.0, 0.0, 1.0, 2.0, 3.0])), Ok(XVal::Num(1.0)));
        let took: Vec<_> = g.take_body_pushes().iter().map(|p| (p.actor, p.point, p.dv)).collect();
        assert_eq!(took, [(FormId::PLAYER_REF, None, [0.0, 300.0, 120.0]), (FormId::PLAYER_REF, Some([1.0, 2.0, 3.0]), [0.0, 400.0, 0.0])]);
        assert_eq!(g.take_shove(FormId::PLAYER_REF), Some([0.0, 100.0, 0.0]), "the knock-down's own throw is as it was");
        for bad in [nums(&[1.0, 2.0]), nums(&[0.0, 2001.0, 0.0]), nums(&[1.0; 5]), vec![XVal::Str("up".into()), XVal::Num(0.0), XVal::Num(0.0)]] {
            assert!(say(g, "nvfpushbody", WHO, &bad).is_err(), "{bad:?}");
        }
        assert!(say(g, "nvfpushbody", None, &dv).is_err());
        assert!(say(g, "nvfpushbody", Some(FormId(0x00AB_CDEF)), &dv).is_err(), "no actor");
        assert!(g.take_body_pushes().is_empty());
        for _ in 0..fnv_game::vehicle_hits::MAX_PUSHES {
            assert_eq!(say(g, "nvfpushbody", WHO, &dv), Ok(XVal::Num(1.0)));
        }
        assert_eq!(say(g, "nvfpushbody", WHO, &dv), Ok(XVal::Num(0.0)), "full");
    });
}

#[test]
fn a_bodys_place_is_told_as_text() {
    with_game(|g| {
        assert!(!g.other.vehicle_hits.watched);
        assert_eq!(say(g, "nvfbodyposition", WHO, &[]), Ok(XVal::Str(String::new())));
        assert!(g.other.vehicle_hits.watched, "asked for: the engine writes them from now on");
        g.other.vehicle_hits.bodies.insert(FormId::PLAYER_REF, [1.5, -20.0, 300.126]);
        assert_eq!(say(g, "nvfbodyposition", WHO, &[]), Ok(XVal::Str("1.50 -20.00 300.13".into())));
        assert!(say(g, "nvfbodyposition", None, &[]).is_err());
    });
}

#[test]
fn a_vehicles_shape_is_told_box_by_box() {
    with_game(|g| {
        let with = |n: &[f64]| [vec![XVal::Str("mod/jeep".into())], nums(n)].concat();
        assert_eq!(say(g, "nvfvehicleshape", None, &with(&[0.0, 50.0, 10.0, 30.0, 40.0, 12.0])), Ok(XVal::Num(1.0)));
        assert_eq!(say(g, "nvfvehicleshape", None, &with(&[0.0, -9.0, 30.0, 30.0, 4.0, 20.0, 0.05, 0.1, 0.0, 0.0, 0.99])), Ok(XVal::Num(2.0)));
        let shape = g.other.vehicle_hits.shape("mod/jeep").to_vec();
        assert_eq!((shape[0].centre, shape[0].half_extents, shape[0].friction, shape[0].rotation), ([0.0, 50.0, 10.0], [30.0, 40.0, 12.0], 0.35, [0.0, 0.0, 0.0, 1.0]));
        assert_eq!((shape[1].friction, shape[1].rotation), (0.05, [0.1, 0.0, 0.0, 0.99]));
        assert!(say(g, "nvfvehicleshape", None, &with(&[0.0; 6])).is_err() && say(g, "nvfvehicleshape", None, &with(&[1.0; 9])).is_err());
        assert!(say(g, "nvfvehicleshape", None, &nums(&[1.0; 7])).is_err(), "no key");
        assert_eq!(say(g, "nvfclearvehicleshapes", None, &with(&[])), Ok(XVal::Num(1.0)));
        assert!(g.other.vehicle_hits.shape("mod/jeep").is_empty());
    });
}
