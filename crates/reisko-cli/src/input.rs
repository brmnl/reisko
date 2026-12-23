//! Reading files.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use reisko_cli::{Job, MAX_JOB_BYTES};

use crate::error::CliError;

/// Reads and checks a job file. At most one byte more than the largest job
/// file is read, so a huge file is rejected without loading it.
pub(crate) fn job(path: &Path) -> Result<Job, CliError> {
    let name = || path.display().to_string();
    let failed = |source| CliError::Read {
        path: name(),
        source,
    };
    let limit = u64::try_from(MAX_JOB_BYTES)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    let mut text = String::new();
    File::open(path)
        .map_err(failed)?
        .take(limit)
        .read_to_string(&mut text)
        .map_err(failed)?;
    Job::parse(&text).map_err(|source| CliError::Job {
        path: name(),
        source,
    })
}

/// Returns the name of a file without its directories, as a manifest
/// records the job file of a pack.
pub(crate) fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned())
}
