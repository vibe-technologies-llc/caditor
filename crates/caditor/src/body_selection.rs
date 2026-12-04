use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

use caditor_document::{Document, Feature, FeatureId, SolidResult};
use caditor_kernel::{EdgeId, FaceId, Solid, hole_faces, tangent_chain, tangent_faces};

use crate::{
    bodies::{self, FaceKey},
    commands::Reason,
    model::Model,
    selection::{Pickable, Selection, SelectionFilter},
    selection_sets,
    similar::{self, Shape},
    visibility::{self, Drawn},
};

pub const IN_SKETCH: &str = "Finish the sketch first; faces, edges and vertices of bodies are not selectable while one is edited";
pub const NO_TANGENT_EDGES: &str = "The selected edges have no tangent edge beyond themselves";
pub const NO_TANGENT_FACES: &str = "The selected faces meet no other face smoothly";
pub const NO_HOLE: &str = "The selected faces are not the round wall of a hole";
pub const NO_FACE_EDGES: &str = "The selected faces have no edge to select";
pub const NOTHING_TO_INVERT: &str =
    "Everything of that kind is selected already, so there is nothing to invert to";
pub const NO_FEATURE_FACES: &str = "The selected faces share their feature with no other face";
pub const NO_LOOP: &str = "The selected edge is on no loop of the selected faces";
pub const NO_SIMILAR: &str =
    "No other shown face or edge is the same kind and size as the selected ones";

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SelectionRefusal {
    #[error("{}", IN_SKETCH)]
    InSketch,
    #[error("Choose faces, edges or vertices in the selection filter first, or select one of them")]
    NoKindToSelect,
    #[error("No shown body has anything of that kind to select")]
    NoShapes,
    #[error("Select an edge first to follow its tangent edges")]
    NoEdgeSelected,
    #[error("Select a face first to spread the selection to its tangent faces")]
    NoTangentFaceSelected,
    #[error("Select a face of a hole's wall first to select the whole hole")]
    NoHoleFaceSelected,
    #[error("Select a face first to select the edges around it")]
    NoFaceSelected,
    #[error("Select a face first to select every face of the feature that made it")]
    NoFeatureFaceSelected,
    #[error("Select an edge and one of the faces it bounds first to select its loop")]
    NoLoopPairSelected,
    #[error("Select a face or an edge first to select the ones of the same kind and size")]
    NoSimilarSelected,
    #[error("Select a face, edge or vertex of each body to select whole")]
    NoBodySelected,
    #[error("{}", selection_sets::NOTHING_TO_KEEP)]
    NothingToKeep,
}

impl Reason for SelectionRefusal {
    fn reason(&self) -> Cow<'static, str> {
        Cow::Owned(self.to_string())
    }
}

fn counted(count: usize, one: &str, several: &str) -> Option<String> {
    match count {
        0 => None,
        1 => Some(format!("1 {one}")),
        count => Some(format!("{count} {several}")),
    }
}

pub fn left_out_words(left_out: &[Pickable]) -> Option<String> {
    let count = |kind: Option<Kind>| {
        left_out
            .iter()
            .filter(|pickable| Kind::of(**pickable) == kind)
            .count()
    };
    let parts: Vec<String> = [
        counted(count(Some(Kind::Faces)), "face", "faces"),
        counted(count(Some(Kind::Edges)), "edge", "edges"),
        counted(count(Some(Kind::Vertices)), "vertex", "vertices"),
        counted(count(None), "other item", "other items"),
    ]
    .into_iter()
    .flatten()
    .collect();
    let verb = if left_out.len() == 1 { "was" } else { "were" };
    match parts.as_slice() {
        [] => None,
        [only] => Some(format!("{only} selected {verb} left out")),
        [rest @ .., last] => Some(format!(
            "{} and {last} selected {verb} left out",
            rest.join(", ")
        )),
    }
}

