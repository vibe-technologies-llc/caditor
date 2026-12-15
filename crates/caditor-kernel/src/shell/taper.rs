use caditor_geometry::{Maths, Plane, Point3, RigidTransform, Vector3};

use crate::{
    curve::{Circle, Curve, Line},
    interval::Interval,
    surface::{Cone, Cylinder, Surface},
    tolerance::{ANGULAR_RESOLUTION, LINEAR_RESOLUTION},
    topology::Edge,
};

const MERIDIAN: f64 = 1e-9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Slopes {
    pub(super) from: f64,
    pub(super) to: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Radii {
    pub(super) from: f64,
    pub(super) to: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Taper {
    axis: Plane,
    shift: Vector3,
    radii: Radii,
    slopes: Slopes,
    surface: Surface,
}

struct Split {
    height: f64,
    radial: Vector3,
}

impl Taper {
    pub(super) fn new(axis: Plane, hinge: f64, slopes: Slopes, middle: f64) -> Option<Self> {
        Self::between(
            axis,
            Radii {
                from: hinge,
                to: hinge,
            },
            slopes,
            middle,
        )
    }

    pub(super) fn between(axis: Plane, radii: Radii, slopes: Slopes, middle: f64) -> Option<Self> {
        let along = axis.normal();
        let radius = radii.to + middle * slopes.to;
        let anchor = Plane::from_frame(axis.origin() + along * middle, along, axis.x_axis())?;
        let half_angle = slopes.to.atan_libm();

        let surface: Surface = if half_angle.abs() <= ANGULAR_RESOLUTION {
            Cylinder::new(anchor, radius).ok()?.into()
        } else {
            Cone::new(anchor, radius, half_angle).ok()?.into()
        };
        Some(Self {
            axis,
            shift: Vector3::ZERO,
            radii,
            slopes,
            surface,
        })
    }

    pub(super) fn shifted(self, shift: Vector3) -> Option<Self> {
        let moving = RigidTransform::translation(shift)?;
        let surface = self.surface.transformed(&moving).ok()?;
        Some(Self {
            axis: self.axis.transformed(&moving),
            shift: self.shift + shift,
            surface,
            ..self
        })
    }

    pub(super) fn surface(&self) -> &Surface {
        &self.surface
    }

    pub(super) fn same_as(&self, other: &Self) -> bool {
        let (here, there) = (self.axis.normal(), other.axis.normal());
        let off_axis = (other.axis.origin() - self.axis.origin()).reject_from(here);
        here.dot(there) >= 1.0 - ANGULAR_RESOLUTION
            && off_axis.length() <= LINEAR_RESOLUTION
            && self.shift.distance(other.shift) <= LINEAR_RESOLUTION
            && (self.radii.from - other.radii.from).abs() <= LINEAR_RESOLUTION
            && (self.radii.to - other.radii.to).abs() <= LINEAR_RESOLUTION
            && (self.slopes.from - other.slopes.from).abs() <= ANGULAR_RESOLUTION
            && (self.slopes.to - other.slopes.to).abs() <= ANGULAR_RESOLUTION
    }

    fn split(&self, point: Point3) -> Split {
        let local = point - self.axis.origin();
        let height = local.dot(self.axis.normal());
        Split {
            height,
            radial: local - self.axis.normal() * height,
        }
    }

    fn before(&self, height: f64) -> f64 {
        self.radii.from + height * self.slopes.from
    }

    fn after(&self, height: f64) -> f64 {
        self.radii.to + height * self.slopes.to
    }

    fn scaled(
        &self,
        point: Point3,
        from: fn(&Self, f64) -> f64,
        to: fn(&Self, f64) -> f64,
    ) -> Point3 {
        let Split { height, radial } = self.split(point);
        let (before, after) = (from(self, height), to(self, height));

        if before.abs() <= LINEAR_RESOLUTION {
            return point;
        }
        self.axis.origin() + self.axis.normal() * height + radial * (after / before)
    }

    pub(super) fn carried(&self, point: Point3) -> Point3 {
        self.scaled(point + self.shift, Self::before, Self::after)
    }

    pub(super) fn pulled_back(&self, point: Point3) -> Point3 {
        self.scaled(point, Self::after, Self::before) - self.shift
    }

    pub(super) fn residual(&self, point: Point3) -> (f64, Vector3) {
        let Split { height, radial } = self.split(point);
        let outward = radial.try_normalize().unwrap_or(self.axis.x_axis());
        let slant = (1.0 + self.slopes.to * self.slopes.to).sqrt();

        let beyond = radial.length() - self.after(height);
        (
            beyond / slant,
            (outward - self.axis.normal() * self.slopes.to) / slant,
        )
    }

    pub(super) fn carried_edge(&self, edge: &Edge) -> Option<(Curve, Interval)> {
        let interval = edge.interval();
        match edge.curve() {
            Curve::Circle(circle) => {
                let frame = Plane::from_frame(
                    circle.center() + self.shift,
                    circle.frame().normal(),
                    circle.frame().x_axis(),
                )?;
                let Split { height, radial } = self.split(frame.origin());

                let coaxial = frame.normal().cross(self.axis.normal()).length()
                    <= ANGULAR_RESOLUTION
                    && radial.length() <= LINEAR_RESOLUTION;

                if !coaxial {
                    return None;
                }

                let before = self.before(height);

                if before.abs() <= LINEAR_RESOLUTION {
                    return None;
                }

                let radius = circle.radius() * self.after(height) / before;
                let carried = Circle::new(frame, radius).ok()?;
                Some((carried.into(), interval))
            }

            Curve::Line(line) => {
                let start = edge.curve().point(interval.start());
                let end = edge.curve().point(interval.end());
                let Split { radial, .. } = self.split(start + self.shift);
                let meridian = self.axis.normal().cross(radial);

                if line.direction().dot(meridian).abs() > MERIDIAN * meridian.length().max(1.0) {
                    return None;
                }

                let (from, to) = (self.carried(start), self.carried(end));

                let carried = Line::through(from, to).ok()?;
                Some((carried.into(), Interval::new(0.0, from.distance(to))?))
            }

            _ => None,
        }
    }
}
