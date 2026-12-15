#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{
    panic::{self, AssertUnwindSafe},
    sync::Arc,
    thread,
};

use caditor_document::{Extrude, FeatureId};
use egui::{Context, Id};
use parking_lot::Mutex;

#[cfg(test)]
use crate::bodies::Hold;
use crate::{
    body_reach::Verdict,
    field,
    model::Model,
    reversing::{self, Reversal},
};

const JUDGING: &str = "flip-judging";
#[cfg(test)]
const HELD: &str = "flip-held";
#[cfg(test)]
const UNSETTLED: &str = "flip-unsettled";

#[derive(Debug, Default)]
struct Verdicts {
    settled: Mutex<Option<Verdict>>,
}

impl Verdicts {
    fn settle(&self, verdict: Verdict) {
        *self.settled.lock() = Some(verdict);
    }

    fn known(&self) -> Option<Verdict> {
        *self.settled.lock()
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
}

impl Judging<'_> {
    pub fn judged(&self, extrude: &Extrude) -> Option<Extrude> {
        let Some(reversal) = Reversal::of(extrude) else {
            return Some(reversing::flipped_extrude(extrude));
        };
        let key = Key {
            revision: self.model.revision(),
            generation: self.model.evaluation_generation(),
            flipped: reversal.flipped().clone(),
        };

        let asked = self
            .asked()
            .filter(|asked| asked.key == key)
            .unwrap_or_else(|| self.ask(key, &reversal));

        asked
            .verdicts
            .known()
            .map(|verdict| reversal.judged(verdict))
    }

    fn id(&self) -> Id {
        Id::unique((JUDGING, self.feature))
    }

    fn asked(&self) -> Option<Asked> {
        self.ctx.data(|data| data.get_temp::<Asked>(self.id()))
    }

    fn ask(&self, key: Key, reversal: &Reversal) -> Asked {
        let question = reversal.question(self.model, self.feature);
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
        #[cfg(test)]
        let unsettled = unsettled_count(self.ctx);

        #[cfg(test)]
        unsettled.fetch_add(1, Ordering::SeqCst);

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
                #[cfg(test)]
                unsettled.fetch_sub(1, Ordering::SeqCst);
            });

        if let Err(error) = spawned {
            log::warn!("could not start judging which way a negative distance goes: {error}");
            verdicts.settle(Verdict::Unknown);
            #[cfg(test)]
            unsettled_count(self.ctx).fetch_sub(1, Ordering::SeqCst);
        }

        self.ctx
            .data_mut(|data| data.insert_temp(self.id(), asked.clone()));
        asked
    }
}

#[cfg(test)]
fn unsettled_count(ctx: &Context) -> Arc<AtomicUsize> {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_insert_with(Id::unique(UNSETTLED), Arc::<AtomicUsize>::default)
            .clone()
    })
}

#[cfg(test)]
pub fn is_judging(ctx: &Context) -> bool {
    unsettled_count(ctx).load(Ordering::SeqCst) > 0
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
