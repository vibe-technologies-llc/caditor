use std::{
    cell::Cell,
    f64::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU},
};

use caditor_geometry::{Aabb, Aabb2, Maths, Plane, Point2, Point3, RigidTransform, Vector3};

use super::*;
use crate::{
    bspline::BSpline,
    curve::{Circle, Curve, Line},
    test_support::{Helix, Random},
    tolerance::{LINEAR_RESOLUTION, MAX_SIZE},
};

fn tilted() -> Plane {
    Plane::with_x_axis(
        Point3::new(2.0, -1.0, 3.0),
        Vector3::new(0.3, -0.5, 1.0),
        Vector3::new(1.0, 1.0, 0.0),
    )
    .unwrap()
}

fn profile_spline() -> Curve {
    BSpline::clamped_uniform(
        3,
        vec![
            Point3::new(2.0, 0.0, -3.0),
            Point3::new(4.0, 0.0, -1.0),
            Point3::new(3.0, 0.0, 1.0),
            Point3::new(5.0, 0.0, 2.5),
            Point3::new(4.0, 0.0, 4.0),
        ],
    )
    .unwrap()
    .into()
}

fn extrusion_profile() -> Curve {
    BSpline::clamped_uniform(
        3,
        vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(2.0, 3.0, 0.0),
            Point3::new(5.0, -1.0, 0.0),
            Point3::new(8.0, 2.0, 0.0),
            Point3::new(10.0, 0.0, 0.0),
        ],
    )
    .unwrap()
    .into()
}

fn dome_profile() -> Curve {
    let frame = Plane::from_frame(Point3::ZERO, Vector3::NEG_Y, Vector3::X).unwrap();
    Circle::new(frame, 3.0).unwrap().into()
}

fn wavy_profile(lift: impl Fn(f64, f64) -> Point3) -> Curve {
    let points = (0..60)
        .map(|index| {
            let along = f64::from(index) * 0.3;
            lift(along, 0.4 * (f64::from(index) * 0.9).sin_libm())
        })
        .collect();
    BSpline::clamped_uniform(3, points).unwrap().into()
}

fn dense_extrusion() -> Extrusion {
    Extrusion::new(
        wavy_profile(|along, across| Point3::new(along, across, 0.0)),
        Vector3::new(0.3, -0.2, 1.0),
    )
    .unwrap()
}

fn dense_revolution() -> Revolution {
    Revolution::new(
        wavy_profile(|along, across| Point3::new(3.0 + across, 0.0, along)),
        Point3::ZERO,
        Vector3::Z,
    )
    .unwrap()
}

fn surfaces() -> Vec<Surface> {
    vec![
        PlaneSurface::new(tilted()).unwrap().into(),
        Cylinder::new(tilted(), 3.0).unwrap().into(),
        Cone::new(tilted(), 2.0, 0.4).unwrap().into(),
        Cone::new(tilted(), 2.0, -0.3).unwrap().into(),
        Sphere::new(tilted(), 4.0).unwrap().into(),
        Torus::new(tilted(), 5.0, 1.5).unwrap().into(),
        Extrusion::new(extrusion_profile(), Vector3::new(0.2, 0.1, 1.0))
            .unwrap()
            .into(),
        Revolution::new(profile_spline(), Point3::new(0.0, 0.0, 1.0), Vector3::Z)
            .unwrap()
            .into(),
        dense_extrusion().into(),
        dense_revolution().into(),
    ]
}

fn interior_uv(surface: &Surface, random: &mut Random) -> Point2 {
    let u = surface
        .u_domain()
        .clipped(3.0)
        .at(random.between(0.05, 0.95));
    let v = surface
        .v_domain()
        .clipped(3.0)
        .at(random.between(0.05, 0.95));
    Point2::new(u, v)
}