pub fn outside_sketch<T>(
    in_sketch: bool,
    offer: Result<T, SelectionRefusal>,
) -> Result<T, SelectionRefusal> {
    if in_sketch {
        Err(SelectionRefusal::InSketch)
    } else {
        offer
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Faces,
    Edges,
    Vertices,
}

impl Kind {
    fn of(pickable: Pickable) -> Option<Self> {
        match pickable {
            Pickable::Face { .. } => Some(Self::Faces),
            Pickable::Edge { .. } => Some(Self::Edges),
            Pickable::Vertex { .. } => Some(Self::Vertices),
            _ => None,
        }
    }

    pub fn chosen(filter: SelectionFilter, selection: &Selection) -> Option<Self> {
        match filter {
            SelectionFilter::Bodies | SelectionFilter::Faces => Some(Self::Faces),
            SelectionFilter::Edges => Some(Self::Edges),
            SelectionFilter::Vertices => Some(Self::Vertices),
            SelectionFilter::SketchGeometry => None,
            SelectionFilter::Everything => {
                let mut kinds = selection.iter().map(Self::of);

                let first = kinds.next()??;
                kinds.all(|kind| kind == Some(first)).then_some(first)
            }
        }
    }
}

pub const NO_BODY_SHOWN: &str = "Make a body first, or show a hidden one";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    None,
    Only(FeatureId),
    Several,
}

pub fn standing_bodies(model: &Model) -> Standing {
    let document = model.document();
    let standing = document.bodies_standing_in(model.evaluation());

    let mut shown = standing
        .into_iter()
        .filter(|body| visibility::is_shown(document, *body));
    match (shown.next(), shown.next()) {
        (None, _) => Standing::None,
        (Some(only), None) => Standing::Only(only),
        (Some(_), Some(_)) => Standing::Several,
    }
}

pub fn tree_or_standing(model: &Model, tree: &[FeatureId]) -> Standing {
    let document = model.document();
    let standing = document.bodies_standing_in(model.evaluation());
    let chosen: Vec<FeatureId> = tree
        .iter()
        .copied()
        .filter(|body| standing.contains(body))
        .collect();

    match chosen.as_slice() {
        [only] => Standing::Only(*only),
        [_, _, ..] => Standing::Several,
        [] => standing_bodies(model),
    }
}

fn drawn_bodies<'a>(
    model: &'a Model,
    drawn: Drawn<'a>,
) -> impl Iterator<Item = (FeatureId, &'a SolidResult)> {
    let evaluation = model.evaluation();
    drawn
        .bodies(evaluation)
        .filter_map(|body| Some((body, bodies::shown(evaluation, body)?)))
}

fn pickable_edges(
    body: FeatureId,
    result: &SolidResult,
    edges: impl IntoIterator<Item = EdgeId>,
) -> Vec<Pickable> {
    edges
        .into_iter()
        .filter(|edge| !bodies::is_seam(&result.solid, *edge))
        .filter_map(|edge| result.solid.edge(edge))
        .map(|edge| Pickable::Edge {
            body,
            edge: edge.name(),
        })
        .collect()
}

pub fn offer_select_all(
    model: &Model,
    drawn: Drawn<'_>,
    selection: &Selection,
    filter: SelectionFilter,
) -> Result<Kind, SelectionRefusal> {
    let kind = Kind::chosen(filter, selection).ok_or(SelectionRefusal::NoKindToSelect)?;

    if drawn_bodies(model, drawn).next().is_none() {
        return Err(SelectionRefusal::NoShapes);
    }
    Ok(kind)
}

pub fn select_all(model: &Model, drawn: Drawn<'_>, kind: Kind) -> Vec<Pickable> {
    drawn_bodies(model, drawn)
        .flat_map(|(body, result)| everything_of(body, result, kind))
        .collect()
}

fn unique(bodies: impl IntoIterator<Item = FeatureId>) -> Vec<FeatureId> {
    let mut unique: Vec<FeatureId> = Vec::new();

    for body in bodies {
        if !unique.contains(&body) {
            unique.push(body);
        }
    }
    unique
}

pub fn bodies_in(selection: &Selection) -> Vec<FeatureId> {
    unique(
        selection
            .in_pick_order()
            .into_iter()
            .filter_map(Pickable::body),
    )
}

pub fn tree_bodies(document: &Document, chosen: &[FeatureId]) -> Vec<FeatureId> {
    unique(
        chosen
            .iter()
            .filter_map(|id| {
                if id.is_piece() {
                    return Some(*id);
                }

                let feature = document.feature(*id)?;
                if feature.separates_pieces() {
                    None
                } else if feature.makes_body() {
                    Some(feature.id())
                } else {
                    feature.body()
                }
            })
            .filter(|body| document.body_maker(*body).is_some_and(Feature::makes_body)),
    )
}

