use caditor_geometry::{Point2, Vector2};

use crate::tolerance::LINEAR_RESOLUTION;

const MEET_SLACK: f64 = 0.1 * LINEAR_RESOLUTION;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Meridian {
    Line { radius: f64, slope: f64 },
    Level(f64),
    Arc { center: Point2, radius: f64 },
}

impl Meridian {
    pub fn tangent_gap(&self, other: &Self) -> Option<(f64, f64)> {
        let Self::Arc { center, radius } = *self else {
            return None;
        };

        let apart = match *other {
            Self::Level(height) => center.y - height,
            Self::Line { .. } => line_distance(*other, center)?,
            Self::Arc { .. } => return None,
        };

        Some((apart.abs() - radius, apart.signum()))
    }
}

fn line_distance(line: Meridian, point: Point2) -> Option<f64> {
    match line {
        Meridian::Line { radius, slope } => {
            Some((point.x - radius - slope * point.y) / (1.0 + slope * slope).sqrt())
        }

        Meridian::Level(height) => Some(point.y - height),
        Meridian::Arc { .. } => None,
    }
}

fn line_direction(line: Meridian) -> Option<Vector2> {
    match line {
        Meridian::Line { slope, .. } => Some(Vector2::new(slope, 1.0).normalize()),
        Meridian::Level(_) => Some(Vector2::NEG_X),
        Meridian::Arc { .. } => None,
    }
}

fn nearest(candidates: impl IntoIterator<Item = Point2>, near: Point2) -> Option<Point2> {
    candidates
        .into_iter()
        .filter(|candidate| candidate.is_finite() && candidate.x > 0.0)
        .min_by(|a, b| a.distance(near).total_cmp(&b.distance(near)))
}

pub(super) fn meet(first: Meridian, second: Meridian, near: Point2) -> Option<Point2> {
    match (first, second) {
        (
            Meridian::Line {
                radius: low,
                slope: rising,
            },
            Meridian::Line { radius, slope },
        ) => {
            let up = (radius - low) / (rising - slope);
            let across = low + rising * up;

            (up.is_finite() && across.is_finite() && across > 0.0).then(|| Point2::new(across, up))
        }

        (Meridian::Line { radius, slope }, Meridian::Level(height))
        | (Meridian::Level(height), Meridian::Line { radius, slope }) => {
            let across = radius + slope * height;

            (across.is_finite() && across > 0.0).then(|| Point2::new(across, height))
        }

        (Meridian::Level(_), Meridian::Level(_)) => None,

        (Meridian::Arc { center, radius }, line @ (Meridian::Line { .. } | Meridian::Level(_)))
        | (line @ (Meridian::Line { .. } | Meridian::Level(_)), Meridian::Arc { center, radius }) =>
        {
            let apart = line_distance(line, center)?;
            let along = line_direction(line)?;

            if apart.abs() - radius > MEET_SLACK {
                return None;
            }

            let normal = Vector2::new(along.y, -along.x);
            let foot = center - normal * apart;
            let half = (radius * radius - apart * apart).max(0.0).sqrt();

            nearest([foot + along * half, foot - along * half], near)
        }

        (
            Meridian::Arc {
                center: first_center,
                radius: first_radius,
            },
            Meridian::Arc {
                center: second_center,
                radius: second_radius,
            },
        ) => {
            let between = second_center - first_center;
            let apart = between.length();

            if apart <= f64::MIN_POSITIVE
                || apart - (first_radius + second_radius) > MEET_SLACK
                || (first_radius - second_radius).abs() - apart > MEET_SLACK
            {
                return None;
            }

            let toward = between / apart;
            let reach = (apart * apart + first_radius * first_radius
                - second_radius * second_radius)
                / (2.0 * apart);
            let half = (first_radius * first_radius - reach * reach)
                .max(0.0)
                .sqrt();

            let base = first_center + toward * reach;
            let across = Vector2::new(-toward.y, toward.x);

            nearest([base + across * half, base - across * half], near)
        }
    }
}