#[test]
fn derivatives_match_finite_differences() {
    let mut random = Random::new(5);
    let step = 1e-6;

    for surface in surfaces() {
        for _ in 0..40 {
            let uv = interior_uv(&surface, &mut random);
            let exact = surface.evaluate(uv.x, uv.y);
            let u_ahead = surface.evaluate(uv.x + step, uv.y);
            let u_behind = surface.evaluate(uv.x - step, uv.y);
            let v_ahead = surface.evaluate(uv.x, uv.y + step);
            let v_behind = surface.evaluate(uv.x, uv.y - step);
            let close = |numeric: Vector3, analytic: Vector3| {
                (numeric - analytic).length() < 1e-5 * (1.0 + analytic.length())
            };

            assert!(
                close((u_ahead.point - u_behind.point) / (2.0 * step), exact.du),
                "{surface:?}"
            );
            assert!(
                close((v_ahead.point - v_behind.point) / (2.0 * step), exact.dv),
                "{surface:?}"
            );
            assert!(
                close((u_ahead.du - u_behind.du) / (2.0 * step), exact.duu),
                "{surface:?}"
            );
            assert!(
                close((v_ahead.du - v_behind.du) / (2.0 * step), exact.duv),
                "{surface:?}"
            );
            assert!(
                close((u_ahead.dv - u_behind.dv) / (2.0 * step), exact.duv),
                "{surface:?}"
            );
            assert!(
                close((v_ahead.dv - v_behind.dv) / (2.0 * step), exact.dvv),
                "{surface:?}"
            );
        }
    }
}

#[test]
fn normals_follow_the_parametrization() {
    let mut random = Random::new(9);

    for surface in surfaces() {
        for _ in 0..40 {
            let uv = interior_uv(&surface, &mut random);
            let parametric = surface.evaluate(uv.x, uv.y).normal().unwrap();
            let normal = surface.normal(uv.x, uv.y).unwrap();

            assert!((normal - parametric).length() < 1e-9, "{surface:?} at {uv}");
        }
    }
}

#[test]
fn projection_round_trips_points_on_and_near_the_surface() {
    let mut random = Random::new(13);

    for surface in surfaces() {
        for _ in 0..100 {
            let uv = interior_uv(&surface, &mut random);
            let point = surface.point_at(uv);
            let found = surface.project(point, None);

            assert!(
                surface.point_at(found).distance(point) < 1e-9,
                "{surface:?} at {uv}"
            );

            let normal = surface.normal(uv.x, uv.y).unwrap();
            let lifted = point + normal * 0.05;
            let found = surface.project(lifted, Some(uv));

            assert!(
                surface.point_at(found).distance(point) < 1e-7,
                "{surface:?} at {uv}: {found}"
            );
            assert!((found - uv).length() < 1e-6, "{surface:?} at {uv}: {found}");
        }
    }
}

#[test]
fn projection_picks_the_periodic_branch_nearest_the_hint() {
    let mut random = Random::new(17);

    for surface in surfaces() {
        let (Some(u_period), v_period) = (surface.u_period(), surface.v_period()) else {
            continue;
        };

        for _ in 0..20 {
            let uv = interior_uv(&surface, &mut random);
            let point = surface.point_at(uv);
            let shifted = Point2::new(uv.x + u_period, uv.y + v_period.unwrap_or(0.0));

            let found = surface.project(point, Some(shifted + Point2::splat(0.1)));

            assert!(
                (found - shifted).length() < 1e-7,
                "{surface:?}: {found} vs {shifted}"
            );

            let principal = surface.project(point, None);

            assert!((0.0..u_period).contains(&principal.x));
        }
    }
}

