use std::collections::{BTreeMap, BTreeSet};

use crate::{
    id::ConstraintId,
    solve::{
        equation::Gradient,
        numeric::{self, Cancelled},
        tally,
    },
};

const STEP_TOLERANCE: f64 = 1e-12;
const EXTRA_ITERATIONS: usize = 100;
const ITERATIONS_PER_VARIABLE: usize = 4;
const NEGLIGIBLE: f64 = 1e-15;
const NEIGHBOURHOOD_HOPS: usize = 2;
const CLIQUE_LIMIT: usize = 32;
const GRAM_ITERATIONS: usize = 16;
pub(crate) const GRAM_SHIFTS: [f64; 4] = [1e-12, 1e-10, 1e-8, 1e-6];
const STEP_SHIFTS: [f64; 5] = [0.0, 1e-12, 1e-10, 1e-8, 1e-6];
const GRAM_LEAST_PIVOT: f64 = 1e-14;

pub(crate) type Row = Vec<(usize, f64)>;

pub(crate) fn row(gradient: &Gradient, variables: &[usize]) -> Row {
    let mut merged: BTreeMap<usize, f64> = BTreeMap::new();

    for (variable, partial) in gradient {
        if let Ok(column) = variables.binary_search(variable) {
            *merged.entry(column).or_default() += partial;
        }
    }
    merged
        .into_iter()
        .filter(|(_, value)| *value != 0.0)
        .collect()
}

pub(crate) fn norm(row: &Row) -> f64 {
    row.iter()
        .map(|(_, value)| value * value)
        .sum::<f64>()
        .sqrt()
}

pub(crate) fn normalized(row: Row) -> Row {
    let length = norm(&row);
    if length > 0.0 && length.is_finite() {
        row.into_iter()
            .map(|(column, value)| (column, value / length))
            .collect()
    } else {
        Vec::new()
    }
}

fn squared(vector: &[f64]) -> f64 {
    vector.iter().map(|value| value * value).sum()
}

pub(crate) fn minimal_norm_step(rows: &[Row], residuals: &[f64], width: usize) -> Option<Vec<f64>> {
    if rows.is_empty() || width == 0 {
        return None;
    }

    let mut scaled = Vec::with_capacity(rows.len());
    let mut target = Vec::with_capacity(rows.len());
    let mut held_residuals_finite = true;

    for (row, residual) in rows.iter().zip(residuals) {
        let length = norm(row);

        if length == 0.0 {
            held_residuals_finite &= residual.is_finite();
            continue;
        }

        scaled.push(
            row.iter()
                .map(|(column, value)| (*column, value / length))
                .collect::<Row>(),
        );
        target.push(-residual / length);
    }

    let finite = scaled
        .iter()
        .flatten()
        .map(|(_, value)| value)
        .chain(&target)
        .all(|value| value.is_finite());

    if !finite || !held_residuals_finite {
        return None;
    }

    let nonzeros: usize = scaled.iter().map(Vec::len).sum();
    let iteration = 2 * nonzeros + width;
    let most = GRAM_ITERATIONS.saturating_mul(iteration);

    let step = match Gram::factor(&scaled, width, &STEP_SHIFTS, most) {
        Ok(gram) => {
            let multipliers = gram.solve(&target);

            tally::add(nonzeros);
            transposed_times(&scaled, &multipliers, width)
        }

        Err(Unfactored { .. }) => conjugate_gradients(&scaled, target, width, iteration),
    };
    step.iter().all(|value| value.is_finite()).then_some(step)
}

pub(crate) fn times(rows: &[Row], vector: &[f64]) -> Vec<f64> {
    rows.iter()
        .map(|row| {
            row.iter()
                .map(|(column, value)| value * vector.get(*column).copied().unwrap_or(0.0))
                .sum()
        })
        .collect()
}

pub(crate) fn transposed_times(rows: &[Row], vector: &[f64], width: usize) -> Vec<f64> {
    let mut result = vec![0.0; width];

    for (row, factor) in rows.iter().zip(vector) {
        for (column, value) in row {
            if let Some(slot) = result.get_mut(*column) {
                *slot += value * factor;
            }
        }
    }
    result
}

