mod as_spline;
mod closing;
mod conform;
mod fault;
mod finish;
mod geometry;
mod graph;
#[cfg(test)]
mod look_tests;
mod loose;
mod offset;
mod presentation;
mod rebuild;
mod region;
#[cfg(test)]
mod seeds;
mod snap;
mod spline;
mod structure;
mod tally;
#[cfg(test)]
mod tests;
mod topology;
mod units;

use std::{
    collections::{BTreeMap, BTreeSet},
    panic,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use caditor_geometry::Similarity;
use caditor_kernel::{
    HelperThreads, Solid, available_threads, check_interrupt, current_interrupt, interruptible,
};

pub use crate::read::{
    fault::Fault,
    finish::Finish,
    offset::{OffsetBasis, OffsetRefusal},
    presentation::FaceLook,
};
use crate::{
    part21::{Exchange, SyntaxError, parse},
    read::{
        geometry::{Crossings, Geometry, MAX_WORK, Work},
        graph::{Entity, Graph, Problem},
        presentation::{Consulted, Look, Presentation, SolidParts},
        rebuild::{turnings, unreadable_edges},
        structure::{
            MAX_DEPTH, MAX_INSTANCES as MAX_SHARED_COPIES, Placements, Structure, Unplaced,
        },
        topology::{
            Bending, Built, Faceting, Healing, Lost, Rebuilt, Snapping, SolidShells, Topology,
            Unreadable, short, unreadable_faces,
        },
        units::Units,
    },
};

const SOLID_KINDS: [&str; 3] = ["MANIFOLD_SOLID_BREP", "BREP_WITH_VOIDS", "FACETED_BREP"];
const UNIT_SLACK: f64 = 1e-9;
const MAX_SEPARATE_COPIES: usize = 1000;
const TESSELLATED_KINDS: [&str; 5] = [
    "TESSELLATED_SOLID",
    "TESSELLATED_SHELL",
    "TESSELLATED_SURFACE_SET",
    "TRIANGULATED_SURFACE_SET",
    "COMPLEX_TRIANGULATED_SURFACE_SET",
];
const WIREFRAME_KINDS: [&str; 2] = ["GEOMETRIC_CURVE_SET", "GEOMETRIC_SET"];

#[derive(Clone, Debug, PartialEq)]
pub struct StepSolid {
    pub name: String,
    pub solid: Solid,
    pub colour: Option<[u8; 3]>,
    pub opacity: Option<u8>,
    pub finish: Option<Finish>,
    pub layer: Option<String>,
    pub faces: Vec<FaceLook>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StepModel {
    pub solids: Vec<StepSolid>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StepCopy {
    pub name: String,
    pub solid: Arc<Solid>,
    pub placement: Similarity,
    pub colour: Option<[u8; 3]>,
    pub opacity: Option<u8>,
    pub finish: Option<Finish>,
    pub layer: Option<String>,
    pub faces: Vec<FaceLook>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReadProgress {
    pub built: usize,
    pub solids: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StepCopies {
    pub copies: Vec<StepCopy>,
    pub notes: Vec<String>,
}

struct Read<T> {
    solids: Vec<(String, Look, T)>,
    notes: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub schema: Option<String>,
    pub surface_bodies: usize,
    pub tessellated_shapes: usize,
    pub wireframes: usize,
}

impl std::fmt::Display for Held {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut found = Vec::new();

        if let Some(schema) = &self.schema {
            found.push(format!("its schema is {schema}"));
        }

        let counted = [
            (
                self.surface_bodies,
                "open surface body",
                "open surface bodies",
            ),
            (
                self.tessellated_shapes,
                "tessellated shape",
                "tessellated shapes",
            ),
            (self.wireframes, "wireframe", "wireframes"),
        ];
        let contents: Vec<String> = counted
            .into_iter()
            .filter(|(count, _, _)| *count > 0)
            .map(|(count, one, many)| format!("{count} {}", if count == 1 { one } else { many }))
            .collect();

        if !contents.is_empty() {
            found.push(format!("it holds {}", contents.join(", ")));
        }

        if found.is_empty() {
            return Ok(());
        }
        write!(formatter, " ({})", found.join(" and "))
    }
}

fn file_schema(exchange: &Exchange<'_>) -> Option<String> {
    let record = exchange
        .header()
        .find(|record| record.name() == "FILE_SCHEMA")?;
    let schemas = record.parameters().first()?.list()?;
    let first = schemas.first()?.text()?;
    let name = first.split_whitespace().next()?;
    Some(name.to_owned())
}

fn count_of(graph: &Graph<'_>, kinds: &[&str]) -> usize {
    graph
        .entities()
        .filter(|entity| kinds.contains(&entity.kind()))
        .count()
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum ReadError {
    #[error("it is not a STEP file")]
    NotStep,
    #[error("the file is damaged near line {0}")]
    Damaged(usize),
    #[error("it is larger than the 4 GiB caditor reads")]
    TooLarge,
    #[error("reading it was stopped")]
    Cancelled,
    #[error("it holds no solid bodies{0}; caditor imports closed solids only")]
    NoSolids(Held),
    #[error("“{name}” could not be rebuilt, because its entity #{entity} {fault}")]
    NotRebuilt {
        name: String,
        entity: u64,
        fault: Fault,
    },
    #[error("{}", .misplacement.note(.name).trim_end_matches('.'))]
    NotPlaced {
        name: String,
        misplacement: Misplacement,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Misplacement {
    InsideItself,
    Unreadable,
    TooDeep,
    SomeCopiesUnreadable,
    CopyUnplaceable,
}

impl Misplacement {
    pub fn note(self, name: &str) -> String {
        match self {
            Self::InsideItself => {
                format!("“{name}” was left out, because the assembly places it inside itself.")
            }

            Self::Unreadable => format!(
                "“{name}” was left out, because its placement in the assembly could not be read."
            ),
            Self::TooDeep => format!(
                "“{name}” was left out, because the assembly nests it more than {MAX_DEPTH} \
                 levels deep."
            ),
            Self::SomeCopiesUnreadable => format!(
                "Some copies of “{name}” were left out, because their placement in the assembly \
                 could not be read."
            ),
            Self::CopyUnplaceable => format!(
                "A copy of “{name}” was left out, because its placement in the assembly scales it \
                 beyond what caditor can model."
            ),
        }
    }
}

impl From<Unplaced> for Misplacement {
    fn from(reason: Unplaced) -> Self {
        match reason {
            Unplaced::InsideItself => Self::InsideItself,
            Unplaced::Unreadable => Self::Unreadable,
            Unplaced::TooDeep => Self::TooDeep,
        }
    }
}

pub fn read_step(text: &str) -> Result<StepModel, ReadError> {
    read_step_checking(text, Crossings::Checked)
}

pub fn read_own_step(text: &str) -> Result<StepModel, ReadError> {
    read_step_checking(text, Crossings::Trusted)
}

fn read_step_checking(text: &str, crossings: Crossings) -> Result<StepModel, ReadError> {
    let reading = Reading {
        report: &|_| {},
        crossings,
        copies: MAX_SEPARATE_COPIES,
    };
    let read = read_placed(text, &reading, |solid, placement| {
        if placement == Similarity::IDENTITY {
            Some(Solid::clone(solid))
        } else {
            solid.mapped(&placement).ok()
        }
    })?;
    Ok(StepModel {
        solids: read
            .solids
            .into_iter()
            .map(|(name, look, solid)| StepSolid {
                name,
                solid,
                colour: look.colour,
                opacity: look.opacity,
                finish: look.finish,
                layer: look.layer,
                faces: look.faces,
            })
            .collect(),
        notes: read.notes,
    })
}

pub fn read_step_copies(text: &str) -> Result<StepCopies, ReadError> {
    read_step_copies_reporting(text, &|_| {})
}

pub fn read_step_copies_reporting(
    text: &str,
    report: &(dyn Fn(ReadProgress) + Sync),
) -> Result<StepCopies, ReadError> {
    let reading = Reading {
        report,
        crossings: Crossings::Checked,
        copies: MAX_SHARED_COPIES,
    };
    let read = read_placed(text, &reading, |solid, placement| {
        Some((Arc::clone(solid), placement))
    })?;
    Ok(StepCopies {
        copies: read
            .solids
            .into_iter()
            .map(|(name, look, (solid, placement))| StepCopy {
                name,
                solid,
                placement,
                colour: look.colour,
                opacity: look.opacity,
                finish: look.finish,
                layer: look.layer,
                faces: look.faces,
            })
            .collect(),
        notes: read.notes,
    })
}

fn taken_placements(
    placements: &Placements,
    budget: usize,
) -> Vec<(Similarity, Option<&str>, &[u64])> {
    let unnamed = std::iter::repeat(None);
    let unwalked = std::iter::repeat(&[][..]);

    placements
        .transforms
        .iter()
        .copied()
        .zip(
            placements
                .occurrences
                .iter()
                .map(Option::as_deref)
                .chain(unnamed),
        )
        .zip(placements.paths.iter().map(Vec::as_slice).chain(unwalked))
        .map(|((transform, occurrence), path)| (transform, occurrence, path))
        .take(budget)
        .collect()
}

fn read_placed<T>(
    text: &str,
    reading: &Reading<'_>,
    mut place: impl FnMut(&Arc<Solid>, Similarity) -> Option<T>,
) -> Result<Read<T>, ReadError> {
    check_interrupt().map_err(|_| ReadError::Cancelled)?;

    let exchange = parse(text).map_err(|error| match error {
        SyntaxError::NotStep => ReadError::NotStep,
        SyntaxError::Damaged { line } => ReadError::Damaged(line),
        SyntaxError::TooLarge => ReadError::TooLarge,
    })?;
    let graph = Graph::new(&exchange);
    let work = Work::new(MAX_WORK);

    let mut structure = Structure::read(&graph, &work);

    let presentation = Presentation::of(&graph, &Work::new(MAX_WORK), structure.classes())
        .map_err(|_| ReadError::Cancelled)?;
    let mut model = Read {
        solids: Vec::new(),
        notes: Vec::new(),
    };
    let mut failures = Vec::new();
    let mut unnamed_units = false;
    let mut converted: Vec<f64> = Vec::new();
    let mut repaired = 0;
    let mut faceted_bodies = Vec::new();
    let mut bent_bodies = Vec::new();
    let mut snapped_bodies = Vec::new();
    let mut unchecked_notes = Vec::new();
    let mut lost_notes = Vec::new();
    let mut rebuilt_notes = Vec::new();
    let encloses = |entity: &Entity<'_>| {
        entity.fields().is_ok_and(|fields| {
            fields.references(1).is_ok_and(|shells| {
                shells.into_iter().any(|shell| {
                    graph
                        .entity(shell)
                        .is_ok_and(|shell| shell.kind() == "CLOSED_SHELL")
                })
            })
        })
    };

    let solids: Vec<Entity<'_>> = graph
        .entities()
        .filter(|entity| {
            SOLID_KINDS.contains(&entity.kind())
                || (entity.kind() == "SHELL_BASED_SURFACE_MODEL" && encloses(entity))
        })
        .collect();
    let skipped = graph
        .entities()
        .filter(|entity| entity.kind() == "SHELL_BASED_SURFACE_MODEL" && !encloses(entity))
        .count();
    let mut solids_per_representation: BTreeMap<u64, usize> = BTreeMap::new();

    for entity in &solids {
        if let Some(representation) = structure.representation_of(entity.id) {
            *solids_per_representation.entry(representation).or_default() += 1;
        }
    }

    let mut consulted = Consulted::default();
    let wanted: Vec<(u64, Units)> = solids
        .iter()
        .map(|entity| {
            let units = structure
                .representation_of(entity.id)
                .map(|representation| structure.units_of(&graph, representation))
                .unwrap_or_default();
            (entity.id, units)
        })
        .collect();

    check_interrupt().map_err(|_| ReadError::Cancelled)?;

    let mut builds = Builds::of(graph, &wanted, (reading, &work));
    let mut budget = reading.copies;
    let mut unplaced = Vec::new();

    for (index, entity) in solids.iter().enumerate() {
        check_interrupt().map_err(|_| ReadError::Cancelled)?;

        if budget == 0 {
            structure.truncated = true;
            continue;
        }

        let representation = structure.representation_of(entity.id);
        let units = representation
            .map(|representation| structure.units_of(&graph, representation))
            .unwrap_or_default();

        unnamed_units |= !units.named;

        if units.named && (units.length - 1.0).abs() > UNIT_SLACK {
            converted.push(units.length);
        }

        let siblings = representation.map_or(1, |representation| {
            solids_per_representation
                .get(&representation)
                .copied()
                .unwrap_or(1)
        });
        let name = solid_name(entity, &structure, representation, index, siblings);
        let placements = match representation {
            Some(representation) => structure
                .placements(representation)
                .map_err(|_| ReadError::Cancelled)?,
            None => Arc::new(Placements::at_origin()),
        };

        if let Some(reason) = placements.unplaced {
            unplaced.push((name, reason.into()));
            continue;
        }

        if placements.left_out {
            unplaced.push((name.clone(), Misplacement::SomeCopiesUnreadable));
        }

        if placements.transforms.len() > budget {
            structure.truncated = true;
        }

        if placements.transforms.is_empty() {
            continue;
        }

        match builds.take(entity.id) {
            Ok(Built {
                solid,
                healed,
                unchecked,
                faceted,
                bent,
                snapped,
                faces,
                lost,
                rebuilt,
                ..
            }) => {
                if let Some(rebuilt) = rebuilt {
                    rebuilt_notes.push(rebuilt_note(&name, &rebuilt));
                }

                match lost {
                    Some(lost) => lost_notes.push(lost_note(&name, &lost)),

                    None => {
                        if let Some(faceting) = faceted {
                            faceted_bodies.push((name.clone(), faceting, units.precision));
                        }
                    }
                }

                if faceted.is_none() {
                    repaired += healed;
                }

                if snapped.faces() > 0 {
                    snapped_bodies.push((name.clone(), snapped, units.precision));
                }

                if let Some(bending) = bent.filter(|bending| bending.faces > 0) {
                    bent_bodies.push((name.clone(), bending, units.precision));
                }

                if let Some(faces) = unchecked {
                    unchecked_notes.push(unchecked_note(&name, faces));
                }

                let transforms = taken_placements(&placements, budget);
                let named_occurrences: BTreeSet<&str> = transforms
                    .iter()
                    .filter_map(|(_, occurrence, _)| *occurrence)
                    .collect();
                let count = transforms.len();

                let occurrences_name_each = count > 1 && named_occurrences.len() == count;
                let parts = SolidParts::of(&graph, entity.id);
                let mut looks: BTreeMap<Vec<u64>, Look> = BTreeMap::new();
                let mut misplaced = false;
                let solid = Arc::new(solid);

                for (instance, (placement, occurrence, path)) in transforms.into_iter().enumerate()
                {
                    let Some(placed) = place(&solid, placement) else {
                        misplaced = true;
                        continue;
                    };
                    let look = looks
                        .entry(presentation.placement_key(path))
                        .or_insert_with(|| presentation.look(&parts, &faces, path, &mut consulted))
                        .clone();
                    let name = match occurrence {
                        Some(occurrence) if occurrences_name_each => occurrence.to_string(),
                        _ if count > 1 && instance > 0 => format!("{name} {}", instance + 1),
                        _ => name.clone(),
                    };

                    budget = budget.saturating_sub(1);
                    model.solids.push((name, look, placed));
                }

                if misplaced {
                    unplaced.push((name.clone(), Misplacement::CopyUnplaceable));
                }
            }

            Err(problem) => {
                log::warn!("could not import solid #{}: {problem}", entity.id);
                failures.push((name, problem));
            }
        }
    }

    for (name, problem) in &failures {
        model.notes.push(format!(
            "“{name}” could not be imported, because its entity {problem}."
        ));
    }

    model.notes.extend(rebuilt_notes);
    model.notes.extend(lost_notes);
    model.notes.extend(
        unplaced
            .iter()
            .map(|(name, misplacement)| misplacement.note(name)),
    );
    model.notes.extend(
        faceted_bodies
            .iter()
            .map(|(name, faceting, precision)| faceted_note(name, *faceting, *precision)),
    );
    model.notes.extend(
        snapped_bodies
            .iter()
            .map(|(name, snapping, precision)| snapped_note(name, *snapping, *precision)),
    );
    model.notes.extend(
        bent_bodies
            .iter()
            .map(|(name, bending, precision)| bent_note(name, *bending, *precision)),
    );
    model.notes.extend(unchecked_notes);
    model.notes.extend(presentation.note(&consulted));
    model.notes.extend(damage_notes(&exchange));

    if structure.truncated {
        model.notes.push(format!(
            "The file places parts more than {} times in all; only the first {} copies were \
             imported.",
            reading.copies, reading.copies
        ));
    }

    if skipped > 0 {
        model.notes.push(format!(
            "{} that {} not closed solids {} left out.",
            if skipped == 1 {
                "1 surface body".to_owned()
            } else {
                format!("{skipped} surface bodies")
            },
            if skipped == 1 { "is" } else { "are" },
            if skipped == 1 { "was" } else { "were" }
        ));
    }

    if repaired > 0 {
        model.notes.push(format!(
            "{} that did not quite meet {} moved onto {} faces.",
            if repaired == 1 {
                "1 edge or corner".to_owned()
            } else {
                format!("{repaired} edges and corners")
            },
            if repaired == 1 {
                "its faces was"
            } else {
                "their faces were"
            },
            if repaired == 1 { "its" } else { "their" }
        ));
    }

    converted.sort_by(f64::total_cmp);
    converted.dedup_by(|a, b| (*a - *b).abs() <= UNIT_SLACK * b.abs());

    if !model.solids.is_empty() {
        for scale in converted {
            model.notes.push(format!(
                "The file measures lengths in {}, so they were converted to millimetres.",
                unit_name(scale)
            ));
        }
    }

    if unnamed_units && !model.solids.is_empty() {
        model.notes.push(
            "The file does not say which unit it uses, so its numbers were read as millimetres."
                .to_owned(),
        );
    }

    if model.solids.is_empty() {
        return Err(
            match (failures.into_iter().next(), unplaced.into_iter().next()) {
                (Some((name, problem)), _) => ReadError::NotRebuilt {
                    name,
                    entity: problem.entity,
                    fault: problem.fault,
                },
                (None, Some((name, misplacement))) => ReadError::NotPlaced { name, misplacement },
                (None, None) => ReadError::NoSolids(Held {
                    schema: file_schema(&exchange),
                    surface_bodies: skipped,
                    tessellated_shapes: count_of(&graph, &TESSELLATED_KINDS),
                    wireframes: count_of(&graph, &WIREFRAME_KINDS),
                }),
            },
        );
    }
    Ok(model)
}

fn damage_notes(exchange: &Exchange) -> Vec<String> {
    let mut notes = Vec::new();

    if let Some(first) = exchange.unreadable.first() {
        notes.push(match exchange.unreadable.len() {
            1 => format!(
                "An entry of the file near line {first} could not be read and was left out."
            ),
            count => format!(
                "{count} entries of the file, the first near line {first}, could not be read and \
                 were left out."
            ),
        });
    }

    if exchange.header_damaged {
        notes.push("The header of the file is damaged and was ignored.".to_owned());
    }

    if exchange.cut_short {
        notes.push(
            "The file ends in the middle of its data, so it is cut short (an interrupted download \
             or copy leaves it so); everything before the end was read."
                .to_owned(),
        );
    } else if exchange.trailer_missing {
        notes.push(
            "The file ends without its closing line, so it may be cut short; everything before \
             the end was read."
                .to_owned(),
        );
    }

    if let Some(first) = exchange.repeated.first() {
        notes.push(match exchange.repeated.len() {
            1 => format!(
                "The file defines entity #{first} more than once; its first definition was used."
            ),
            count => format!(
                "The file defines {count} entities, such as #{first}, more than once; their first \
                 definitions were used."
            ),
        });
    }
    notes
}

fn unit_name(millimetres: f64) -> String {
    const NAMED: [(f64, &str); 9] = [
        (0.001, "micrometres"),
        (0.0254, "thousandths of an inch"),
        (10.0, "centimetres"),
        (25.4, "inches"),
        (100.0, "decimetres"),
        (304.8, "feet"),
        (914.4, "yards"),
        (1_000.0, "metres"),
        (1_000_000.0, "kilometres"),
    ];
    NAMED
        .iter()
        .find(|(scale, _)| (scale - millimetres).abs() <= UNIT_SLACK * scale)
        .map_or_else(
            || format!("units of {millimetres} mm"),
            |(_, name)| (*name).to_owned(),
        )
}

fn faceted_note(name: &str, faceting: Faceting, precision: Option<f64>) -> String {
    let flat = "its curved faces are approximated by flat ones, so they cannot be filleted or \
                measured as curves";
    match (faceting, precision) {
        (Faceting::Apart { loosest }, Some(precision)) => format!(
            "“{name}” was imported as flat facets, because its faces lie up to {} mm apart, \
             beyond the file's precision of {} mm; {flat}, and its shape may be off by as much.",
            short(loosest),
            short(precision)
        ),
        _ => format!(
            "“{name}” was imported as flat facets, because its faces meet only within the \
             file's precision and not within the 0.000001 mm caditor needs; {flat}."
        ),
    }
}

fn rebuilt_note(name: &str, rebuilt: &Rebuilt) -> String {
    match rebuilt.edges.as_slice() {
        [edge] => format!(
            "In “{name}”, the curve of edge #{edge} could not be read, because its entity {}; \
             it was rebuilt where the edge's two faces meet.",
            rebuilt.problem
        ),
        edges => format!(
            "In “{name}”, the curves of {} edges, {}, could not be read, the first because its \
             entity {}; they were rebuilt where each edge's two faces meet.",
            edges.len(),
            listed(edges),
            rebuilt.problem
        ),
    }
}

fn listed(entities: &[u64]) -> String {
    let named: Vec<String> = entities.iter().map(|entity| format!("#{entity}")).collect();
    match named.as_slice() {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn lost_note(name: &str, lost: &Lost) -> String {
    let reason = match lost.edge {
        Some(edge) => format!(
            "the curve of its edge #{edge} could not be read (its entity {}) nor rebuilt where \
             the edge's faces meet",
            lost.problem
        ),
        None => format!("its entity {}", lost.problem),
    };
    let listed = listed(&lost.faces);
    let plural = lost.faces.len() > 1;

    if lost.voids + lost.lumps == 0 {
        let around = match lost.holes_kept {
            0 => String::new(),
            1 => format!(
                " around the {} own hole",
                if plural { "faces'" } else { "face's" }
            ),
            holes => format!(
                " around the {} own {holes} holes",
                if plural { "faces'" } else { "face's" }
            ),
        };

        return format!(
            "“{name}” was imported without its {} {listed}, because {reason}; the {} left \
             {} closed with flat facets{around}, so its curved faces are approximated by flat \
             ones.",
            if plural { "faces" } else { "face" },
            if plural { "holes they" } else { "hole it" },
            if plural { "were" } else { "was" },
        );
    }

    let mut parts = Vec::new();

    for (count, one, many) in [
        (lost.voids, "hollow", "hollows"),
        (lost.lumps, "separate piece", "separate pieces"),
    ] {
        match count {
            0 => {}
            1 => parts.push(format!("1 {one}")),
            count => parts.push(format!("{count} {many}")),
        }
    }
    format!(
        "“{name}” was imported without {} of it, holding its {} {listed} that could not be read, \
         because {reason}.",
        parts.join(" and "),
        if plural { "faces" } else { "face" },
    )
}

fn bent_note(name: &str, bending: Bending, precision: Option<f64>) -> String {
    let faces = if bending.faces == 1 {
        "1 curved face was".to_owned()
    } else {
        format!("{} curved faces were", bending.faces)
    };
    let within = precision.map_or_else(String::new, |precision| {
        format!(", within the file's precision of {} mm", short(precision))
    });
    format!(
        "In “{name}”, {faces} bent by up to {} mm so that they meet their neighbours exactly{within}.",
        short(bending.farthest)
    )
}

fn snapped_note(name: &str, snapping: Snapping, precision: Option<f64>) -> String {
    let kind = match (snapping.flat, snapping.curved) {
        (_, 0) => "flat ",
        (0, _) => "curved ",
        _ => "",
    };
    let (faces, neighbours) = if snapping.faces() == 1 {
        (format!("1 {kind}face was"), "its")
    } else {
        (format!("{} {kind}faces were", snapping.faces()), "their")
    };
    let within = precision.map_or_else(String::new, |precision| {
        format!(", within the file's precision of {} mm", short(precision))
    });
    format!(
        "In “{name}”, {faces} moved by up to {} mm to meet {neighbours} neighbours exactly{within}.",
        short(snapping.farthest)
    )
}

fn unchecked_note(name: &str, [first, second]: [u64; 2]) -> String {
    let what = if first == second {
        format!("the edges of its face #{first} cross each other")
    } else {
        format!("its faces #{first} and #{second} cross each other")
    };
    format!(
        "“{name}” was imported, but whether {what} could not be checked, so features built on it \
         may fail."
    )
}

type BuildKey = (SolidShells, [u64; 3]);

struct Builds(BTreeMap<u64, Result<Built, Problem>>);

impl Builds {
    fn of(graph: Graph<'_>, wanted: &[(u64, Units)], reading: (&Reading<'_>, &Work)) -> Self {
        let mut firsts: BTreeMap<BuildKey, u64> = BTreeMap::new();
        let mut keyed: Vec<(u64, Result<BuildKey, Problem>)> = Vec::with_capacity(wanted.len());
        let mut jobs: Vec<Job> = Vec::new();

        for (id, units) in wanted {
            let key = SolidShells::of(&graph, *id).map(|shells| {
                (
                    shells,
                    [
                        units.length.to_bits(),
                        units.angle.to_bits(),
                        units.uncertainty().to_bits(),
                    ],
                )
            });

            if let Ok(key) = &key
                && !firsts.contains_key(key)
            {
                firsts.insert(key.clone(), *id);
                jobs.push(Job {
                    id: *id,
                    units: *units,
                    shells: key.0.clone(),
                });
            }

            keyed.push((*id, key));
        }

        let mut uses: BTreeMap<u64, usize> = BTreeMap::new();

        for key in keyed.iter().filter_map(|(_, key)| key.as_ref().ok()) {
            if let Some(first) = firsts.get(key) {
                *uses.entry(*first).or_default() += 1;
            }
        }

        let mut firsts_built: BTreeMap<u64, Result<Built, Problem>> = jobs
            .iter()
            .map(|job| job.id)
            .zip(built_together(graph, &jobs, reading))
            .collect();

        let builds = keyed
            .into_iter()
            .map(|(id, key)| {
                let built = key.and_then(|key| {
                    let first = firsts.get(&key).copied().unwrap_or(id);
                    let left = uses.entry(first).or_default();

                    *left = left.saturating_sub(1);

                    let built = if *left == 0 {
                        firsts_built.remove(&first)
                    } else {
                        firsts_built.get(&first).cloned()
                    };
                    built
                        .unwrap_or_else(|| Err(Problem::new(id, Fault::Unreadable)))
                        .map_err(|problem| {
                            if problem.entity == first {
                                Problem::new(id, problem.fault)
                            } else {
                                problem
                            }
                        })
                });
                (id, built)
            })
            .collect();
        Self(builds)
    }

    fn take(&mut self, id: u64) -> Result<Built, Problem> {
        self.0
            .remove(&id)
            .unwrap_or_else(|| Err(Problem::new(id, Fault::Unreadable)))
    }
}

#[derive(Clone, Copy)]
struct Reading<'r> {
    report: &'r (dyn Fn(ReadProgress) + Sync),
    crossings: Crossings,
    copies: usize,
}

struct Job {
    id: u64,
    units: Units,
    shells: SolidShells,
}

fn built_together(
    graph: Graph<'_>,
    jobs: &[Job],
    (reading, work): (&Reading<'_>, &Work),
) -> Vec<Result<Built, Problem>> {
    let Reading {
        report, crossings, ..
    } = *reading;
    let finished = AtomicUsize::new(0);
    let total = jobs.len();

    let count = || {
        let solids = finished.fetch_add(1, Ordering::Relaxed) + 1;

        report(ReadProgress {
            built: solids,
            solids: total,
        });
    };

    report(ReadProgress {
        built: 0,
        solids: total,
    });

    let threads = available_threads().min(jobs.len());
    let helpers = HelperThreads::take(threads);

    if helpers.count() <= 1 {
        let mut geometries = Vec::new();

        return jobs
            .iter()
            .map(|job| {
                let built = build_one(graph, (work, crossings), &mut geometries, job);

                count();
                built
            })
            .collect();
    }

    let next = AtomicUsize::new(0);
    let interrupt = current_interrupt();
    let mut built: Vec<Option<Result<Built, Problem>>> = jobs.iter().map(|_| None).collect();

    thread::scope(|scope| {
        let workers: Vec<_> = (0..helpers.count())
            .map(|_| {
                let (next, work, count, interrupt) = (&next, work, &count, interrupt.clone());
                scope.spawn(move || {
                    let serve = || {
                        let mut geometries = Vec::new();
                        let mut done = Vec::new();

                        loop {
                            let at = next.fetch_add(1, Ordering::Relaxed);
                            let Some(job) = jobs.get(at) else {
                                break;
                            };

                            if check_interrupt().is_err() {
                                break;
                            }

                            done.push((
                                at,
                                build_one(graph, (work, crossings), &mut geometries, job),
                            ));
                            count();
                        }
                        done
                    };
                    match interrupt {
                        Some(interrupt) => interruptible(interrupt, serve),
                        None => serve(),
                    }
                })
            })
            .collect();

        for worker in workers {
            let done = worker
                .join()
                .unwrap_or_else(|panic| panic::resume_unwind(panic));

            for (at, result) in done {
                if let Some(slot) = built.get_mut(at) {
                    *slot = Some(result);
                }
            }
        }
    });
    built
        .into_iter()
        .zip(jobs)
        .map(|(built, job)| built.unwrap_or_else(|| Err(Problem::new(job.id, Fault::Unreadable))))
        .collect()
}

fn build_one<'a>(
    graph: Graph<'a>,
    (work, crossings): (&Work, Crossings),
    geometries: &mut Vec<Geometry<'a>>,
    job: &Job,
) -> Result<Built, Problem> {
    work.charge(job.id)?;

    let position = match geometries
        .iter()
        .position(|geometry| geometry.units == job.units)
    {
        Some(position) => position,

        None => {
            geometries
                .push(Geometry::new(graph, job.units, work.clone()).with_crossings(crossings));
            geometries.len() - 1
        }
    };
    let geometry = geometries
        .get(position)
        .ok_or_else(|| Problem::new(job.id, Fault::Unreadable))?;
    healed(geometry, job.id, &job.shells).or_else(|problem| match check_interrupt() {
        Ok(()) => without_unreadable(geometry, job.id, &job.shells, problem),
        Err(_) => Err(problem),
    })
}

fn healed(geometry: &Geometry<'_>, id: u64, shells: &SolidShells) -> Result<Built, Problem> {
    let built = |healing| Topology::new(geometry, healing).solid(id, shells);
    built(Healing::Exact).or_else(|problem| {
        for turned in turnings(geometry, shells) {
            if check_interrupt().is_err() {
                return Err(problem);
            }

            if let Ok(rebuilt) = Topology::new(geometry, Healing::Exact)
                .turning(turned)
                .solid(id, shells)
            {
                return Ok(rebuilt);
            }
        }

        let looser: &[Healing] = match geometry.units.precision {
            Some(_) => &[
                Healing::Extended,
                Healing::Snapped,
                Healing::Bent,
                Healing::Faceted,
            ],
            None => &[Healing::Extended],
        };

        for healing in looser {
            if check_interrupt().is_err() {
                break;
            }

            if let Ok(rebuilt) = built(*healing) {
                return Ok(rebuilt);
            }
        }
        Err(problem)
    })
}

fn without_unreadable(
    geometry: &Geometry<'_>,
    id: u64,
    shells: &SolidShells,
    problem: Problem,
) -> Result<Built, Problem> {
    let mut unreadable = unreadable_faces(geometry, shells);

    for edge in unreadable_edges(geometry, shells) {
        for face in edge.faces {
            if unreadable.iter().all(|known| known.face != face) {
                unreadable.push(Unreadable {
                    shell: edge.shell,
                    face,
                    edge: Some(edge.edge),
                    problem: edge.problem.clone(),
                });
            }
        }
    }

    let Some(first) = unreadable.first() else {
        return Err(problem);
    };
    let outer = shells.outer();

    let dropped: BTreeSet<u64> = unreadable
        .iter()
        .map(|face| face.shell)
        .filter(|shell| *shell != outer)
        .collect();
    let kept = shells.without(&dropped);
    let lost_faces: BTreeSet<u64> = unreadable
        .iter()
        .filter(|face| face.shell == outer)
        .map(|face| face.face)
        .collect();

    let built = if lost_faces.is_empty() {
        healed(geometry, id, &kept)
    } else {
        Topology::new(geometry, Healing::Faceted)
            .leaving_out(lost_faces.clone())
            .solid(id, &kept)
    };
    let Ok(mut built) = built else {
        return Err(problem);
    };
    let named = unreadable
        .iter()
        .find(|face| lost_faces.is_empty() || face.shell == outer)
        .unwrap_or(first);
    let voids = dropped
        .iter()
        .filter(|shell| shells.is_void(**shell))
        .count();

    built.lost = Some(Lost {
        faces: if lost_faces.is_empty() {
            unreadable.iter().map(|face| face.face).collect()
        } else {
            lost_faces.into_iter().collect()
        },
        edge: named.edge,
        problem: named.problem.clone(),
        voids,
        lumps: dropped.len() - voids,
        holes_kept: built.holes_kept,
    });
    Ok(built)
}

fn solid_name(
    entity: &Entity<'_>,
    structure: &Structure,
    representation: Option<u64>,
    index: usize,
    siblings: usize,
) -> String {
    let own = entity
        .fields()
        .ok()
        .and_then(|fields| fields.name(0))
        .unwrap_or_default();
    let product = representation.and_then(|representation| structure.name_of(representation));
    match product {
        Some(product) if own.is_empty() || siblings <= 1 => product.to_owned(),
        _ if !own.is_empty() => own,
        _ => format!("Body {}", index + 1),
    }
}