#[test]
fn poles_sit_where_the_u_derivative_vanishes() {
    for surface in surfaces() {
        for pole in surface.poles() {
            for u in [0.0, 1.0, 4.0] {
                let at = surface.evaluate(u, pole.v);

                assert!(at.point.distance(pole.point) < 1e-9);
                assert!(at.du.length() < 1e-9);
                assert!(surface.pole_at(Point2::new(u, pole.v)).is_some());
            }
        }
    }

    let sphere = Surface::from(Sphere::new(Plane::XY, 2.0).unwrap());

    assert_eq!(sphere.poles().len(), 2);

    let north = sphere.project(Point3::new(0.0, 0.0, 5.0), Some(Point2::new(1.25, 0.0)));

    assert_eq!(north, Point2::new(1.25, FRAC_PI_2));
    assert!(sphere.normal(3.0, FRAC_PI_2).unwrap().distance(Vector3::Z) < 1e-15);

    let cone = Surface::from(Cone::new(Plane::XY, 2.0, 0.5).unwrap());
    let apex = cone.poles()[0];

    assert!(
        apex.point
            .distance(Point3::new(0.0, 0.0, -2.0 / 0.5f64.tan_libm()))
            < 1e-12
    );

    let below = cone.project(Point3::new(0.1, 0.0, -20.0), Some(Point2::new(2.0, 0.0)));

    assert_eq!(below, Point2::new(2.0, apex.v));
    assert!(cone.normal(1.0, apex.v).is_some());

    let dome = Surface::from(Revolution::new(dome_profile(), Point3::ZERO, Vector3::Z).unwrap());

    assert!(dome.poles().is_empty());

    let capped = Revolution::new(
        BSpline::clamped_uniform(
            1,
            vec![
                Point3::new(0.0, 0.0, 3.0),
                Point3::new(3.0, 0.0, 3.0),
                Point3::new(3.0, 0.0, 0.0),
            ],
        )
        .unwrap()
        .into(),
        Point3::ZERO,
        Vector3::Z,
    )
    .unwrap();
    let capped = Surface::from(capped);
    let poles = capped.poles();

    assert_eq!(poles.len(), 1);
    assert_eq!(poles[0].v, 0.0);
    assert!(capped.normal(0.3, 0.0).unwrap().distance(Vector3::NEG_Z) < 1e-6);
    assert_eq!(dome.u_period(), Some(TAU));
    assert_eq!(dome.v_period(), Some(TAU));
}

#[test]
fn transforms_move_every_point() {
    let transform = RigidTransform::rotation_about(
        Point3::new(1.0, 2.0, 0.0),
        Vector3::new(1.0, 0.3, 0.2),
        0.9,
    )
    .unwrap()
    .then(&RigidTransform::translation(Vector3::new(-4.0, 6.0, 1.0)).unwrap());
    let mut random = Random::new(19);

    for surface in surfaces() {
        let moved = surface.transformed(&transform).unwrap();

        for _ in 0..10 {
            let uv = interior_uv(&surface, &mut random);
            let expected = transform.apply_point(surface.point_at(uv));

            assert!(moved.point_at(uv).distance(expected) < 1e-9, "{surface:?}");
        }
    }
}

#[test]
fn every_surface_is_the_same_as_itself_and_its_transformed_copy_is_not() {
    let shift = RigidTransform::translation(Vector3::new(0.0, 0.0, 0.01))
        .unwrap()
        .then(&RigidTransform::rotation_about(Point3::ZERO, Vector3::X, 0.01).unwrap());

    for surface in surfaces() {
        assert_eq!(
            surface.same_surface(&surface),
            Some(Sense::Same),
            "{surface:?}"
        );

        let moved = surface.transformed(&shift).unwrap();

        assert_eq!(surface.same_surface(&moved), None, "{surface:?}");
    }
}

#[test]
fn planes_match_regardless_of_frame_and_report_flipped_normals() {
    let base = Surface::from(PlaneSurface::new(tilted()).unwrap());
    let origin = tilted().to_world(Point2::new(7.0, -3.0));
    let turned = Plane::with_x_axis(origin, tilted().normal(), tilted().y_axis()).unwrap();

    assert_eq!(
        base.same_surface(&PlaneSurface::new(turned).unwrap().into()),
        Some(Sense::Same)
    );

    let flipped = PlaneSurface::new(turned.flipped()).unwrap();

    assert_eq!(base.same_surface(&flipped.into()), Some(Sense::Reversed));

    let parallel = Plane::from_frame(
        origin + tilted().normal() * 0.01,
        tilted().normal(),
        tilted().x_axis(),
    )
    .unwrap();

    assert_eq!(
        base.same_surface(&PlaneSurface::new(parallel).unwrap().into()),
        None
    );
}