pub fn offer_whole_bodies(selection: &Selection) -> Result<Vec<FeatureId>, SelectionRefusal> {
    let bodies = bodies_in(selection);

    if bodies.is_empty() {
        return Err(SelectionRefusal::NoBodySelected);
    }
    Ok(bodies)
}

pub fn whole_bodies(
    model: &Model,
    drawn: Drawn<'_>,
    bodies: &[FeatureId],
    kind: Kind,
) -> Vec<Pickable> {
    drawn_bodies(model, drawn)
        .filter(|(body, _)| bodies.contains(body))
        .flat_map(|(body, result)| everything_of(body, result, kind))
        .collect()
}

fn everything_of(body: FeatureId, result: &SolidResult, kind: Kind) -> Vec<Pickable> {
    match kind {
        Kind::Faces => bodies::face_keys(&result.solid)
            .into_iter()
            .map(|(_, face)| Pickable::Face { body, face })
            .collect::<Vec<_>>(),
        Kind::Edges => pickable_edges(body, result, result.solid.edges().map(|(id, _)| id)),
        Kind::Vertices => bodies::vertex_keys(result)
            .into_iter()
            .map(|(_, vertex)| Pickable::Vertex { body, vertex })
            .collect(),
    }
}

fn selected_edges(model: &Model, selection: &Selection) -> Vec<(FeatureId, EdgeId)> {
    selection
        .iter()
        .filter_map(|pickable| match pickable {
            Pickable::Edge { body, edge } => {
                let result = bodies::shown(model.evaluation(), body)?;
                Some((body, bodies::find_edge(result, edge)?))
            }
            _ => None,
        })
        .collect()
}

pub fn offer_tangent_edges(selection: &Selection) -> Result<(), SelectionRefusal> {
    selection
        .iter()
        .any(|pickable| Kind::of(pickable) == Some(Kind::Edges))
        .then_some(())
        .ok_or(SelectionRefusal::NoEdgeSelected)
}

pub fn tangent_edges(model: &Model, selection: &Selection) -> Vec<Pickable> {
    let selected = selected_edges(model, selection);
    let bodies: BTreeSet<FeatureId> = selected.iter().map(|(body, _)| *body).collect();
    bodies
        .into_iter()
        .filter_map(|body| Some((body, bodies::shown(model.evaluation(), body)?)))
        .flat_map(|(body, result)| {
            let starts: Vec<EdgeId> = selected
                .iter()
                .filter(|(owner, _)| *owner == body)
                .map(|(_, edge)| *edge)
                .collect();
            pickable_edges(body, result, tangent_chain(&result.solid, &starts))
        })
        .filter(|pickable| !selection.contains(*pickable))
        .collect()
}

fn selected_faces(selection: &Selection) -> Vec<(FeatureId, FaceKey)> {
    selection
        .iter()
        .filter_map(|pickable| match pickable {
            Pickable::Face { body, face } => Some((body, face)),
            _ => None,
        })
        .collect()
}

pub fn offer_tangent_faces(selection: &Selection) -> Result<(), SelectionRefusal> {
    selection
        .iter()
        .any(|pickable| Kind::of(pickable) == Some(Kind::Faces))
        .then_some(())
        .ok_or(SelectionRefusal::NoTangentFaceSelected)
}

pub fn tangent_faces_of(model: &Model, selection: &Selection) -> Vec<Pickable> {
    spread_faces(model, selection, tangent_faces)
}

pub fn offer_hole(selection: &Selection) -> Result<(), SelectionRefusal> {
    selection
        .iter()
        .any(|pickable| Kind::of(pickable) == Some(Kind::Faces))
        .then_some(())
        .ok_or(SelectionRefusal::NoHoleFaceSelected)
}

pub fn hole_of(model: &Model, selection: &Selection) -> Vec<Pickable> {
    spread_faces(model, selection, hole_faces)
}

