use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
};

use crate::{
    entity::Entity,
    id::{ConstraintId, EntityId},
    sketch::{Sketch, SketchError},
    solve::{
        equation::value,
        numeric::{Cancelled, Component, Descent, FROZEN, Failure, Solver, components},
        system::System,
        witness::{Factored, Strained},
    },
};

pub(super) const DIAGNOSIS_WORK: usize = 500_000;
pub(super) const DIAGNOSIS_STEPS: usize = 400;
const SOLVES_PER_STEP: usize = 32;
const MID_RANGE: f64 = 0.5;
const DIAGNOSED_PARTS: usize = 8;

#[derive(Debug)]
pub(super) struct Found {
    variables: Vec<usize>,
    values: Vec<f64>,
}

impl Found {
    pub fn apply(&self, values: &mut [f64]) {
        overlay(values, &self.variables, &self.values);
    }
}

enum Diagnosed {
    Report(SketchError),
    Solved(Found),
}

pub(super) fn diagnose_failure(
    sketch: &Sketch,
    solver: &Solver<'_>,
    failed: &[Failure],
    (work, steps): (usize, usize),
) -> Result<Vec<Found>, SketchError> {
    let collapsed = failed.iter().find_map(|failure| {
        solver
            .collapsed(&solver.part(&failure.component), &solver.system.values)
            .next()
    });

    if let Some(entity) = collapsed {
        return Err(SketchError::NoLength {
            entity,
            label: sketch.entity_label(entity),
        });
    }

    let mut parts: Vec<(&Failure, Vec<ConstraintId>)> = failed
        .iter()
        .map(|failure| {
            let suspects = owners_newest_first(solver.system, &failure.component.equations);
            (failure, suspects)
        })
        .collect();

    parts.sort_by_key(|(_, suspects)| std::cmp::Reverse(suspects.first().copied()));

    let mut reports = Vec::new();
    let mut found = Vec::new();

    for (index, (failure, suspects)) in parts.iter().enumerate() {
        let diagnosed = if index < DIAGNOSED_PARTS {
            diagnose_part(sketch, solver, failure, suspects, (work, steps))?
        } else {
            Diagnosed::Report(unsolvable(sketch, solver, failure, suspects))
        };
        match diagnosed {
            Diagnosed::Report(report) => reports.push(report),
            Diagnosed::Solved(solution) => found.push(solution),
        }
    }
    match reports.len() {
        0 => Ok(found),
        1 => Err(reports.swap_remove(0)),
        _ => Err(SketchError::Several(reports)),
    }
}

#[cfg(test)]
pub(super) struct Trimmed {
    pub kept: Vec<ConstraintId>,
    pub witnesses: Vec<Vec<f64>>,
    pub work: usize,
}

#[cfg(test)]
pub(super) fn trimmed(
    solver: &Solver<'_>,
    failure: &Failure,
    newest_first: Vec<ConstraintId>,
) -> Option<Trimmed> {
    let mut diagnosis = Diagnosis::new(solver, failure, DIAGNOSIS_WORK);

    let (kept, witnesses) = diagnosis.without_bystanders(newest_first).ok()?;
    Some(Trimmed {
        kept,
        witnesses,
        work: DIAGNOSIS_WORK - diagnosis.work_left.get(),
    })
}

pub(super) fn work_for(equations: usize, (work, steps): (usize, usize)) -> usize {
    work.max(equations.saturating_mul(steps))
}

