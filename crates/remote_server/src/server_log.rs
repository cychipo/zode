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

/// One log line, in the server's format, naming the signal that ends it.
#[cfg(unix)]
macro_rules! fatal_signal_line {
    ($name:literal) => {
        concat!(
            "{\"level\":1,\"module_path\":\"remote_server::server_log\",\"file\":null,\"line\":null,",
            "\"message\":\"(remote server) terminated by ",
            $name,
            "\"}\n"
        )
    };
}

/// Signals that end the server without running any of its code, each with
/// the line it leaves in the log first.
#[cfg(unix)]
const FATAL_SIGNALS: [(libc::c_int, &str); 8] = [
    (libc::SIGSEGV, fatal_signal_line!("SIGSEGV")),
    (libc::SIGBUS, fatal_signal_line!("SIGBUS")),
    (libc::SIGILL, fatal_signal_line!("SIGILL")),
    (libc::SIGFPE, fatal_signal_line!("SIGFPE")),
    (libc::SIGABRT, fatal_signal_line!("SIGABRT")),
    (libc::SIGHUP, fatal_signal_line!("SIGHUP")),
    (libc::SIGINT, fatal_signal_line!("SIGINT")),
    (libc::SIGQUIT, fatal_signal_line!("SIGQUIT")),
];

/// The log the fatal-signal handler writes to: a path rather than a
/// descriptor, so the line lands in the current file after a rotation.
#[cfg(unix)]
static FATAL_SIGNAL_LOG_PATH: std::sync::OnceLock<std::ffi::CString> = std::sync::OnceLock::new();

/// Makes each of [`FATAL_SIGNALS`] leave its line in the log at `log_path`
/// before the signal ends the process the way it would have. A crash, an
/// abort or a hangup otherwise ends the log mid-sentence: the server's stderr
/// goes nowhere.
#[cfg(unix)]
pub(crate) fn note_fatal_signals_in(log_path: &Path) -> anyhow::Result<()> {
    use anyhow::Context as _;
    use std::os::unix::ffi::OsStrExt as _;

    let log_path = std::ffi::CString::new(log_path.as_os_str().as_bytes())
        .context("the log path holds a NUL byte")?;
    FATAL_SIGNAL_LOG_PATH
        .set(log_path)
        .map_err(|_| anyhow::anyhow!("fatal signals are already noted in a log"))?;
    for (signal, _) in FATAL_SIGNALS {
        // SAFETY: the handler only calls async-signal-safe functions. The
        // struct is zeroed and then the fields that matter are set.
        // A signal the server was started ignoring (under `nohup`, say) stays
        // ignored: noting it would turn it from harmless into fatal.
        // SAFETY: a null new action only reads the current one.
        let current_is_ignore = unsafe {
            let mut current: libc::sigaction = std::mem::zeroed();
            libc::sigaction(signal, std::ptr::null(), &mut current) == 0
                && current.sa_sigaction == libc::SIG_IGN
        };
        if current_is_ignore {
            continue;
        }
        let installed = unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = on_fatal_signal as *const () as usize;
            libc::sigemptyset(&mut action.sa_mask);
            // SA_RESETHAND restores the default action as the handler starts,
            // so the signal it raises again ends the process. SA_ONSTACK lets
            // it run after a stack overflow, on the stack std set aside.
            action.sa_flags = libc::SA_RESETHAND | libc::SA_ONSTACK;
            libc::sigaction(signal, &action, std::ptr::null_mut())
        };
        if installed != 0 {
            return Err(io::Error::last_os_error())
                .with_context(|| format!("handling signal {signal}"));
        }
    }
    Ok(())
}

#[cfg(unix)]
extern "C" fn on_fatal_signal(signal: libc::c_int) {
    if let Some(log_path) = FATAL_SIGNAL_LOG_PATH.get()
        && let Some((_, line)) = FATAL_SIGNALS.iter().find(|(fatal, _)| *fatal == signal)
    {
        // SAFETY: `open`, `write` and `close` are async-signal-safe, and the
        // path and line live as long as the process. Nothing can be done
        // about a failure here, the process is ending either way.
        unsafe {
            let descriptor = libc::open(
                log_path.as_ptr(),
                libc::O_WRONLY | libc::O_APPEND | libc::O_CLOEXEC,
            );
            if descriptor >= 0 {
                libc::write(descriptor, line.as_ptr().cast(), line.len());
                libc::close(descriptor);
            }
        }
    }
    // SAFETY: `sigaction` and `raise` are async-signal-safe. The default
    // action is set again here, not left to SA_RESETHAND alone: POSIX lets a
    // system decline to reset SIGILL, and then the raise would come straight
    // back to this handler. The signal is blocked until the handler returns,
    // and then the default action ends the process.
    unsafe {
        let mut default: libc::sigaction = std::mem::zeroed();
        default.sa_sigaction = libc::SIG_DFL;
        libc::sigemptyset(&mut default.sa_mask);
        libc::sigaction(signal, &default, std::ptr::null_mut());
        libc::raise(signal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn every_fatal_signal_leaves_a_log_record_naming_it() {
        let expected = [
            (libc::SIGSEGV, "SIGSEGV"),
            (libc::SIGBUS, "SIGBUS"),
            (libc::SIGILL, "SIGILL"),
            (libc::SIGFPE, "SIGFPE"),
            (libc::SIGABRT, "SIGABRT"),
            (libc::SIGHUP, "SIGHUP"),
            (libc::SIGINT, "SIGINT"),
            (libc::SIGQUIT, "SIGQUIT"),
        ];
        assert_eq!(FATAL_SIGNALS.len(), expected.len());
        for (signal, name) in expected {
            let line = FATAL_SIGNALS
                .iter()
                .find(|(fatal, _)| *fatal == signal)
                .map(|(_, line)| *line)
                .unwrap_or_else(|| panic!("{name} leaves no line"));
            assert!(line.ends_with('\n'), "{name}'s line ends the record");
            let record: remote::json_log::LogRecord =
                serde_json::from_str(line.trim_end()).expect("the line is a log record");
            assert_eq!(record.level, log::Level::Error as usize);
            assert_eq!(
                record.message,
                format!("(remote server) terminated by {name}")
            );
        }
    }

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
