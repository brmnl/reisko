//! Writing to standard output and standard error.
//!
//! A reader may close a stream before everything is written, for example
//! `reisko solve ... | head -c 100`. That ends the command quietly with a
//! success status. Nothing here panics on a failed write.

use std::io::{self, BufWriter, ErrorKind, Write};
use std::process::ExitCode;

use serde::Serialize;

use crate::error::CliError;

/// The exit status of a command line that could not be read.
const USAGE: u8 = 2;

/// Writes a result as JSON to standard output, followed by a line break.
pub(crate) fn json<T: Serialize>(value: &T, pretty: bool) -> Result<(), CliError> {
    let mut writer = BufWriter::new(io::stdout().lock());
    finish(write_json(&mut writer, value, pretty))
}

/// Writes a result as text to standard output.
pub(crate) fn text(text: &str) -> Result<(), CliError> {
    let mut stdout = io::stdout().lock();
    let written = stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush());
    finish(written)
}

/// Writes a warning to standard error as one line. The command goes on,
/// and its exit status does not change.
pub(crate) fn warning(text: &str) {
    // If standard error is closed, the result still says what the warning
    // says.
    let _ = writeln!(io::stderr().lock(), "warning: {text}");
}

/// Writes a failure to standard error and returns the exit status 1.
pub(crate) fn failure(error: &CliError) -> ExitCode {
    // If standard error is closed there is nowhere left to report to.
    let _ = writeln!(io::stderr().lock(), "error: {error}");
    ExitCode::FAILURE
}

/// Writes what the command-line parser has to say: a help text or a version
/// to standard output with status 0, or an error to standard error with
/// status 2.
pub(crate) fn usage(error: &clap::Error) -> ExitCode {
    let text = error.render().to_string();
    if error.use_stderr() {
        // If standard error is closed there is nowhere left to report to.
        let _ = io::stderr().lock().write_all(text.as_bytes());
        return ExitCode::from(USAGE);
    }
    let mut stdout = io::stdout().lock();
    let written = stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush());
    match finish(written) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => failure(&error),
    }
}

/// Serializes a value into a writer, followed by a line break, and flushes.
fn write_json<W: Write, T: Serialize>(writer: &mut W, value: &T, pretty: bool) -> io::Result<()> {
    let serialized = if pretty {
        serde_json::to_writer_pretty(&mut *writer, value)
    } else {
        serde_json::to_writer(&mut *writer, value)
    };
    serialized.map_err(io::Error::from)?;
    writer.write_all(b"\n")?;
    writer.flush()
}

/// Turns the result of writing to standard output into the result of the
/// command. A closed pipe is not a failure.
fn finish(written: io::Result<()>) -> Result<(), CliError> {
    match written {
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Ok(()),
        other => other.map_err(CliError::Output),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A writer that fails every write with a given kind of error.
    struct Failing(ErrorKind);

    impl Write for Failing {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::from(self.0))
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[derive(Serialize)]
    struct Sample {
        schema: u32,
        values: [f64; 2],
    }

    const SAMPLE: Sample = Sample {
        schema: 1,
        values: [0.5, 75.0],
    };

    #[test]
    fn json_is_one_line_unless_pretty() {
        let mut compact = Vec::new();
        write_json(&mut compact, &SAMPLE, false).unwrap();
        assert_eq!(compact, b"{\"schema\":1,\"values\":[0.5,75.0]}\n");

        let mut pretty = Vec::new();
        write_json(&mut pretty, &SAMPLE, true).unwrap();
        let expected = "{\n  \"schema\": 1,\n  \"values\": [\n    0.5,\n    75.0\n  ]\n}\n";
        assert_eq!(String::from_utf8(pretty).unwrap(), expected);
    }

    #[test]
    fn a_closed_pipe_is_not_a_failure() {
        let written = write_json(&mut Failing(ErrorKind::BrokenPipe), &SAMPLE, false);
        assert_eq!(written.as_ref().unwrap_err().kind(), ErrorKind::BrokenPipe);
        assert!(finish(written).is_ok());
    }

    #[test]
    fn another_write_error_is_reported() {
        let written = write_json(&mut Failing(ErrorKind::StorageFull), &SAMPLE, true);
        let error = finish(written).unwrap_err();
        assert!(
            matches!(&error, CliError::Output(source) if source.kind() == ErrorKind::StorageFull)
        );
        assert!(error.to_string().starts_with("cannot write the result"));
    }
}
