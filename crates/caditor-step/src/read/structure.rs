use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use caditor_geometry::{Plane, RigidTransform, Similarity, Vector3};
use caditor_kernel::{Interrupted, check_interrupt};

use crate::read::{
    geometry::{Geometry, Work},
    graph::{Entity, Fields, Graph},
    tally,
    units::{Units, context_units},
};

pub(crate) const MAX_INSTANCES: usize = 10_000;
pub(crate) const MAX_DEPTH: usize = 32;
pub(crate) const MAX_WALKED_PLACEMENTS: usize = 20 * MAX_INSTANCES;
const OPERATOR_FIELDS: usize = 8;

#[derive(Clone, Debug, PartialEq)]
struct Parent {
    representation: u64,
    transform: Option<Similarity>,
    occurrence: Option<Arc<str>>,
    links: Vec<u64>,
}

struct Occurrence {
    child: u64,
    name: Option<Arc<str>>,
    usage: u64,
}

pub(crate) struct Structure {
    item_representation: BTreeMap<u64, u64>,
    contexts: BTreeMap<u64, u64>,
    names: BTreeMap<u64, Arc<str>>,
    classes: Classes,
    parents: BTreeMap<u64, Vec<Parent>>,
    units: BTreeMap<u64, Units>,
    walked: BTreeMap<u64, Walk>,
    walked_placements: usize,
    work: Work,
    pub truncated: bool,
}

impl Structure {
    pub fn read(graph: &Graph<'_>, work: &Work) -> Self {
        let mut structure = Self {
            item_representation: BTreeMap::new(),
            contexts: BTreeMap::new(),
            names: BTreeMap::new(),
            classes: Classes::default(),
            parents: BTreeMap::new(),
            units: BTreeMap::new(),
            walked: BTreeMap::new(),
            walked_placements: 0,
            work: work.clone(),
            truncated: false,
        };

        for entity in graph.entities() {
            structure.representation(entity);
        }

        let definitions = definition_representations(graph);
        let children = assembly_children(graph, &definitions);
        let occurrences = occurrences(graph);

        let context = Context {
            children: &children,
            definitions: &definitions,
            occurrences: &occurrences,
        };

        for entity in graph.entities() {
            structure.relationship(graph, entity, &context);
            structure.mapped_items(graph, entity);
        }

        structure.names = structure.class_names(product_names(graph, &definitions));
        structure
    }

    fn class_names(&self, names: BTreeMap<u64, Arc<str>>) -> BTreeMap<u64, Arc<str>> {
        let mut by_class = BTreeMap::new();

        for (representation, name) in names {
            by_class
                .entry(self.classes.key(representation))
                .or_insert(name);
        }
        by_class
    }

    pub fn classes(&self) -> &Classes {
        &self.classes
    }

    fn representation(&mut self, entity: Entity<'_>) {
        let Ok(fields) = entity.fields() else {
            return;
        };
        let kind = entity.kind();

        if !kind.ends_with("REPRESENTATION") || kind.contains("DEFINITION") {
            return;
        }

        let (Ok(items), Ok(context)) = (fields.references(1), fields.reference(2)) else {
            return;
        };

        self.contexts.insert(entity.id, context);

        for item in items {
            self.item_representation.entry(item).or_insert(entity.id);
        }
    }

    pub fn units_of(&mut self, graph: &Graph<'_>, representation: u64) -> Units {
        if let Some(units) = self.units.get(&representation) {
            return *units;
        }

        let units = self
            .contexts
            .get(&representation)
            .map(|context| context_units(graph, *context))
            .unwrap_or_default();

        self.units.insert(representation, units);
        units
    }

    pub fn representation_of(&self, item: u64) -> Option<u64> {
        self.item_representation.get(&item).copied()
    }

    pub fn name_of(&self, representation: u64) -> Option<&str> {
        self.names
            .get(&self.classes.key(representation))
            .map(AsRef::as_ref)
    }

