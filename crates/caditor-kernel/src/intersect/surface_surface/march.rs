use caditor_geometry::{Aabb, Point2, Point3, Vector2, Vector3};

use crate::{
    coordinates::angle_between,
    curve::{Curve, IntersectionCurve},
    interrupt,
    intersect::{
        IntersectionError, SurfacePatch, boxes_overlap, parameter_slack,
        solve::{
            Constraint, Contact, Coordinate, SeparationForm, bracket_reachable_root,
            carried_on_plane, closest_approach, contact_direction, contact_normals, nearest_turn,
            parallel_normals, refine_contact, refine_on_plane, uv_direction,
        },
        surface_surface::{
            Raw, RawCurve, RawPoint,
            isolated::{IsolatedTouch, isolated_touch},
            recognize::recognize,
            subdivision::{MIN_LEAF, Subdivision},
        },
        wrap_into,
    },
    surface::Surface,
    tally,
    tolerance::LINEAR_RESOLUTION,
};

const TOLERANCE: f64 = LINEAR_RESOLUTION;
const MAX_SEED_PAIRS: usize = 1 << 17;
const MAX_SEED_DEPTH: usize = 40;
const TOUCH_SINE: f64 = STOP_SINE;
const TOUCH_SEARCH_SINE: f64 = 0.05;
const STOP_SINE: f64 = 1e-6;
const FAR_STOP_SINE: f64 = 1e-8;
const PASSING_GAP: f64 = STOP_SINE * STOP_SINE;
const MET_GAP: f64 = 1e-3 * LINEAR_RESOLUTION;
const SEED_MERGE: f64 = 1e-7;
const COVERED_SINE: f64 = 0.2;
const ON_BRANCH: f64 = 10.0 * LINEAR_RESOLUTION;
const STEP_FRACTION: f64 = 0.125;
const TARGET_TURN: f64 = 0.1;
const MAX_TURN: f64 = 0.3;
const MAX_CORRECTION: f64 = 0.35;
const MAX_SAGITTA: f64 = 0.03;
const CHORD_CHECKS: [f64; 3] = [0.5, 0.25, 0.75];
const HINT_REACH: f64 = 1e3 * LINEAR_RESOLUTION;
const MIN_STEP: f64 = 1e-2 * LINEAR_RESOLUTION;
const MAX_STEPS: usize = 1 << 15;
const GRID: usize = 3;
const MAX_ARC_TO_CHORD: f64 = 2.0;
const EXIT_BISECTIONS: usize = 48;
const PERIOD_SLACK: f64 = 1e-9;
const TOUCH_SLACK: f64 = 0.1;
const HAIRPIN_SINE: f64 = 1e-4;
const MAX_HOP: f64 = 8.0 * LINEAR_RESOLUTION;
const HOP_STRAY: f64 = 0.1 * LINEAR_RESOLUTION;
const MAX_HOPS: usize = 8;

#[derive(Clone, Copy, Debug)]
struct Seed {
    contact: Contact,
    sine: f64,
}

fn signed_distance(surface: &Surface, point: Point3) -> f64 {
    let uv = surface.project(point, None);
    let offset = point - surface.point_at(uv);
    match surface.normal(uv.x, uv.y) {
        Some(normal) => offset.dot(normal),
        None => offset.length(),
    }
}

struct Arena<'s, 'a> {
    subdivision: &'s mut Subdivision<'a>,
    other: &'a Surface,
    apart: Vec<Option<bool>>,
    leaf: f64,
}

impl<'s, 'a> Arena<'s, 'a> {
    fn new(subdivision: &'s mut Subdivision<'a>, other: &'a Surface) -> Self {
        let leaf = subdivision.leaf();
        Self {
            subdivision,
            other,
            apart: Vec::new(),
            leaf,
        }
    }

    fn apart(&mut self, index: usize) -> bool {
        if let Some(Some(apart)) = self.apart.get(index) {
            return *apart;
        }

        let apart = self.subdivision.apart_from(index, self.other);

        if self.apart.len() <= index {
            self.apart.resize(index + 1, None);
        }

        if let Some(slot) = self.apart.get_mut(index) {
            *slot = Some(apart);
        }
        apart
    }
}

struct Tracer<'a> {
    patches: [SurfacePatch<'a>; 2],
    max_step: f64,
    curves: Vec<(Curve, Aabb)>,
    points: Vec<RawPoint>,
    touches: Vec<Point3>,
}

struct Marched {
    contacts: Vec<Contact>,
    closed: bool,
    tangent_end: bool,
}

enum Stalled {
    Tangent,
    Collapsed,
}

enum StallTouch {
    Ahead(Contact),
    Passed(Contact),
}

struct Step {
    contact: Contact,
    tangent: Vector3,
    turn: f64,
    on_boundary: bool,
    leaves_through: Option<Contact>,
}

impl<'a> Tracer<'a> {
    fn surfaces(&self) -> [&'a Surface; 2] {
        let [first, second] = self.patches;
        [first.surface(), second.surface()]
    }

    fn inside(&self, contact: &Contact) -> bool {
        let [first, second] = self.patches;
        let [a, b] = contact.uv;
        first.contains(a) && second.contains(b)
    }

    fn at_pole(&self, contact: &Contact) -> bool {
        let [first, second] = self.surfaces();
        let [first_uv, second_uv] = contact.uv;
        first.pole_at(first_uv).is_some() || second.pole_at(second_uv).is_some()
    }

    fn seed_at(&self, contact: Contact) -> Option<Seed> {
        if !self.inside(&contact) {
            return None;
        }

        let sine = contact_direction(self.surfaces(), &contact).map_or(0.0, |(_, sine)| sine);
        Some(Seed { contact, sine })
    }

    fn on_both(&self, contact: &Contact) -> bool {
        let [first, second] = self.surfaces();
        let [first_uv, second_uv] = contact.uv;
        first
            .point_at(first_uv)
            .distance(second.point_at(second_uv))
            <= MET_GAP
    }

    fn hint_seed(&self, point: Point3) -> Option<Seed> {
        let [first, second] = self.patches;

        let guess = [first.place(point), second.place(point)];
        let contact = refine_contact(self.surfaces(), guess, Constraint::Free)?;

        if contact.point.distance(point) > HINT_REACH {
            return None;
        }
        self.seed_at(contact)
    }

