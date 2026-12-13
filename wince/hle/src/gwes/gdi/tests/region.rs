use crate::gwes::gdi::constants::*;
use crate::gwes::gdi::region::Region;
use crate::gwes::Rect;

fn area(r: &Region) -> i32 {
    r.rects.iter().map(|q| q.width() * q.height()).sum()
}

fn no_overlap(r: &Region) {
    for (i, a) in r.rects.iter().enumerate() {
        for b in &r.rects[i + 1..] {
            assert!(a.intersect(b).is_empty(), "{a:?} overlaps {b:?}");
        }
    }
}

/// Point-wise check of a combine result against the boolean definition.
fn check(a: &Region, b: &Region, mode: u32) {
    let res = Region::combine(a, b, mode).unwrap();
    no_overlap(&res);
    for y in -2..25 {
        for x in -2..25 {
            let (ia, ib) = (a.contains(x, y), b.contains(x, y));
            let want = match mode {
                RGN_AND => ia && ib,
                RGN_OR => ia || ib,
                RGN_XOR => ia != ib,
                RGN_DIFF => ia && !ib,
                _ => ia,
            };
            assert_eq!(res.contains(x, y), want, "mode {mode} at ({x},{y})");
        }
    }
}

#[test]
fn combine_all_modes() {
    let a = Region::from_rect(Rect::new(0, 0, 10, 10));
    let b = Region::from_rect(Rect::new(5, 5, 15, 15));
    for mode in [RGN_AND, RGN_OR, RGN_XOR, RGN_DIFF, RGN_COPY] {
        check(&a, &b, mode);
    }
    let and = Region::combine(&a, &b, RGN_AND).unwrap();
    assert_eq!(and.rects, vec![Rect::new(5, 5, 10, 10)]);
    assert_eq!(and.complexity(), SIMPLEREGION);
    let or = Region::combine(&a, &b, RGN_OR).unwrap();
    assert_eq!(area(&or), 175);
    assert_eq!(or.complexity(), COMPLEXREGION);
    assert_eq!(or.bbox(), Rect::new(0, 0, 15, 15));
    let diff = Region::combine(&a, &b, RGN_DIFF).unwrap();
    assert_eq!(area(&diff), 75);
    let xor = Region::combine(&a, &b, RGN_XOR).unwrap();
    assert_eq!(area(&xor), 150);
}

#[test]
fn disjoint_and_empty_results() {
    let a = Region::from_rect(Rect::new(0, 0, 4, 4));
    let b = Region::from_rect(Rect::new(10, 10, 12, 12));
    let and = Region::combine(&a, &b, RGN_AND).unwrap();
    assert_eq!(and.complexity(), NULLREGION);
    let self_diff = Region::combine(&a, &a, RGN_DIFF).unwrap();
    assert!(self_diff.is_empty());
    check(&a, &b, RGN_OR);
    assert!(Region::combine(&a, &b, 9).is_none());
}

#[test]
fn hole_and_merge() {
    // A frame: big minus small in the middle, then OR the hole back gives one rectangle again.
    let big = Region::from_rect(Rect::new(0, 0, 20, 20));
    let hole = Region::from_rect(Rect::new(5, 5, 15, 15));
    let frame = Region::combine(&big, &hole, RGN_DIFF).unwrap();
    check(&big, &hole, RGN_DIFF);
    assert_eq!(area(&frame), 400 - 100);
    assert!(!frame.contains(7, 7));
    let back = Region::combine(&frame, &hole, RGN_OR).unwrap();
    assert_eq!(back.rects, vec![Rect::new(0, 0, 20, 20)]);
}

#[test]
fn overlapping_input_is_normalised_and_offset() {
    let mut r = Region::from_rects(&[Rect::new(0, 0, 10, 10), Rect::new(5, 0, 15, 10), Rect::new(0, 10, 15, 12)]);
    no_overlap(&r);
    assert_eq!(r.rects, vec![Rect::new(0, 0, 15, 12)]);
    r.offset(3, -2);
    assert_eq!(r.bbox(), Rect::new(3, -2, 18, 10));
    assert!(r.intersects(&Rect::new(17, 9, 30, 30)));
    assert!(!r.intersects(&Rect::new(18, 0, 30, 30)));
}
