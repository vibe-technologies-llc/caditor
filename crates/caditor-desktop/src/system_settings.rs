#[cfg(any(test, feature = "test-support"))]
use std::cell::Cell;
use std::{
    sync::{
        Once,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use parking_lot::Mutex;

use crate::portal::{self, DesktopSettings};

pub type Waker = Box<dyn Fn() + Send>;

const POLL: Duration = Duration::from_secs(5);

static REDUCED: AtomicBool = AtomicBool::new(false);
static CONTRAST: AtomicBool = AtomicBool::new(false);
static WATCHING: Once = Once::new();
static WAKE: Mutex<Option<Waker>> = Mutex::new(None);

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static PRETENDED_CONTRAST: Cell<bool> = const { Cell::new(false) };
}

pub fn reduces_motion() -> bool {
    REDUCED.load(Ordering::Relaxed)
}

#[cfg(not(any(test, feature = "test-support")))]
pub fn more_contrast() -> bool {
    CONTRAST.load(Ordering::Relaxed)
}

#[cfg(any(test, feature = "test-support"))]
pub fn more_contrast() -> bool {
    PRETENDED_CONTRAST.with(Cell::get)
}

pub fn wake_with(wake: Waker) {
    *WAKE.lock() = Some(wake);
}

pub fn watch() {
    if cfg!(any(test, feature = "test-support")) {
        return;
    }

    WATCHING.call_once(|| {
        let started = thread::Builder::new()
            .name("system settings".to_owned())
            .spawn(follow);

        if let Err(error) = started {
            log::warn!("could not watch the system's accessibility settings ({error})");
        }
    });
}

fn store(settings: DesktopSettings) {
    let motion_before = REDUCED.swap(settings.reduces_motion, Ordering::Relaxed);
    let contrast_before = CONTRAST.swap(settings.more_contrast, Ordering::Relaxed);

    let changed =
        motion_before != settings.reduces_motion || contrast_before != settings.more_contrast;

    if changed && let Some(wake) = WAKE.lock().as_ref() {
        wake();
    }
}

fn follow() {
    match portal::watch_desktop(store) {
        Ok(()) => log::debug!("the desktop stopped announcing accessibility setting changes"),

        Err(error) => {
            log::debug!("the system's accessibility settings cannot be watched ({error})");
        }
    }

    poll();
}

fn poll() {
    let mut failing = false;
    loop {
        match portal::desktop_settings() {
            Ok(settings) => {
                store(settings);
                failing = false;
            }

            Err(error) => {
                store(DesktopSettings::default());

                if !failing {
                    log::debug!("the system's accessibility settings are unknown ({error})");
                }

                failing = true;
            }
        }

        thread::sleep(POLL);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn pretend(reduced: bool) {
    REDUCED.store(reduced, Ordering::Relaxed);
}

#[cfg(any(test, feature = "test-support"))]
pub fn pretend_contrast(more: bool) {
    PRETENDED_CONTRAST.with(|pretended| pretended.set(more));
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, atomic::AtomicUsize};

    use super::*;

    #[test]
    fn a_stored_change_wakes_the_event_loop_and_a_repeat_does_not() {
        let woken = Arc::new(AtomicUsize::new(0));
        let counting = Arc::clone(&woken);

        wake_with(Box::new(move || {
            counting.fetch_add(1, Ordering::SeqCst);
        }));

        let contrast = DesktopSettings {
            reduces_motion: false,
            more_contrast: true,
        };

        store(DesktopSettings::default());

        let before = woken.load(Ordering::SeqCst);

        store(contrast);

        assert_eq!(woken.load(Ordering::SeqCst), before + 1);

        store(contrast);

        assert_eq!(woken.load(Ordering::SeqCst), before + 1);

        store(DesktopSettings::default());

        assert_eq!(woken.load(Ordering::SeqCst), before + 2);
    }
}
