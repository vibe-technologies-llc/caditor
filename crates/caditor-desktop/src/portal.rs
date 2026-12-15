use std::{io, path::PathBuf};

#[cfg(windows)]
mod windows;
#[cfg(unix)]
mod xdg;

#[cfg(windows)]
pub use self::windows::{choose, desktop_settings, own_dialogs, watch_desktop};
#[cfg(unix)]
pub use self::xdg::{ParentWindow, choose, desktop_settings, own_dialogs, watch_desktop};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DesktopSettings {
    pub reduces_motion: bool,
    pub more_contrast: bool,
}

const TRY_AGAIN: &str = " Try again, or choose a file on this computer.";
const ANY_EXTENSION: &str = "*";
const ALL_FILES: &str = "All files";

#[derive(Debug, thiserror::Error)]
pub enum DialogError {
    #[cfg(unix)]
    #[error("there is no desktop session bus to ask for a file dialog ({0})")]
    NoSessionBus(zbus::Error),
    #[cfg(unix)]
    #[error("no desktop portal offers a file dialog, and zenity is not installed ({0})")]
    NoPortal(zbus::Error),
    #[cfg(unix)]
    #[error("the desktop portal's file dialog failed ({0})")]
    Portal(zbus::Error),
    #[cfg(unix)]
    #[error("the desktop portal closed the file dialog without an answer")]
    PortalClosed,
    #[cfg(unix)]
    #[error("the desktop portal chose “{0}”, which is not a local file")]
    NotALocalFile(String),
    #[cfg(unix)]
    #[error("zenity could not show the file dialog ({0})")]
    Zenity(io::Error),
    #[cfg(unix)]
    #[error("zenity's file dialog failed with exit status {0}")]
    ZenityFailed(i32),
    #[cfg(unix)]
    #[error("zenity's file dialog was killed (signal {0:?})")]
    ZenityKilled(Option<i32>),
    #[error("could not start the file dialog's thread ({0})")]
    Thread(io::Error),
    #[error("caditor ran into an internal error while showing it")]
    Crashed,
}

#[derive(Debug, thiserror::Error)]
pub enum SettingError {
    #[cfg(unix)]
    #[error("there is no desktop session bus to ask for settings ({0})")]
    NoSessionBus(zbus::Error),
    #[cfg(unix)]
    #[error("the desktop portal does not give the desktop's accessibility settings ({0})")]
    Unavailable(zbus::Error),
    #[cfg(windows)]
    #[error("Windows did not say whether it animates windows ({0})")]
    Animations(io::Error),
    #[cfg(windows)]
    #[error("Windows did not say whether a high contrast theme is on ({0})")]
    HighContrast(io::Error),
    #[cfg(windows)]
    #[error("Windows sends no signal when it changes an accessibility setting")]
    NoChangeSignal,
}

impl DialogError {
    pub fn notice(&self) -> String {
        let remedy = match self {
            #[cfg(unix)]
            Self::NoSessionBus(_) | Self::NoPortal(_) => {
                " Install xdg-desktop-portal with the backend for your desktop (such as \
                 xdg-desktop-portal-gtk or xdg-desktop-portal-kde), or zenity, then try again."
            }

            #[cfg(unix)]
            Self::Portal(_)
            | Self::PortalClosed
            | Self::NotALocalFile(_)
            | Self::Zenity(_)
            | Self::ZenityFailed(_)
            | Self::ZenityKilled(_) => TRY_AGAIN,
            Self::Thread(_) | Self::Crashed => TRY_AGAIN,
        };
        format!("The file dialog could not be shown: {self}.{remedy}")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filter {
    pub name: String,
    pub extensions: Vec<String>,
}

impl Filter {
    pub fn new(name: &str, extensions: &[&str]) -> Self {
        Self {
            name: name.to_owned(),
            extensions: extensions
                .iter()
                .map(|&extension| extension.to_owned())
                .collect(),
        }
    }

    pub fn any() -> Self {
        Self::new(ALL_FILES, &[ANY_EXTENSION])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Open,
    Save,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRequest {
    pub mode: Mode,
    pub title: String,
    pub directory: Option<PathBuf>,
    pub file_name: Option<String>,
    pub filters: Vec<Filter>,
}