    fn leaf_seeds(&self, a: &SurfacePatch, b: &SurfacePatch) -> Option<Seed> {
        let surfaces = self.surfaces();
        let start = [a.bounds().center(), b.bounds().center()];

        let (uv, gap) = closest_approach(surfaces, start);

        if gap <= TOLERANCE {
            let [first, second] = uv;

            let fallback = Contact {
                uv,
                point: a
                    .surface()
                    .point_at(first)
                    .lerp(b.surface().point_at(second), 0.5),
            };
            let seed = match refine_contact(surfaces, uv, Constraint::Free)
                .filter(|contact| self.on_both(contact))
            {
                Some(contact) => self.seed_at(contact),
                None => self
                    .seed_at(fallback)
                    .filter(|seed| seed.sine <= TOUCH_SINE || self.isolated_touch(seed).is_some()),
            };

            if seed.is_some() {
                return seed;
            }
        }
        self.grid_seed(a, b)
    }

    fn grid_seed(&self, a: &SurfacePatch, b: &SurfacePatch) -> Option<Seed> {
        let (u, v) = (a.u_range(), a.v_range());
        let other = b.surface();
        let value = |uv: Point2| signed_distance(other, a.surface().point_at(uv));

        let nodes: Vec<Vec<(Point2, f64)>> = (0..=GRID)
            .map(|row| {
                (0..=GRID)
                    .map(|column| {
                        let uv = Point2::new(
                            u.at(column as f64 / GRID as f64),
                            v.at(row as f64 / GRID as f64),
                        );
                        (uv, value(uv))
                    })
                    .collect()
            })
            .collect();
        let node = |row: usize, column: usize| nodes.get(row).and_then(|row| row.get(column));
        let mut pairs = Vec::new();

        for row in 0..=GRID {
            for column in 0..=GRID {
                if column < GRID {
                    pairs.extend(node(row, column).zip(node(row, column + 1)));
                }

                if row < GRID {
                    pairs.extend(node(row, column).zip(node(row + 1, column)));
                }
            }
        }

        for (&(start, low), &(end, high)) in pairs {
            if (low < 0.0) == (high < 0.0) {
                continue;
            }

            let along = |fraction: f64| value(start.lerp(end, fraction));
            let at = |fraction: f64| a.surface().point_at(start.lerp(end, fraction));
            let reachable = |[from, to]: [f64; 2], [at_from, at_to]: [f64; 2]| {
                at_from.abs() + at_to.abs()
                    <= MAX_ARC_TO_CHORD * at(from).distance(at(to)) + 2.0 * TOLERANCE
            };

            let Some(fraction) = bracket_reachable_root(along, reachable, [0.0, 1.0], [low, high])
            else {
                continue;
            };
            let uv = start.lerp(end, fraction.clamp(0.0, 1.0));
            let point = a.surface().point_at(uv);

            let guess = [uv, other.project(point, Some(b.bounds().center()))];

            if let Some(seed) = refine_contact(self.surfaces(), guess, Constraint::Free)
                .and_then(|contact| self.seed_at(contact))
            {
                return Some(seed);
            }
        }
        None
    }

