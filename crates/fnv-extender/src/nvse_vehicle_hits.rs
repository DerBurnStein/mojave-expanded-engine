//! The names code mods call for `fnv_game::vehicle_hits` (`script.call`): `NVFPushBody`,
//! `NVFBodyPosition`, `NVFVehicleShape`, `NVFClearVehicleShapes`.

use fnv_game::game::Game;
use fnv_game::vehicle_hits::{VehicleBox, MAX_PUSH};
use fnv_script::vm::XVal;
use fnv_sim::FormId;

/// The arguments from `from` on as numbers; an error names one that is none.
fn numbers(args: &[XVal], from: usize) -> Result<Vec<f32>, String> {
    args.iter()
        .enumerate()
        .skip(from)
        .map(|(i, a)| match a {
            XVal::Num(n) if (*n as f32).is_finite() => Ok(*n as f32),
            _ => Err(format!("argument {} must be a finite number", i + 1)),
        })
        .collect()
}

fn actor(g: &Game, subject: Option<FormId>) -> Result<FormId, String> {
    subject.filter(|&r| crate::nvse::actor_receiver(g, r)).ok_or_else(|| "the calling reference must be an actor".to_string())
}

fn key(args: &[XVal]) -> Result<&str, String> {
    match args.first() {
        Some(XVal::Str(s)) if !s.trim().is_empty() => Ok(s.trim()),
        _ => Err("the first argument must be the vehicle key".into()),
    }
}

fn push_body(g: &mut Game, subject: Option<FormId>, args: &[XVal]) -> Result<XVal, String> {
    let r = actor(g, subject)?;
    let n = numbers(args, 0)?;
    let (dv, point) = match n[..] {
        [x, y, z] => ([x, y, z], None),
        [x, y, z, px, py, pz] => ([x, y, z], Some([px, py, pz])),
        _ => return Err("NVFPushBody takes a velocity (3 numbers) and, if wanted, a point (3 more)".into()),
    };
    if dv.iter().any(|v| v.abs() > MAX_PUSH) {
        return Err(format!("the velocity must be at most {MAX_PUSH} on each axis"));
    }
    Ok(XVal::Num(f64::from(u8::from(g.push_body(r, point, dv)))))
}

fn vehicle_shape(g: &mut Game, args: &[XVal]) -> Result<XVal, String> {
    let key = key(args)?;
    let n = numbers(args, 1)?;
    let (at, friction, rotation) = match n[..] {
        [x, y, z, hx, hy, hz] => ([x, y, z, hx, hy, hz], 0.35, [0.0, 0.0, 0.0, 1.0]),
        [x, y, z, hx, hy, hz, f] => ([x, y, z, hx, hy, hz], f, [0.0, 0.0, 0.0, 1.0]),
        [x, y, z, hx, hy, hz, f, qx, qy, qz, qw] => ([x, y, z, hx, hy, hz], f, [qx, qy, qz, qw]),
        _ => return Err("NVFVehicleShape takes the vehicle key, a centre and half extents (6 numbers), then a friction and a rotation (4 numbers) if wanted".into()),
    };
    let [x, y, z, hx, hy, hz] = at;
    let b = VehicleBox { centre: [x, y, z], half_extents: [hx, hy, hz], rotation, friction };
    g.other.vehicle_hits.add_box(key, b).map(|n| XVal::Num(n as f64))
}

pub(crate) fn call(g: &mut Game, name: &str, subject: Option<FormId>, args: &[XVal]) -> Option<Result<XVal, String>> {
    Some(match name {
        "nvfpushbody" => push_body(g, subject, args),
        "nvfbodyposition" => actor(g, subject).map(|r| {
            let hits = &mut g.other.vehicle_hits;
            hits.watched = true;
            XVal::Str(hits.bodies.get(&r).map_or(String::new(), |p| format!("{:.2} {:.2} {:.2}", p[0], p[1], p[2])))
        }),
        "nvfvehicleshape" => vehicle_shape(g, args),
        "nvfclearvehicleshapes" => key(args).map(|k| XVal::Num(f64::from(u8::from(g.other.vehicle_hits.clear_shape(k))))),
        _ => return None,
    })
}

#[cfg(test)]
#[path = "nvse_vehicle_hits_tests.rs"]
mod tests;
