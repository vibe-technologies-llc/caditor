use caditor_document::{
    Extrude, ExtrudeEnd, ExtrudeExtent, FeatureId, FeatureKind, ParameterValues, RegionChoice,
    SolidFeature, SolidStart, Transaction, displayed_axis, displayed_start_offset,
};
use caditor_expression::{Dimension, Expression};
use caditor_geometry::{Aabb2, Plane, Point3, Ray, Vector2, Vector3};
use caditor_render::{Batch, View};

use crate::{
    handle_snap::{self, Guide, Snap},
    manipulator::{self, Held},
    model::Model,
    move_manipulator::{
        ARROW_POINTS, Arrow, END_ON, GAP_POINTS, HIT_POINTS, Handle, HandleSegment, Reach,
        segment_distance, step_for,
    },
    reversing::{self, Flip},
    scene_palette::ScenePalette,
    selection,
    units::Units,
};

#[cfg(test)]
const GRIP_FRACTION: f64 = 0.6;

#[derive(Clone, Copy, Debug, PartialEq)]
struct ReachArrow {
    reach: Reach,
    end: Point3,
    direction: Vector3,
    per_point: f64,
}

impl ReachArrow {
    fn segment(&self) -> (Point3, Point3) {
        (
            self.end + self.direction * GAP_POINTS * self.per_point,
            self.end + self.direction * ARROW_POINTS * self.per_point,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReachHandles {
    pub feature: FeatureId,
    arrows: [Option<ReachArrow>; 2],
    forward: Vector3,
}

fn shown_extrude(model: &Model, feature: FeatureId) -> Option<&Extrude> {
    let kind = model
        .draft_kind(feature)
        .or_else(|| Some(&model.document().feature(feature)?.kind))?;
    match kind {
        FeatureKind::Solid(SolidFeature::Extrude(extrude)) => Some(extrude),
        _ => None,
    }
}

fn committed_extrude(model: &Model, feature: FeatureId) -> Option<&Extrude> {
    match &model.document().feature(feature)?.kind {
        FeatureKind::Solid(SolidFeature::Extrude(extrude)) => Some(extrude),
        _ => None,
    }
}

fn length(parameters: &ParameterValues, expression: &Expression) -> Option<f64> {
    expression
        .evaluate_as(Dimension::LENGTH, &|id| parameters.value(id))
        .ok()
}

pub fn start_offset(
    model: &Model,
    feature: FeatureId,
    sketch_plane: &Plane,
    start: Option<&SolidStart>,
) -> Option<f64> {
    match start {
        None => Some(0.0),
        Some(SolidStart::Distance(distance)) => length(model.shown_parameters(feature), distance),

        Some(SolidStart::Plane(target)) => {
            displayed_start_offset(model.evaluation(), feature, sketch_plane, target)
        }
    }
}

fn reaches(parameters: &ParameterValues, extent: &ExtrudeExtent) -> [Option<(Reach, f64, f64)>; 2] {
    let end_length = |end: &ExtrudeEnd| end.distance().and_then(|value| length(parameters, value));
    match extent {
        ExtrudeExtent::OneSide { end, reversed } => {
            let sign = if *reversed { -1.0 } else { 1.0 };
            [
                end_length(end).map(|value| (Reach::Only, sign, value)),
                None,
            ]
        }

        ExtrudeExtent::Symmetric { distance } => [
            length(parameters, distance).map(|value| (Reach::Symmetric, 1.0, value / 2.0)),
            None,
        ],
        ExtrudeExtent::TwoSides { forward, backward } => [
            end_length(forward).map(|value| (Reach::Forward, 1.0, value)),
            end_length(backward).map(|value| (Reach::Backward, -1.0, value)),
        ],
    }
}

fn distance_of(model: &Model, extent: &ExtrudeExtent, reach: Reach) -> Option<f64> {
    let parameters = model.parameters();
    let end_length = |end: &ExtrudeEnd| end.distance().and_then(|value| length(parameters, value));
    match (extent, reach) {
        (ExtrudeExtent::OneSide { end, .. }, Reach::Only) => end_length(end),
        (ExtrudeExtent::Symmetric { distance }, Reach::Symmetric) => length(parameters, distance),
        (ExtrudeExtent::TwoSides { forward, .. }, Reach::Forward) => end_length(forward),
        (ExtrudeExtent::TwoSides { backward, .. }, Reach::Backward) => end_length(backward),
        _ => None,
    }
}

fn slot_mut(extent: &mut ExtrudeExtent, reach: Reach) -> Option<&mut Expression> {
    match (extent, reach) {
        (ExtrudeExtent::OneSide { end, .. }, Reach::Only)
        | (ExtrudeExtent::TwoSides { forward: end, .. }, Reach::Forward)
        | (ExtrudeExtent::TwoSides { backward: end, .. }, Reach::Backward) => match end {
            ExtrudeEnd::Distance(distance) => Some(distance),
            _ => None,
        },
        (ExtrudeExtent::Symmetric { distance }, Reach::Symmetric) => Some(distance),
        _ => None,
    }
}

fn held(model: &Model, feature: FeatureId, extrude: &Extrude, reach: Reach) -> Option<Held> {
    let mut extent = extrude.extent.clone();

    let slot = slot_mut(&mut extent, reach)?;
    Some(Held::of(
        model.document(),
        feature,
        reach.field_caption(),
        slot,
    ))
}

pub fn swept_bounds(model: &Model, extrude: &Extrude, plane: &Plane) -> Option<Aabb2> {
    let document = model.document();
    let chosen = match (&extrude.regions, extrude.wall.as_deref()) {
        (RegionChoice::Chosen(_), None) => selection::offered(model.evaluation(), extrude.sketch)
            .and_then(|offered| {
                let keys = offered.chosen(&extrude.regions);
                offered
                    .regions
                    .iter()
                    .filter(|region| keys.contains(&region.region.key()))
                    .filter_map(|region| region.region.bounds())
                    .reduce(Aabb2::union)
            }),
        _ => None,
    };
    chosen.or_else(|| {
        let bounds = model.sketch_bounds(document.feature(extrude.sketch)?)?;
        let centre = plane.to_local(bounds.center());

        let half = plane.to_local(bounds.max()) - centre;
        let half = Vector2::new(half.x.abs(), half.y.abs());
        Aabb2::from_points([centre - half, centre + half])
    })
}

const DIRECTION_ALONG_PLANE: f64 = 1e-6;

fn base_of(model: &Model, feature: FeatureId, extrude: &Extrude) -> Option<(Point3, Vector3)> {
    let document = model.document();
    let plane = crate::scene::sketch_plane(document, model.evaluation(), extrude.sketch)?;
    let start = start_offset(model, feature, &plane, extrude.start.as_ref())?;
    let bounds = swept_bounds(model, extrude, &plane)?;
    let normal = plane.normal();
    let direction = match extrude.direction.as_deref() {
        Some(reference) => {
            let axis = displayed_axis(model.evaluation(), feature, reference)?;
            let along = axis.direction().try_normalize()?;
            let dot = along.dot(normal);

            if dot.abs() <= DIRECTION_ALONG_PLANE {
                return None;
            }
            if dot < 0.0 { -along } else { along }
        }

        None => normal,
    };
    Some((plane.to_world(bounds.center()) + normal * start, direction))
}

pub fn primary(model: &Model, feature: FeatureId) -> Option<Reach> {
    let extrude = committed_extrude(model, feature)?;
    let (reach, ..) = reaches(model.parameters(), &extrude.extent)
        .into_iter()
        .flatten()
        .next()?;

    let free = held(model, feature, extrude, reach)?.driven().is_none();
    free.then_some(reach)
}

pub fn reach_lines(model: &Model, feature: FeatureId) -> Vec<(Reach, [Point3; 2])> {
    let Some(extrude) = committed_extrude(model, feature) else {
        return Vec::new();
    };
    let Some((base, normal)) = base_of(model, feature, extrude) else {
        return Vec::new();
    };
    reaches(model.parameters(), &extrude.extent)
        .into_iter()
        .flatten()
        .map(|(reach, sign, distance)| {
            let direction = normal * sign * distance;
            let from = match reach {
                Reach::Symmetric => base - direction,
                Reach::Only | Reach::Forward | Reach::Backward => base,
            };
            (reach, [from, base + direction])
        })
        .collect()
}

impl ReachHandles {
    pub fn of(
        model: &Model,
        feature: FeatureId,
        view: &View,
        pixels_per_point: f64,
    ) -> Option<Self> {
        let extrude = shown_extrude(model, feature)?;
        let parameters = model.shown_parameters(feature);
        let (base, normal) = base_of(model, feature, extrude)?;
        let forward = view.forward();

        let arrow = |found: Option<(Reach, f64, f64)>| {
            let (reach, sign, distance) = found?;
            let direction = normal * sign;

            let end = base + direction * distance;
            let depth = view.view_depth(end);
            let per_point = pixels_per_point * view.units_per_pixel_at(depth);

            let shown = view.is_drawn_at(depth)
                && per_point.is_finite()
                && per_point > 0.0
                && direction.dot(view.sight_at(end)).abs() < END_ON;
            shown.then_some(ReachArrow {
                reach,
                end,
                direction,
                per_point,
            })
        };
        let arrows = reaches(parameters, &extrude.extent).map(arrow);
        arrows.iter().any(Option::is_some).then_some(Self {
            feature,
            arrows,
            forward,
        })
    }

    pub fn driven(&self, model: &Model, handle: Handle) -> Option<String> {
        let Handle::Reach(reach) = handle else {
            return None;
        };
        held(
            model,
            self.feature,
            committed_extrude(model, self.feature)?,
            reach,
        )?
        .driven()
    }

    fn arrows(&self) -> impl Iterator<Item = &ReachArrow> {
        self.arrows.iter().flatten()
    }

    fn arrow(&self, reach: Reach) -> Option<&ReachArrow> {
        self.arrows().find(|arrow| arrow.reach == reach)
    }

    pub fn segments(&self) -> Vec<HandleSegment> {
        self.arrows().map(ReachArrow::segment).collect()
    }

    pub fn step(&self) -> f64 {
        self.arrows()
            .next()
            .map_or(1.0, |arrow| step_for(arrow.per_point))
    }

    pub fn hit(&self, view: &View, cursor: Vector2, pixels_per_point: f64) -> Option<Handle> {
        let reach = HIT_POINTS * pixels_per_point;
        self.arrows()
            .filter_map(|arrow| {
                let (from, to) = arrow.segment();

                let distance = segment_distance(view.project(from)?, view.project(to)?, cursor);
                Some((distance, Handle::Reach(arrow.reach)))
            })
            .filter(|(distance, _)| *distance <= reach)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, handle)| handle)
    }

    #[cfg(test)]
    pub fn grip(&self, handle: Handle, along: f64) -> Option<Point3> {
        let Handle::Reach(reach) = handle else {
            return None;
        };
        let arrow = self.arrow(reach)?;
        let (from, tip) = arrow.segment();
        Some(from.lerp(tip, GRIP_FRACTION) + arrow.direction * along)
    }

    #[cfg(test)]
    pub fn foot(&self, handle: Handle) -> Option<Point3> {
        let Handle::Reach(reach) = handle else {
            return None;
        };
        Some(self.arrow(reach)?.end)
    }

    pub fn add_to(&self, batch: &mut Batch, palette: &ScenePalette, highlighted: Option<Handle>) {
        for arrow in self.arrows() {
            let (from, tip) = arrow.segment();
            let colour = if highlighted == Some(Handle::Reach(arrow.reach)) {
                palette.handle_highlighted
            } else {
                palette.handle
            };

            Arrow {
                from,
                tip,
                direction: arrow.direction,
                per_point: arrow.per_point,
                forward: self.forward,
            }
            .add_to(batch, colour);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReachDrag {
    start: Extrude,
    flipped: Extrude,
    reach: Reach,
    end: Point3,
    direction: Vector3,
    grabbed: f64,
    step: f64,
    from: f64,
    distance: f64,
    snapped: Option<Snap>,
}

impl ReachDrag {
    pub fn begin(model: &Model, handles: &ReachHandles, reach: Reach, ray: Ray) -> Option<Self> {
        let start = committed_extrude(model, handles.feature)?;
        let arrow = handles.arrow(reach)?;
        let from = distance_of(model, &start.extent, reach)?;
        let grabbed = ray.closest_along_line(arrow.end, arrow.direction)?;
        let flipped = match reach {
            Reach::Only => reversing::flipped_by_body(model, handles.feature, start),
            Reach::Symmetric | Reach::Forward | Reach::Backward => start.clone(),
        };

        Some(Self {
            start: start.clone(),
            flipped,
            reach,
            end: arrow.end,
            direction: arrow.direction,
            grabbed,
            step: handles.step(),
            from,
            distance: from,
            snapped: None,
        })
    }

    fn grown(&self, pulled: f64) -> f64 {
        match self.reach {
            Reach::Symmetric => 2.0 * pulled,
            Reach::Only | Reach::Forward | Reach::Backward => pulled,
        }
    }

    fn limited(&self, distance: f64) -> f64 {
        match self.reach {
            Reach::Only => distance.abs().max(self.step).copysign(distance),
            Reach::Symmetric | Reach::Forward | Reach::Backward => distance.max(self.step),
        }
    }

    fn flips(&self) -> bool {
        self.distance < 0.0
    }

    pub fn guide(&self) -> Guide {
        Guide::Line {
            base: self.end,
            direction: self.direction,
        }
    }

    pub fn follow(&mut self, ray: Ray, free: bool, snap: Option<Snap>) -> bool {
        let pulled = ray
            .closest_along_line(self.end, self.direction)
            .map(|at| self.from + self.grown(at - self.grabbed));
        let snapped = snap.filter(|_| !free).and_then(|snap| {
            let distance = self.from + self.grown(snap.along(self.end, self.direction)?);
            let off = handle_snap::off_line(&ray, self.end, self.direction);
            snap.holds(distance, pulled, off, self.step)
                .then_some((distance, snap))
        });

        let (distance, snap) = match snapped {
            Some((distance, snap)) => (distance, Some(snap)),

            None => {
                let Some(wanted) = pulled else {
                    return false;
                };
                let rounded = if free {
                    wanted
                } else {
                    handle_snap::stepped_from(self.from, wanted, self.step)
                };
                (rounded, None)
            }
        };
        let distance = self.limited(distance);

        let changed = distance != self.distance || snap != self.snapped;

        self.distance = distance;
        self.snapped = snap;
        changed
    }

    pub fn has_moved(&self) -> bool {
        self.distance != self.from
    }

    pub fn transaction(&self, model: &Model, feature: FeatureId) -> Option<Transaction> {
        let distance = model.units().measured(self.distance.abs());
        let held = held(model, feature, &self.start, self.reach)?;
        let mut extrude = match self.flips() {
            true => self.flipped.clone(),
            false => self.start.clone(),
        };
        let mut named = Vec::new();

        held.set(
            slot_mut(&mut extrude.extent, self.reach)?,
            distance,
            &mut named,
        );

        let kind = FeatureKind::Solid(SolidFeature::Extrude(extrude));
        manipulator::keeping_names(model.document(), feature, kind, named)
    }

    pub fn readout(&self, units: Units) -> String {
        let shown = format!(
            "{} {}",
            self.reach.caption(),
            units.readout_text(self.distance.abs())
        );
        let shown = match self.snapped {
            Some(snap) => format!("{shown} {}", snap.kind.words()),
            None => shown,
        };
        let flip = self
            .flips()
            .then(|| Flip::between(&self.start, &self.flipped))
            .flatten();
        match flip {
            Some(flip) => format!("{shown}, {}", flip.words()),
            None => shown,
        }
    }
}

pub fn typed(
    model: &Model,
    feature: FeatureId,
    reach: Reach,
    value: Expression,
) -> Option<Transaction> {
    let start = committed_extrude(model, feature)?;
    let held = held(model, feature, start, reach)?;
    let (value, negative) = match reach {
        Reach::Only => reversing::unsigned(model.parameters(), value),
        Reach::Symmetric | Reach::Forward | Reach::Backward => (value, false),
    };
    let mut extrude = start.clone();
    let mut named = Vec::new();

    held.set(slot_mut(&mut extrude.extent, reach)?, value, &mut named);

    let extrude = if negative {
        reversing::flipped_by_body(model, feature, &extrude)
    } else {
        extrude
    };
    let kind = FeatureKind::Solid(SolidFeature::Extrude(extrude));
    manipulator::keeping_names(model.document(), feature, kind, named)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dragged_distance_replaces_only_its_own_end() {
        let ten = Expression::number(10.0);
        let two = ExtrudeExtent::two_sides(ten.clone(), ten.clone());

        let mut changed = two.clone();
        let mut unchanged = two.clone();

        if let Some(slot) = slot_mut(&mut changed, Reach::Backward) {
            *slot = Expression::number(4.0);
        }

        assert!(slot_mut(&mut unchanged, Reach::Only).is_none());
        assert_eq!(
            changed,
            ExtrudeExtent::two_sides(ten.clone(), Expression::number(4.0))
        );
        assert_eq!(unchanged, two);
    }
}