fn diagnose_part(
    sketch: &Sketch,
    solver: &Solver<'_>,
    failure: &Failure,
    suspects: &[ConstraintId],
    (work, steps): (usize, usize),
) -> Result<Diagnosed, SketchError> {
    let work = work_for(failure.component.equations.len(), (work, steps));
    let mut diagnosis = Diagnosis::new(solver, failure, work);

    let support = diagnosis.irreducible_where_it_settled(failure);
    let found = match diagnosis.minimal_conflict(suspects, support) {
        Ok(Some(constraints)) => {
            return Ok(Diagnosed::Report(SketchError::Conflict { constraints }));
        }

        Ok(None) | Err(Stop::Exhausted) => diagnosis.whole_part_solved(&failure.component),
        Err(Stop::Cancelled) => Err(Stop::Cancelled),
    };
    match found {
        Ok(Some(found)) => Ok(Diagnosed::Solved(found)),
        Ok(None) | Err(Stop::Exhausted) => Ok(Diagnosed::Report(unsolvable(
            sketch, solver, failure, suspects,
        ))),
        Err(Stop::Cancelled) => Err(SketchError::Cancelled),
    }
}

fn unsolvable(
    sketch: &Sketch,
    solver: &Solver<'_>,
    failure: &Failure,
    suspects: &[ConstraintId],
) -> SketchError {
    SketchError::Unsolvable {
        entities: named_entities(sketch, solver.system, &failure.component),
        newest: suspects.first().copied(),
    }
}

pub(super) fn owners_newest_first(system: &System, equations: &[usize]) -> Vec<ConstraintId> {
    equations
        .iter()
        .filter_map(|index| system.equations.get(*index)?.owner)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .rev()
        .collect()
}

fn named_entities(sketch: &Sketch, system: &System, component: &Component) -> Vec<EntityId> {
    let moving: BTreeSet<usize> = component.variables.iter().copied().collect();
    let involved: Vec<(EntityId, &Entity)> = system
        .entity_variables
        .iter()
        .filter(|(_, variables)| variables.iter().any(|variable| moving.contains(variable)))
        .filter_map(|(entity, _)| Some((*entity, sketch.entity(*entity)?)))
        .collect();
    let points_of_curves: BTreeSet<EntityId> = involved
        .iter()
        .flat_map(|(_, entity)| entity.points())
        .collect();
    involved
        .into_iter()
        .filter(|(id, _)| !points_of_curves.contains(id))
        .map(|(id, _)| id)
        .collect()
}

fn solve_cost(factored: &Factored) -> usize {
    factored.component.equations.len().div_ceil(SOLVES_PER_STEP)
}

fn gather(values: &[f64], variables: &[usize]) -> Vec<f64> {
    variables
        .iter()
        .map(|variable| value(values, *variable))
        .collect()
}

fn overlay(values: &mut [f64], variables: &[usize], taken: &[f64]) {
    for (variable, taken) in variables.iter().zip(taken) {
        if let Some(slot) = values.get_mut(*variable) {
            *slot = *taken;
        }
    }
}

#[derive(Clone, Copy)]
enum Start {
    Closest,
    Drawn,
}

enum Stop {
    Cancelled,
    Exhausted,
}

enum Verdict {
    Contradiction,
    Holds,
    Undecided,
}

enum Settling {
    Short(f64),
    Solved,
    Unsure(f64),
}

impl From<Cancelled> for Stop {
    fn from(_: Cancelled) -> Self {
        Self::Cancelled
    }
}

struct Probe {
    holds: bool,
    variables: Vec<usize>,
    end: Vec<f64>,
    cost: f64,
    conclusive: bool,
    from_drawn: bool,
}

struct Diagnosis<'a> {
    solver: &'a Solver<'a>,
    scope: Vec<usize>,
    variables: Vec<usize>,
    probes: BTreeMap<Vec<usize>, Probe>,
    solved: Vec<f64>,
    settled: Vec<f64>,
    work_left: Cell<usize>,
}

impl<'a> Diagnosis<'a> {
    fn new(solver: &'a Solver<'a>, failure: &Failure, work: usize) -> Self {
        let drawn = &solver.system.values;
        let component = &failure.component;
        let mut settled = drawn.clone();

        if !failure.settled.pressed {
            overlay(&mut settled, &component.variables, &failure.settled.end);
        }

        let probe = Probe {
            holds: false,
            variables: component.variables.clone(),
            end: failure.settled.end.clone(),
            cost: failure.settled.cost,
            conclusive: failure.settled.conclusive,
            from_drawn: false,
        };
        Self {
            solver,
            scope: component.equations.clone(),
            variables: component.variables.clone(),
            probes: BTreeMap::from([(component.equations.clone(), probe)]),
            solved: drawn.clone(),
            settled,
            work_left: Cell::new(work),
        }
    }