#[test]
fn cylinders_match_with_different_seams_and_axis_directions() {
    let base = Surface::from(Cylinder::new(Plane::XY, 3.0).unwrap());
    let reseamed = Plane::with_x_axis(
        Point3::new(0.0, 0.0, 17.0),
        Vector3::NEG_Z,
        Vector3::new(1.0, 1.0, 0.0),
    )
    .unwrap();
    let other = Surface::from(Cylinder::new(reseamed, 3.0).unwrap());

    assert_eq!(base.same_surface(&other), Some(Sense::Same));
    assert_eq!(other.same_surface(&base), Some(Sense::Same));

    let wider = Surface::from(Cylinder::new(reseamed, 3.1).unwrap());

    assert_eq!(base.same_surface(&wider), None);

    let beside = Plane::from_frame(Point3::new(0.1, 0.0, 0.0), Vector3::Z, Vector3::X).unwrap();

    assert_eq!(
        base.same_surface(&Cylinder::new(beside, 3.0).unwrap().into()),
        None
    );

    let circle: Curve = Circle::new(
        Plane::from_frame(Point3::new(0.0, 0.0, 4.0), Vector3::Z, Vector3::Y).unwrap(),
        3.0,
    )
    .unwrap()
    .into();
    let outward = Extrusion::new(circle.clone(), Vector3::Z).unwrap();

    assert_eq!(base.same_surface(&outward.into()), Some(Sense::Same));

    let inward = Extrusion::new(circle, Vector3::NEG_Z).unwrap();

    assert_eq!(base.same_surface(&inward.into()), Some(Sense::Reversed));

    let revolved_line = Revolution::new(
        Line::new(Point3::new(0.0, 3.0, 0.0), Vector3::Z)
            .unwrap()
            .into(),
        Point3::ZERO,
        Vector3::Z,
    )
    .unwrap();

    assert_eq!(base.same_surface(&revolved_line.into()), Some(Sense::Same));
}

#[test]
fn spheres_cones_and_tori_match_by_shape_not_frame() {
    let frame = Plane::with_x_axis(Point3::new(1.0, 2.0, 3.0), Vector3::Y, Vector3::Z).unwrap();
    let flipped = Plane::with_x_axis(frame.origin(), Vector3::NEG_Y, Vector3::X).unwrap();
    let sphere = Surface::from(Sphere::new(frame, 2.0).unwrap());

    assert_eq!(
        sphere.same_surface(&Sphere::new(flipped, 2.0).unwrap().into()),
        Some(Sense::Same)
    );

    let torus = Surface::from(Torus::new(frame, 5.0, 1.0).unwrap());

    assert_eq!(
        torus.same_surface(&Torus::new(flipped, 5.0, 1.0).unwrap().into()),
        Some(Sense::Same)
    );
    assert_eq!(
        torus.same_surface(&Torus::new(flipped, 5.0, 1.1).unwrap().into()),
        None
    );

    let cone = Cone::new(frame, 2.0, 0.4).unwrap();
    let apex = cone.apex();
    let from_apex = Plane::with_x_axis(apex, Vector3::NEG_Y, Vector3::X).unwrap();
    let opposite = Cone::new(from_apex, 0.0, -0.4).unwrap();
    let cone = Surface::from(cone);

    assert_eq!(cone.same_surface(&opposite.into()), Some(Sense::Same));

    let mirrored = Cone::new(from_apex, 0.0, 0.4).unwrap();

    assert_eq!(cone.same_surface(&mirrored.into()), None);
    assert_eq!(cone.same_surface(&sphere), None);
}