    fn seeds(
        &self,
        subdivisions: [&mut Subdivision<'a>; 2],
    ) -> Result<Vec<Seed>, IntersectionError> {
        let [first, second] = self.patches;
        let [first_subdivision, second_subdivision] = subdivisions;

        let mut arenas = [
            Arena::new(first_subdivision, second.surface()),
            Arena::new(second_subdivision, first.surface()),
        ];
        let mut pending = vec![(0usize, 0usize, 0usize)];
        let mut seeds: Vec<Seed> = Vec::new();
        let mut visited = 0usize;

        while let Some((a, b, depth)) = pending.pop() {
            interrupt::check()?;
            visited += 1;

            if visited > MAX_SEED_PAIRS {
                return Err(IntersectionError::TooComplex(MAX_SEED_PAIRS));
            }

            let [first_arena, second_arena] = &mut arenas;

            let (Some(a_box), Some(b_box)) = (
                first_arena.subdivision.bounds(a),
                second_arena.subdivision.bounds(b),
            ) else {
                continue;
            };

            if first_arena.apart(a)
                || second_arena.apart(b)
                || !boxes_overlap(&a_box, &b_box, TOLERANCE)
            {
                continue;
            }

            let a_ratio = a_box.diagonal() / first_arena.leaf;
            let b_ratio = b_box.diagonal() / second_arena.leaf;

            if (a_ratio <= 1.0 && b_ratio <= 1.0) || depth >= MAX_SEED_DEPTH {
                let covered = seeds.iter().any(|known| {
                    known.sine > COVERED_SINE
                        && boxes_overlap(&a_box, &Aabb::from_point(known.contact.point), TOLERANCE)
                        && boxes_overlap(&b_box, &Aabb::from_point(known.contact.point), TOLERANCE)
                });

                if covered {
                    continue;
                }

                let (Some(a_patch), Some(b_patch)) = (
                    first_arena.subdivision.patch(a),
                    second_arena.subdivision.patch(b),
                ) else {
                    continue;
                };

                if let Some(seed) = self.leaf_seeds(&a_patch, &b_patch)
                    && !seeds
                        .iter()
                        .any(|known| known.contact.point.distance(seed.contact.point) <= SEED_MERGE)
                {
                    seeds.push(seed);
                }

                continue;
            }

            if a_ratio >= b_ratio {
                let [low, high] = first_arena.subdivision.children(a);

                pending.push((high, b, depth + 1));
                pending.push((low, b, depth + 1));
            } else {
                let [low, high] = second_arena.subdivision.children(b);

                pending.push((a, high, depth + 1));
                pending.push((a, low, depth + 1));
            }
        }
        Ok(seeds)
    }

    fn isolated_touch(&self, seed: &Seed) -> Option<IsolatedTouch> {
        if seed.sine > TOUCH_SEARCH_SINE {
            return None;
        }
        isolated_touch(self.surfaces(), &seed.contact)
    }

    fn isolated_touches(&self, seeds: &[Seed]) -> Result<Vec<IsolatedTouch>, IntersectionError> {
        let mut found: Vec<IsolatedTouch> = Vec::new();

        for seed in seeds {
            if seed.sine > TOUCH_SEARCH_SINE || set_aside(&found, seed.contact.point) {
                continue;
            }

            interrupt::check()?;
            found.extend(self.isolated_touch(seed));
        }
        Ok(found)
    }

    fn touch_contact(&self, from: &Contact, touch: Point3) -> Contact {
        let [first, second] = self.patches;
        let [first_uv, second_uv] = from.uv;
        Contact {
            uv: [
                first.place_near(touch, first_uv),
                second.place_near(touch, second_uv),
            ],
            point: touch,
        }
    }

    fn touch_near(&self, from: &Contact) -> Option<Contact> {
        self.touches
            .iter()
            .find(|touch| touch.distance(from.point) <= HINT_REACH)
            .map(|touch| self.touch_contact(from, *touch))
    }

    fn touch_at_stall(&self, contacts: &[Contact], tangent: Vector3) -> Option<StallTouch> {
        let [.., previous, current] = contacts else {
            return None;
        };
        let touch = parallel_normals(self.surfaces(), current.uv)?;

        if touch.gap > TOLERANCE {
            return None;
        }

        let contact = self.touch_contact(current, touch.point);
        let ahead = touch.point - current.point;
        let reach = ahead.length();

        if reach > TOLERANCE && reach <= self.max_step && angle_between(tangent, ahead) <= MAX_TURN
        {
            return Some(StallTouch::Ahead(contact));
        }

        let chord = current.point - previous.point;
        let length = chord.length();
        let along = (touch.point - previous.point).dot(chord) / chord.length_squared();

        let nearest = previous.point + chord * along.clamp(0.0, 1.0);
        let passed = along > 0.0
            && along < 1.0
            && nearest.distance(touch.point) <= TOUCH_SLACK * length + TOLERANCE;
        passed.then_some(StallTouch::Passed(contact))
    }

    fn touch_between(&self, from: &Contact, to: Point3) -> Option<Contact> {
        self.on_chord(self.touches.iter().copied(), from, to)
    }

    fn tangent_end_between(&self, from: &Contact, to: Point3) -> Option<Contact> {
        let ends = self
            .points
            .iter()
            .filter(|point| point.tangent)
            .map(|point| point.point);
        self.on_chord(ends, from, to)
    }

    fn on_chord(
        &self,
        mut candidates: impl Iterator<Item = Point3>,
        from: &Contact,
        to: Point3,
    ) -> Option<Contact> {
        let chord = to - from.point;
        let length = chord.length_squared();

        if length <= 0.0 {
            return None;
        }
        candidates
            .find(|touch| {
                let along = ((*touch - from.point).dot(chord) / length).clamp(0.0, 1.0);
                let nearest = from.point + chord * along;
                nearest.distance(*touch) <= TOUCH_SLACK * length.sqrt() + TOLERANCE
            })
            .map(|touch| self.touch_contact(from, touch))
    }

    fn distance_to_branches(&self, point: Point3) -> f64 {
        self.curves
            .iter()
            .filter(|(_, bounds)| boxes_overlap(bounds, &Aabb::from_point(point), ON_BRANCH))
            .filter_map(|(curve, _)| {
                let Curve::Intersection(intersection) = curve else {
                    return None;
                };
                let parameter = curve.closest_parameter(point, intersection.domain());
                Some(curve.point(parameter).distance(point))
            })
            .fold(f64::INFINITY, f64::min)
    }

    fn step(
        &self,
        current: &Contact,
        tangent: Vector3,
        step: &mut f64,
        stop_sine: f64,
    ) -> Result<Step, Stalled> {
        let surfaces = self.surfaces();
        let (direction, sine) = contact_direction(surfaces, current).ok_or(Stalled::Tangent)?;

        if sine < stop_sine {
            return Err(Stalled::Tangent);
        }

        let orientation = if direction.dot(tangent) < 0.0 {
            -1.0
        } else {
            1.0
        };
        let direction = direction * orientation;
        let [first, second] = surfaces;
        let [uv_first, uv_second] = current.uv;

        let (first_derivatives, second_derivatives) = (
            first.evaluate(uv_first.x, uv_first.y),
            second.evaluate(uv_second.x, uv_second.y),
        );
        let mut boundary_tried = false;

        while *step >= MIN_STEP {
            let h = *step;
            let predicted = current.point + direction * h;
            let guess = [
                uv_first + within_a_turn(first, uv_direction(&first_derivatives, direction * h)),
                uv_second + within_a_turn(second, uv_direction(&second_derivatives, direction * h)),
            ];

            let check = |contact: Contact| {
                let (next, _) = contact_direction(surfaces, &contact)?;
                let next = next * orientation;
                let next = if next.dot(direction) < 0.0 {
                    self.touches_between(current, &contact, h)
                        .then_some(-next)?
                } else {
                    next
                };
                let turn = angle_between(direction, next);
                let correction = contact.point.distance(predicted);
                let moved = contact.point.distance(current.point);

                if correction > MAX_CORRECTION * h
                    || moved < 0.5 * h
                    || turn > MAX_TURN
                    || !self.on_both(&contact)
                {
                    return None;
                }

                let chord = self.chord_contacts(current, &contact, direction, h)?;
                let leaves_through = chord
                    .into_iter()
                    .filter(|(_, between)| !self.inside(between))
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, between)| between)
                    .or_else(|| self.excursion(current, &contact, [direction, next], h));

                Some(Step {
                    contact,
                    tangent: next,
                    turn,
                    on_boundary: false,
                    leaves_through,
                })
            };
            let on_plane = refine_contact(
                surfaces,
                guess,
                Constraint::Plane {
                    point: predicted,
                    normal: direction,
                },
            );
            let ahead = Contact {
                uv: guess,
                point: predicted,
            };

            let accepted = match on_plane {
                Some(contact) => check(contact),

                None if !boundary_tried && !self.inside(&ahead) => {
                    boundary_tried = true;
                    self.boundary_within(current, &ahead, direction, orientation)?
                        .or_else(|| {
                            carried_on_plane(surfaces, guess, predicted, direction).and_then(check)
                        })
                }

                None => carried_on_plane(surfaces, guess, predicted, direction).and_then(check),
            };

            if let Some(found) = accepted {
                let growth = (TARGET_TURN / found.turn.max(1e-6)).clamp(0.5, 2.0);

                *step = (h * growth).min(self.max_step);
                return Ok(found);
            }

            *step *= 0.5;
        }
        Err(Stalled::Collapsed)
    }

    fn boundary_within(
        &self,
        current: &Contact,
        ahead: &Contact,
        direction: Vector3,
        orientation: f64,
    ) -> Result<Option<Step>, Stalled> {
        let Some(contact) = self
            .crossing_bound(current, ahead)
            .filter(|contact| !self.at_pole(contact))
        else {
            return Ok(None);
        };
        let moved = contact.point - current.point;
        let reach = moved.length();

        if reach <= TOLERANCE {
            return Err(Stalled::Collapsed);
        }

        if moved.dot(direction) <= TOLERANCE {
            return Ok(None);
        }

        let Some((next, _)) = contact_direction(self.surfaces(), &contact) else {
            return Ok(None);
        };
        let next = next * orientation;
        let turn = angle_between(direction, next);
        let follows = turn <= MAX_TURN && self.hugs_chord(current, &contact, direction, reach);
        Ok(follows.then_some(Step {
            contact,
            tangent: next,
            turn,
            on_boundary: true,
            leaves_through: None,
        }))
    }

    fn hugs_chord(&self, from: &Contact, to: &Contact, direction: Vector3, step: f64) -> bool {
        self.chord_contacts(from, to, direction, step).is_some()
    }

    fn chord_contacts(
        &self,
        from: &Contact,
        to: &Contact,
        direction: Vector3,
        step: f64,
    ) -> Option<[(f64, Contact); 3]> {
        let between = |fraction: f64| {
            self.chord_contact(from, to, direction, step, fraction)
                .map(|found| (fraction, found))
        };
        let [middle, early, late] = CHORD_CHECKS;

        Some([between(middle)?, between(early)?, between(late)?])
    }

    fn chord_contact(
        &self,
        from: &Contact,
        to: &Contact,
        direction: Vector3,
        step: f64,
        fraction: f64,
    ) -> Option<Contact> {
        let [from_first, from_second] = from.uv;
        let [to_first, to_second] = to.uv;

        let along = from.point.lerp(to.point, fraction);
        let guess = [
            from_first.lerp(to_first, fraction),
            from_second.lerp(to_second, fraction),
        ];
        refine_contact(
            self.surfaces(),
            guess,
            Constraint::Plane {
                point: along,
                normal: direction,
            },
        )
        .filter(|found| {
            found.point.distance(along) <= MAX_SAGITTA * step && self.heads_along(found, direction)
        })
    }

    fn excursion(
        &self,
        from: &Contact,
        to: &Contact,
        headings: [Vector3; 2],
        step: f64,
    ) -> Option<Contact> {
        let chord = from.point.distance(to.point);
        let [from_heading, to_heading] = headings;
        let mut deepest: Option<(f64, f64)> = None;

        for ((patch, from_uv), to_uv) in self.patches.iter().zip(from.uv).zip(to.uv) {
            let surface = patch.surface();
            let slopes = [
                uv_direction(&surface.evaluate(from_uv.x, from_uv.y), from_heading) * chord,
                uv_direction(&surface.evaluate(to_uv.x, to_uv.y), to_heading) * chord,
            ];

            let coordinates = [
                (
                    patch.u_range(),
                    surface.u_period(),
                    [from_uv.x, to_uv.x],
                    slopes.map(|slope| slope.x),
                ),
                (
                    patch.v_range(),
                    surface.v_period(),
                    [from_uv.y, to_uv.y],
                    slopes.map(|slope| slope.y),
                ),
            ];

            for (range, period, [start, end], [start_slope, end_slope]) in coordinates {
                if period.is_some_and(|period| range.length() >= period * (1.0 - PERIOD_SLACK)) {
                    continue;
                }

                let shift = start - wrap_into(start, range, period);
                let slack = parameter_slack(range);

                let (low, high) = (range.start() + shift - slack, range.end() + shift + slack);
                let end = nearest_turn(end, start, period);

                for (fraction, value) in hermite_peaks([start, end], [start_slope, end_slope]) {
                    let beyond = (low - value).max(value - high);

                    if beyond > 0.0 && deepest.is_none_or(|(_, known)| beyond > known) {
                        deepest = Some((fraction, beyond));
                    }
                }
            }
        }

        let (fraction, _) = deepest?;

        self.chord_contact(from, to, from_heading, step, fraction)
            .filter(|found| !self.inside(found))
    }

    fn touches_between(&self, from: &Contact, to: &Contact, step: f64) -> bool {
        let [from_first, from_second] = from.uv;
        let [to_first, to_second] = to.uv;
        let middle = from.point.lerp(to.point, 0.5);
        parallel_normals(
            self.surfaces(),
            [
                from_first.lerp(to_first, 0.5),
                from_second.lerp(to_second, 0.5),
            ],
        )
        .is_some_and(|touch| touch.gap <= PASSING_GAP && touch.point.distance(middle) <= step)
    }

    fn heads_along(&self, contact: &Contact, direction: Vector3) -> bool {
        contact_direction(self.surfaces(), contact).is_none_or(|(heading, _)| {
            angle_between(direction, heading).min(angle_between(direction, -heading)) <= MAX_TURN
        })
    }

    fn exit(&self, inside: &Contact, outside: &Contact) -> Option<Contact> {
        self.crossing_bound(inside, outside)
            .or_else(|| self.bisect_exit(inside, outside))
    }

    fn crossing_bound(&self, inside: &Contact, outside: &Contact) -> Option<Contact> {
        let mut best: Option<(f64, Coordinate, f64)> = None;
        let [inside_first, inside_second] = inside.uv;
        let [outside_first, outside_second] = outside.uv;
        let [first, second] = self.patches;

        let checks = [
            (
                first,
                true,
                inside_first.x,
                outside_first.x,
                Coordinate::FirstU,
            ),
            (
                first,
                false,
                inside_first.y,
                outside_first.y,
                Coordinate::FirstV,
            ),
            (
                second,
                true,
                inside_second.x,
                outside_second.x,
                Coordinate::SecondU,
            ),
            (
                second,
                false,
                inside_second.y,
                outside_second.y,
                Coordinate::SecondV,
            ),
        ];

        for (patch, along_u, from, to, coordinate) in checks {
            let (range, period) = if along_u {
                (patch.u_range(), patch.surface().u_period())
            } else {
                (patch.v_range(), patch.surface().v_period())
            };

            if period.is_some_and(|period| range.length() >= period * (1.0 - PERIOD_SLACK)) {
                continue;
            }

            let shift = from - wrap_into(from, range, period);
            let (low, high) = (range.start() + shift, range.end() + shift);

            let bound = if to > high {
                high
            } else if to < low {
                low
            } else {
                continue;
            };
            let fraction = if to != from {
                ((bound - from) / (to - from)).clamp(0.0, 1.0)
            } else {
                0.0
            };

            if best.is_none_or(|(known, _, _)| fraction < known) {
                best = Some((fraction, coordinate, bound));
            }
        }

        let (fraction, coordinate, bound) = best?;
        let guess = [
            inside_first.lerp(outside_first, fraction),
            inside_second.lerp(outside_second, fraction),
        ];
        let reach = 2.0 * inside.point.distance(outside.point) + TOLERANCE;
        refine_contact(
            self.surfaces(),
            guess,
            Constraint::Parameter {
                coordinate,
                value: bound,
            },
        )
        .filter(|contact| contact.point.distance(inside.point) <= reach)
    }

    fn boundary_ahead(&self, current: &Contact, tangent: Vector3) -> Option<Contact> {
        let surfaces = self.surfaces();
        let [first, second] = self.patches;
        let [uv_first, uv_second] = current.uv;
        let [surface_first, surface_second] = surfaces;

        let velocity_first = uv_direction(&surface_first.evaluate(uv_first.x, uv_first.y), tangent);
        let velocity_second =
            uv_direction(&surface_second.evaluate(uv_second.x, uv_second.y), tangent);

        let checks = [
            (
                first,
                true,
                uv_first.x,
                velocity_first.x,
                Coordinate::FirstU,
            ),
            (
                first,
                false,
                uv_first.y,
                velocity_first.y,
                Coordinate::FirstV,
            ),
            (
                second,
                true,
                uv_second.x,
                velocity_second.x,
                Coordinate::SecondU,
            ),
            (
                second,
                false,
                uv_second.y,
                velocity_second.y,
                Coordinate::SecondV,
            ),
        ];
        let mut nearest: Option<(f64, Coordinate, f64)> = None;

        for (patch, along_u, value, velocity, coordinate) in checks {
            let (range, period) = if along_u {
                (patch.u_range(), patch.surface().u_period())
            } else {
                (patch.v_range(), patch.surface().v_period())
            };

            if period.is_some_and(|period| range.length() >= period * (1.0 - PERIOD_SLACK))
                || velocity == 0.0
                || !velocity.is_finite()
            {
                continue;
            }

            let shift = value - wrap_into(value, range, period);
            let bound = if velocity > 0.0 {
                range.end() + shift
            } else {
                range.start() + shift
            };
            let overshoot = (value - bound) * velocity.signum();

            let reach = if overshoot > 0.0 && overshoot <= parameter_slack(range) {
                0.0
            } else {
                (bound - value) / velocity
            };

            if reach >= 0.0 && nearest.is_none_or(|(known, _, _)| reach < known) {
                nearest = Some((reach, coordinate, bound));
            }
        }

        let (reach, coordinate, bound) = nearest?;

        if reach > self.max_step {
            return None;
        }
        refine_contact(
            surfaces,
            current.uv,
            Constraint::Parameter {
                coordinate,
                value: bound,
            },
        )
        .filter(|contact| contact.point.distance(current.point) <= 2.0 * self.max_step)
    }

    fn bisect_exit(&self, inside: &Contact, outside: &Contact) -> Option<Contact> {
        let normal = (outside.point - inside.point).try_normalize()?;
        let (mut low, mut high) = (*inside, *outside);

        for _ in 0..EXIT_BISECTIONS {
            let [a0, a1] = low.uv;
            let [b0, b1] = high.uv;

            let guess = [a0.lerp(b0, 0.5), a1.lerp(b1, 0.5)];
            let middle = refine_on_plane(
                self.surfaces(),
                guess,
                low.point.lerp(high.point, 0.5),
                normal,
            )?;
            if self.inside(&middle) {
                low = middle;
            } else {
                high = middle;
            }
        }
        Some(low)
    }

    fn hairpin_hop(&self, contacts: &[Contact]) -> Option<(usize, Contact, Vector3)> {
        let surfaces = self.surfaces();

        for index in (1..contacts.len()).rev() {
            let (Some(contact), Some(previous)) = (contacts.get(index), contacts.get(index - 1))
            else {
                continue;
            };
            let (direction, sine) = contact_direction(surfaces, contact)?;

            if sine > HAIRPIN_SINE {
                return None;
            }

            let orientation = if direction.dot(contact.point - previous.point) < 0.0 {
                -1.0
            } else {
                1.0
            };
            let [first, second] = contact_normals(surfaces, contact)?;

            let rising = (second - first * second.dot(first)).try_normalize()?;
            let (lateral, bend) = SeparationForm::at(surfaces, contact)?.steepest_bend()?;

            let reach = 2.0 * sine * rising.dot(lateral).abs() / bend.abs();

            if !reach.is_finite() || reach > MAX_HOP {
                return None;
            }

            let heading = direction * orientation;
            let across = [lateral * reach, -lateral * reach];

            if let Some((other, tangent)) = across.into_iter().find_map(|offset| {
                self.other_arm(contact, heading, orientation, offset)
                    .filter(|(other, _)| {
                        let hop = other.point.distance(contact.point);
                        hop >= 0.5 * reach && hop <= 2.0 * reach
                    })
            }) {
                return Some((index, other, tangent));
            }
        }
        None
    }

    fn other_arm(
        &self,
        contact: &Contact,
        heading: Vector3,
        orientation: f64,
        offset: Vector3,
    ) -> Option<(Contact, Vector3)> {
        let surfaces = self.surfaces();
        let [first, second] = surfaces;
        let [first_uv, second_uv] = contact.uv;

        let guess = [
            first_uv
                + within_a_turn(
                    first,
                    uv_direction(&first.evaluate(first_uv.x, first_uv.y), offset),
                ),
            second_uv
                + within_a_turn(
                    second,
                    uv_direction(&second.evaluate(second_uv.x, second_uv.y), offset),
                ),
        ];
        let other = refine_contact(
            surfaces,
            guess,
            Constraint::Plane {
                point: contact.point,
                normal: heading,
            },
        )
        .filter(|other| self.on_both(other) && self.inside(other))?;
        let (direction, _) = contact_direction(surfaces, &other)?;
        let tangent = direction * orientation;

        let strays = CHORD_CHECKS.iter().any(|fraction| {
            let point = contact.point.lerp(other.point, *fraction);
            surfaces
                .iter()
                .any(|surface| surface.distance(point) > HOP_STRAY)
        });
        (tangent.dot(heading) < 0.0 && !strays).then_some((other, tangent))
    }

    fn march(&self, seed: &Contact, forward: bool) -> Result<Marched, IntersectionError> {
        let mut contacts = vec![*seed];
        let Some((initial, _)) = contact_direction(self.surfaces(), seed) else {
            return Ok(Marched {
                contacts,
                closed: false,
                tangent_end: true,
            });
        };
        let seed_tangent = if forward { initial } else { -initial };
        let mut tangent = seed_tangent;
        let mut step = self.max_step * 0.25;
        let mut steps = 0usize;
        let mut stop_sine = STOP_SINE;
        let mut hops = 0usize;

        while steps < MAX_STEPS {
            interrupt::check()?;
            tally::add_marched_step();
            steps += 1;

            let Some(current) = contacts.last().copied() else {
                break;
            };
            let next = match self.step(&current, tangent, &mut step, stop_sine) {
                Ok(next) => next,

                Err(Stalled::Tangent) => {
                    if let Some(touch) = self.touch_near(&current) {
                        end_at_touch(&mut contacts, touch);
                    } else if let Some(touch) = self.touch_at_stall(&contacts, tangent) {
                        if let StallTouch::Passed(_) = touch {
                            contacts.pop();
                        }

                        let (StallTouch::Ahead(touch) | StallTouch::Passed(touch)) = touch;

                        end_at_touch(&mut contacts, touch);
                    } else if stop_sine > FAR_STOP_SINE {
                        stop_sine = FAR_STOP_SINE;
                        continue;
                    }

                    return Ok(Marched {
                        contacts,
                        closed: false,
                        tangent_end: true,
                    });
                }

                Err(Stalled::Collapsed) if self.at_pole(&current) => {
                    return Ok(Marched {
                        contacts,
                        closed: false,
                        tangent_end: false,
                    });
                }

                Err(Stalled::Collapsed) => {
                    if let Some(boundary) = self.boundary_ahead(&current, tangent) {
                        end_on_boundary(&mut contacts, boundary, tangent);
                        return Ok(Marched {
                            contacts,
                            closed: false,
                            tangent_end: false,
                        });
                    }

                    let (kept, other, turned) = (hops < MAX_HOPS)
                        .then(|| self.hairpin_hop(&contacts))
                        .flatten()
                        .ok_or(IntersectionError::Unfollowable)?;

                    hops += 1;
                    contacts.truncate(kept + 1);
                    contacts.push(other);
                    tangent = turned;
                    step = self.max_step * 0.25;
                    continue;
                }
            };

            if let Some(touch) = self.touch_between(&current, next.contact.point) {
                end_at_touch(&mut contacts, touch);
                return Ok(Marched {
                    contacts,
                    closed: false,
                    tangent_end: true,
                });
            }

            if next.on_boundary {
                end_on_boundary(&mut contacts, next.contact, tangent);
                return Ok(Marched {
                    contacts,
                    closed: false,
                    tangent_end: false,
                });
            }

            if !self.inside(&next.contact) {
                let boundary = self
                    .exit(&current, &next.contact)
                    .filter(|boundary| boundary.point.distance(current.point) > TOLERANCE);
                let jumped = next.contact.point.distance(current.point);

                if boundary
                    .is_some_and(|boundary| (boundary.point - current.point).dot(tangent) <= 0.0)
                    && jumped > MIN_STEP
                {
                    step = 0.5 * jumped;
                    continue;
                }

                if let Some(boundary) = boundary {
                    end_on_boundary(&mut contacts, boundary, tangent);
                }

                return Ok(Marched {
                    contacts,
                    closed: false,
                    tangent_end: false,
                });
            }

            if let Some(outside) = next.leaves_through {
                if let Some(boundary) = self
                    .exit(&current, &outside)
                    .filter(|boundary| boundary.point.distance(current.point) > TOLERANCE)
                {
                    end_on_boundary(&mut contacts, boundary, tangent);
                }

                return Ok(Marched {
                    contacts,
                    closed: false,
                    tangent_end: false,
                });
            }

            if steps >= 3 && closes(seed, seed_tangent, &current, &next) {
                contacts.push(*seed);
                return Ok(Marched {
                    contacts,
                    closed: true,
                    tangent_end: false,
                });
            }

            let merged = self.distance_to_branches(next.contact.point) <= ON_BRANCH;

            if merged && let Some(touch) = self.tangent_end_between(&current, next.contact.point) {
                end_at_touch(&mut contacts, touch);
                return Ok(Marched {
                    contacts,
                    closed: false,
                    tangent_end: true,
                });
            }

            contacts.push(next.contact);
            tangent = next.tangent;

            if merged {
                return Ok(Marched {
                    contacts,
                    closed: false,
                    tangent_end: false,
                });
            }
        }
        Err(IntersectionError::Unfollowable)
    }

    fn trace(&mut self, seed: &Seed) -> Result<(), IntersectionError> {
        let forward = self.march(&seed.contact, true)?;
        let (contacts, closed, ends) = if forward.closed {
            (forward.contacts, true, Vec::new())
        } else {
            let backward = self.march(&seed.contact, false)?;
            if backward.closed {
                (
                    backward.contacts.into_iter().rev().collect(),
                    true,
                    Vec::new(),
                )
            } else {
                joined(backward, forward)
            }
        };

        self.points.extend(ends.into_iter().map(|point| RawPoint {
            point,
            tangent: true,
        }));

        if contacts.len() < 2 {
            return Ok(());
        }

        for half in halves_of_lobe(&contacts, closed) {
            self.add_curve(half, closed)?;
        }
        Ok(())
    }

    fn add_curve(&mut self, contacts: &[Contact], closed: bool) -> Result<(), IntersectionError> {
        let [first, second] = self.surfaces();

        let curve = match IntersectionCurve::from_contacts(
            [first.clone(), second.clone()],
            contacts,
            closed,
        ) {
            Ok(curve) => curve,
            Err(IntersectionError::Geometry(_)) => return Ok(()),
            Err(error) => return Err(error),
        };
        let curve = Curve::Intersection(curve);
        let bounds = curve.bounding_box(curve.domain().clipped(1.0));

        self.curves.push((curve, bounds));
        Ok(())
    }
}