    fn whole_part_solved(&mut self, component: &Component) -> Result<Option<Found>, Stop> {
        let known = self
            .probes
            .get(&component.equations)
            .filter(|probe| probe.holds);

        if let Some(probe) = known {
            return Ok(Some(Found {
                variables: probe.variables.clone(),
                values: probe.end.clone(),
            }));
        }

        let (mut values, _) = self.start_for(component);
        Ok(match self.budgeted(component, &mut values)? {
            Descent::Solved => Some(Found {
                variables: component.variables.clone(),
                values: gather(&values, &component.variables),
            }),
            Descent::Failed(_) => None,
        })
    }

    fn irreducible_where_it_settled(&self, failure: &Failure) -> Vec<ConstraintId> {
        if failure.settled.pressed {
            return Vec::new();
        }

        let irreducible = self.solver.irreducible(&failure.component, &self.settled);
        owners_newest_first(self.solver.system, &irreducible)
    }

    fn minimal_conflict(
        &mut self,
        suspects: &[ConstraintId],
        support: Vec<ConstraintId>,
    ) -> Result<Option<Vec<ConstraintId>>, Stop> {
        if suspects.is_empty() || !self.solves_with(&[])? {
            return Ok(None);
        }

        let mut support = (!support.is_empty()).then_some(support);
        loop {
            let found = match support.take() {
                Some(support) if !self.solves_from(&support, Start::Drawn)? => support,

                Some(_) | None => {
                    let found = self.conflict(&[], false, suspects)?;

                    if found.is_empty() || self.solves_with(&found)? {
                        return Ok(None);
                    }
                    found
                }
            };
            let (mut conflict, witnesses) = self.without_bystanders(found)?;
            match self.verdict(&conflict, &witnesses)? {
                Verdict::Contradiction => {
                    conflict.sort_unstable();
                    return Ok(Some(conflict));
                }

                Verdict::Holds => {}
                Verdict::Undecided => return Ok(None),
            }
        }
    }

    fn conflict(
        &mut self,
        kept: &[ConstraintId],
        just_added: bool,
        candidates: &[ConstraintId],
    ) -> Result<Vec<ConstraintId>, Stop> {
        if just_added && !self.solves_with(kept)? {
            return Ok(Vec::new());
        }

        if candidates.len() <= 1 {
            return Ok(candidates.to_vec());
        }

        let (first, second) = candidates.split_at(candidates.len() / 2);
        let with_first: Vec<ConstraintId> = kept.iter().chain(first).copied().collect();

        let from_second = self.conflict(&with_first, !first.is_empty(), second)?;
        let with_found: Vec<ConstraintId> = kept.iter().chain(&from_second).copied().collect();

        let from_first = self.conflict(&with_found, !from_second.is_empty(), first)?;
        Ok(from_first.into_iter().chain(from_second).collect())
    }

    fn without_bystanders(
        &mut self,
        mut conflict: Vec<ConstraintId>,
    ) -> Result<(Vec<ConstraintId>, Vec<Vec<f64>>), Stop> {
        let oldest_first: Vec<ConstraintId> = conflict.iter().rev().copied().collect();
        let mut witnesses = Vec::new();
        let mut factored = self.factored(&conflict)?;
        let mut strained: Option<Strained> = None;

        for constraint in oldest_first {
            if let Some(next) = self.transferred(&mut factored, strained.as_ref(), constraint)? {
                witnesses.push(gather(&next.values, &self.variables));
                strained = Some(next);
                continue;
            }

            let rest: Vec<ConstraintId> = conflict
                .iter()
                .copied()
                .filter(|kept| *kept != constraint)
                .collect();
            let stepped = match &factored {
                Some(factored) => self.stepped_without(factored, constraint, &rest)?,
                None => None,
            };

            let witness = match stepped {
                Some(witness) => Some(witness),
                None if self.solves_with(&rest)? => Some(self.solution_of(&rest)),
                None => None,
            };
            match witness {
                Some(witness) => {
                    witnesses.push(gather(&witness, &self.variables));

                    let base = factored
                        .as_ref()
                        .and_then(|factored| factored.strained(self.solver, witness, constraint));

                    strained = base.or(strained);
                }

                None => {
                    conflict = rest;
                    factored = self.factored(&conflict)?;
                }
            }
        }
        Ok((conflict, witnesses))
    }