#[test]
fn swept_surfaces_match_shifted_and_reversed_copies() {
    let direction = Vector3::new(0.2, 0.1, 1.0);
    let base = Surface::from(Extrusion::new(extrusion_profile(), direction).unwrap());
    let shifted_profile = extrusion_profile()
        .transformed(&RigidTransform::translation(direction * 2.5).unwrap())
        .unwrap();

    let shifted = Surface::from(Extrusion::new(shifted_profile, -direction).unwrap());

    assert_eq!(base.same_surface(&shifted), Some(Sense::Reversed));

    let reversed =
        Surface::from(Extrusion::new(extrusion_profile().reversed(), -direction).unwrap());

    assert_eq!(base.same_surface(&reversed), Some(Sense::Same));

    let revolved = Surface::from(
        Revolution::new(profile_spline(), Point3::new(0.0, 0.0, 1.0), Vector3::Z).unwrap(),
    );
    let turned_profile = profile_spline()
        .transformed(&RigidTransform::rotation_about(Point3::ZERO, Vector3::Z, 2.0).unwrap())
        .unwrap();
    let turned = Surface::from(
        Revolution::new(turned_profile, Point3::new(0.0, 0.0, -4.0), Vector3::NEG_Z).unwrap(),
    );

    assert_eq!(revolved.same_surface(&turned), Some(Sense::Reversed));
}

#[test]
fn projecting_a_non_finite_point_stays_finite() {
    for surface in surfaces() {
        let found = surface.project(Point3::new(f64::NAN, 0.0, 1.0), None);

        assert!(found.is_finite(), "{surface:?}");

        let hint = Point2::new(0.5, 0.25);

        assert_eq!(
            surface.project(Point3::splat(f64::INFINITY), Some(hint)),
            hint
        );
    }
}

#[test]
fn constructors_reject_degenerate_surfaces() {
    assert!(matches!(
        Cylinder::new(Plane::XY, 0.0),
        Err(GeometryError::NonPositive(_))
    ));
    assert!(matches!(
        Cone::new(Plane::XY, 1.0, 0.0),
        Err(GeometryError::ConeAngle(_))
    ));
    assert!(matches!(
        Cone::new(Plane::XY, 1.0, FRAC_PI_2),
        Err(GeometryError::ConeAngle(_))
    ));
    assert!(matches!(
        Cone::new(Plane::XY, -1.0, 0.3),
        Err(GeometryError::NonPositive(_))
    ));
    assert!(matches!(
        Cone::new(Plane::XY, 2.0 * MAX_SIZE, 0.3),
        Err(GeometryError::BeyondMaximum(_))
    ));
    assert!(matches!(
        Sphere::new(Plane::XY, 0.1 * LINEAR_RESOLUTION),
        Err(GeometryError::BelowResolution(_))
    ));
    assert!(matches!(
        Torus::new(Plane::XY, 2.0 * MAX_SIZE, 1.0),
        Err(GeometryError::BeyondMaximum(_))
    ));
    assert!(Cylinder::new(Plane::XY, MAX_SIZE).is_ok());
    assert!(Cylinder::new(Plane::XY, LINEAR_RESOLUTION).is_ok());
    assert!(Torus::new(Plane::XY, 2.0, 3.0).is_ok());
    assert!(matches!(
        Sphere::new(Plane::XY, f64::NAN),
        Err(GeometryError::NonFinite)
    ));

    let vertical = Curve::from(Line::new(Point3::ZERO, Vector3::Z).unwrap());

    assert_eq!(
        Extrusion::new(vertical.clone(), Vector3::Z),
        Err(GeometryError::DegenerateSurface)
    );
    assert_eq!(
        Revolution::new(vertical, Point3::ZERO, Vector3::Z),
        Err(GeometryError::DegenerateSurface)
    );
    assert_eq!(
        Revolution::new(profile_spline(), Point3::ZERO, Vector3::ZERO),
        Err(GeometryError::ZeroDirection)
    );

    let skew =
        Curve::from(Line::new(Point3::new(1.0, 0.0, 0.0), Vector3::new(0.0, 1.0, 1.0)).unwrap());

    assert_eq!(
        Revolution::new(skew, Point3::ZERO, Vector3::Z),
        Err(GeometryError::ProfileOutsideMeridian)
    );

    let flat_ring = Curve::from(Circle::new(Plane::XY, 3.0).unwrap());

    assert_eq!(
        Revolution::new(flat_ring, Point3::ZERO, Vector3::Z),
        Err(GeometryError::ProfileOutsideMeridian)
    );

    let straddling = Curve::from(Circle::new(Plane::XZ, 1.0).unwrap());

    assert!(Revolution::new(straddling, Point3::new(-5.0, 0.0, 0.0), Vector3::Z).is_ok());

    let _ = PI;
}