fn hermite_peaks(values: [f64; 2], slopes: [f64; 2]) -> impl Iterator<Item = (f64, f64)> {
    let ([start, end], [start_slope, end_slope]) = (values, slopes);

    let square = 3.0 * (end - start) - 2.0 * start_slope - end_slope;
    let cube = 2.0 * (start - end) + start_slope + end_slope;

    let discriminant = square * square - 3.0 * cube * start_slope;

    let fractions = if cube == 0.0 {
        [Some(-start_slope / (2.0 * square)), None]
    } else if discriminant >= 0.0 {
        let root = discriminant.sqrt();
        [
            Some((-square - root) / (3.0 * cube)),
            Some((-square + root) / (3.0 * cube)),
        ]
    } else {
        [None, None]
    };
    fractions
        .into_iter()
        .flatten()
        .filter(|t| t.is_finite() && *t > 0.0 && *t < 1.0)
        .map(move |t| (t, start + t * (start_slope + t * (square + t * cube))))
}

fn set_aside(isolated: &[IsolatedTouch], point: Point3) -> bool {
    isolated.iter().any(|touch| touch.holds(point))
}

fn within_a_turn(surface: &Surface, step: Vector2) -> Vector2 {
    Vector2::new(
        nearest_turn(step.x, 0.0, surface.u_period()),
        nearest_turn(step.y, 0.0, surface.v_period()),
    )
}

