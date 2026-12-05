use std::{
    fs::File,
    io::{self, Write},
    path::{Path, PathBuf},
};

/// The size a server log may reach before it is moved aside. With the one
/// older copy kept, a server's logs never take more than twice this.
pub(crate) const SERVER_LOG_MAX_BYTES: u64 = 32 * 1024 * 1024;

/// A server's log file, kept below a size: when it reaches it, the file
/// becomes `<name>.old`, replacing the previous one, and a new file starts.
pub(crate) struct ServerLogFile {
    path: PathBuf,
    rotated_path: PathBuf,
    file: File,
    size: u64,
    max_size: u64,
}

impl ServerLogFile {
    pub(crate) fn open(path: &Path, max_size: u64) -> io::Result<Self> {
        let file = open_for_append(path)?;
        let size = file.metadata()?.len();
        let mut log_file = Self {
            path: path.to_path_buf(),
            rotated_path: rotated_log_path(path),
            file,
            size,
            max_size,
        };
        if log_file.size >= log_file.max_size {
            log_file.rotate()?;
        }
        Ok(log_file)
    }

    /// Moves the log aside and starts a new one. Renaming, unlike the copy the
    /// app's log uses, costs nothing however large the log has grown.
    fn rotate(&mut self) -> io::Result<()> {
        // Counted as empty whatever happens below, so a failing rotation is
        // tried again only after another full log rather than on every line.
        self.size = 0;
        match std::fs::rename(&self.path, &self.rotated_path) {
            Ok(()) => {
                self.file = open_for_append(&self.path)?;
                Ok(())
            }
            // Without the older copy the cap still holds: start over in place.
            Err(rename_error) => self.file.set_len(0).map_err(|truncate_error| {
                io::Error::other(format!(
                    "moving the log aside failed ({rename_error}), and so did emptying it ({truncate_error})"
                ))
            }),
        }
    }
}

impl Write for ServerLogFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.file.write(buf)?;
        self.size += written as u64;
        if self.size >= self.max_size
            && let Err(error) = self.rotate()
        {
            // This is the logger itself, so the log file is the only place to
            // say so. The record was written either way, so a failure to add
            // this note is not the caller's to handle.
            writeln!(self.file, "log rotation failed: {error}").ok();
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

fn open_for_append(path: &Path) -> io::Result<File> {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
}

/// `server-workspace-1.log` is kept as `server-workspace-1.log.old`, the way
/// the app keeps `Zode.log.old`.
fn rotated_log_path(path: &Path) -> PathBuf {
    let mut rotated = path.as_os_str().to_owned();
    rotated.push(".old");
    PathBuf::from(rotated)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_line(log: &mut ServerLogFile, line: &str) {
        log.write_all(line.as_bytes())
            .expect("writing to the log works");
        log.flush().expect("flushing the log works");
    }

    #[test]
    fn a_log_that_reaches_its_cap_moves_aside_and_starts_over() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let path = directory.path().join("server-workspace-1.log");
        let rotated_path = directory.path().join("server-workspace-1.log.old");
        let mut log = ServerLogFile::open(&path, 32).expect("the log opens");

        write_line(&mut log, "first line, sixteen\n");
        assert!(!rotated_path.exists(), "below the cap nothing moves");

        write_line(&mut log, "second line, past the cap\n");
        assert_eq!(
            std::fs::read_to_string(&rotated_path).expect("the old log was kept"),
            "first line, sixteen\nsecond line, past the cap\n"
        );
        assert_eq!(std::fs::read_to_string(&path).expect("a new log"), "");

        write_line(&mut log, "third\n");
        write_line(&mut log, "fourth line that passes the cap again\n");
        assert_eq!(
            std::fs::read_to_string(&rotated_path).expect("the old log was replaced"),
            "third\nfourth line that passes the cap again\n",
            "only one older copy is kept"
        );
        assert_eq!(std::fs::read_to_string(&path).expect("a new log"), "");
    }

    #[test]
    fn a_log_already_past_its_cap_is_moved_aside_when_opened() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let path = directory.path().join("server-setup-2.log");
        let rotated_path = directory.path().join("server-setup-2.log.old");
        std::fs::write(&path, "x".repeat(64)).expect("an oversized log from an earlier server");

        let mut log = ServerLogFile::open(&path, 32).expect("the log opens");
        write_line(&mut log, "starting up\n");

        assert_eq!(
            std::fs::read_to_string(&rotated_path)
                .expect("the old log was kept")
                .len(),
            64
        );
        assert_eq!(
            std::fs::read_to_string(&path).expect("a new log"),
            "starting up\n"
        );
    }
}
