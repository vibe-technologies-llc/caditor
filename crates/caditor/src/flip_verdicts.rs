use std::{
    panic::{self, AssertUnwindSafe},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use caditor_document::{Extrude, FeatureId};
use egui::{Context, Id};
use parking_lot::{Condvar, Mutex};

#[cfg(test)]
use crate::bodies::Hold;
use crate::{
    body_reach::{REACH_BUDGET, Verdict},
    feature_fields::Stage,
    field,
    model::Model,
    reversing::{self, Reversal},
};

const JUDGING: &str = "flip-judging";
const WAIT_SLACK: Duration = Duration::from_secs(2);
#[cfg(test)]
const HELD: &str = "flip-held";

#[derive(Debug, Default)]
struct Verdicts {
    settled: Mutex<Option<Verdict>>,
    arrived: Condvar,
}

impl Verdicts {
    fn settle(&self, verdict: Verdict) {
        *self.settled.lock() = Some(verdict);
        self.arrived.notify_all();
    }

    fn known(&self) -> Option<Verdict> {
        *self.settled.lock()
    }

    fn wait(&self) -> Verdict {
        let deadline = Instant::now() + REACH_BUDGET + WAIT_SLACK;
        let mut settled = self.settled.lock();

        while settled.is_none() {
            if self.arrived.wait_until(&mut settled, deadline).timed_out() {
                break;
            }
        }
        settled.unwrap_or(Verdict::Unknown)
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Key {
    revision: u64,
    generation: u64,
    flipped: Extrude,
}

#[derive(Clone, Debug)]
struct Asked {
    key: Key,
    verdicts: Arc<Verdicts>,
    started: usize,
}

pub struct Judging<'a> {
    pub ctx: &'a Context,
    pub model: &'a Model,
    pub feature: FeatureId,
    pub field: Id,
    pub stage: Stage,
}

impl Judging<'_> {
    pub fn judged(&self, extrude: &Extrude) -> Option<Extrude> {
        let Some(flip) = Reversal::of(extrude) else {
            return Some(reversing::flipped_extrude(extrude));
        };
        let key = Key {
            revision: self.model.revision(),
            generation: self.model.evaluation_generation(),
            flipped: flip.flipped().clone(),
        };

        let asked = self
            .asked()
            .filter(|asked| asked.key == key)
            .unwrap_or_else(|| self.ask(key, &flip));
        let verdict = match self.stage {
            Stage::Draft => asked.verdicts.known(),
            Stage::Commit => Some(asked.verdicts.wait()),
        };

        verdict.map(|verdict| flip.judged(verdict))
    }

    fn id(&self) -> Id {
        Id::unique((JUDGING, self.feature))
    }

    fn asked(&self) -> Option<Asked> {
        self.ctx.data(|data| data.get_temp::<Asked>(self.id()))
    }

    fn ask(&self, key: Key, flip: &Reversal) -> Asked {
        let question = flip.question(self.model, self.feature);
        let verdicts = Arc::new(Verdicts::default());
        let started = self.asked().map_or(0, |asked| asked.started) + 1;

        let asked = Asked {
            key,
            verdicts: Arc::clone(&verdicts),
            started,
        };

        #[cfg(test)]
        let hold = self
            .ctx
            .data(|data| data.get_temp::<Hold>(Id::unique(HELD)));
        let ctx = self.ctx.clone();
        let field = self.field;
        let answering = Arc::clone(&verdicts);

        let spawned = thread::Builder::new()
            .name("flip verdict".to_owned())
            .spawn(move || {
                #[cfg(test)]
                if let Some(hold) = hold {
                    let _ = hold.wait();
                }

                let verdict = panic::catch_unwind(AssertUnwindSafe(|| question.verdict()))
                    .unwrap_or_else(|_| {
                        log::error!("judging which way a negative distance goes panicked");
                        Verdict::Unknown
                    });

                answering.settle(verdict);
                field::ask_redraft(&ctx, field);
            });

        if let Err(error) = spawned {
            log::warn!("could not start judging which way a negative distance goes: {error}");
            verdicts.settle(Verdict::Unknown);
        }
        self.ctx
            .data_mut(|data| data.insert_temp(self.id(), asked.clone()));
        asked
    }
}

#[cfg(test)]
pub fn hold_judging(ctx: &Context, hold: Hold) {
    ctx.data_mut(|data| data.insert_temp(Id::unique(HELD), hold));
}

#[cfg(test)]
pub fn judgings_started(ctx: &Context, feature: FeatureId) -> usize {
    ctx.data(|data| data.get_temp::<Asked>(Id::unique((JUDGING, feature))))
        .map_or(0, |asked| asked.started)
}
