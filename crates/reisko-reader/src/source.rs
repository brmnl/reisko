//! Reading a part of a file at a position, from many threads at once.

use std::fs::File;
use std::io;

/// A file that is read at given positions.
///
/// On Unix a read at a position does not use the cursor of the file, so
/// threads do not wait for each other. On other platforms the reads share
/// the cursor of the file and take turns.
#[cfg(unix)]
pub(crate) type Source = Positioned;

/// A file that is read at given positions. See the Unix variant.
#[cfg(not(unix))]
pub(crate) type Source = Locked;

/// A file with positioned reads of the operating system.
#[cfg(unix)]
#[derive(Debug)]
pub(crate) struct Positioned {
    file: File,
}

#[cfg(unix)]
impl Positioned {
    pub(crate) fn new(file: File) -> Positioned {
        Positioned { file }
    }

    /// Returns the length of the file in bytes.
    pub(crate) fn len(&self) -> io::Result<u64> {
        Ok(self.file.metadata()?.len())
    }

    /// Fills the buffer with the bytes at `offset`. Fails if the file ends
    /// before the buffer is full.
    pub(crate) fn read_exact_at(&self, buffer: &mut [u8], offset: u64) -> io::Result<()> {
        std::os::unix::fs::FileExt::read_exact_at(&self.file, buffer, offset)
    }
}

/// A file behind a lock: a read moves the cursor and then reads, and no
/// other read comes in between.
///
/// This is the portable way. It is compiled for the tests on every platform,
/// so that it does not go stale.
#[cfg(any(not(unix), test))]
#[derive(Debug)]
pub(crate) struct Locked {
    file: std::sync::Mutex<File>,
}

#[cfg(any(not(unix), test))]
impl Locked {
    pub(crate) fn new(file: File) -> Locked {
        Locked {
            file: std::sync::Mutex::new(file),
        }
    }

    /// Returns the file. A thread that panicked during a read leaves the
    /// cursor anywhere, which does no harm: every read sets it first.
    fn file(&self) -> std::sync::MutexGuard<'_, File> {
        self.file
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Returns the length of the file in bytes.
    pub(crate) fn len(&self) -> io::Result<u64> {
        Ok(self.file().metadata()?.len())
    }

    /// Fills the buffer with the bytes at `offset`. Fails if the file ends
    /// before the buffer is full.
    pub(crate) fn read_exact_at(&self, buffer: &mut [u8], offset: u64) -> io::Result<()> {
        use std::io::{Read, Seek, SeekFrom};

        let mut file = self.file();
        file.seek(SeekFrom::Start(offset))?;
        file.read_exact(buffer)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::path::PathBuf;

    use super::*;

    /// Writes a file with the bytes 0 to 249, four times, and returns its
    /// path.
    fn numbered_file(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("reisko-reader-{}-{name}", std::process::id()));
        let bytes: Vec<u8> = (0..4).flat_map(|_| 0..250u8).collect();
        File::create(&path).unwrap().write_all(&bytes).unwrap();
        path
    }

    /// The checks that every kind of source must pass.
    fn check(
        len: impl Fn() -> io::Result<u64>,
        read: impl Fn(&mut [u8], u64) -> io::Result<()> + Sync,
    ) {
        assert_eq!(len().unwrap(), 1_000);

        let mut buffer = [0; 5];
        read(&mut buffer, 0).unwrap();
        assert_eq!(buffer, [0, 1, 2, 3, 4]);
        read(&mut buffer, 248).unwrap();
        assert_eq!(buffer, [248, 249, 0, 1, 2]);
        // An earlier position after a later one.
        read(&mut buffer, 7).unwrap();
        assert_eq!(buffer, [7, 8, 9, 10, 11]);
        read(&mut buffer, 995).unwrap();
        assert_eq!(buffer, [245, 246, 247, 248, 249]);
        read(&mut [], 1_000).unwrap();

        // The file ends before the buffer is full.
        let error = read(&mut buffer, 996).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
        let error = read(&mut buffer, 5_000).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);

        // Many threads read different places at once.
        std::thread::scope(|scope| {
            for thread in 0..8u64 {
                let read = &read;
                scope.spawn(move || {
                    for step in 0..500u64 {
                        let offset = (thread * 131 + step * 17) % 990;
                        let mut buffer = [0; 10];
                        read(&mut buffer, offset).unwrap();
                        for (index, byte) in (0..).zip(buffer) {
                            assert_eq!(u64::from(byte), (offset + index) % 250);
                        }
                    }
                });
            }
        });
    }

    #[cfg(unix)]
    #[test]
    fn positioned_reads_return_the_bytes_at_the_position() {
        let path = numbered_file("positioned");
        let source = Positioned::new(File::open(&path).unwrap());
        check(
            || source.len(),
            |buffer, offset| source.read_exact_at(buffer, offset),
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn locked_reads_return_the_bytes_at_the_position() {
        let path = numbered_file("locked");
        let source = Locked::new(File::open(&path).unwrap());
        check(
            || source.len(),
            |buffer, offset| source.read_exact_at(buffer, offset),
        );
        std::fs::remove_file(path).unwrap();
    }
}