    fn transferred(
        &mut self,
        factored: &mut Option<Factored>,
        from: Option<&Strained>,
        constraint: ConstraintId,
    ) -> Result<Option<Strained>, Stop> {
        let (Some(factored), Some(from)) = (factored.as_mut(), from) else {
            return Ok(None);
        };
        let solve_cost = solve_cost(factored);

        let transferred =
            factored.transferred(self.solver, from, constraint, solve_cost, &mut |units| {
                self.charge(units)
            })?;

        if let Some(next) = &transferred {
            let variables = &factored.component.variables;

            overlay(
                &mut self.solved,
                variables,
                &gather(&next.values, variables),
            );
        }
        Ok(transferred)
    }

    fn factored(&self, conflict: &[ConstraintId]) -> Result<Option<Factored>, Stop> {
        let failing = self.parts_with(conflict).into_iter().find_map(|part| {
            let probe = self.probes.get(&part.equations)?;
            (!probe.holds).then_some((part, probe))
        });
        let Some((part, probe)) = failing else {
            return Ok(None);
        };

        self.charge(part.equations.len())?;

        let mut values = self.solver.system.values.clone();

        overlay(&mut values, &probe.variables, &probe.end);
        Ok(Some(Factored::at(self.solver, &part, &values)))
    }

    fn stepped_without(
        &mut self,
        factored: &Factored,
        constraint: ConstraintId,
        rest: &[ConstraintId],
    ) -> Result<Option<Vec<f64>>, Stop> {
        if !factored.reaches(constraint) {
            return Ok(None);
        }

        let solve_cost = solve_cost(factored);
        let Some(values) =
            factored.without(self.solver, constraint, &mut || self.charge(solve_cost))?
        else {
            return Ok(None);
        };
        let parts = self.parts_with(rest);
        let (stepped, elsewhere): (Vec<Component>, Vec<Component>) =
            parts.into_iter().partition(|part| factored.contains(part));

        let confirmed = stepped
            .iter()
            .all(|part| self.solver.holds(part, &values) && self.within_range(part, &values));
        let mut witness = self.solver.system.values.clone();

        for part in &elsewhere {
            match self.probes.get(&part.equations) {
                Some(probe) if probe.holds => overlay(&mut witness, &probe.variables, &probe.end),
                _ => return Ok(None),
            }
        }

        if !confirmed {
            return Ok(None);
        }

        for part in stepped {
            let end = gather(&values, &part.variables);

            overlay(&mut self.solved, &part.variables, &end);
            overlay(&mut witness, &part.variables, &end);
            self.probes.insert(
                part.equations,
                Probe {
                    holds: true,
                    variables: part.variables,
                    end,
                    cost: 0.0,
                    conclusive: false,
                    from_drawn: false,
                },
            );
        }
        Ok(Some(witness))
    }

    fn within_range(&self, part: &Component, values: &[f64]) -> bool {
        part.variables
            .iter()
            .filter(|variable| self.solver.system.parameter_variables.contains(variable))
            .all(|variable| (0.0..=1.0).contains(&value(values, *variable)))
    }

    fn charge(&self, units: usize) -> Result<(), Stop> {
        if (self.solver.cancelled)() {
            return Err(Stop::Cancelled);
        }

        let left = self
            .work_left
            .get()
            .checked_sub(units)
            .ok_or(Stop::Exhausted)?;

        self.work_left.set(left);
        Ok(())
    }