fn conjugate_gradients(
    scaled: &[Row],
    target: Vec<f64>,
    width: usize,
    iteration: usize,
) -> Vec<f64> {
    let mut step = vec![0.0; width];
    let mut remaining = target;

    let mut gradient = transposed_times(scaled, &remaining, width);

    let mut direction = gradient.clone();
    let mut gamma = squared(&gradient);

    let stop = STEP_TOLERANCE * gamma.sqrt();
    let limit = width
        .saturating_mul(ITERATIONS_PER_VARIABLE)
        .saturating_add(EXTRA_ITERATIONS);

    for _ in 0..limit {
        if gamma.sqrt() <= stop || gamma == 0.0 {
            break;
        }

        tally::add(iteration);

        let image = times(scaled, &direction);
        let curvature = squared(&image);

        if curvature <= 0.0 || !curvature.is_finite() {
            break;
        }

        let alpha = gamma / curvature;

        step.iter_mut()
            .zip(&direction)
            .for_each(|(value, delta)| *value += alpha * delta);
        remaining
            .iter_mut()
            .zip(&image)
            .for_each(|(value, delta)| *value -= alpha * delta);
        gradient = transposed_times(scaled, &remaining, width);

        let next = squared(&gradient);
        let beta = next / gamma;

        direction
            .iter_mut()
            .zip(&gradient)
            .for_each(|(value, fresh)| *value = fresh + beta * *value);
        gamma = next;
    }
    step
}

#[derive(Clone, Debug)]
pub(crate) struct Gram {
    factored: Cholesky,
    work: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Unfactored {
    pub work: usize,
}

impl Gram {
    pub fn factor(
        rows: &[Row],
        width: usize,
        shifts: &[f64],
        most: usize,
    ) -> Result<Self, Unfactored> {
        let mut by_column: Vec<Row> = vec![Vec::new(); width];

        for (index, row) in rows.iter().enumerate() {
            for (column, entry) in row {
                if let Some(slot) = by_column.get_mut(*column) {
                    slot.push((index, *entry));
                }
            }
        }

        let built: usize = by_column
            .iter()
            .map(|column| column.len() * column.len())
            .sum();
        let widest = by_column.iter().map(Vec::len).max().unwrap_or(0);
        let clique = widest.saturating_pow(3) / 3;

        if built.max(clique) > most {
            return Err(Unfactored { work: 0 });
        }

        let mut gram: Vec<BTreeMap<usize, f64>> = vec![BTreeMap::new(); rows.len()];
        let mut trace = 0.0;

        for column in &by_column {
            for (index, entry) in column {
                trace += entry * entry;

                let Some(slot) = gram.get_mut(*index) else {
                    continue;
                };

                for (other, other_entry) in column {
                    *slot.entry(*other).or_default() += entry * other_entry;
                }
            }
        }

        tally::add(built);

        let gram: Vec<Row> = gram
            .into_iter()
            .map(|entries| entries.into_iter().collect())
            .collect();
        let typical = trace / rows.len().max(1) as f64;
        let typical = if typical > 0.0 { typical } else { 1.0 };
        let mut work = built;

        for shift in shifts {
            let left = most.saturating_sub(work);
            let least_pivot = GRAM_LEAST_PIVOT * typical;
            match Cholesky::factor_within(&gram, shift * typical, least_pivot, &by_column, left) {
                Ok(factored) => {
                    work += factored.work();
                    return Ok(Self { factored, work });
                }

                Err(Refused::NotDefinite { work: refused }) => work += refused,

                Err(Refused::Costly { work: refused }) => {
                    return Err(Unfactored {
                        work: work + refused,
                    });
                }
            }
        }
        Err(Unfactored { work })
    }

    pub fn work(&self) -> usize {
        self.work
    }

    pub fn entries(&self) -> usize {
        self.factored.entries()
    }