fn spread_faces(
    model: &Model,
    selection: &Selection,
    spread: fn(&Solid, &[FaceId]) -> Vec<FaceId>,
) -> Vec<Pickable> {
    let selected = selected_faces(selection);
    let bodies: BTreeSet<FeatureId> = selected.iter().map(|(body, _)| *body).collect();
    bodies
        .into_iter()
        .filter_map(|body| Some((body, bodies::shown(model.evaluation(), body)?)))
        .flat_map(|(body, result)| {
            let starts: Vec<FaceId> = selected
                .iter()
                .filter(|(owner, _)| *owner == body)
                .filter_map(|(_, key)| bodies::find_face(result, *key))
                .collect();
            let keys: BTreeMap<FaceId, FaceKey> =
                bodies::face_keys(&result.solid).into_iter().collect();
            spread(&result.solid, &starts)
                .into_iter()
                .filter_map(|face| {
                    let key = *keys.get(&face)?;
                    Some(Pickable::Face { body, face: key })
                })
                .collect::<Vec<_>>()
        })
        .filter(|pickable| !selection.contains(*pickable))
        .collect()
}

pub fn face_boundary(solid: &Solid, face: FaceId) -> Vec<EdgeId> {
    let Some(face) = solid.face(face) else {
        return Vec::new();
    };
    face.loops()
        .iter()
        .filter_map(|id| solid.face_loop(*id))
        .flat_map(|face_loop| face_loop.coedges().iter())
        .filter_map(|id| solid.coedge(*id))
        .map(|coedge| coedge.edge())
        .collect()
}

pub fn offer_face_edges(selection: &Selection) -> Result<(), SelectionRefusal> {
    selection
        .iter()
        .any(|pickable| Kind::of(pickable) == Some(Kind::Faces))
        .then_some(())
        .ok_or(SelectionRefusal::NoFaceSelected)
}

pub fn face_edges(model: &Model, selection: &Selection) -> Vec<Pickable> {
    selected_faces(selection)
        .into_iter()
        .filter_map(|(body, key)| {
            let result = bodies::shown(model.evaluation(), body)?;
            let face = bodies::find_face(result, key)?;
            Some(pickable_edges(
                body,
                result,
                face_boundary(&result.solid, face),
            ))
        })
        .flatten()
        .collect()
}

pub fn invert(
    model: &Model,
    drawn: Drawn<'_>,
    selection: &Selection,
    kind: Kind,
    filter: SelectionFilter,
) -> Vec<Pickable> {
    if filter == SelectionFilter::Bodies {
        let chosen = bodies_in(selection);

        return drawn_bodies(model, drawn)
            .filter(|(body, _)| !chosen.contains(body))
            .flat_map(|(body, result)| everything_of(body, result, Kind::Faces))
            .collect();
    }
    select_all(model, drawn, kind)
        .into_iter()
        .filter(|pickable| !selection.contains(*pickable))
        .collect()
}

pub fn offer_feature_faces(selection: &Selection) -> Result<(), SelectionRefusal> {
    selection
        .iter()
        .any(|pickable| Kind::of(pickable) == Some(Kind::Faces))
        .then_some(())
        .ok_or(SelectionRefusal::NoFeatureFaceSelected)
}

pub fn feature_faces(model: &Model, selection: &Selection) -> Vec<Pickable> {
    let selected = selected_faces(selection);
    let bodies: BTreeSet<FeatureId> = selected.iter().map(|(body, _)| *body).collect();
    bodies
        .into_iter()
        .filter_map(|body| Some((body, bodies::shown(model.evaluation(), body)?)))
        .flat_map(|(body, result)| {
            let makers: BTreeSet<FeatureId> = selected
                .iter()
                .filter(|(owner, _)| *owner == body)
                .filter_map(|(_, key)| bodies::face_origin(result, *key))
                .map(bodies::origin_feature)
                .collect();
            bodies::face_keys(&result.solid)
                .into_iter()
                .filter(|(face, _)| {
                    result
                        .solid
                        .face(*face)
                        .and_then(|face| face.origin())
                        .map(bodies::origin_feature)
                        .is_some_and(|maker| makers.contains(&maker))
                })
                .map(|(_, face)| Pickable::Face { body, face })
                .collect::<Vec<_>>()
        })
        .filter(|pickable| !selection.contains(*pickable))
        .collect()
}