#[test]
fn a_line_extruded_almost_along_itself_is_refused_and_a_steep_one_projects_exactly() {
    let along = Line::new(Point3::ZERO, Vector3::new(1e-8, 0.0, 1.0)).unwrap();

    assert_eq!(
        Extrusion::new(along.into(), Vector3::Z),
        Err(GeometryError::DegenerateSurface)
    );

    let steep = Line::new(Point3::new(3.0, -2.0, 1.0), Vector3::new(1e-4, 0.0, 1.0)).unwrap();
    let surface: Surface = Extrusion::new(steep.into(), Vector3::Z).unwrap().into();

    for (u, v) in [(0.0, 0.0), (250.0, -40.0), (-3_000.0, 7_000.0)] {
        let point = surface.evaluate(u, v).point;
        let found = surface.project(point, None);
        let back = surface.evaluate(found.x, found.y).point;

        assert!(back.distance(point) < 1e-9, "{u} {v}: {found:?}");
        assert!(
            (found.x - u).abs() < 1e-6 * (1.0 + u.abs()),
            "{u}: {found:?}"
        );
    }
}

#[test]
fn a_pole_far_from_the_origin_keeps_the_hints_angle() {
    let far = Point3::new(9_000.0, -7_500.0, 8_250.0);
    let frame = Plane::with_x_axis(far, Vector3::new(1.0, 2.0, 3.0), Vector3::X).unwrap();
    let sphere: Surface = Sphere::new(frame, 5.0).unwrap().into();
    let cone: Surface = Cone::new(frame, 5.0, 0.4).unwrap().into();
    let hint = Point2::new(1.25, 0.0);

    for (surface, pole) in [
        (&sphere, far + frame.normal() * 5.0),
        (&sphere, far - frame.normal() * 5.0),
        (&cone, cone.pole_slots()[0].unwrap().point),
    ] {
        let found = surface.project(pole, Some(hint));

        assert_eq!(found.x, hint.x, "{found:?}");
        assert!(surface.pole_at(found).is_some());
    }
}

#[test]
fn a_revolution_profile_outside_a_plane_through_its_axis_is_refused() {
    let skew: Curve = Line::new(Point3::new(3.0, 0.0, 0.0), Vector3::new(0.0, 1.0, 1.0))
        .unwrap()
        .into();

    assert_eq!(
        Revolution::new(skew, Point3::ZERO, Vector3::Z),
        Err(GeometryError::ProfileOutsideMeridian)
    );

    let meridian: Curve = Line::new(Point3::new(3.0, 0.0, 0.0), Vector3::new(1.0, 0.0, 1.0))
        .unwrap()
        .into();

    assert!(Revolution::new(meridian, Point3::ZERO, Vector3::Z).is_ok());
}

fn flat_net(size: usize, bump: Option<(usize, usize)>) -> Surface {
    let knots: Vec<f64> = std::iter::once(0.0)
        .chain((0..size).map(|index| index as f64 / (size - 1) as f64))
        .chain(std::iter::once(1.0))
        .collect();
    let control_points = (0..size)
        .flat_map(|row| {
            (0..size).map(move |column| {
                let height = if bump == Some((column, row)) {
                    0.01
                } else {
                    0.0
                };
                Point3::new(column as f64, row as f64, height)
            })
        })
        .collect();
    BSplineSurface::new(1, 1, knots.clone(), knots, size, control_points, None)
        .unwrap()
        .into()
}

#[test]
fn a_spline_patch_with_a_bump_narrower_than_the_sampling_grid_is_not_a_plane() {
    let plane = Surface::from(PlaneSurface::new(Plane::XY).unwrap());
    let flat = flat_net(50, None);
    let bumped = flat_net(50, Some((15, 15)));

    assert_eq!(flat.same_surface(&plane), Some(Sense::Same));
    assert_eq!(plane.same_surface(&flat), Some(Sense::Same));
    assert_eq!(bumped.same_surface(&plane), None);
    assert_eq!(plane.same_surface(&bumped), None);
}

