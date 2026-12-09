use caditor_geometry::{Plane, RigidTransform, Vector3};

use super::{
    tests::{edge_through, fillet, polygon, run, spandrel, swept, volume},
    *,
};
use crate::test_support::assert_watertight;

const WALL_LENGTH: f64 = 41.231_056_256_176_6;
const POCKETED_VOLUME: f64 = 13_825.0;

fn rail_whose_corner_bevel_meets_its_inner_wall() -> Solid {
    let outline = swept(
        Plane::XY,
        &polygon(&[
            (5.0, 0.0),
            (60.0, 0.0),
            (60.0, 40.0),
            (0.0, 40.0),
            (0.0, 7.0),
        ]),
        10.0,
    );
    let raised = RigidTransform::translation(Vector3::new(0.0, 0.0, 5.0)).unwrap();
    let pocket = swept(
        Plane::XY,
        &polygon(&[(3.75, -5.0), (70.0, -5.0), (70.0, 45.0), (16.25, 45.0)]),
        10.0,
    )
    .transformed(&raised)
    .unwrap();
    boolean(&outline, &pocket, BooleanOperation::Difference).unwrap()
}

fn assert_filled(name: &str, result: &Solid, section: f64) {
    assert_eq!(result.validate(), Ok(()), "{name}");

    assert_watertight(
        name,
        &result.tessellate(&result.default_tolerance()).unwrap(),
    );

    let expected = POCKETED_VOLUME + section * WALL_LENGTH;
    let found = volume(result);

    assert!(
        (found - expected).abs() <= 0.05,
        "{name}: volume {found} instead of {expected}"
    );
}

#[test]
fn a_floor_edge_ending_where_a_corner_bevel_meets_its_wall_is_clipped_by_the_front_face() {
    let solid = rail_whose_corner_bevel_meets_its_inner_wall();

    let edge = edge_through(&solid, (10.0, 20.0, 5.0));
    let filleted = run(&solid, &[edge], fillet(1.0));
    let chamfered = run(&solid, &[edge], BlendShape::Chamfer { distance: 1.0 });

    assert_filled("fillet", &filleted, spandrel(1.0));
    assert_filled("chamfer", &chamfered, 0.5);
}