    pub fn solve(&self, load: &[f64]) -> Vec<f64> {
        self.factored.solve(load)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Triangular {
    columns: Vec<usize>,
    positions: Vec<usize>,
    rows: Vec<Option<Row>>,
    rank: usize,
}

impl Triangular {
    pub fn ordered_for<'a>(width: usize, rows: impl IntoIterator<Item = &'a Row>) -> Self {
        let (columns, _) = fill_reducing_order(width, rows);
        let mut positions = vec![0; width];

        for (position, column) in columns.iter().enumerate() {
            if let Some(slot) = positions.get_mut(*column) {
                *slot = position;
            }
        }
        Self {
            rows: vec![None; columns.len()],
            columns,
            positions,
            rank: 0,
        }
    }

    pub fn insert(&mut self, row: &Row, tolerance: f64) -> bool {
        let mut remainder: Row = row
            .iter()
            .filter_map(|(column, value)| Some((*self.positions.get(*column)?, *value)))
            .collect();

        remainder.sort_by_key(|(position, _)| *position);
        loop {
            let Some(&(position, value)) = remainder.first() else {
                return false;
            };
            let Some(slot) = self.rows.get_mut(position) else {
                return false;
            };
            match slot {
                Some(pivot_row) => remainder = rotate(pivot_row, &remainder),

                None if value.abs() > tolerance => {
                    *slot = Some(remainder);
                    self.rank += 1;
                    return true;
                }

                None => {
                    remainder.remove(0);
                }
            }
        }
    }

    pub fn rank(&self) -> usize {
        self.rank
    }

    pub fn normal_solution(&self, gradient: &[f64]) -> Vec<f64> {
        let width = self.rows.len();
        let mut forward: Vec<f64> = self
            .columns
            .iter()
            .map(|column| gradient.get(*column).copied().unwrap_or(0.0))
            .collect();

        for position in 0..width {
            let Some(load) = forward.get(position).copied() else {
                continue;
            };
            let pivot = match self.rows.get(position) {
                Some(Some(row)) => row.first().map(|(_, diagonal)| (row, load / diagonal)),
                _ => None,
            };
            let entry = pivot.map_or(0.0, |(_, entry)| entry);

            if let Some(slot) = forward.get_mut(position) {
                *slot = entry;
            }

            let Some((row, entry)) = pivot.filter(|(_, entry)| *entry != 0.0) else {
                continue;
            };

            tally::add(row.len());

            for (later, value) in row.iter().skip(1) {
                if let Some(slot) = forward.get_mut(*later) {
                    *slot -= value * entry;
                }
            }
        }

        let mut solution = vec![0.0; width];

        for position in (0..width).rev() {
            let Some(Some(row)) = self.rows.get(position) else {
                continue;
            };
            let Some((_, diagonal)) = row.first() else {
                continue;
            };

            tally::add(row.len());

            let sum: f64 = row
                .iter()
                .skip(1)
                .map(|(later, entry)| entry * solution.get(*later).copied().unwrap_or(0.0))
                .sum();
            let load = forward.get(position).copied().unwrap_or(0.0);

            if let Some(slot) = solution.get_mut(position) {
                *slot = (load - sum) / diagonal;
            }
        }

        let mut by_column = vec![0.0; width];

        for (column, entry) in self.columns.iter().zip(solution) {
            if let Some(slot) = by_column.get_mut(*column) {
                *slot = entry;
            }
        }
        by_column
    }

    pub fn fixed_columns(
        &self,
        tolerance: f64,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<bool>, Cancelled> {
        let width = self.rows.len();
        let mut fixed = vec![true; width];
        let mut reaches_free = vec![false; width];

        for position in (0..width).rev() {
            let reaches = match self.rows.get(position) {
                Some(Some(row)) => row.iter().skip(1).any(|(later, _)| {
                    reaches_free.get(*later).copied().unwrap_or(false)
                        || matches!(self.rows.get(*later), Some(None))
                }),

                _ => {
                    if let Some(slot) = fixed.get_mut(position) {
                        *slot = false;
                    }
                    false
                }
            };

            if let Some(slot) = reaches_free.get_mut(position) {
                *slot = reaches;
            }
        }

        let free: Vec<usize> = (0..width)
            .filter(|position| matches!(self.rows.get(*position), Some(None)))
            .collect();
        let reaching: Vec<usize> = (0..width)
            .filter(|position| reaches_free.get(*position).copied().unwrap_or(false))
            .collect();

        tally::add(width);

        if free.len() <= reaching.len() {
            let largest = self.null_space_extent(&free, &reaches_free, cancelled)?;

            for position in &reaching {
                if let (Some(slot), Some(extent)) =
                    (fixed.get_mut(*position), largest.get(*position))
                {
                    *slot = *extent <= tolerance;
                }
            }
        } else {
            for position in &reaching {
                if cancelled() {
                    return Err(Cancelled);
                }

                if let Some(slot) = fixed.get_mut(*position) {
                    *slot = self.spans_unit(*position, tolerance);
                }
            }
        }

        let mut by_column = vec![false; width];

        for (column, is_fixed) in self.columns.iter().zip(fixed) {
            if let Some(slot) = by_column.get_mut(*column) {
                *slot = is_fixed;
            }
        }
        Ok(by_column)
    }

    fn null_space_extent(
        &self,
        free: &[usize],
        reaches_free: &[bool],
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<f64>, Cancelled> {
        let width = self.rows.len();
        let mut largest = vec![0.0_f64; width];
        let mut vector = vec![0.0; width];

        for &start in free {
            if cancelled() {
                return Err(Cancelled);
            }

            vector.iter_mut().for_each(|entry| *entry = 0.0);

            if let Some(slot) = vector.get_mut(start) {
                *slot = 1.0;
            }

            for position in (0..start).rev() {
                if !reaches_free.get(position).copied().unwrap_or(false) {
                    continue;
                }

                let Some(Some(row)) = self.rows.get(position) else {
                    continue;
                };
                let Some((_, diagonal)) = row.first() else {
                    continue;
                };

                tally::add(row.len());

                let sum: f64 = row
                    .iter()
                    .skip(1)
                    .map(|(later, entry)| entry * vector.get(*later).copied().unwrap_or(0.0))
                    .sum();
                let entry = -sum / diagonal;

                if let Some(slot) = vector.get_mut(position) {
                    *slot = entry;
                }

                if let Some(slot) = largest.get_mut(position) {
                    *slot = slot.max(entry.abs());
                }
            }
        }
        Ok(largest)
    }

    fn spans_unit(&self, position: usize, tolerance: f64) -> bool {
        let mut remainder = BTreeMap::from([(position, 1.0_f64)]);

        while let Some((current, value)) = remainder.pop_first() {
            if value.abs() <= NEGLIGIBLE {
                continue;
            }
            match self.rows.get(current) {
                Some(Some(row)) => {
                    let Some((_, diagonal)) = row.first() else {
                        continue;
                    };
                    let factor = value / diagonal;

                    tally::add(row.len());

                    for (later, entry) in row.iter().skip(1) {
                        *remainder.entry(*later).or_insert(0.0) -= factor * entry;
                    }
                }

                _ if value.abs() > tolerance => return false,
                _ => {}
            }
        }
        true
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Cholesky {
    columns: Vec<usize>,
    rows: Vec<Row>,
    work: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NotDefinite {
    pub work: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refused {
    NotDefinite { work: usize },
    Costly { work: usize },
}

impl Cholesky {
    pub fn factor<'a>(
        matrix: &[Row],
        shift: f64,
        least_pivot: f64,
        pattern: impl IntoIterator<Item = &'a Row>,
    ) -> Option<Self> {
        Self::factor_counting(matrix, shift, least_pivot, pattern).ok()
    }

    pub fn factor_counting<'a>(
        matrix: &[Row],
        shift: f64,
        least_pivot: f64,
        pattern: impl IntoIterator<Item = &'a Row>,
    ) -> Result<Self, NotDefinite> {
        Self::factor_within(matrix, shift, least_pivot, pattern, usize::MAX).map_err(|refused| {
            match refused {
                Refused::NotDefinite { work } | Refused::Costly { work } => NotDefinite { work },
            }
        })
    }

    pub fn factor_within<'a>(
        matrix: &[Row],
        shift: f64,
        least_pivot: f64,
        pattern: impl IntoIterator<Item = &'a Row>,
        most: usize,
    ) -> Result<Self, Refused> {
        let width = matrix.len();
        let (columns, ordering) = fill_reducing_order(width, pattern);
        let mut positions = vec![0; width];

        for (position, column) in columns.iter().enumerate() {
            if let Some(slot) = positions.get_mut(*column) {
                *slot = position;
            }
        }

        let mut pending: Vec<BTreeMap<usize, f64>> = vec![BTreeMap::new(); width];

        for (column, entries) in matrix.iter().enumerate() {
            let Some(&position) = positions.get(column) else {
                continue;
            };
            let Some(row) = pending.get_mut(position) else {
                continue;
            };

            row.insert(position, shift);

            for (other, value) in entries {
                let Some(&other_position) = positions.get(*other) else {
                    continue;
                };

                if other_position >= position {
                    *row.entry(other_position).or_default() += value;
                }
            }
        }

        let mut rows = Vec::with_capacity(width);
        let mut work = ordering;

        for position in 0..width {
            let row = pending
                .get_mut(position)
                .map(std::mem::take)
                .unwrap_or_default();
            let pivot = row.get(&position).copied().unwrap_or(0.0);

            if pivot.is_nan() || pivot <= least_pivot {
                return Err(Refused::NotDefinite { work });
            }

            let root = pivot.sqrt();
            let factor_row: Row = row
                .into_iter()
                .map(|(later, value)| (later, value / root))
                .collect();
            let row_work = factor_row.len() * factor_row.len();

            tally::add(row_work);
            work += row_work;

            if work > most {
                return Err(Refused::Costly { work });
            }

            for (index, (first, first_value)) in factor_row.iter().enumerate().skip(1) {
                let Some(target) = pending.get_mut(*first) else {
                    continue;
                };

                for (second, second_value) in factor_row.iter().skip(index) {
                    *target.entry(*second).or_default() -= first_value * second_value;
                }
            }

            rows.push(factor_row);
        }
        Ok(Self {
            columns,
            rows,
            work,
        })
    }

    pub fn work(&self) -> usize {
        self.work
    }

    pub fn entries(&self) -> usize {
        self.rows.iter().map(Vec::len).sum()
    }

    pub fn solve(&self, load: &[f64]) -> Vec<f64> {
        let width = self.rows.len();
        let mut forward: Vec<f64> = self
            .columns
            .iter()
            .map(|column| load.get(*column).copied().unwrap_or(0.0))
            .collect();

        for (position, row) in self.rows.iter().enumerate() {
            let Some((_, diagonal)) = row.first() else {
                continue;
            };
            let Some(entry) = forward.get(position).map(|value| value / diagonal) else {
                continue;
            };

            if let Some(slot) = forward.get_mut(position) {
                *slot = entry;
            }

            tally::add(row.len());

            for (later, value) in row.iter().skip(1) {
                if let Some(slot) = forward.get_mut(*later) {
                    *slot -= value * entry;
                }
            }
        }

        let mut solution = vec![0.0; width];

        for (position, row) in self.rows.iter().enumerate().rev() {
            let Some((_, diagonal)) = row.first() else {
                continue;
            };

            tally::add(row.len());

            let sum: f64 = row
                .iter()
                .skip(1)
                .map(|(later, entry)| entry * solution.get(*later).copied().unwrap_or(0.0))
                .sum();
            let load = forward.get(position).copied().unwrap_or(0.0);

            if let Some(slot) = solution.get_mut(position) {
                *slot = (load - sum) / diagonal;
            }
        }

        let mut by_column = vec![0.0; width];

        for (column, entry) in self.columns.iter().zip(solution) {
            if let Some(slot) = by_column.get_mut(*column) {
                *slot = entry;
            }
        }
        by_column
    }
}

fn rotate(pivot_row: &mut Row, incoming: &[(usize, f64)]) -> Row {
    let (Some(&(_, diagonal)), Some(&(_, value))) = (pivot_row.first(), incoming.first()) else {
        return Vec::new();
    };

    let radius = diagonal.hypot(value);
    let (cosine, sine) = (diagonal / radius, value / radius);

    tally::add(pivot_row.len() + incoming.len());

    let mut rotated = Vec::with_capacity(pivot_row.len() + incoming.len());
    let mut remainder = Vec::with_capacity(pivot_row.len() + incoming.len());
    let mut pivot_entries = pivot_row.iter().skip(1).peekable();
    let mut incoming_entries = incoming.iter().skip(1).peekable();

    rotated.extend(pivot_row.first().map(|(position, _)| (*position, radius)));

    loop {
        let (position, kept, arriving) = match (pivot_entries.peek(), incoming_entries.peek()) {
            (Some(&&(a, kept)), Some(&&(b, _))) if a < b => {
                pivot_entries.next();
                (a, kept, 0.0)
            }

            (Some(&&(a, _)), Some(&&(b, arriving))) if b < a => {
                incoming_entries.next();
                (b, 0.0, arriving)
            }

            (Some(&&(a, kept)), Some(&&(_, arriving))) => {
                pivot_entries.next();
                incoming_entries.next();
                (a, kept, arriving)
            }

            (Some(&&(a, kept)), None) => {
                pivot_entries.next();
                (a, kept, 0.0)
            }

            (None, Some(&&(b, arriving))) => {
                incoming_entries.next();
                (b, 0.0, arriving)
            }

            (None, None) => break,
        };

        let stays = cosine * kept + sine * arriving;
        let leaves = cosine * arriving - sine * kept;

        if stays.abs() > NEGLIGIBLE {
            rotated.push((position, stays));
        }

        if leaves.abs() > NEGLIGIBLE {
            remainder.push((position, leaves));
        }
    }

    *pivot_row = rotated;
    remainder
}

fn fill_reducing_order<'a>(
    width: usize,
    rows: impl IntoIterator<Item = &'a Row>,
) -> (Vec<usize>, usize) {
    let mut neighbours: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); width];
    let mut work = 0;

    for row in rows {
        let pairs = row.len() * row.len();

        tally::add(pairs);
        work += pairs;

        for (column, _) in row {
            if let Some(adjacent) = neighbours.get_mut(*column) {
                adjacent.extend(
                    row.iter()
                        .map(|(other, _)| *other)
                        .filter(|other| other != column && *other < width),
                );
            }
        }
    }

    let mut queue: BTreeSet<(usize, usize)> = neighbours
        .iter()
        .enumerate()
        .map(|(column, adjacent)| (adjacent.len(), column))
        .collect();
    let mut order = Vec::with_capacity(width);

    while let Some((degree, column)) = queue.pop_first() {
        order.push(column);

        let adjacent = neighbours
            .get_mut(column)
            .map(std::mem::take)
            .unwrap_or_default();
        let eliminated = degree * degree.min(CLIQUE_LIMIT) + 1;

        tally::add(eliminated);
        work += eliminated;

        for other in &adjacent {
            let Some(theirs) = neighbours.get_mut(*other) else {
                continue;
            };
            let before = theirs.len();

            theirs.remove(&column);

            if degree <= CLIQUE_LIMIT {
                theirs.extend(adjacent.iter().copied().filter(|next| next != other));
            }

            if queue.remove(&(before, *other)) {
                queue.insert((theirs.len(), *other));
            }
        }
    }
    (order, work)
}

pub(crate) fn duplicates(
    rows: &[Row],
    earlier: &[(Option<ConstraintId>, Row)],
    width: usize,
) -> Vec<ConstraintId> {
    let mut columns: BTreeSet<usize> = rows.iter().flatten().map(|(column, _)| *column).collect();
    let mut chosen = BTreeSet::new();

    for _ in 0..NEIGHBOURHOOD_HOPS {
        for (index, (_, row)) in earlier.iter().enumerate() {
            if row.iter().any(|(column, _)| columns.contains(column)) {
                chosen.insert(index);
            }
        }

        for index in &chosen {
            if let Some((_, row)) = earlier.get(*index) {
                columns.extend(row.iter().map(|(column, _)| *column));
            }
        }
    }

    let local: Vec<usize> = columns
        .into_iter()
        .filter(|column| *column < width)
        .collect();
    let dense = |row: &Row| -> Vec<f64> {
        let mut values = vec![0.0; local.len()];

        for (column, value) in row {
            if let Ok(position) = local.binary_search(column)
                && let Some(slot) = values.get_mut(position)
            {
                *slot = *value;
            }
        }
        values
    };
    let rows: Vec<Vec<f64>> = rows.iter().map(dense).collect();
    let earlier: Vec<(Option<ConstraintId>, Vec<f64>)> = chosen
        .iter()
        .filter_map(|index| earlier.get(*index))
        .map(|(owner, row)| (*owner, dense(row)))
        .collect();
    numeric::duplicates(&rows, &earlier)
}