    fn verdict(
        &mut self,
        conflict: &[ConstraintId],
        witnesses: &[Vec<f64>],
    ) -> Result<Verdict, Stop> {
        let failing = self.parts_with(conflict).into_iter().find_map(|part| {
            let probe = self.probes.get(&part.equations)?;
            (!probe.holds).then_some((probe.conclusive, probe.cost, probe.from_drawn, part))
        });
        let Some((true, mut lowest, from_drawn, part)) = failing else {
            return Ok(Verdict::Undecided);
        };
        let drawn = self.solver.system.values.clone();

        let fresh_starts = [
            (!from_drawn).then(|| drawn.clone()),
            self.mid_range_start(&part, &drawn)?,
        ];

        for start in fresh_starts.into_iter().flatten() {
            match self.settle(&part, start)? {
                Settling::Short(cost) => lowest = lowest.min(cost),
                Settling::Solved => return Ok(Verdict::Holds),
                Settling::Unsure(_) => return Ok(Verdict::Undecided),
            }
        }

        let mut start = drawn;

        let mut ranked: Vec<(f64, &Vec<f64>)> = witnesses
            .iter()
            .map(|witness| {
                overlay(&mut start, &self.variables, witness);
                (self.solver.cost(&part, &start), witness)
            })
            .collect();

        ranked.sort_by(|a, b| a.0.total_cmp(&b.0));

        for (rank, (cost, witness)) in ranked.into_iter().enumerate() {
            if rank > 0 && cost >= lowest {
                break;
            }

            overlay(&mut start, &self.variables, witness);
            match self.settle(&part, start.clone())? {
                Settling::Short(cost) => lowest = lowest.min(cost),
                Settling::Unsure(cost) if cost >= lowest => {}
                Settling::Solved => return Ok(Verdict::Holds),
                Settling::Unsure(_) => return Ok(Verdict::Undecided),
            }
        }
        Ok(Verdict::Contradiction)
    }

    fn mid_range_start(&self, part: &Component, drawn: &[f64]) -> Result<Option<Vec<f64>>, Stop> {
        let parameters: BTreeSet<usize> = part
            .variables
            .iter()
            .copied()
            .filter(|variable| self.solver.system.parameter_variables.contains(variable))
            .collect();

        if parameters.is_empty() {
            return Ok(None);
        }

        let mut start = drawn.to_vec();

        for parameter in &parameters {
            if let Some(slot) = start.get_mut(*parameter) {
                *slot = MID_RANGE;
            }
        }

        if let Descent::Failed(settled) = self.budgeted_by(part, &mut start, &parameters, FROZEN)? {
            overlay(&mut start, &part.variables, &settled.end);
        }
        Ok(Some(start))
    }

    fn settle(&mut self, part: &Component, mut start: Vec<f64>) -> Result<Settling, Stop> {
        Ok(match self.budgeted(part, &mut start)? {
            Descent::Failed(settled) if settled.conclusive => Settling::Short(settled.cost),
            Descent::Failed(settled) => Settling::Unsure(settled.cost),

            Descent::Solved => {
                let end = gather(&start, &part.variables);

                overlay(&mut self.solved, &part.variables, &end);
                self.probes.insert(
                    part.equations.clone(),
                    Probe {
                        holds: true,
                        variables: part.variables.clone(),
                        end,
                        cost: 0.0,
                        conclusive: false,
                        from_drawn: false,
                    },
                );
                Settling::Solved
            }
        })
    }

    fn solution_of(&self, constraints: &[ConstraintId]) -> Vec<f64> {
        let mut values = self.solver.system.values.clone();

        for part in self.parts_with(constraints) {
            if let Some(probe) = self.probes.get(&part.equations) {
                overlay(&mut values, &probe.variables, &probe.end);
            }
        }
        values
    }

