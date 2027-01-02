//! Where in a `talk` animation the games play each mouth shape of a voiced
//! line (`fmt_odyssey::lip::Lip::clip_share`).

use fmt_odyssey::lip::{Lip, SHAPES};

#[test]
fn a_mouth_shape_is_the_end_of_its_sixteenth() {
    assert_eq!(Lip::clip_share(0), 0.0625);
    assert_eq!(Lip::clip_share(7), 0.5);
    assert_eq!(Lip::clip_share(SHAPES - 1), 1.0);
}