fn joined(backward: Marched, forward: Marched) -> (Vec<Contact>, bool, Vec<Point3>) {
    let mut ends = Vec::new();

    if backward.tangent_end
        && let Some(first) = backward.contacts.last()
    {
        ends.push(first.point);
    }

    if forward.tangent_end
        && let Some(last) = forward.contacts.last()
    {
        ends.push(last.point);
    }

    let mut contacts: Vec<Contact> = backward.contacts.into_iter().rev().collect();

    contacts.extend(forward.contacts.into_iter().skip(1));
    (contacts, false, ends)
}

fn halves_of_lobe(contacts: &[Contact], closed: bool) -> Vec<&[Contact]> {
    let returns = contacts
        .first()
        .zip(contacts.last())
        .is_some_and(|(first, last)| first.point.distance(last.point) <= TOLERANCE);
    let middle = contacts.len() / 2;
    match (contacts.get(..=middle), contacts.get(middle..)) {
        (Some(before), Some(after)) if returns && !closed && contacts.len() >= 3 => {
            vec![before, after]
        }

        _ => vec![contacts],
    }
}

fn end_at_touch(contacts: &mut Vec<Contact>, touch: Contact) {
    if contacts
        .last()
        .is_none_or(|last| last.point.distance(touch.point) > TOLERANCE)
    {
        contacts.push(touch);
    } else if let Some(last) = contacts.last_mut() {
        *last = touch;
    }
}