    fn relationship(&mut self, graph: &Graph<'_>, entity: Entity<'_>, context: &Context<'_>) {
        let Some(relation) = entity
            .find("REPRESENTATION_RELATIONSHIP")
            .or_else(|| entity.find("SHAPE_REPRESENTATION_RELATIONSHIP"))
        else {
            return;
        };
        let (Ok(first), Ok(second)) = (relation.reference(2), relation.reference(3)) else {
            return;
        };
        let transformation = entity
            .find("REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION")
            .and_then(|with| with.reference(0).ok());
        let Some(transformation) = transformation else {
            self.classes.join(first, second);
            return;
        };
        let occurrence = context.occurrences.get(&entity.id);
        let owned_by = |representation: u64, definition: u64| {
            context
                .definitions
                .get(&definition)
                .is_some_and(|representations| {
                    representations
                        .iter()
                        .any(|owned| self.classes.same(*owned, representation))
                })
        };

        let child_is_first = match occurrence {
            Some(occurrence) if owned_by(first, occurrence.child) => true,
            Some(occurrence) if owned_by(second, occurrence.child) => false,
            _ => !(context.children.contains(&second) && !context.children.contains(&first)),
        };
        let (child, parent) = if child_is_first {
            (first, second)
        } else {
            (second, first)
        };
        let transform = self.item_transform(graph, transformation, (first, second), child_is_first);

        self.parents.entry(child).or_default().push(Parent {
            representation: parent,
            transform,
            occurrence: occurrence.and_then(|occurrence| occurrence.name.clone()),
            links: std::iter::once(entity.id)
                .chain(occurrence.map(|occurrence| occurrence.usage))
                .collect(),
        });
    }

    fn mapped_items(&mut self, graph: &Graph<'_>, entity: Entity<'_>) {
        if entity.kind() != "MAPPED_ITEM" {
            return;
        }

        let Some(parent) = self.representation_of(entity.id) else {
            return;
        };
        let Ok(fields) = entity.fields() else {
            return;
        };
        let (Ok(source), Ok(target)) = (fields.reference(1), fields.reference(2)) else {
            return;
        };
        let Ok(map) = graph
            .entity(source)
            .and_then(|map| map.record("REPRESENTATION_MAP"))
        else {
            return;
        };
        let (Ok(origin), Ok(child)) = (map.reference(0), map.reference(1)) else {
            return;
        };

        let transform = self.mapped_transform(graph, (entity.id, parent), origin, target);

        self.parents.entry(child).or_default().push(Parent {
            representation: parent,
            transform,
            occurrence: None,
            links: vec![entity.id],
        });
    }

    fn mapped_transform(
        &mut self,
        graph: &Graph<'_>,
        (item, parent): (u64, u64),
        origin: u64,
        target: u64,
    ) -> Option<Similarity> {
        self.work.charge(item).ok()?;

        let geometry = self.geometry(graph, parent);

        let to = frame(&geometry, target).or_else(|| operator(&geometry, target));
        frame(&geometry, origin)
            .zip(to)
            .map(|(from, to)| from.inverse().then(&to))
    }