#[test]
fn projection_onto_a_profile_of_many_spans_finds_the_nearest_foot() {
    let mut random = Random::new(23);

    for surface in [
        Surface::from(dense_extrusion()),
        Surface::from(dense_revolution()),
    ] {
        let (u_range, v_range) = (
            surface.u_domain().clipped(3.0),
            surface.v_domain().clipped(3.0),
        );

        let samples: Vec<Point3> = v_range
            .split(120)
            .flat_map(|v| u_range.split(2400).map(move |u| Point2::new(u, v)))
            .map(|uv| surface.point_at(uv))
            .collect();

        for _ in 0..60 {
            let uv = interior_uv(&surface, &mut random);
            let point = surface.point_at(uv) + random.point(1.5);

            let found = surface.point_at(surface.project(point, None));
            let sampled = samples
                .iter()
                .map(|sample| sample.distance(point))
                .fold(f64::INFINITY, f64::min);

            assert!(
                found.distance(point) <= sampled + 1e-9,
                "{point}: {} against {sampled}",
                found.distance(point)
            );
        }
    }
}

#[test]
fn projection_leaves_a_corner_where_the_surface_curves_back_from_the_point() {
    let rail = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(0.15, 0.0, 0.15),
        Point3::new(1.8, 0.0, 1.7),
        Point3::new(1.92, 0.0, 1.8),
    ];
    let lifted = rail.map(|point| point + Vector3::new(0.0, 0.6, 0.0));

    let spline = BSplineSurface::new(
        3,
        1,
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.06, 0.06],
        4,
        rail.iter().chain(&lifted).copied().collect(),
        None,
    )
    .unwrap();
    let surface = Surface::from(spline);
    let foot = Point2::new(0.9375, 0.0);

    let point = surface.point_at(foot);

    let found = [None, Some(Point2::new(1.0, 0.0))].map(|hint| surface.project(point, hint));

    for uv in found {
        assert!(surface.point_at(uv).distance(point) < 1e-9, "{uv}");
        assert!((uv - foot).length() < 1e-9, "{uv}");
    }
}

#[test]
fn a_point_just_beyond_the_side_of_a_strip_of_many_turns_projects_onto_its_own_turn() {
    let turns = 40;
    let spans = 4 * turns;
    let pitch = 0.5;
    let corner_weight = FRAC_PI_4.cos_libm();

    let at = |radius: f64, half_steps: usize| {
        let angle = FRAC_PI_4 * half_steps as f64;
        let stretch = if half_steps % 2 == 1 {
            1.0 / corner_weight
        } else {
            1.0
        };
        Point3::new(
            radius * stretch * angle.cos_libm(),
            radius * stretch * angle.sin_libm(),
            pitch * half_steps as f64 / 8.0,
        )
    };
    let count = 2 * spans + 1;
    let mut v_knots = vec![0.0; 3];

    for span in 1..spans {
        v_knots.extend([span as f64; 2]);
    }

    v_knots.extend([spans as f64; 3]);

    let control_points: Vec<Point3> = (0..count)
        .flat_map(|index| [at(1.0, index), at(2.0, index)])
        .collect();
    let weights: Vec<f64> = (0..count)
        .flat_map(|index| [if index % 2 == 1 { corner_weight } else { 1.0 }; 2])
        .collect();

    let surface = Surface::from(
        BSplineSurface::new(
            1,
            2,
            vec![0.0, 0.0, 1.0, 1.0],
            v_knots,
            2,
            control_points,
            Some(weights),
        )
        .unwrap(),
    );
    let beyond = 8e-5;

    let missed: Vec<(f64, f64)> = (0..400)
        .flat_map(|step| [(0.0, step), (1.0, step)])
        .map(|(u, step)| {
            let foot = Point2::new(u, spans as f64 * f64::from(step) / 400.0);
            let side = surface.point_at(foot);
            let radial = Vector3::new(side.x, side.y, 0.0).normalize();
            let outward = if u == 0.0 { -radial } else { radial };

            let point = side + outward * beyond;
            let found = surface.point_at(surface.project(point, None));
            (foot.y, found.distance(point))
        })
        .filter(|(_, distance)| *distance > 2.0 * beyond)
        .collect();

    assert!(missed.is_empty(), "{missed:?}");
}