pub fn offer_loop(selection: &Selection) -> Result<(), SelectionRefusal> {
    let has = |kind| {
        selection
            .iter()
            .any(|pickable| Kind::of(pickable) == Some(kind))
    };
    (has(Kind::Edges) && has(Kind::Faces))
        .then_some(())
        .ok_or(SelectionRefusal::NoLoopPairSelected)
}

fn loops_holding(solid: &Solid, face: FaceId, edge: EdgeId) -> Vec<Vec<EdgeId>> {
    let Some(face) = solid.face(face) else {
        return Vec::new();
    };
    face.loops()
        .iter()
        .filter_map(|id| solid.face_loop(*id))
        .map(|face_loop| {
            face_loop
                .coedges()
                .iter()
                .filter_map(|id| solid.coedge(*id))
                .map(|coedge| coedge.edge())
                .collect::<Vec<_>>()
        })
        .filter(|edges| edges.contains(&edge))
        .collect()
}

pub fn loops_of(model: &Model, selection: &Selection) -> Vec<Pickable> {
    let faces = selected_faces(selection);
    selected_edges(model, selection)
        .into_iter()
        .filter_map(|(body, edge)| {
            let result = bodies::shown(model.evaluation(), body)?;
            let edges: Vec<EdgeId> = faces
                .iter()
                .filter(|(owner, _)| *owner == body)
                .filter_map(|(_, key)| bodies::find_face(result, *key))
                .flat_map(|face| loops_holding(&result.solid, face, edge))
                .flatten()
                .collect();
            Some(pickable_edges(body, result, edges))
        })
        .flatten()
        .collect()
}

pub fn offer_similar(selection: &Selection) -> Result<(), SelectionRefusal> {
    selection
        .iter()
        .any(|pickable| matches!(Kind::of(pickable), Some(Kind::Faces | Kind::Edges)))
        .then_some(())
        .ok_or(SelectionRefusal::NoSimilarSelected)
}

pub struct Similar {
    pub found: Vec<Pickable>,
    pub words: Option<String>,
}

fn matched_words(
    model: &Model,
    count: usize,
    kinds: [&str; 2],
    shapes: &[Shape],
) -> Option<String> {
    let [one, several] = kinds;

    let counted = counted(count, one, several)?;
    Some(match shapes {
        [only] => format!("{counted} of {}", only.words(model)),
        shapes => format!("{counted} of {} shapes", shapes.len()),
    })
}

pub fn similar_to(model: &Model, drawn: Drawn<'_>, selection: &Selection) -> Similar {
    let evaluation = model.evaluation();
    let face_shapes = similar::distinct(selected_faces(selection).into_iter().filter_map(
        |(body, key)| {
            let result = bodies::shown(evaluation, body)?;
            let face = bodies::find_face(result, key)?;
            Shape::of_face(model, body, &result.solid, face)
        },
    ));
    let edge_shapes =
        similar::distinct(selected_edges(model, selection).into_iter().filter_map(
            |(body, edge)| Shape::of_edge(&bodies::shown(evaluation, body)?.solid, edge),
        ));

    let mut matching: Vec<Pickable> = Vec::new();
    let mut faces = 0;
    let mut edges = 0;

    for (body, result) in drawn_bodies(model, drawn) {
        if !face_shapes.is_empty() {
            for (face, key) in bodies::face_keys(&result.solid) {
                let like = Shape::of_face(model, body, &result.solid, face)
                    .is_some_and(|shape| similar::any_matches(&face_shapes, &shape));
                if like {
                    faces += 1;
                    matching.push(Pickable::Face { body, face: key });
                }
            }
        }
        if !edge_shapes.is_empty() {
            for (edge, _) in result.solid.edges() {
                let like = Shape::of_edge(&result.solid, edge)
                    .is_some_and(|shape| similar::any_matches(&edge_shapes, &shape));
                if like {
                    let named = pickable_edges(body, result, [edge]);

                    edges += named.len();
                    matching.extend(named);
                }
            }
        }
    }

    let words: Vec<String> = [
        matched_words(model, faces, ["face", "faces"], &face_shapes),
        matched_words(model, edges, ["edge", "edges"], &edge_shapes),
    ]
    .into_iter()
    .flatten()
    .collect();
    Similar {
        found: matching
            .into_iter()
            .filter(|pickable| !selection.contains(*pickable))
            .collect(),
        words: (!words.is_empty()).then(|| words.join(" and ")),
    }
}