fn end_on_boundary(contacts: &mut Vec<Contact>, boundary: Contact, tangent: Vector3) {
    let behind = |contact: &Contact| (boundary.point - contact.point).dot(tangent) <= 0.0;

    if contacts.len() > 1 && contacts.last().is_some_and(behind) {
        contacts.pop();
    }

    let ahead_of_last = contacts
        .last()
        .is_none_or(|last| !behind(last) && boundary.point.distance(last.point) > TOLERANCE);

    if ahead_of_last {
        contacts.push(boundary);
    }
}

fn closes(seed: &Contact, seed_tangent: Vector3, current: &Contact, next: &Step) -> bool {
    let (from, to) = (current.point, next.contact.point);

    let (before, after) = (
        (from - seed.point).dot(seed_tangent),
        (to - seed.point).dot(seed_tangent),
    );

    if before >= 0.0 || after < 0.0 {
        return false;
    }

    let fraction = -before / (after - before);
    let crossing = from.lerp(to, fraction);
    let chord = from.distance(to);
    crossing.distance(seed.point) <= chord * (0.25 * next.turn + 0.05) + TOLERANCE
}

pub(crate) fn intersect<'a>(
    first: &SurfacePatch<'a>,
    second: &SurfacePatch<'a>,
    hints: &[Point3],
    touches: Vec<Point3>,
    subdivisions: [&mut Subdivision<'a>; 2],
) -> Result<Raw, IntersectionError> {
    let [first_subdivision, second_subdivision] = subdivisions;

    let smallest = first_subdivision
        .root_bounds()
        .diagonal()
        .min(second_subdivision.root_bounds().diagonal());
    let touch_merge = 0.5 * first_subdivision.leaf().min(second_subdivision.leaf());
    let mut tracer = Tracer {
        patches: [*first, *second],
        max_step: (STEP_FRACTION * smallest).max(MIN_LEAF),
        curves: Vec::new(),
        points: Vec::new(),
        touches,
    };

    let seeds = tracer.seeds([first_subdivision, second_subdivision])?;
    let mut isolated = tracer.isolated_touches(&seeds)?;

    for hint in hints {
        let Some(seed) = tracer.hint_seed(*hint) else {
            continue;
        };

        if set_aside(&isolated, seed.contact.point) {
            continue;
        }

        if let Some(touch) = tracer.isolated_touch(&seed) {
            isolated.push(touch);
            continue;
        }

        if seed.sine > TOUCH_SINE
            && tracer.distance_to_branches(seed.contact.point) > ON_BRANCH
            && let Err(IntersectionError::Cancelled(interrupted)) = tracer.trace(&seed)
        {
            return Err(IntersectionError::Cancelled(interrupted));
        }
    }

    let mut touches: Vec<Seed> = Vec::new();

    for seed in &seeds {
        if set_aside(&isolated, seed.contact.point) {
            continue;
        }

        if seed.sine <= TOUCH_SINE {
            touches.push(*seed);
            continue;
        }

        if tracer.distance_to_branches(seed.contact.point) <= ON_BRANCH {
            continue;
        }

        tracer.trace(seed)?;
    }

    let mut raw = Raw::default();

    raw.points.extend(
        isolated
            .iter()
            .filter(|touch| tracer.inside(&touch.contact))
            .map(|touch| RawPoint {
                point: touch.contact.point,
                tangent: true,
            }),
    );

    for touch in touches {
        let point = touch.contact.point;
        let known = tracer
            .points
            .iter()
            .chain(&raw.points)
            .any(|existing| existing.point.distance(point) <= touch_merge);

        if known || tracer.distance_to_branches(point) <= ON_BRANCH {
            continue;
        }

        raw.points.push(RawPoint {
            point,
            tangent: true,
        });
    }

    raw.points.extend(tracer.points.iter().copied());

    for (curve, _) in tracer.curves {
        let Curve::Intersection(intersection) = &curve else {
            continue;
        };
        let (curve, range) = recognize(intersection).unwrap_or_else(|| {
            let range = intersection.domain();
            (curve.clone(), range)
        });

        raw.curves.push(RawCurve {
            curve,
            range,
            tangent: false,
        });
    }
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use std::f64::consts::{FRAC_PI_2, TAU};

    use caditor_geometry::Plane;

    use super::*;
    use crate::{
        intersect::tests::{around, patch, plane},
        surface::{Cylinder, Sphere},
    };

    #[test]
    fn a_branch_leaving_a_pole_stays_within_a_turn_of_it() {
        let post: Surface = Cylinder::new(Plane::XY, 1.0).unwrap().into();
        let centre = Point3::new(1.0, 0.0, 2.0);
        let ball: Surface = Sphere::new(
            Plane::from_frame(centre, Vector3::Z, Vector3::X).unwrap(),
            1.5,
        )
        .unwrap()
        .into();

        let tracer = Tracer {
            patches: [
                patch(&post, (0.0, TAU), (0.0, 4.0)),
                patch(&ball, (0.0, TAU), (-FRAC_PI_2, FRAC_PI_2)),
            ],
            max_step: 0.5,
            curves: Vec::new(),
            points: Vec::new(),
            touches: Vec::new(),
        };

        let just_off_the_pole = Point2::new(0.7, -FRAC_PI_2 + 1e-14);
        let point = ball.point_at(just_off_the_pole);

        let seed = Contact {
            uv: [post.project(point, None), just_off_the_pole],
            point,
        };

        let marched = tracer.march(&seed, true).unwrap();
        let farthest = marched
            .contacts
            .iter()
            .map(|contact| contact.point.distance(seed.point))
            .fold(0.0, f64::max);

        assert!(marched.closed);
        assert!(farthest > 2.9, "only {farthest} from the pole");
        assert!(
            marched
                .contacts
                .iter()
                .all(|contact| contact.uv[1].x.abs() < 2.0 * TAU)
        );
    }

    #[test]
    fn a_branch_starting_a_hair_past_a_bound_ends_on_it_rather_than_failing() {
        let floor = plane(Point3::ZERO, Vector3::Z);
        let wall = plane(Point3::new(0.5, 0.0, 0.0), Vector3::X);
        let floor_patch = patch(&floor, (0.0, 1.0), (0.0, 1.0));
        let wall_patch = patch(&wall, (-2.0, 2.0), (-2.0, 2.0));

        let tracer = Tracer {
            patches: [floor_patch, wall_patch],
            max_step: 0.1,
            curves: Vec::new(),
            points: Vec::new(),
            touches: Vec::new(),
        };

        let corner = Point3::new(0.5, 1.0, 0.0);
        let floor_uv = floor.project(corner, None);
        let past = Point2::new(floor_uv.x, floor_uv.y + 1e-13);
        let point = floor.point_at(past);

        let current = Contact {
            uv: [past, wall.project(point, None)],
            point,
        };
        let heading = floor.evaluate(past.x, past.y).dv.normalize();

        let boundary = tracer.boundary_ahead(&current, heading);

        assert_eq!(floor_uv, Point2::new(0.5, 1.0));
        assert!(boundary.is_some_and(|contact| contact.point.distance(corner) < TOLERANCE));
    }

    #[test]
    fn crossed_cylinders_their_radii_apart_marched_touch_at_one_point() {
        let corner: Surface = Cylinder::new(Plane::XY, 12.0).unwrap().into();
        let corner_patch = around(&corner, (0.0, 3.0));

        for (height, gap) in [(1.5, 0.0), (1.5, 3e-7), (1.5, -3e-7), (2.2, 0.0)] {
            let axis = Plane::new(Point3::new(13.5 + gap, 0.0, height), -Vector3::Y).unwrap();
            let rolling: Surface = Cylinder::new(axis, 1.5).unwrap().into();
            let expected = Point3::new(12.0 + 0.5 * gap, 0.0, height);

            let rolling_patch = around(&rolling, (-20.0, 20.0));

            let raw = intersect(
                &corner_patch,
                &rolling_patch,
                &[],
                Vec::new(),
                [
                    &mut Subdivision::new(corner_patch),
                    &mut Subdivision::new(rolling_patch),
                ],
            )
            .unwrap();

            assert!(raw.curves.is_empty(), "{raw:?}");

            let [touch] = raw.points.as_slice() else {
                panic!("{raw:?}");
            };

            assert!(touch.tangent);
            assert!(touch.point.distance(expected) <= 1e-9, "{touch:?}");
        }
    }
}
