use std::collections::{BTreeMap, BTreeSet};

use crate::{
    id::{ConstraintId, EntityId},
    sketch::DimensionValues,
    solve::{
        equation::value,
        numeric::{Cancelled, Component, ComponentAnalysis},
        system::System,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Variable {
    X(EntityId),
    Y(EntityId),
    Radius(EntityId),
    Parameter(ConstraintId, usize),
    Control(EntityId, usize),
    Target(ConstraintId, usize),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    scale: u64,
    entities: Vec<EntityId>,
    constraints: Vec<(ConstraintId, Option<u64>)>,
    start: Vec<(Variable, u64)>,
    weights: Vec<(EntityId, Vec<u64>)>,
    meshes: Vec<(EntityId, EntityId, u64, u64)>,
}

#[derive(Clone, Debug, PartialEq)]
struct Outcome {
    analysed: bool,
    solved: Vec<f64>,
    rank: usize,
    fixed_columns: Vec<usize>,
    contributions: Vec<(ConstraintId, bool, Vec<ConstraintId>)>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct BeyondReach {
    dragged: Vec<Variable>,
    from: Key,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SolveMemo {
    anchors: Vec<u64>,
    outcomes: BTreeMap<Key, Outcome>,
    beyond_reach: BTreeMap<BeyondReach, Vec<f64>>,
    recalled: usize,
}

impl SolveMemo {
    pub fn remembered(&self) -> usize {
        self.outcomes.len()
    }

    pub fn recalled(&self) -> usize {
        self.recalled
    }

    pub fn beyond_reach(&self) -> usize {
        self.beyond_reach.len()
    }
}

pub(crate) struct Recall<'a> {
    system: &'a System,
    dimensions: &'a DimensionValues,
    names: Names,
    targets: &'a [(usize, f64)],
    parts: &'a [Component],
    keys: Vec<Option<Key>>,
    part_from_first_equation: Vec<Option<usize>>,
    previous: Option<&'a SolveMemo>,
    next: SolveMemo,
}

pub(crate) struct Held<'a> {
    pub stiff: &'a BTreeSet<usize>,
    pub targets: &'a [(usize, f64)],
}

struct Aimed {
    beyond: BeyondReach,
    variables: Vec<usize>,
    aims: Vec<f64>,
}

impl<'a> Recall<'a> {
    pub fn new(
        system: &'a System,
        dimensions: &'a DimensionValues,
        parts: &'a [Component],
        held: Held<'a>,
        previous: Option<&'a SolveMemo>,
    ) -> Self {
        let Held { stiff, targets } = held;
        let names = Names::of(system);
        let anchors = system.anchor_bits();

        let keys = parts
            .iter()
            .map(|component| {
                let remembered = !component.variables.is_empty()
                    && !component
                        .variables
                        .iter()
                        .any(|variable| stiff.contains(variable));
                remembered
                    .then(|| {
                        let scale = system.context_of(component).scale;
                        Key::of(system, &system.values, scale, dimensions, component, &names)
                    })
                    .flatten()
            })
            .collect();
        let mut part_from_first_equation = vec![None; system.equations.len()];

        for (index, component) in parts.iter().enumerate() {
            if let Some(slot) = component
                .equations
                .first()
                .and_then(|first| part_from_first_equation.get_mut(*first))
            {
                *slot = Some(index);
            }
        }
        Self {
            system,
            dimensions,
            names,
            targets,
            parts,
            keys,
            part_from_first_equation,
            previous: previous.filter(|previous| previous.anchors == anchors),
            next: SolveMemo {
                anchors,
                ..SolveMemo::default()
            },
        }
    }

    pub fn start_from(&self, values: &mut [f64]) {
        let Some(previous) = self.previous else {
            return;
        };

        for (component, key) in self.parts.iter().zip(&self.keys) {
            let Some(outcome) = key.as_ref().and_then(|key| previous.outcomes.get(key)) else {
                continue;
            };

            for (variable, solved) in component.variables.iter().zip(&outcome.solved) {
                if let Some(slot) = values.get_mut(*variable) {
                    *slot = *solved;
                }
            }
        }
    }

    pub fn analysis(
        &mut self,
        component: &Component,
        values: &[f64],
        analyze: impl FnOnce() -> Result<ComponentAnalysis, Cancelled>,
    ) -> Result<ComponentAnalysis, Cancelled> {
        let Some(key) = self.key_of(component).cloned() else {
            return analyze();
        };
        let recalled = self
            .previous
            .and_then(|previous| previous.outcomes.get(&key))
            .filter(|outcome| outcome.analysed && outcome.holds(component, values))
            .cloned();
        let outcome = match recalled {
            Some(outcome) => {
                self.next.recalled += 1;
                outcome
            }

            None => Outcome::analysed(component, values, analyze()?),
        };
        let analysis = outcome.restore(component);

        self.remember(key, outcome);
        Ok(analysis)
    }

    pub fn remember_geometry(&mut self, component: &Component, values: &[f64]) {
        let Some(key) = self.key_of(component).cloned() else {
            return;
        };
        let outcome = Outcome {
            analysed: false,
            solved: solved_values(component, values),
            rank: 0,
            fixed_columns: Vec::new(),
            contributions: Vec::new(),
        };

        self.remember(key, outcome);
    }

    pub fn ended_beyond_reach(&self, component: &Component, drawn: &[f64]) -> bool {
        let Some(previous) = self.previous else {
            return false;
        };
        let Some(aimed) = self.aimed_from(component, drawn) else {
            return false;
        };

        let Some(aimed_before) = previous.beyond_reach.get(&aimed.beyond) else {
            return false;
        };
        let along_the_last_miss: f64 = aimed
            .variables
            .iter()
            .zip(&aimed.aims)
            .zip(aimed_before)
            .map(|((variable, aim), before)| {
                let at = value(drawn, *variable);
                (aim - at) * (before - at)
            })
            .sum();
        along_the_last_miss > 0.0
    }

    pub fn remember_beyond_reach(&mut self, component: &Component, ended: &[f64]) {
        if let Some(Aimed { beyond, aims, .. }) = self.aimed_from(component, ended) {
            self.next.beyond_reach.insert(beyond, aims);
        }
    }

    fn aimed_from(&self, component: &Component, values: &[f64]) -> Option<Aimed> {
        let (variables, aims): (Vec<usize>, Vec<f64>) = component
            .variables
            .iter()
            .filter_map(|variable| {
                self.targets
                    .iter()
                    .find(|(aimed, _)| aimed == variable)
                    .map(|(_, to)| (*variable, *to))
            })
            .unzip();

        if variables.is_empty() {
            return None;
        }

        let dragged = variables
            .iter()
            .map(|variable| self.names.variables.get(*variable).copied().flatten())
            .collect::<Option<Vec<_>>>()?;
        let scale = self.system.context_at(component, values).scale;
        let from = Key::of(
            self.system,
            values,
            scale,
            self.dimensions,
            component,
            &self.names,
        )?;
        Some(Aimed {
            beyond: BeyondReach { dragged, from },
            variables,
            aims,
        })
    }

    pub fn finish(self) -> SolveMemo {
        self.next
    }

    fn key_of(&self, component: &Component) -> Option<&Key> {
        let index = component
            .equations
            .first()
            .and_then(|first| self.part_from_first_equation.get(*first))
            .copied()
            .flatten()?;
        let part = self.parts.get(index)?;
        let same = part.equations == component.equations && part.variables == component.variables;

        if !same {
            return None;
        }
        self.keys.get(index)?.as_ref()
    }

    fn remember(&mut self, key: Key, outcome: Outcome) {
        let settled = key.settled(&outcome);

        if settled != key {
            self.next.outcomes.insert(settled, outcome.clone());
        }

        self.next.outcomes.insert(key, outcome);
    }
}

fn solved_values(component: &Component, values: &[f64]) -> Vec<f64> {
    component
        .variables
        .iter()
        .map(|variable| value(values, *variable))
        .collect()
}

impl Outcome {
    fn analysed(component: &Component, values: &[f64], analysis: ComponentAnalysis) -> Self {
        Self {
            analysed: true,
            solved: solved_values(component, values),
            rank: analysis.rank,
            fixed_columns: analysis
                .fixed
                .iter()
                .filter_map(|variable| component.variables.binary_search(variable).ok())
                .collect(),
            contributions: analysis.contributions,
        }
    }

    fn holds(&self, component: &Component, values: &[f64]) -> bool {
        component.variables.len() == self.solved.len()
            && component
                .variables
                .iter()
                .zip(&self.solved)
                .all(|(variable, solved)| value(values, *variable).to_bits() == solved.to_bits())
    }

    fn restore(&self, component: &Component) -> ComponentAnalysis {
        ComponentAnalysis {
            rank: self.rank,
            fixed: self
                .fixed_columns
                .iter()
                .filter_map(|column| component.variables.get(*column).copied())
                .collect(),
            contributions: self.contributions.clone(),
        }
    }
}

struct Names {
    variables: Vec<Option<Variable>>,
    first_owner: Vec<usize>,
    owners: Vec<EntityId>,
}

impl Names {
    fn of(system: &System) -> Self {
        let mut variables = vec![None; system.values.len()];

        let mut name = |index: usize, variable: Variable| {
            if let Some(slot) = variables.get_mut(index) {
                *slot = Some(variable);
            }
        };

        for (entity, x) in &system.points {
            name(*x, Variable::X(*entity));
            name(x + 1, Variable::Y(*entity));
        }

        for (entity, radius) in &system.radii {
            name(*radius, Variable::Radius(*entity));
        }

        for (spline, hidden) in &system.hidden {
            for (ordinal, x) in hidden.iter().enumerate() {
                name(*x, Variable::Control(*spline, 2 * ordinal));
                name(x + 1, Variable::Control(*spline, 2 * ordinal + 1));
            }
        }

        for (constraint, hidden) in &system.targets {
            for (ordinal, x) in hidden.iter().enumerate() {
                name(*x, Variable::Target(*constraint, 2 * ordinal));
                name(x + 1, Variable::Target(*constraint, 2 * ordinal + 1));
            }
        }

        for (constraint, parameters) in &system.parameters {
            for (ordinal, parameter) in parameters.iter().enumerate() {
                name(*parameter, Variable::Parameter(*constraint, ordinal));
            }
        }

        let mut counts = vec![0; system.values.len()];

        for variable in system.entity_variables.values().flatten() {
            if let Some(count) = counts.get_mut(*variable) {
                *count += 1;
            }
        }

        let first_owner: Vec<usize> = std::iter::once(0)
            .chain(counts.iter().scan(0, |total, count| {
                *total += count;
                Some(*total)
            }))
            .collect();
        let mut owners = vec![EntityId::ORIGIN; first_owner.last().copied().unwrap_or(0)];
        let mut filled = first_owner.clone();

        for (entity, variables) in &system.entity_variables {
            for variable in variables {
                let Some(next) = filled.get_mut(*variable) else {
                    continue;
                };

                if let Some(slot) = owners.get_mut(*next) {
                    *slot = *entity;
                }

                *next += 1;
            }
        }
        Self {
            variables,
            first_owner,
            owners,
        }
    }

    fn owners_of(&self, variable: usize) -> &[EntityId] {
        let first = self.first_owner.get(variable).copied().unwrap_or(0);
        let end = self.first_owner.get(variable + 1).copied().unwrap_or(first);
        self.owners.get(first..end).unwrap_or_default()
    }
}

impl Key {
    fn settled(&self, outcome: &Outcome) -> Self {
        Self {
            start: self
                .start
                .iter()
                .zip(&outcome.solved)
                .map(|((variable, _), solved)| (*variable, solved.to_bits()))
                .collect(),
            ..self.clone()
        }
    }

    fn of(
        system: &System,
        start: &[f64],
        scale: f64,
        dimensions: &DimensionValues,
        component: &Component,
        names: &Names,
    ) -> Option<Self> {
        let mut entities: Vec<EntityId> = component
            .variables
            .iter()
            .flat_map(|variable| names.owners_of(*variable))
            .copied()
            .collect();

        entities.sort_unstable();
        entities.dedup();

        let mut constraints: Vec<ConstraintId> = component
            .equations
            .iter()
            .filter_map(|index| system.equations.get(*index)?.owner)
            .collect();

        constraints.sort_unstable();
        constraints.dedup();

        let start = component
            .variables
            .iter()
            .map(|index| {
                let name = names.variables.get(*index).copied().flatten()?;
                Some((name, value(start, *index).to_bits()))
            })
            .collect::<Option<Vec<_>>>()?;
        let weights = entities
            .iter()
            .filter_map(|entity| {
                let weights = system.splines.get(entity)?.weights.as_ref()?;
                Some((
                    *entity,
                    weights.iter().map(|weight| weight.to_bits()).collect(),
                ))
            })
            .collect();
        let meshes = system
            .meshes
            .iter()
            .filter(|mesh| {
                entities.contains(&mesh.partner_centre) || entities.contains(&mesh.driver_centre)
            })
            .map(|mesh| {
                (
                    mesh.driver_centre,
                    mesh.partner_centre,
                    mesh.distance.to_bits(),
                    mesh.direction.to_bits(),
                )
            })
            .collect();
        Some(Self {
            scale: scale.to_bits(),
            weights,
            meshes,
            entities,
            constraints: constraints
                .into_iter()
                .map(|constraint| {
                    let dimension = dimensions.dimension(constraint).map(f64::to_bits);
                    (constraint, dimension)
                })
                .collect(),
            start,
        })
    }
}
