pub mod bridge;
mod curves;
mod datum_schemas;
mod datums;
mod edges;
mod edits;
mod feature_schemas;
mod features;
mod files;
pub mod json_rpc;
mod mates;
mod places;
mod reading;
mod references;
mod reshaping;
pub mod resources;
pub mod server;
pub mod session;
mod sketch_additions;
mod sketch_cuts;
mod sketch_edits;
mod sketch_moves;
mod sketch_projections;
mod sketch_schemas;
mod sketching;
mod solids;
mod sweep_schemas;
mod sweeps;
pub mod tools;
mod tree_edits;
mod writing;

#[cfg(test)]
mod curve_tests;
#[cfg(test)]
mod datum_tests;
#[cfg(test)]
mod edit_tests;
#[cfg(test)]
mod end_to_end_tests;
#[cfg(test)]
mod feature_tests;
#[cfg(test)]
mod sketch_cut_tests;
#[cfg(test)]
mod sketch_edit_tests;
#[cfg(test)]
mod sketch_shape_tests;
#[cfg(test)]
mod sketch_source_tests;
#[cfg(test)]
mod sketch_stored_tests;
#[cfg(test)]
mod sketching_tests;
#[cfg(test)]
mod sweep_tests;
#[cfg(test)]
mod tests;

use std::{
    io::{self, BufReader},
    path::PathBuf,
    process::ExitCode,
    sync::Arc,
    time::Duration,
};

use anyhow::Result;
use caditor_file::{SessionLog, StorageConfig, crash};

use crate::{
    cli::Serving,
    logging::Logging,
    mcp::session::{Opening, Session},
    model::{PanicFlush, display_name},
    preferences::Preferences,
};

const CLOSING_PATIENCE: Duration = Duration::from_secs(30);

pub fn run(serving: &Serving) -> Result<ExitCode> {
    let state_dir = caditor_file::state_dir();
    let logging = Logging::start(state_dir.as_deref());

    let served = serve_stdio(serving, state_dir, logging.ending());

    if let Err(error) = &served {
        log::error!("{error:#}");
    }

    logging.end();
    served.map(|()| ExitCode::SUCCESS)
}

fn serve_stdio(
    serving: &Serving,
    state_dir: Option<PathBuf>,
    ending: Option<Arc<SessionLog>>,
) -> Result<()> {
    let panic_flush = PanicFlush::default();

    crash::protect(&panic_flush, ending);

    if let Some(dir) = &state_dir {
        caditor_file::remember_checked_imports(dir);
    }

    let retention = caditor_file::config_dir()
        .map(|dir| caditor_file::Settings::load(&dir))
        .map(|settings| Preferences::from_settings(settings).retention)
        .unwrap_or_default();
    let session = Session::open(Opening {
        model: serving.model.clone(),
        folders: serving.folders.clone(),
        storage: StorageConfig {
            recovery_dir: state_dir.as_deref().map(caditor_file::recovery_dir),
            ..StorageConfig::default()
        },
        panic_flush,
        retention,
    })?;

    log::info!(
        "serving “{}” over the Model Context Protocol on standard input and output",
        display_name(Some(session.model()))
    );

    let session = server::serve(BufReader::new(io::stdin()), io::stdout(), session);

    if let Some(closing) = session.close()
        && !closing.wait(CLOSING_PATIENCE)
    {
        log::warn!("the recovery journal was not closed in time; it is kept for recovery");
    }
    Ok(())
}