    fn geometry<'g>(&mut self, graph: &Graph<'g>, representation: u64) -> Geometry<'g> {
        Geometry::new(
            *graph,
            self.units_of(graph, representation),
            self.work.clone(),
        )
    }

    fn item_transform(
        &mut self,
        graph: &Graph<'_>,
        transformation: u64,
        (first, second): (u64, u64),
        child_is_first: bool,
    ) -> Option<Similarity> {
        self.work.charge(transformation).ok()?;

        let entity = graph.entity(transformation).ok()?;

        if entity.is("CARTESIAN_TRANSFORMATION_OPERATOR_3D") {
            let geometry = self.geometry(graph, second);
            let carried = operator(&geometry, transformation)?;

            return Some(if child_is_first {
                carried
            } else {
                carried.inverse()
            });
        }

        let fields = entity.find("ITEM_DEFINED_TRANSFORMATION")?;
        let mut item = |representation: u64, index: usize| {
            let geometry = self.geometry(graph, representation);
            frame(&geometry, fields.reference(index).ok()?)
        };

        let in_first = item(first, 2)?;
        let in_second = item(second, 3)?;
        Some(if child_is_first {
            in_first.inverse().then(&in_second)
        } else {
            in_second.inverse().then(&in_first)
        })
    }

    pub fn placements(&mut self, representation: u64) -> Result<Arc<Placements>, Interrupted> {
        self.walk(representation, 0)
    }

    fn walk(&mut self, representation: u64, depth: usize) -> Result<Arc<Placements>, Interrupted> {
        check_interrupt()?;

        let key = self.classes.key(representation);

        match self.walked.get(&key) {
            Some(Walk::Done(placements)) => return Ok(Arc::clone(placements)),

            Some(Walk::InProgress) => {
                return Ok(Arc::new(Placements::unplaced(Unplaced::InsideItself)));
            }

            None => {}
        }

        let parents: Vec<Parent> = self
            .classes
            .of(representation)
            .iter()
            .flat_map(|member| self.parents.get(member).into_iter().flatten())
            .filter(|parent| !self.classes.same(parent.representation, representation))
            .cloned()
            .collect();

        let placements = if parents.is_empty() {
            Placements {
                paths: vec![vec![key]],
                ..Placements::at_origin()
            }
        } else if depth >= MAX_DEPTH {
            Placements::unplaced(Unplaced::TooDeep)
        } else {
            self.walked.insert(key, Walk::InProgress);

            let mut placed = Placements {
                transforms: Vec::new(),
                occurrences: Vec::new(),
                paths: Vec::new(),
                unplaced: None,
                left_out: false,
            };
            let mut walked_parents: Vec<(Parent, Option<Arc<Placements>>)> =
                Vec::with_capacity(parents.len());

            for parent in parents {
                let outer = match parent.transform {
                    Some(_) => Some(self.walk(parent.representation, depth + 1)?),
                    None => None,
                };

                walked_parents.push((parent, outer));
            }

            for (parent, outer) in walked_parents {
                check_interrupt()?;

                let (Some(transform), Some(outer)) = (parent.transform, outer) else {
                    placed.left_out = true;
                    continue;
                };

                placed.left_out |= outer.left_out;

                if outer.transforms.is_empty() {
                    placed.unplaced = placed.unplaced.or(outer.unplaced);
                }

                let unwalked: &[u64] = &[];
                let outer_paths = outer
                    .paths
                    .iter()
                    .map(Vec::as_slice)
                    .chain(std::iter::repeat(unwalked));

                for (taken, (outer, outer_path)) in
                    outer.transforms.iter().zip(outer_paths).enumerate()
                {
                    let walked = self.walked_placements + placed.transforms.len();
                    let budget_spent = walked >= MAX_WALKED_PLACEMENTS && taken > 0;

                    if placed.transforms.len() >= MAX_INSTANCES || budget_spent {
                        self.truncated = true;
                        break;
                    }

                    tally::add(1);
                    placed.transforms.push(transform.then(outer));
                    placed.occurrences.push(parent.occurrence.clone());
                    placed.paths.push(
                        std::iter::once(&key)
                            .chain(&parent.links)
                            .chain(outer_path)
                            .copied()
                            .collect(),
                    );
                }
            }

            self.walked_placements += placed.transforms.len();

            if !placed.transforms.is_empty() {
                placed.unplaced = None;
            } else if placed.unplaced.is_none() && placed.left_out {
                placed.unplaced = Some(Unplaced::Unreadable);
            }
            placed
        };
        let placements = Arc::new(placements);

        self.walked.insert(key, Walk::Done(Arc::clone(&placements)));
        Ok(placements)
    }
}

#[derive(Default)]
pub(crate) struct Classes {
    labels: BTreeMap<u64, usize>,
    members: Vec<BTreeSet<u64>>,
}

impl Classes {
    fn label(&mut self, representation: u64) -> usize {
        if let Some(label) = self.labels.get(&representation) {
            return *label;
        }

        let label = self.members.len();

        self.members.push(BTreeSet::from([representation]));
        self.labels.insert(representation, label);
        label
    }

    fn join(&mut self, first: u64, second: u64) {
        let (first, second) = (self.label(first), self.label(second));

        if first == second {
            return;
        }

        let size = |label: usize| self.members.get(label).map_or(0, BTreeSet::len);
        let (kept, absorbed) = if size(first) >= size(second) {
            (first, second)
        } else {
            (second, first)
        };
        let moved = self
            .members
            .get_mut(absorbed)
            .map(std::mem::take)
            .unwrap_or_default();

        for representation in &moved {
            self.labels.insert(*representation, kept);
        }

        if let Some(members) = self.members.get_mut(kept) {
            members.extend(moved);
        }
    }

