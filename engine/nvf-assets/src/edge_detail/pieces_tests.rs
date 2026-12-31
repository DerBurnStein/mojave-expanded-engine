use super::find::find;
use super::find_tests::Shape;
use super::pieces::*;
use super::shape::{leave, Leave, Limits};
use super::v3::V3;

/// All of a part is one piece, or several of the same sort.
fn is_loose(s: &Shape) -> bool {
    let l = loose(&[s.part()]).remove(0);
    assert_eq!(l.len(), s.tris.len());
    assert!(l.iter().all(|x| *x == l[0]), "{l:?}");
    l[0]
}

fn solid(size: [f32; 3]) -> Shape {
    let mut s = Shape::default();
    s.solid([0.0; 3], size);
    s
}

#[test]
fn boards_posts_and_doors_are_loose_and_walls_are_not() {
    assert!(is_loose(&solid([120.0, 10.0, 2.0])), "board");
    assert!(is_loose(&solid([4.0, 4.0, 120.0])), "post");
    assert!(is_loose(&solid([64.0, 4.0, 128.0])), "door");
    assert!(!is_loose(&solid([256.0, 8.0, 256.0])), "wall of a kit");
    assert!(!is_loose(&solid([240.0, 200.0, 150.0])), "house");
    assert!(!is_loose(&solid([30.0, 30.0, 300.0])), "pillar");
    let mut sheet = Shape::default();
    sheet.quad([[0.0, 0.0, 0.0], [256.0, 0.0, 0.0], [256.0, 0.0, 128.0], [0.0, 0.0, 128.0]]);
    assert!(!is_loose(&sheet), "wall of one sheet");
}

/// However it lies.
#[test]
fn a_board_nailed_on_aslant_is_loose() {
    let mut s = solid([120.0, 10.0, 2.0]);
    for p in &mut s.at {
        let (sin, cos) = 0.7f32.sin_cos();
        *p = V3(p.0 * cos - p.1 * sin, p.2 + 40.0, p.0 * sin + p.1 * cos);
    }
    assert!(is_loose(&s));
}

/// A door frame is as wide as a small wall, but mostly a hole.
#[test]
fn a_frame_in_one_piece_is_loose() {
    let mut s = Shape::default();
    let (o, i) = ([[0.0, 0.0], [90.0, 0.0], [90.0, 140.0], [0.0, 140.0]], [[8.0, 8.0], [82.0, 8.0], [82.0, 132.0], [8.0, 132.0]]);
    for k in 0..4 {
        let j = (k + 1) % 4;
        s.quad([[o[k][0], 0.0, o[k][1]], [o[j][0], 0.0, o[j][1]], [i[j][0], 0.0, i[j][1]], [i[k][0], 0.0, i[k][1]]]);
    }
    assert!(is_loose(&s));
}

/// The boards may be in one part with the wall they are nailed to: each piece counts for itself, and every edge
/// belongs to one side.
#[test]
fn a_house_with_a_board_is_taken_apart() {
    let mut s = solid([240.0, 200.0, 150.0]);
    s.solid([40.0, -6.0, 60.0], [140.0, -3.0, 70.0]);
    let parts = [s.part()];
    let l = loose(&parts).remove(0);
    assert_eq!((&l[..12], &l[12..]), (&[false; 12][..], &[true; 12][..]));
    let all = find(&parts);
    let (shell, boards) = split(all.clone(), &parts);
    assert_eq!(shell.len() + boards.len(), all.len());
    // Of the board its four long edges: its ends are shorter than `SHORTEST`.
    assert_eq!((shell.len(), boards.len()), (12, 4));
    assert!(shell.iter().all(|e| e.a.1 >= 0.0) && boards.iter().all(|e| e.a.1 < 0.0 && e.length() == 100.0));
}

#[test]
fn broken_input_is_no_piece() {
    let mut s = solid([120.0, 10.0, 2.0]);
    s.at[0] = V3(f32::NAN, 0.0, 0.0);
    s.tris.push([900, 0, 1]);
    assert_eq!(loose(&[s.part()])[0].len(), 13);
    assert!(!loose(&[s.part()])[0][12]);
    assert!(loose(&[]).is_empty());
}

/// What lies about is no piece of a kit and does not stand in the ground.
#[test]
fn the_rules_for_walls_can_be_put_off() {
    let mut s = Shape::default();
    s.quad([[0.0, 0.0, 0.0], [256.0, 0.0, 0.0], [256.0, 0.0, 128.0], [0.0, 0.0, 128.0]]);
    let edges = find(&[s.part()]);
    let why = |l: &Limits| edges.iter().map(|e| leave(e, 0.0, l)).collect::<Vec<_>>();
    assert!(why(&Limits::BUILDING).contains(&Some(Leave::Joint)));
    assert!(why(&Limits::BUILDING).contains(&Some(Leave::Foot)));
    assert!(why(&Limits { kit: false, foot: false, ..Limits::BUILDING }).iter().all(Option::is_none));
}
