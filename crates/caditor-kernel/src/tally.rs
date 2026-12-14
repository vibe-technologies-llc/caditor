#[cfg(test)]
use std::cell::Cell;

#[cfg(test)]
thread_local! {
    static UNITS: Cell<usize> = const { Cell::new(0) };
    static MESHED_FACES: Cell<usize> = const { Cell::new(0) };
    static MESHED_LOOPS: Cell<usize> = const { Cell::new(0) };
    static JUDGED_FRAGMENTS: Cell<usize> = const { Cell::new(0) };
    static SEARCHED: Cell<usize> = const { Cell::new(0) };
    static SEARCHED_EDGES: Cell<usize> = const { Cell::new(0) };
    static MARCHED_STEPS: Cell<usize> = const { Cell::new(0) };
    static VISITED_SAMPLES: Cell<usize> = const { Cell::new(0) };
    static BOXED_CURVES: Cell<usize> = const { Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn add(units: usize) {
    UNITS.with(|tally| tally.set(tally.get().saturating_add(units)));
}

#[cfg(not(test))]
pub(crate) fn add(_units: usize) {}

#[cfg(test)]
pub(crate) fn add_meshed_faces(faces: usize) {
    add(faces);
    MESHED_FACES.with(|tally| tally.set(tally.get().saturating_add(faces)));
}

#[cfg(not(test))]
pub(crate) fn add_meshed_faces(_faces: usize) {}

#[cfg(test)]
pub(crate) fn add_meshed_loops(loops: usize) {
    add(loops);
    MESHED_LOOPS.with(|tally| tally.set(tally.get().saturating_add(loops)));
}

#[cfg(not(test))]
pub(crate) fn add_meshed_loops(_loops: usize) {}

#[cfg(test)]
pub(crate) fn add_judged_fragment() {
    add(1);
    JUDGED_FRAGMENTS.with(|tally| tally.set(tally.get().saturating_add(1)));
}

#[cfg(not(test))]
pub(crate) fn add_judged_fragment() {}

#[cfg(test)]
pub(crate) fn add_searched(units: usize) {
    add(units);
    SEARCHED.with(|tally| tally.set(tally.get().saturating_add(units)));
}

#[cfg(not(test))]
pub(crate) fn add_searched(_units: usize) {}

#[cfg(test)]
pub(crate) fn add_searched_edge() {
    add(1);
    SEARCHED_EDGES.with(|tally| tally.set(tally.get().saturating_add(1)));
}

#[cfg(not(test))]
pub(crate) fn add_searched_edge() {}

#[cfg(test)]
pub(crate) fn add_marched_step() {
    add(1);
    MARCHED_STEPS.with(|tally| tally.set(tally.get().saturating_add(1)));
}

#[cfg(not(test))]
pub(crate) fn add_marched_step() {}

#[cfg(test)]
pub(crate) fn add_visited_samples(samples: usize) {
    VISITED_SAMPLES.with(|tally| tally.set(tally.get().saturating_add(samples)));
}

#[cfg(not(test))]
pub(crate) fn add_visited_samples(_samples: usize) {}

#[cfg(test)]
pub(crate) fn add_boxed_curve() {
    BOXED_CURVES.with(|tally| tally.set(tally.get().saturating_add(1)));
}

#[cfg(not(test))]
pub(crate) fn add_boxed_curve() {}

#[cfg(test)]
pub(crate) fn measure_visited_samples<T>(work: impl FnOnce() -> T) -> (T, usize) {
    let before = VISITED_SAMPLES.with(Cell::get);
    let result = work();
    (result, VISITED_SAMPLES.with(Cell::get) - before)
}

#[cfg(test)]
pub(crate) fn measure_boxed_curves<T>(work: impl FnOnce() -> T) -> (T, usize) {
    let before = BOXED_CURVES.with(Cell::get);
    let result = work();
    (result, BOXED_CURVES.with(Cell::get) - before)
}

#[cfg(test)]
pub(crate) fn measure<T>(work: impl FnOnce() -> T) -> (T, usize) {
    let before = UNITS.with(Cell::get);
    let result = work();
    (result, UNITS.with(Cell::get) - before)
}

#[cfg(test)]
pub(crate) fn measure_meshed_faces<T>(work: impl FnOnce() -> T) -> (T, usize) {
    let before = MESHED_FACES.with(Cell::get);
    let result = work();
    (result, MESHED_FACES.with(Cell::get) - before)
}

#[cfg(test)]
pub(crate) fn measure_meshed_loops<T>(work: impl FnOnce() -> T) -> (T, usize) {
    let before = MESHED_LOOPS.with(Cell::get);
    let result = work();
    (result, MESHED_LOOPS.with(Cell::get) - before)
}

#[cfg(test)]
pub(crate) fn measure_judged_fragments<T>(work: impl FnOnce() -> T) -> (T, usize) {
    let before = JUDGED_FRAGMENTS.with(Cell::get);
    let result = work();
    (result, JUDGED_FRAGMENTS.with(Cell::get) - before)
}

#[cfg(test)]
pub(crate) fn measure_searched<T>(work: impl FnOnce() -> T) -> (T, usize) {
    let before = SEARCHED.with(Cell::get);
    let result = work();
    (result, SEARCHED.with(Cell::get) - before)
}

#[cfg(test)]
pub(crate) fn measure_searched_edges<T>(work: impl FnOnce() -> T) -> (T, usize) {
    let before = SEARCHED_EDGES.with(Cell::get);
    let result = work();
    (result, SEARCHED_EDGES.with(Cell::get) - before)
}

#[cfg(test)]
pub(crate) fn measure_marched_steps<T>(work: impl FnOnce() -> T) -> (T, usize) {
    let before = MARCHED_STEPS.with(Cell::get);
    let result = work();
    (result, MARCHED_STEPS.with(Cell::get) - before)
}