    fn parts_with(&self, constraints: &[ConstraintId]) -> Vec<Component> {
        let kept: BTreeSet<ConstraintId> = constraints.iter().copied().collect();
        let system = self.solver.system;

        let active: Vec<usize> = self
            .scope
            .iter()
            .copied()
            .filter(|index| {
                system.equations.get(*index).is_some_and(|equation| {
                    equation.owner.is_none_or(|owner| kept.contains(&owner))
                })
            })
            .collect();
        components(system, &active, &system.values)
    }

    fn solves_with(&mut self, constraints: &[ConstraintId]) -> Result<bool, Stop> {
        self.solves_from(constraints, Start::Closest)
    }

    fn solves_from(&mut self, constraints: &[ConstraintId], start: Start) -> Result<bool, Stop> {
        let parts = self.parts_with(constraints);
        let known_to_fail = parts.iter().any(|part| {
            self.probes
                .get(&part.equations)
                .is_some_and(|probe| !probe.holds)
        });

        if known_to_fail {
            return Ok(false);
        }

        for part in parts {
            if self.probes.contains_key(&part.equations) {
                continue;
            }

            let probe = self.probe(&part, start)?;
            let holds = probe.holds;

            self.probes.insert(part.equations, probe);

            if !holds {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn probe(&mut self, part: &Component, start: Start) -> Result<Probe, Stop> {
        let (mut values, from_drawn) = match start {
            Start::Closest => self.start_for(part),
            Start::Drawn => (self.solver.system.values.clone(), true),
        };
        let variables = part.variables.clone();
        Ok(match self.budgeted(part, &mut values)? {
            Descent::Solved => {
                let end = gather(&values, &variables);

                overlay(&mut self.solved, &variables, &end);
                Probe {
                    holds: true,
                    variables,
                    end,
                    cost: 0.0,
                    conclusive: false,
                    from_drawn,
                }
            }

            Descent::Failed(settled) => {
                if !settled.pressed {
                    overlay(&mut self.settled, &variables, &settled.end);
                }
                Probe {
                    holds: false,
                    variables,
                    end: settled.end,
                    cost: settled.cost,
                    conclusive: settled.conclusive,
                    from_drawn,
                }
            }
        })
    }

    fn start_for(&self, part: &Component) -> (Vec<f64>, bool) {
        let drawn = &self.solver.system.values;
        let closest = [&self.solved, &self.settled, drawn]
            .into_iter()
            .map(|candidate| (self.solver.cost(part, candidate), candidate))
            .fold(
                None,
                |best: Option<(f64, &Vec<f64>)>, (cost, candidate)| match best {
                    Some((lowest, _)) if lowest <= cost => best,
                    _ => Some((cost, candidate)),
                },
            )
            .map_or(drawn, |(_, candidate)| candidate);

        let from_drawn = part.variables.iter().all(|variable| {
            value(closest, *variable).to_bits() == value(drawn, *variable).to_bits()
        });
        (closest.clone(), from_drawn)
    }

    fn budgeted(&self, part: &Component, values: &mut [f64]) -> Result<Descent, Stop> {
        self.budgeted_by(part, values, self.solver.stiff, self.solver.stiffness)
    }

    fn budgeted_by(
        &self,
        part: &Component,
        values: &mut [f64],
        stiff: &BTreeSet<usize>,
        stiffness: f64,
    ) -> Result<Descent, Stop> {
        let step_cost = part.equations.len();
        let exhausted = Cell::new(false);

        let stop = || {
            if (self.solver.cancelled)() {
                return true;
            }
            match self.work_left.get().checked_sub(step_cost) {
                Some(left) => {
                    self.work_left.set(left);
                    false
                }

                None => {
                    exhausted.set(true);
                    true
                }
            }
        };
        let probe = Solver {
            cancelled: &stop,
            stiff,
            stiffness,
            ..*self.solver
        };
        match probe.descend(part, values) {
            Ok(descent) => Ok(descent),
            Err(Cancelled) if exhausted.get() => Err(Stop::Exhausted),
            Err(Cancelled) => Err(Stop::Cancelled),
        }
    }
}