    fn of(&self, representation: u64) -> Cow<'_, BTreeSet<u64>> {
        match self
            .labels
            .get(&representation)
            .and_then(|label| self.members.get(*label))
        {
            Some(members) => Cow::Borrowed(members),
            None => Cow::Owned(BTreeSet::from([representation])),
        }
    }

    pub fn key(&self, representation: u64) -> u64 {
        self.labels
            .get(&representation)
            .and_then(|label| self.members.get(*label))
            .and_then(|members| members.first())
            .copied()
            .unwrap_or(representation)
    }

    fn same(&self, first: u64, second: u64) -> bool {
        first == second
            || self
                .labels
                .get(&first)
                .is_some_and(|label| self.labels.get(&second) == Some(label))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unplaced {
    InsideItself,
    TooDeep,
    Unreadable,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placements {
    pub transforms: Vec<Similarity>,
    pub occurrences: Vec<Option<Arc<str>>>,
    pub paths: Vec<Vec<u64>>,
    pub unplaced: Option<Unplaced>,
    pub left_out: bool,
}

impl Placements {
    pub fn at_origin() -> Self {
        Self {
            transforms: vec![Similarity::IDENTITY],
            occurrences: vec![None],
            paths: vec![Vec::new()],
            unplaced: None,
            left_out: false,
        }
    }

    fn unplaced(reason: Unplaced) -> Self {
        Self {
            transforms: Vec::new(),
            occurrences: Vec::new(),
            paths: Vec::new(),
            unplaced: Some(reason),
            left_out: false,
        }
    }
}

struct Context<'a> {
    children: &'a BTreeSet<u64>,
    definitions: &'a BTreeMap<u64, Vec<u64>>,
    occurrences: &'a BTreeMap<u64, Occurrence>,
}

fn occurrences(graph: &Graph<'_>) -> BTreeMap<u64, Occurrence> {
    let mut found = BTreeMap::new();

    for entity in graph.entities() {
        if entity.kind() != "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION" {
            continue;
        }

        let Ok(fields) = entity.fields() else {
            continue;
        };
        let (Ok(relationship), Ok(shape)) = (fields.reference(0), fields.reference(1)) else {
            continue;
        };
        let usage = graph
            .entity(shape)
            .ok()
            .and_then(|shape| shape.fields().ok()?.reference(2).ok())
            .and_then(|usage| graph.entity(usage).ok());
        let Some(usage) = usage else {
            continue;
        };
        let Ok(usage_fields) = usage.fields() else {
            continue;
        };
        let Ok(child) = usage_fields.reference(4) else {
            continue;
        };
        let name = usage_fields
            .name(1)
            .or_else(|| usage_fields.name(5))
            .map(Arc::from);

        found.insert(
            relationship,
            Occurrence {
                child,
                name,
                usage: usage.id,
            },
        );
    }
    found
}

#[derive(Clone, Debug)]
enum Walk {
    InProgress,
    Done(Arc<Placements>),
}

fn frame(geometry: &Geometry<'_>, id: u64) -> Option<Similarity> {
    let plane: Plane = geometry.placement(id).ok()?;
    RigidTransform::from_frame(&plane).map(Similarity::from)
}

struct Operator {
    axis1: Option<u64>,
    axis2: Option<u64>,
    origin: u64,
    scale: Option<f64>,
    axis3: Option<u64>,
}

fn operator_fields(graph: &Graph<'_>, entity: Entity<'_>) -> Option<Operator> {
    let scale = |fields: &Fields<'_>, index: usize| fields.get(index).ok()?.real();

    if let (Some(base), Some(spatial)) = (
        entity.find("CARTESIAN_TRANSFORMATION_OPERATOR"),
        entity.find("CARTESIAN_TRANSFORMATION_OPERATOR_3D"),
    ) {
        return Some(Operator {
            axis1: base.optional_reference(0),
            axis2: base.optional_reference(1),
            origin: base.reference(2).ok()?,
            scale: scale(&base, 3),
            axis3: spatial.optional_reference(0),
        });
    }

    let fields = entity.find("CARTESIAN_TRANSFORMATION_OPERATOR_3D")?;
    let is_point = |index: usize| {
        fields
            .optional_reference(index)
            .and_then(|id| graph.entity(id).ok())
            .is_some_and(|point| point.kind() == "CARTESIAN_POINT")
    };
    let origin = (2..OPERATOR_FIELDS).find(|index| is_point(*index))?;
    Some(Operator {
        axis1: fields.optional_reference(origin - 2),
        axis2: fields.optional_reference(origin - 1),
        origin: fields.reference(origin).ok()?,
        scale: scale(&fields, origin + 1),
        axis3: fields.optional_reference(origin + 2),
    })
}

pub(crate) fn operator(geometry: &Geometry<'_>, id: u64) -> Option<Similarity> {
    let entity = geometry.graph.entity(id).ok()?;
    let fields = operator_fields(&geometry.graph, entity)?;
    let scale = fields.scale.unwrap_or(1.0);
    let direction = |id: Option<u64>| match id {
        Some(id) => geometry.direction(id).ok().map(Some),
        None => Some(None),
    };

    let z = direction(fields.axis3)?.unwrap_or(Vector3::Z);
    let x = direction(fields.axis1)?
        .unwrap_or(Vector3::X)
        .reject_from_normalized(z)
        .try_normalize()
        .or_else(|| Vector3::Y.reject_from_normalized(z).try_normalize())?;

    let right_handed = z.cross(x);
    let y = match direction(fields.axis2)? {
        Some(y) => {
            let across = y.reject_from_normalized(x).reject_from_normalized(z);
            if across.dot(right_handed) < 0.0 {
                -right_handed
            } else {
                right_handed
            }
        }

        None => right_handed,
    };
    let origin = geometry.cartesian_point(fields.origin).ok()?;
    Similarity::from_axes(origin, [x, y, z], scale)
}

fn definition_representations(graph: &Graph<'_>) -> BTreeMap<u64, Vec<u64>> {
    let mut by_definition: BTreeMap<u64, Vec<u64>> = BTreeMap::new();

    for entity in graph.entities() {
        if entity.kind() != "SHAPE_DEFINITION_REPRESENTATION" {
            continue;
        }

        let Ok(fields) = entity.fields() else {
            continue;
        };
        let (Ok(shape), Ok(representation)) = (fields.reference(0), fields.reference(1)) else {
            continue;
        };
        let definition = graph
            .entity(shape)
            .ok()
            .and_then(|shape| shape.fields().ok())
            .and_then(|fields| fields.reference(2).ok());

        if let Some(definition) = definition {
            by_definition
                .entry(definition)
                .or_default()
                .push(representation);
        }
    }
    by_definition
}

fn assembly_children(graph: &Graph<'_>, definitions: &BTreeMap<u64, Vec<u64>>) -> BTreeSet<u64> {
    graph
        .entities()
        .filter(|entity| entity.kind() == "NEXT_ASSEMBLY_USAGE_OCCURRENCE")
        .filter_map(|entity| entity.fields().ok()?.reference(4).ok())
        .flat_map(|child| definitions.get(&child).cloned().unwrap_or_default())
        .collect()
}

fn product_names(
    graph: &Graph<'_>,
    definitions: &BTreeMap<u64, Vec<u64>>,
) -> BTreeMap<u64, Arc<str>> {
    let mut names = BTreeMap::new();

    for (definition, representations) in definitions {
        let name = graph
            .entity(*definition)
            .ok()
            .and_then(|definition| definition.fields().ok()?.reference(2).ok())
            .and_then(|formation| {
                graph
                    .entity(formation)
                    .ok()?
                    .fields()
                    .ok()?
                    .reference(2)
                    .ok()
            })
            .and_then(|product| {
                let fields = graph.entity(product).ok()?.fields().ok()?;
                fields.name(1).or_else(|| fields.name(0))
            });

        if let Some(name) = name.map(Arc::<str>::from) {
            for representation in representations {
                names.insert(*representation, Arc::clone(&name));
            }
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use std::fmt::Write;

    use caditor_kernel::interruptible;

    use super::*;
    use crate::{part21::parse, read::geometry::MAX_WORK};

    const ORIGIN: &str = "#1=AXIS2_PLACEMENT_3D('',#2,#3,#4);#2=CARTESIAN_POINT('',(0.,0.,0.));\
                          #3=DIRECTION('',(0.,0.,1.));#4=DIRECTION('',(1.,0.,0.));\
                          #5=ITEM_DEFINED_TRANSFORMATION('','',#1,#1);";

    fn representation(id: u64) -> String {
        format!("#{id}=SHAPE_REPRESENTATION('',(#1),#9);")
    }

    fn placed(id: u64, child: u64, parent: u64) -> String {
        format!(
            "#{id}=(REPRESENTATION_RELATIONSHIP('','',#{child},#{parent})\
             REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#5)\
             SHAPE_REPRESENTATION_RELATIONSHIP());"
        )
    }

    fn file(data: &str) -> String {
        format!("ISO-10303-21;HEADER;ENDSEC;DATA;{ORIGIN}{data}ENDSEC;END-ISO-10303-21;")
    }

    fn read(graph: &Graph<'_>) -> Structure {
        Structure::read(graph, &Work::new(MAX_WORK))
    }

    fn placements_of(structure: &mut Structure, representation: u64) -> Arc<Placements> {
        structure.placements(representation).unwrap()
    }

    #[test]
    fn a_long_chain_of_identical_representations_is_one_class_labelled_as_it_grows() {
        let links = 50_000_u64;
        let mut classes = Classes::default();

        for representation in 0..links {
            classes.join(representation, representation + 1);
        }

        assert!(classes.same(0, links));
        assert!(classes.same(links, 0));
        assert!(!classes.same(0, links + 1));
        assert_eq!(classes.key(links), 0);
        assert_eq!(classes.of(17).len() as u64, links + 1);
    }

    #[test]
    fn classes_merge_only_what_a_relationship_joined() {
        let mut classes = Classes::default();

        classes.join(5, 6);
        classes.join(7, 8);

        assert!(classes.same(5, 6));
        assert!(!classes.same(6, 7));
        assert_eq!(classes.key(8), 7);
        assert_eq!(classes.of(99).as_ref(), &BTreeSet::from([99]));
        assert_eq!(classes.key(99), 99);

        classes.join(8, 5);

        assert!(classes.same(6, 7));
        assert_eq!(classes.key(8), 5);
    }

    #[test]
    fn thousands_of_identical_relationships_are_read_and_named_without_searching() {
        let links = 20_000_u64;
        let mut data = String::new();

        for link in 0..=links {
            data.push_str(&representation(100 + link));
        }

        for link in 0..links {
            write!(
                data,
                "#{}=REPRESENTATION_RELATIONSHIP('','',#{},#{});",
                1_000_000 + link,
                100 + link,
                101 + link
            )
            .unwrap();
        }

        let text = file(&data);
        let exchange = parse(&text).unwrap();
        let graph = Graph::new(&exchange);

        let mut structure = read(&graph);

        assert!(structure.classes.same(100, 100 + links));
        assert_eq!(structure.classes.key(100 + links), 100);
        assert_eq!(structure.name_of(100), None);
        assert!(
            !placements_of(&mut structure, 100 + links / 2)
                .transforms
                .is_empty()
        );
    }

    fn joined_and_mapped(representations: u64, items: u64) -> String {
        let mut data = String::new();

        for member in 0..representations {
            data.push_str(&representation(100 + member));
        }

        for member in 1..representations {
            write!(
                data,
                "#{}=REPRESENTATION_RELATIONSHIP('','',#{},#{});",
                1_000_000 + member,
                99 + member,
                100 + member
            )
            .unwrap();
        }

        for item in 0..items {
            write!(
                data,
                "#{map}=REPRESENTATION_MAP(#1,#{child});#{mapped}=MAPPED_ITEM('',#{map},#1);\
                 #{parent}=SHAPE_REPRESENTATION('',(#{mapped}),#9);",
                map = 2_000_000 + item,
                child = 100 + item % representations,
                mapped = 3_000_000 + item,
                parent = 4_000_000 + item,
            )
            .unwrap();
        }
        file(&data)
    }

    fn ids_in_paths(representations: u64, items: u64) -> usize {
        let text = joined_and_mapped(representations, items);
        let exchange = parse(&text).unwrap();
        let graph = Graph::new(&exchange);
        let mut structure = read(&graph);

        let first = placements_of(&mut structure, 100);
        let last = placements_of(&mut structure, 99 + representations);

        assert!(Arc::ptr_eq(&first, &last));
        assert_eq!(first.transforms.len() as u64, items);
        assert!(first.paths.iter().all(|path| path.len() == 3));

        first.paths.iter().map(Vec::len).sum()
    }

    #[test]
    fn a_large_class_placed_many_times_is_named_by_its_key_so_paths_grow_with_the_placements() {
        let small = ids_in_paths(1_000, 100);
        let large = ids_in_paths(4_000, 400);

        assert!(large <= 4 * small, "{small} ids grew to {large}");
    }

    #[test]
    fn a_path_holds_the_key_of_each_class_and_the_items_linking_them() {
        let text = joined_and_mapped(3, 2);
        let exchange = parse(&text).unwrap();
        let graph = Graph::new(&exchange);
        let mut structure = read(&graph);

        let placements = placements_of(&mut structure, 102);

        assert_eq!(
            placements.paths,
            [
                vec![100, 3_000_000, 4_000_000],
                vec![100, 3_000_001, 4_000_001]
            ]
        );
        assert_eq!(structure.classes().key(102), 100);
        assert_eq!(structure.classes().key(3_000_001), 3_000_001);
    }

    #[test]
    fn an_interrupt_stops_the_walk_of_placements() {
        let text = joined_and_mapped(10, 10);
        let exchange = parse(&text).unwrap();
        let graph = Graph::new(&exchange);
        let mut structure = read(&graph);

        let stopped = interruptible(Arc::new(|| true), || structure.placements(100));

        assert!(stopped.is_err());
        assert!(structure.placements(100).is_ok());
    }

    #[test]
    fn placements_are_read_against_the_one_budget_of_the_file() {
        let items = 50;
        let budget = 20;
        let text = joined_and_mapped(5, items);
        let exchange = parse(&text).unwrap();
        let graph = Graph::new(&exchange);
        let work = Work::new(budget);

        let mut structure = Structure::read(&graph, &work);

        let placements = placements_of(&mut structure, 100);

        assert_eq!(placements.transforms.len(), budget);
        assert!(placements.left_out);
        assert!(work.charge(0).is_err());
    }

    #[test]
    fn a_layered_assembly_is_walked_once_per_part_and_capped_per_file() {
        let layers = 30_u64;
        let mut data = String::new();
        let mut relation = 10_000;

        for layer in 0..=layers {
            for side in 0..2 {
                data.push_str(&representation(100 + layer * 2 + side));
            }
        }

        for layer in 0..layers {
            for side in 0..2 {
                for parent in 0..2 {
                    relation += 1;

                    let child = 100 + layer * 2 + side;

                    write!(
                        data,
                        "{}",
                        placed(relation, child, 102 + layer * 2 + parent)
                    )
                    .unwrap();
                }
            }
        }

        let text = file(&data);
        let exchange = parse(&text).unwrap();
        let graph = Graph::new(&exchange);
        let mut structure = read(&graph);

        let placements = placements_of(&mut structure, 100);

        assert!(!placements.transforms.is_empty());
        assert!(placements.transforms.len() <= MAX_INSTANCES);
        assert!(structure.truncated);

        let links = usize::try_from(relation - 10_000).unwrap();

        assert!(structure.walked_placements <= MAX_WALKED_PLACEMENTS + links);
    }

    #[test]
    fn a_part_placed_only_inside_itself_is_reported() {
        let data = [
            representation(100),
            representation(101),
            representation(102),
            placed(200, 100, 101),
            placed(201, 101, 100),
        ]
        .concat();
        let text = file(&data);
        let exchange = parse(&text).unwrap();
        let graph = Graph::new(&exchange);
        let mut structure = read(&graph);

        assert_eq!(
            placements_of(&mut structure, 100).unplaced,
            Some(Unplaced::InsideItself)
        );

        let data = [data, placed(202, 101, 102)].concat();
        let text = file(&data);
        let exchange = parse(&text).unwrap();
        let graph = Graph::new(&exchange);
        let mut structure = read(&graph);

        let placements = placements_of(&mut structure, 100);

        assert_eq!(placements.transforms, [Similarity::IDENTITY]);
        assert_eq!(placements.unplaced, None);
    }

    #[test]
    fn a_nested_subassembly_is_placed_by_its_occurrences_whichever_way_it_is_listed() {
        let data = "\
            #20=CARTESIAN_POINT('',(10.,0.,0.));#21=AXIS2_PLACEMENT_3D('',#20,#3,#4);\
            #22=CARTESIAN_POINT('',(0.,5.,0.));#23=AXIS2_PLACEMENT_3D('',#22,#3,#4);\
            #30=ITEM_DEFINED_TRANSFORMATION('','',#1,#21);\
            #31=ITEM_DEFINED_TRANSFORMATION('','',#23,#1);\
            #100=SHAPE_REPRESENTATION('',(#1),#9);\
            #101=SHAPE_REPRESENTATION('',(#1),#9);\
            #102=SHAPE_REPRESENTATION('',(#1),#9);\
            #400=PRODUCT_DEFINITION_SHAPE('','',#300);\
            #401=PRODUCT_DEFINITION_SHAPE('','',#301);\
            #402=PRODUCT_DEFINITION_SHAPE('','',#302);\
            #410=SHAPE_DEFINITION_REPRESENTATION(#400,#100);\
            #411=SHAPE_DEFINITION_REPRESENTATION(#401,#101);\
            #412=SHAPE_DEFINITION_REPRESENTATION(#402,#102);\
            #500=NEXT_ASSEMBLY_USAGE_OCCURRENCE('1','Frame:1','',#300,#301,$);\
            #501=NEXT_ASSEMBLY_USAGE_OCCURRENCE('2','Bolt:1','',#301,#302,$);\
            #510=PRODUCT_DEFINITION_SHAPE('','',#500);\
            #511=PRODUCT_DEFINITION_SHAPE('','',#501);\
            #600=(REPRESENTATION_RELATIONSHIP('','',#101,#100)\
            REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#30)\
            SHAPE_REPRESENTATION_RELATIONSHIP());\
            #601=(REPRESENTATION_RELATIONSHIP('','',#101,#102)\
            REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#31)\
            SHAPE_REPRESENTATION_RELATIONSHIP());\
            #700=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#600,#510);\
            #701=CONTEXT_DEPENDENT_SHAPE_REPRESENTATION(#601,#511);";
        let text = file(data);
        let exchange = parse(&text).unwrap();
        let graph = Graph::new(&exchange);
        let mut structure = read(&graph);
        let moved = |x: f64, y: f64| {
            Similarity::from(
                RigidTransform::translation(caditor_geometry::Vector3::new(x, y, 0.0)).unwrap(),
            )
        };
        let frame = placements_of(&mut structure, 101);

        assert_eq!(frame.transforms, [moved(10.0, 0.0)]);
        assert_eq!(frame.occurrences, [Some(Arc::from("Frame:1"))]);

        let bolt = placements_of(&mut structure, 102);

        assert_eq!(bolt.transforms.len(), 1);

        let origin = bolt.transforms[0].apply_point(caditor_geometry::Point3::ZERO);

        assert!(
            origin.distance(caditor_geometry::Point3::new(10.0, 5.0, 0.0)) < 1e-12,
            "{origin}"
        );
        assert_eq!(bolt.occurrences, [Some(Arc::from("Bolt:1"))]);
        assert_eq!(
            placements_of(&mut structure, 100).transforms,
            [Similarity::IDENTITY]
        );
    }

    fn operated(operator: &str) -> Arc<Placements> {
        let data = format!(
            "#20=CARTESIAN_POINT('',(5.,0.,0.));#21=DIRECTION('',(0.,1.,0.));\
             #22=DIRECTION('',(-1.,0.,0.));#30={operator};\
             #100=SHAPE_REPRESENTATION('',(#1),#9);\
             #101=SHAPE_REPRESENTATION('',(#1),#9);\
             #600=(REPRESENTATION_RELATIONSHIP('','',#100,#101)\
             REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#30)\
             SHAPE_REPRESENTATION_RELATIONSHIP());"
        );
        let text = file(&data);
        let exchange = parse(&text).unwrap();
        let graph = Graph::new(&exchange);
        placements_of(&mut read(&graph), 100)
    }

    #[test]
    fn a_part_placed_by_a_transformation_operator_is_turned_and_moved() {
        use caditor_geometry::Point3;

        let simple = operated("CARTESIAN_TRANSFORMATION_OPERATOR_3D('','',$,#21,#22,#20,1.,#3)");
        let complex = operated(
            "(CARTESIAN_TRANSFORMATION_OPERATOR(#21,$,#20,$)\
             CARTESIAN_TRANSFORMATION_OPERATOR_3D(#3)\
             FUNCTIONALLY_DEFINED_TRANSFORMATION('','')\
             GEOMETRIC_REPRESENTATION_ITEM()REPRESENTATION_ITEM(''))",
        );

        for placements in [simple, complex] {
            assert_eq!(placements.unplaced, None);
            assert!(!placements.left_out);

            let [transform] = placements.transforms.as_slice() else {
                panic!("expected one placement, found {placements:?}");
            };
            let moved = transform.apply_point(Point3::X);

            assert!(
                moved.distance(Point3::new(5.0, 1.0, 0.0)) < 1e-12,
                "{moved}"
            );
        }
    }

    #[test]
    fn a_part_placed_by_a_scaling_or_mirroring_operator_is_scaled_or_mirrored() {
        use caditor_geometry::Point3;

        let scaled = operated("CARTESIAN_TRANSFORMATION_OPERATOR_3D('','',$,#21,$,#20,2.,#3)");
        let mirrored = operated("CARTESIAN_TRANSFORMATION_OPERATOR_3D('','',$,#21,#4,#20,1.,#3)");
        let flat = operated("CARTESIAN_TRANSFORMATION_OPERATOR_3D('','',$,#21,$,#20,0.,#3)");

        let [scaled] = scaled.transforms.as_slice() else {
            panic!("expected one scaled placement, found {scaled:?}");
        };

        assert!(!scaled.is_mirrored());
        assert!((scaled.scale() - 2.0).abs() < 1e-12);

        let moved = scaled.apply_point(Point3::X);

        assert!(
            moved.distance(Point3::new(5.0, 2.0, 0.0)) < 1e-12,
            "{moved}"
        );

        let [mirrored] = mirrored.transforms.as_slice() else {
            panic!("expected one mirrored placement, found {mirrored:?}");
        };

        assert!(mirrored.is_mirrored());

        let moved = mirrored.apply_point(Point3::new(1.0, 2.0, 0.0));

        assert!(
            moved.distance(Point3::new(7.0, 1.0, 0.0)) < 1e-12,
            "{moved}"
        );

        assert!(flat.transforms.is_empty());
        assert_eq!(flat.unplaced, Some(Unplaced::Unreadable));
    }
}
