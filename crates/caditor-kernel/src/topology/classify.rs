use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

use caditor_geometry::{Aabb, Aabb2, Point2, Point3, Vector2, Vector3, larger};

use crate::{
    box_tree::BoxTree,
    curve::{Curve, Line},
    interrupt::Interrupted,
    intersect::{
        IntersectionError, boxes_overlap, intersect_curve_surface, line_window, patch_bounds,
    },
    interval::Interval,
    sense::Sense,
    surface::Surface,
    tally,
    tolerance::{LINEAR_RESOLUTION, PCURVE_TOLERANCE},
    topology::{CoedgeId, EdgeId, Face, FaceId, LoopId, PolygonIndex, Solid, VertexId},
};

const TOLERANCE: f64 = LINEAR_RESOLUTION;
const NEAR_BOUNDARY: f64 = 8.0 * PCURVE_TOLERANCE;
const GRAZING_COSINE: f64 = 1e-4;
const COINCIDENT_SINE: f64 = 1e-6;
const POLE_NUDGE: f64 = 1e-7;
const NEGLIGIBLE_HEIGHT: f64 = 1e-3 * TOLERANCE;
const RELATIVE_POLE_NUDGE: f64 = 1e-6;
const RAY_REACH_MARGIN: f64 = 1.0;
const WINDOW_MARGIN: f64 = 16.0 * TOLERANCE;
const MAX_PERIOD_SHIFTS: usize = 1 << 12;
const POLE_PROBES: usize = 5;
const OWN_FACE_REACH: f64 = 100.0 * TOLERANCE;
const RAY_TOUCH: f64 = 8.0 * TOLERANCE;
const OVERLAP_PROBES: usize = 17;
const CUSP_SINE: f64 = 1e-6;
const CUSP_STEP: f64 = 1e-2;
const CUSP_BEND: f64 = 1e-3;
const RAY_DIRECTIONS: [[f64; 3]; 12] = [
    [0.573_462, 0.612_378, 0.544_223],
    [-0.408_248, 0.707_817, 0.576_479],
    [0.267_261, -0.534_522, 0.801_784],
    [0.801_784, 0.267_261, -0.534_522],
    [-0.639_602, -0.426_401, 0.639_602],
    [0.371_391, 0.928_477, 0.017_391],
    [-0.912_871, 0.182_574, -0.365_148],
    [0.123_091, -0.861_640, -0.492_366],
    [0.696_311, -0.696_311, 0.174_078],
    [-0.235_702, -0.235_702, -0.942_809],
    [0.980_581, -0.078_446, 0.179_605],
    [-0.057_735, 0.519_615, -0.852_332],
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cusp {
    Outward,
    Inward,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointClass {
    Inside,
    Outside,
    OnBoundary(FaceId),
    Undecided,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaceContainment {
    Inside,
    Outside,
    OnBoundary,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RayCrossing {
    Crossing {
        face: FaceId,
        distance: f64,
        entering: bool,
    },
    Nothing,
    Undecided,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RayView {
    Covered,
    Clear,
    Undecided,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoundaryClass {
    Inside,
    Outside,
    Coincident { face: FaceId, sense: Sense },
    Touching(FaceId),
    Undecided,
}

#[derive(Clone, Debug)]
struct BoundaryCoedge {
    id: CoedgeId,
    edge: EdgeId,
    face_loop: LoopId,
    bounds: Aabb,
}

#[derive(Clone, Debug)]
struct Boundary {
    coedges: Vec<BoundaryCoedge>,
    tree: BoxTree,
    ids: BTreeSet<CoedgeId>,
    seams: Vec<EdgeId>,
}

impl Boundary {
    fn of(solid: &Solid, face: &Face) -> Option<Self> {
        let mut uses: BTreeMap<EdgeId, usize> = BTreeMap::new();

        for loop_id in face.loops() {
            for coedge in solid.face_loop(*loop_id)?.coedges() {
                *uses.entry(solid.coedge(*coedge)?.edge()).or_insert(0) += 1;
            }
        }

        let mut coedges = Vec::new();
        let mut ids = BTreeSet::new();
        let mut seams = Vec::new();

        for loop_id in face.loops() {
            let face_loop = solid.face_loop(*loop_id)?;

            for coedge_id in face_loop.coedges() {
                let coedge = solid.coedge(*coedge_id)?;
                let seam = uses.get(&coedge.edge()).is_some_and(|count| *count > 1);

                if seam {
                    if !seams.contains(&coedge.edge()) {
                        seams.push(coedge.edge());
                    }

                    continue;
                }

                let edge = solid.edge(coedge.edge())?;

                ids.insert(*coedge_id);
                coedges.push(BoundaryCoedge {
                    id: *coedge_id,
                    edge: coedge.edge(),
                    face_loop: *loop_id,
                    bounds: edge.bounds(),
                });
            }
        }
        Some(Self {
            tree: BoxTree::new(coedges.iter().map(|coedge| coedge.bounds)),
            coedges,
            ids,
            seams,
        })
    }

    fn near(&self, point: Point3) -> impl Iterator<Item = &BoundaryCoedge> {
        self.tree
            .overlapping(&Aabb::from_point(point), NEAR_BOUNDARY)
            .into_iter()
            .filter_map(|index| self.coedges.get(index))
    }
}

#[derive(Clone, Debug)]
struct FaceData {
    id: FaceId,
    uv_box: Aabb2,
    bounds: Aabb,
    boundary: OnceLock<Option<Boundary>>,
    polygon_index: OnceLock<PolygonIndex>,
}

impl FaceData {
    fn boundary(&self, solid: &Solid) -> Option<&Boundary> {
        self.boundary
            .get_or_init(|| Boundary::of(solid, solid.face(self.id)?))
            .as_ref()
    }

    fn polygon_index(&self, solid: &Solid) -> &PolygonIndex {
        self.polygon_index.get_or_init(|| {
            let loops = solid
                .face(self.id)
                .into_iter()
                .flat_map(|face| face.loops())
                .filter_map(|loop_id| solid.face_loop(*loop_id))
                .map(|face_loop| {
                    face_loop
                        .coedges()
                        .iter()
                        .filter_map(|coedge| solid.coedge(*coedge))
                        .map(|coedge| coedge.pcurve().clone())
                        .collect()
                });
            PolygonIndex::new(loops)
        })
    }
}

#[derive(Clone, Debug)]
pub struct SolidClassifier<'a> {
    solid: &'a Solid,
    faces: Vec<FaceData>,
    positions: Vec<Option<usize>>,
    tree: BoxTree,
    bounds: Option<Aabb>,
}

fn positions_of(faces: &[FaceData]) -> Vec<Option<usize>> {
    let size = faces
        .iter()
        .map(|data| data.id.index() + 1)
        .max()
        .unwrap_or(0);
    let mut positions = vec![None; size];

    for (position, data) in faces.iter().enumerate() {
        if let Some(slot) = positions.get_mut(data.id.index()) {
            *slot = Some(position);
        }
    }
    positions
}

fn face_data(solid: &Solid, id: FaceId) -> Option<FaceData> {
    let face = solid.face(id)?;
    let mut uv_box: Option<Aabb2> = None;

    for loop_id in face.loops() {
        for coedge in solid.face_loop(*loop_id)?.coedges() {
            let bounds = solid.coedge(*coedge)?.pcurve().uv_bounds();

            uv_box = Some(uv_box.map_or(bounds, |known| known.union(bounds)));
        }
    }

    let uv_box = uv_box?;
    Some(FaceData {
        id,
        uv_box,
        bounds: patch_bounds(face.surface(), uv_box).expanded(TOLERANCE),
        boundary: OnceLock::new(),
        polygon_index: OnceLock::new(),
    })
}

fn shifts(period: Option<f64>, value: f64, low: f64, high: f64) -> Vec<f64> {
    let Some(period) = period else {
        return vec![0.0];
    };
    let first = ((low - value) / period).ceil();
    let last = ((high - value) / period).floor();

    if !first.is_finite() || !last.is_finite() || last < first {
        return Vec::new();
    }

    let mut turns: Vec<f64> = (0..=(last - first) as usize)
        .map(|index| first + index as f64)
        .collect();

    turns.sort_by(|a, b| a.abs().total_cmp(&b.abs()));
    turns
        .into_iter()
        .take(MAX_PERIOD_SHIFTS)
        .map(|turn| turn * period)
        .collect()
}

fn contains_point(bounds: &Aabb, point: Point3, margin: f64) -> bool {
    boxes_overlap(bounds, &Aabb::from_point(point), margin)
}

impl<'a> SolidClassifier<'a> {
    pub fn new(solid: &'a Solid) -> Self {
        let faces = solid
            .faces()
            .filter_map(|(id, _)| face_data(solid, id))
            .collect::<Vec<_>>();
        Self::of_faces(solid, faces)
    }

    pub(crate) fn of_face(solid: &'a Solid, face: FaceId) -> Option<Self> {
        Some(Self::of_faces(solid, vec![face_data(solid, face)?]))
    }

    fn of_faces(solid: &'a Solid, faces: Vec<FaceData>) -> Self {
        let bounds = faces.iter().map(|face| face.bounds).reduce(Aabb::union);
        Self {
            solid,
            positions: positions_of(&faces),
            tree: BoxTree::new(faces.iter().map(|face| face.bounds)),
            faces,
            bounds,
        }
    }

    fn faces_near(&self, point: Point3) -> impl Iterator<Item = &FaceData> {
        let query = Aabb::from_point(point);
        self.tree
            .overlapping(&query, TOLERANCE)
            .into_iter()
            .filter_map(|position| self.faces.get(position))
    }

    fn faces_along(
        &self,
        origin: Point3,
        direction: Vector3,
        reach: f64,
    ) -> impl Iterator<Item = &FaceData> {
        self.tree
            .matching(|bounds| {
                line_window(origin, direction, bounds).is_some_and(|window| {
                    window.start() - WINDOW_MARGIN <= reach && window.end() + WINDOW_MARGIN >= 0.0
                })
            })
            .into_iter()
            .filter_map(|position| self.faces.get(position))
    }

    fn data(&self, face: FaceId) -> Option<&FaceData> {
        let position = (*self.positions.get(face.index())?)?;
        self.faces.get(position)
    }

    pub(crate) fn face_uv_box(&self, face: FaceId) -> Option<Aabb2> {
        self.data(face).map(|data| data.uv_box)
    }

    pub(crate) fn face_bounds(&self, face: FaceId) -> Option<Aabb> {
        self.data(face).map(|data| data.bounds)
    }

    fn outward_normal(&self, face: FaceId, uv: Point2) -> Option<Vector3> {
        let face = self.solid.face(face)?;
        let surface = face.surface();
        let normal = surface.normal(uv.x, uv.y).or_else(|| {
            let nudged = Point2::new(uv.x, surface.v_domain().clamp(uv.y + POLE_NUDGE));
            surface
                .normal(nudged.x, nudged.y)
                .or_else(|| surface.normal(uv.x, surface.v_domain().clamp(uv.y - POLE_NUDGE)))
        })?;
        Some(normal * face.sense().sign())
    }

    pub fn point_in_face(&self, face: FaceId, uv: Point2) -> Option<FaceContainment> {
        let nearest = self.nearest_boundary(face, uv)?;

        if nearest.is_some_and(|(distance, _, _)| distance <= TOLERANCE) {
            return Some(FaceContainment::OnBoundary);
        }
        Some(if self.side_in_face(face, uv, nearest)? {
            FaceContainment::Inside
        } else {
            FaceContainment::Outside
        })
    }

    pub(crate) fn exactly_inside_face(&self, face: FaceId, uv: Point2) -> Option<bool> {
        let nearest = self.nearest_boundary(face, uv)?;
        self.side_in_face(face, uv, nearest)
    }

    fn nearest_boundary(
        &self,
        face: FaceId,
        uv: Point2,
    ) -> Option<Option<(f64, &BoundaryCoedge, f64)>> {
        let boundary = self.data(face)?.boundary(self.solid)?;
        let point = self.solid.face(face)?.surface().point_at(uv);
        let mut nearest: Option<(f64, &BoundaryCoedge, f64)> = None;

        for coedge in boundary.near(point) {
            let edge = self.solid.edge(coedge.edge)?;
            let parameter = edge.curve().closest_parameter(point, edge.interval());

            let distance = edge.curve().point(parameter).distance(point);

            if nearest.is_none_or(|(best, _, _)| distance < best) {
                nearest = Some((distance, coedge, parameter));
            }
        }
        Some(nearest)
    }

    fn side_in_face(
        &self,
        face: FaceId,
        uv: Point2,
        nearest: Option<(f64, &BoundaryCoedge, f64)>,
    ) -> Option<bool> {
        let surface = self.solid.face(face)?.surface();
        let point = surface.point_at(uv);
        match nearest {
            Some((distance, coedge, parameter)) if distance <= NEAR_BOUNDARY => {
                self.side_of(face, uv, point, coedge, parameter)
            }

            _ => {
                let data = self.data(face)?;
                Some(self.on_seam(data, point) || self.inside_polygons(data, surface, uv))
            }
        }
    }

    fn on_seam(&self, data: &FaceData, point: Point3) -> bool {
        let Some(boundary) = data.boundary(self.solid) else {
            return false;
        };
        boundary.seams.iter().any(|seam| {
            self.solid.edge(*seam).is_some_and(|edge| {
                let curve = edge.curve();
                let parameter = curve.closest_parameter(point, edge.interval());
                curve.point(parameter).distance(point) <= TOLERANCE
            })
        })
    }

    fn inside_polygons(&self, data: &FaceData, surface: &Surface, uv: Point2) -> bool {
        let probes = match surface.pole_at(uv) {
            Some(pole) => {
                let domain = surface.v_domain();
                let span = domain.end() - domain.start();
                let nudge = if span.is_finite() {
                    POLE_NUDGE.min(span * RELATIVE_POLE_NUDGE)
                } else {
                    POLE_NUDGE
                };
                let from_start = (pole.v - domain.start()).abs();
                let from_end = (pole.v - domain.end()).abs();

                let inward = if from_start <= from_end {
                    nudge
                } else {
                    -nudge
                };
                let u_range = Interval::new(data.uv_box.min().x, data.uv_box.max().x)
                    .unwrap_or(Interval::UNIT);
                (0..POLE_PROBES)
                    .map(|index| {
                        Point2::new(
                            u_range.at((index as f64 + 0.5) / POLE_PROBES as f64),
                            pole.v + inward,
                        )
                    })
                    .collect()
            }

            None => vec![uv],
        };
        let slack = data
            .uv_box
            .expanded(1e-9 * (1.0 + data.uv_box.size().max_element()));
        probes.into_iter().any(|probe| {
            shifts(surface.u_period(), probe.x, slack.min().x, slack.max().x)
                .into_iter()
                .any(|du| {
                    shifts(surface.v_period(), probe.y, slack.min().y, slack.max().y)
                        .into_iter()
                        .any(|dv| {
                            let shifted = probe + Vector2::new(du, dv);
                            slack.contains(shifted)
                                && data.polygon_index(self.solid).contains(shifted)
                        })
                })
        })
    }

    fn coedge_tangent(&self, coedge: CoedgeId, parameter: f64) -> Option<Vector3> {
        let data = self.solid.coedge(coedge)?;
        let edge = self.solid.edge(data.edge())?;
        Some(edge.curve().evaluate(parameter).first * data.sense().sign())
    }

    fn left_of(&self, normal: Vector3, tangent: Vector3, from: Point3, point: Point3) -> bool {
        normal.cross(tangent).dot(point - from) > 0.0
    }

    fn side_of(
        &self,
        face: FaceId,
        uv: Point2,
        point: Point3,
        coedge: &BoundaryCoedge,
        parameter: f64,
    ) -> Option<bool> {
        let normal = self.outward_normal(face, uv)?;
        let edge = self.solid.edge(coedge.edge)?;
        let foot = edge.curve().point(parameter);
        let (start, end) = self.solid.coedge_parameters(coedge.id)?;
        let (from, to) = self.solid.coedge_vertices(coedge.id)?;

        let at_vertex = if parameter == start {
            Some(from)
        } else if parameter == end {
            Some(to)
        } else {
            None
        };
        let Some(vertex) = at_vertex else {
            let tangent = self.coedge_tangent(coedge.id, parameter)?;

            return Some(self.left_of(normal, tangent, foot, point));
        };
        let (incoming, outgoing) = self.corner(coedge, vertex)?;
        let tangent_in = self.coedge_tangent(incoming.0, incoming.1)?;
        let tangent_out = self.coedge_tangent(outgoing.0, outgoing.1)?;

        if let Some(tip) = self.cusp(
            normal,
            foot,
            [incoming, outgoing],
            [tangent_in, tangent_out],
        ) {
            return Some(tip == Cusp::Inward);
        }

        let left_in = self.left_of(normal, tangent_in, foot, point);
        let left_out = self.left_of(normal, tangent_out, foot, point);

        let convex = tangent_in.cross(tangent_out).dot(normal) >= 0.0;
        Some(if convex {
            left_in && left_out
        } else {
            left_in || left_out
        })
    }

    fn cusp(
        &self,
        normal: Vector3,
        tip: Point3,
        coedges: [(CoedgeId, f64); 2],
        tangents: [Vector3; 2],
    ) -> Option<Cusp> {
        let [arriving, leaving] = tangents.map(Vector3::normalize_or_zero);

        if arriving.dot(leaving) >= 0.0 || arriving.cross(leaving).length() > CUSP_SINE {
            return None;
        }

        let left = normal.cross(arriving);
        let [bend_in, bend_out] = coedges.map(|(coedge, parameter)| {
            let (start, end) = self.solid.coedge_parameters(coedge)?;
            let curve = self.solid.edge(self.solid.coedge(coedge)?.edge())?.curve();

            let far = if parameter == end { start } else { end };

            let offset = curve.point(parameter + CUSP_STEP * (far - parameter)) - tip;
            let back = -offset.dot(arriving);
            (back > 0.0).then(|| offset.dot(left) / (back * back))
        });

        let (bend_in, bend_out) = (bend_in?, bend_out?);

        let apart = bend_out - bend_in;

        if apart.abs() <= CUSP_BEND * (bend_in.abs() + bend_out.abs()) {
            return None;
        }
        Some(if apart > 0.0 {
            Cusp::Outward
        } else {
            Cusp::Inward
        })
    }

    fn corner(
        &self,
        coedge: &BoundaryCoedge,
        vertex: VertexId,
    ) -> Option<((CoedgeId, f64), (CoedgeId, f64))> {
        let face_loop = self.solid.face_loop(coedge.face_loop)?;
        let ids = &self.data(face_loop.face())?.boundary(self.solid)?.ids;

        let boundary: Vec<CoedgeId> = face_loop
            .coedges()
            .iter()
            .copied()
            .filter(|id| ids.contains(id))
            .collect();
        let ending = boundary.iter().copied().find(|id| {
            self.solid
                .coedge_vertices(*id)
                .is_some_and(|(_, end)| end == vertex)
        })?;
        let starting = boundary.iter().copied().find(|id| {
            self.solid
                .coedge_vertices(*id)
                .is_some_and(|(start, _)| start == vertex)
        })?;
        let (_, ending_parameter) = self.solid.coedge_parameters(ending)?;
        let (starting_parameter, _) = self.solid.coedge_parameters(starting)?;
        Some(((ending, ending_parameter), (starting, starting_parameter)))
    }

    fn on_face(&self, data: &FaceData, point: Point3) -> Option<Point2> {
        if !contains_point(&data.bounds, point, TOLERANCE) {
            return None;
        }

        let surface = self.solid.face(data.id)?.surface();
        let uv = surface.project(point, Some(data.uv_box.center()));

        if surface.point_at(uv).distance(point) > TOLERANCE {
            return None;
        }
        match self.point_in_face(data.id, uv)? {
            FaceContainment::Outside => None,
            FaceContainment::Inside | FaceContainment::OnBoundary => Some(uv),
        }
    }

    pub fn classify(&self, point: Point3) -> PointClass {
        let directions = RAY_DIRECTIONS.map(|[x, y, z]| Vector3::new(x, y, z).normalize());
        self.classify_along(point, &directions)
    }

    pub(crate) fn classify_along(&self, point: Point3, directions: &[Vector3]) -> PointClass {
        let Some(bounds) = self.bounds else {
            return PointClass::Outside;
        };

        if !point.is_finite() || !contains_point(&bounds, point, TOLERANCE) {
            return PointClass::Outside;
        }

        if let Some(data) = self
            .faces_near(point)
            .find(|data| self.on_face(data, point).is_some())
        {
            return PointClass::OnBoundary(data.id);
        }
        self.cast_rays(point, bounds, directions)
    }

    pub(crate) fn side_of_touched_faces(&self, point: Point3) -> PointClass {
        let mut sides = Vec::new();

        for data in self.faces_near(point) {
            let Some(uv) = self.on_face(data, point) else {
                continue;
            };
            let Some(normal) = self.outward_normal(data.id, uv) else {
                return PointClass::Undecided;
            };

            let height = (point
                - self
                    .solid
                    .face(data.id)
                    .map_or(point, |face| face.surface().point_at(uv)))
            .dot(normal);
            let within = self.exactly_inside_face(data.id, uv);

            if height.abs() <= NEGLIGIBLE_HEIGHT {
                if within == Some(false) {
                    continue;
                }

                return PointClass::Undecided;
            }

            sides.push(TouchedSide {
                inside: height < 0.0,
                within: within == Some(true),
            });
        }

        let over_a_face = sides.iter().any(|side| side.within);
        let mut deciding = sides
            .iter()
            .filter(|side| side.within || !over_a_face)
            .map(|side| side.inside);

        match deciding.next() {
            Some(inside) if deciding.all(|other| other == inside) => {
                if inside {
                    PointClass::Inside
                } else {
                    PointClass::Outside
                }
            }

            Some(_) => PointClass::Undecided,
            None => self.classify(point),
        }
    }

    fn cast_rays(&self, point: Point3, bounds: Aabb, directions: &[Vector3]) -> PointClass {
        let reach = bounds
            .corners()
            .iter()
            .map(|corner| corner.distance(point))
            .fold(0.0, larger)
            + RAY_REACH_MARGIN;

        for direction in directions {
            match self.cast(point, *direction, reach) {
                Ok(Some(class)) => return class,
                Ok(None) => {}
                Err(Interrupted) => break,
            }
        }
        PointClass::Undecided
    }

    fn cast(
        &self,
        origin: Point3,
        direction: Vector3,
        reach: f64,
    ) -> Result<Option<PointClass>, Interrupted> {
        let Ok(line) = Line::new(origin, direction) else {
            return Ok(None);
        };
        let curve = Curve::Line(line);
        let mut nearest: Option<(f64, f64)> = None;
        let mut first_doubt = f64::INFINITY;

        for data in self.faces_along(origin, direction, reach) {
            let Some(window) = crate::intersect::line_window(origin, direction, &data.bounds)
            else {
                continue;
            };
            let low = (window.start() - WINDOW_MARGIN).max(0.0);
            let high = (window.end() + WINDOW_MARGIN).min(reach);

            let Some(range) = Interval::new(low, high) else {
                continue;
            };
            let Some(face) = self.solid.face(data.id) else {
                continue;
            };

            let found =
                match intersect_curve_surface(&curve, range, face.surface(), Some(data.uv_box)) {
                    Ok(found) if found.overlaps.is_empty() => found,
                    Err(IntersectionError::Cancelled(interrupted)) => return Err(interrupted),

                    _ => {
                        first_doubt = first_doubt.min(low);
                        continue;
                    }
                };

            for hit in found.points {
                let clean = match self.point_in_face(data.id, hit.uv) {
                    Some(FaceContainment::Outside) => continue,

                    Some(FaceContainment::Inside) if !hit.tangent && hit.parameter > TOLERANCE => {
                        self.outward_normal(data.id, hit.uv)
                            .map(|normal| normal.dot(direction))
                            .filter(|facing| facing.abs() > GRAZING_COSINE)
                    }

                    _ => None,
                };
                match clean {
                    Some(facing) => {
                        if nearest.is_none_or(|(distance, _)| hit.parameter < distance) {
                            nearest = Some((hit.parameter, facing));
                        }
                    }

                    None => first_doubt = first_doubt.min(hit.parameter),
                }
            }
        }

        let doubtful = match nearest {
            Some((distance, _)) => first_doubt <= distance + TOLERANCE,
            None => first_doubt.is_finite(),
        };

        if doubtful {
            return Ok(None);
        }
        Ok(Some(match nearest {
            Some((_, facing)) if facing > 0.0 => PointClass::Inside,
            _ => PointClass::Outside,
        }))
    }

    pub fn first_crossing(&self, origin: Point3, direction: Vector3, beyond: f64) -> RayCrossing {
        let Some(bounds) = self.bounds else {
            return RayCrossing::Nothing;
        };
        let Ok(line) = Line::new(origin, direction) else {
            return RayCrossing::Undecided;
        };
        let direction = line.direction();
        let reach = bounds
            .corners()
            .iter()
            .map(|corner| corner.distance(origin))
            .fold(0.0, larger)
            + RAY_REACH_MARGIN;
        let curve = Curve::Line(line);
        let mut nearest: Option<(f64, FaceId, f64)> = None;
        let mut first_doubt = f64::INFINITY;

        for data in self.faces_along(origin, direction, reach) {
            let Some(window) = crate::intersect::line_window(origin, direction, &data.bounds)
            else {
                continue;
            };
            let low = (window.start() - WINDOW_MARGIN).max(0.0);
            let high = (window.end() + WINDOW_MARGIN).min(reach);

            if high <= beyond {
                continue;
            }

            let (Some(range), Some(face)) = (Interval::new(low, high), self.solid.face(data.id))
            else {
                continue;
            };

            let found =
                match intersect_curve_surface(&curve, range, face.surface(), Some(data.uv_box)) {
                    Ok(found) => found,
                    Err(IntersectionError::Cancelled(_)) => return RayCrossing::Undecided,

                    Err(_) => {
                        first_doubt = first_doubt.min(low.max(beyond));
                        continue;
                    }
                };

            for overlap in found
                .overlaps
                .iter()
                .filter(|overlap| overlap.range.end() > beyond)
            {
                first_doubt = first_doubt.min(overlap.range.start().max(beyond));
            }

            for hit in found.points.iter().filter(|hit| hit.parameter > beyond) {
                let clean = match self.point_in_face(data.id, hit.uv) {
                    Some(FaceContainment::Outside) => continue,
                    Some(FaceContainment::Inside) if !hit.tangent => self
                        .outward_normal(data.id, hit.uv)
                        .map(|normal| normal.dot(direction))
                        .filter(|facing| facing.abs() > GRAZING_COSINE),
                    Some(FaceContainment::Inside | FaceContainment::OnBoundary) | None => None,
                };
                match clean {
                    Some(facing) => {
                        if nearest.is_none_or(|(distance, _, _)| hit.parameter < distance) {
                            nearest = Some((hit.parameter, data.id, facing));
                        }
                    }

                    None => first_doubt = first_doubt.min(hit.parameter),
                }
            }
        }
        match nearest {
            Some((distance, _, _)) if first_doubt <= distance + TOLERANCE => RayCrossing::Undecided,
            Some((distance, face, facing)) => RayCrossing::Crossing {
                face,
                distance,
                entering: facing < 0.0,
            },
            None if first_doubt.is_finite() => RayCrossing::Undecided,
            None => RayCrossing::Nothing,
        }
    }

    pub(crate) fn bounds(&self) -> Option<Aabb> {
        self.bounds
    }

    pub(crate) fn faces_overlapping(&self, bounds: &Aabb) -> Vec<(FaceId, Aabb2)> {
        self.tree
            .overlapping(bounds, TOLERANCE)
            .into_iter()
            .filter_map(|position| self.faces.get(position))
            .map(|data| (data.id, data.uv_box))
            .collect()
    }

    pub(crate) fn ray_view(&self, origin: Point3, direction: Vector3, own: &[FaceId]) -> RayView {
        let Some(bounds) = self.bounds else {
            return RayView::Clear;
        };
        let Ok(line) = Line::new(origin, direction) else {
            return RayView::Undecided;
        };
        let direction = line.direction();
        let reach = bounds
            .corners()
            .iter()
            .map(|corner| corner.distance(origin))
            .fold(0.0, larger)
            + RAY_REACH_MARGIN;
        let curve = Curve::Line(line);
        let mut doubtful = false;

        for data in self.faces_along(origin, direction, reach) {
            let (Some(window), Some(face)) = (
                crate::intersect::line_window(origin, direction, &data.bounds),
                self.solid.face(data.id),
            ) else {
                continue;
            };
            let low = (window.start() - WINDOW_MARGIN).max(0.0);
            let high = (window.end() + WINDOW_MARGIN).min(reach);

            let Some(range) = Interval::new(low, high) else {
                continue;
            };

            tally::add(1);

            let surface = face.surface();
            let found = match intersect_curve_surface(&curve, range, surface, Some(data.uv_box)) {
                Ok(found) => found,
                Err(IntersectionError::Cancelled(_)) => return RayView::Undecided,

                Err(_) => {
                    doubtful = true;
                    continue;
                }
            };
            let is_own = own.contains(&data.id);

            let skips_point_hits = is_own && matches!(surface, Surface::Plane(_));
            let beyond = if is_own { OWN_FACE_REACH } else { RAY_TOUCH };
            let on_face = |uv: Point2| {
                self.point_in_face(data.id, uv)
                    .is_some_and(|class| class != FaceContainment::Outside)
            };

            let hit_counts = |hit: &crate::intersect::CurveSurfacePoint| {
                !skips_point_hits && hit.parameter > beyond && on_face(hit.uv)
            };
            let overlap_counts = |overlap: &crate::intersect::CurveSurfaceOverlap| {
                (0..OVERLAP_PROBES).any(|index| {
                    let fraction = (index as f64 + 0.5) / OVERLAP_PROBES as f64;
                    let parameter = overlap.range.at(fraction);
                    let hint = overlap.start_uv.lerp(overlap.end_uv, fraction);
                    parameter > RAY_TOUCH
                        && on_face(surface.project(origin + direction * parameter, Some(hint)))
                })
            };

            if found.points.iter().any(hit_counts) || found.overlaps.iter().any(overlap_counts) {
                return RayView::Covered;
            }
        }
        if doubtful {
            RayView::Undecided
        } else {
            RayView::Clear
        }
    }

    pub fn classify_boundary_point(&self, point: Point3, normal: Vector3) -> BoundaryClass {
        self.classify_boundary(point, normal, None)
    }

    pub fn classify_fragment_point(
        &self,
        point: Point3,
        normal: Vector3,
        surface: &Surface,
    ) -> BoundaryClass {
        self.classify_boundary(point, normal, Some(surface))
    }

    fn classify_boundary(
        &self,
        point: Point3,
        normal: Vector3,
        fragment: Option<&Surface>,
    ) -> BoundaryClass {
        let mut touching = None;

        for data in self.faces_near(point) {
            let Some(uv) = self.on_face(data, point) else {
                continue;
            };
            let Some(outward) = self.outward_normal(data.id, uv) else {
                touching.get_or_insert(data.id);
                continue;
            };
            let Some(given) = normal.try_normalize() else {
                touching.get_or_insert(data.id);
                continue;
            };
            let shares_surface = fragment.is_none_or(|surface| {
                self.solid
                    .face(data.id)
                    .is_some_and(|face| lies_on_same_surface(surface, face.surface()))
            });

            if shares_surface && outward.cross(given).length() <= COINCIDENT_SINE {
                return BoundaryClass::Coincident {
                    face: data.id,
                    sense: Sense::from_sign(outward.dot(given)),
                };
            }

            touching.get_or_insert(data.id);
        }

        if let Some(face) = touching {
            return BoundaryClass::Touching(face);
        }
        match self.classify(point) {
            PointClass::Inside => BoundaryClass::Inside,
            PointClass::Outside => BoundaryClass::Outside,
            PointClass::OnBoundary(face) => BoundaryClass::Touching(face),
            PointClass::Undecided => BoundaryClass::Undecided,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct TouchedSide {
    inside: bool,
    within: bool,
}

fn lies_on_same_surface(first: &Surface, second: &Surface) -> bool {
    let elementary = |surface: &Surface| {
        matches!(
            surface,
            Surface::Plane(_)
                | Surface::Cylinder(_)
                | Surface::Cone(_)
                | Surface::Sphere(_)
                | Surface::Torus(_)
        )
    };
    !(elementary(first) && elementary(second)) || first.same_surface(second).is_some()
}

impl Solid {
    pub fn classifier(&self) -> SolidClassifier<'_> {
        SolidClassifier::new(self)
    }

    pub fn classify_point(&self, point: Point3) -> PointClass {
        self.classifier().classify(point)
    }

    pub fn point_in_face(&self, face: FaceId, uv: Point2) -> Option<FaceContainment> {
        SolidClassifier::of_face(self, face)?.point_in_face(face, uv)
    }

    pub fn classify_boundary_point(&self, point: Point3, normal: Vector3) -> BoundaryClass {
        self.classifier().classify_boundary_point(point, normal)
    }
}