fn whole(spline: &BSplineSurface) -> Aabb2 {
    let surface = Surface::from(spline.clone());
    let (u, v) = (
        surface.u_domain().bounded().unwrap(),
        surface.v_domain().bounded().unwrap(),
    );
    Aabb2::from_points([
        Point2::new(u.start(), v.start()),
        Point2::new(u.end(), v.end()),
    ])
    .unwrap()
}

fn evaluations() -> usize {
    spline_counting::POINTS.with(Cell::get) + spline_counting::DERIVATIVES.with(Cell::get)
}

#[test]
fn the_flanks_of_a_long_thread_are_told_apart_span_by_span_without_evaluating_them() {
    let helix = Helix {
        turns: 40,
        pitch: 2.0,
    };
    let rising = helix.flank([(3.8, 0.0), (4.6, 0.4)]);
    let falling = helix.flank([(3.8, 1.2), (4.6, 0.8)]);
    let crossing = helix.flank([(3.8, 0.3), (4.6, -0.1)]);
    let before = evaluations();

    let apart = rising.patches_apart(whole(&rising), &falling, whole(&falling), LINEAR_RESOLUTION);
    let crossed = rising.patches_apart(
        whole(&rising),
        &crossing,
        whole(&crossing),
        LINEAR_RESOLUTION,
    );

    assert!(apart);
    assert!(!crossed);
    assert_eq!(evaluations(), before);
}

#[test]
fn a_box_just_off_a_long_flank_misses_its_span_patches_but_not_their_control_windows() {
    let helix = Helix {
        turns: 40,
        pitch: 2.0,
    };
    let flank = helix.flank([(3.8, 0.0), (4.6, 0.4)]);
    let surface = Surface::from(flank.clone());
    let at = surface.evaluate(0.5, 100.5);

    let off = Aabb::from_point(at.point + at.normal().unwrap() * 0.15).expanded(0.02);
    let on = Aabb::from_point(at.point).expanded(0.02);

    assert!(flank.patches_miss(&off));
    assert!(!flank.hulls_miss(&off));
    assert!(!flank.patches_miss(&on));
}

#[test]
fn a_point_near_a_long_flank_projects_from_its_hint_without_searching_the_whole_strip() {
    let helix = Helix {
        turns: 40,
        pitch: 2.0,
    };
    let surface = Surface::from(helix.flank([(3.8, 0.0), (4.6, 0.4)]));
    let lifted: Vec<(Point3, Point2)> = (0..200)
        .map(|step| {
            let foot = Point2::new(0.3 + 0.002 * f64::from(step), 0.79 * f64::from(step));
            let at = surface.evaluate(foot.x, foot.y);
            (at.point + at.normal().unwrap() * 1e-4, foot)
        })
        .collect();
    let hint = |foot: Point2| foot + Point2::new(0.01, 0.02);

    let start = evaluations();
    let near: Vec<Point2> = lifted
        .iter()
        .map(|(point, foot)| surface.project_near(*point, hint(*foot)))
        .collect();
    let between = evaluations();
    let searched: Vec<Point2> = lifted
        .iter()
        .map(|(point, foot)| surface.project(*point, Some(hint(*foot))))
        .collect();
    let end = evaluations();

    let (from_hints, searching) = (between - start, end - between);

    for ((near, searched), (_, foot)) in near.iter().zip(&searched).zip(&lifted) {
        assert_eq!(near, searched);
        assert!((*near - *foot).length() < 1e-9, "{near} {foot}");
    }

    assert!(from_hints <= 20 * lifted.len(), "{from_hints}");
    assert!(5 * from_hints < searching, "{from_hints} {searching}");
}
