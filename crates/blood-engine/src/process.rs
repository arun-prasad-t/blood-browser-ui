//! Starts the program with a pipe on descriptor 3 (commands) and 4 (answers).

use std::{
    fs::File,
    io,
    path::Path,
    process::{Child, Command},
};

pub struct Started {
    pub child: Child,
    pub commands: File,
    pub answers: File,
}

#[cfg(unix)]
pub fn start(program: &Path, args: &[String]) -> io::Result<Started> {
    use std::os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::process::CommandExt,
    };

    fn pipe() -> io::Result<(OwnedFd, OwnedFd)> {
        let mut ends = [0; 2];
        // SAFETY: `ends` has room for the two descriptors, which nothing else owns yet.
        unsafe {
            if libc::pipe(ends.as_mut_ptr()) != 0 {
                return Err(io::Error::last_os_error());
            }
            let pair = (OwnedFd::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1]));
            for end in ends {
                if libc::fcntl(end, libc::F_SETFD, libc::FD_CLOEXEC) != 0 {
                    return Err(io::Error::last_os_error());
                }
            }
            Ok(pair)
        }
    }

    let (child_in, commands) = pipe()?;
    let (answers, child_out) = pipe()?;
    let (from, to) = (child_in.as_raw_fd(), child_out.as_raw_fd());
    let mut command = Command::new(program);
    command.args(args);
    // SAFETY: only async-signal-safe calls run between fork and exec.
    unsafe {
        command.pre_exec(move || {
            // Copy both out of the way first: either may already be number 3 or 4.
            let from = libc::fcntl(from, libc::F_DUPFD_CLOEXEC, 10);
            let to = libc::fcntl(to, libc::F_DUPFD_CLOEXEC, 10);
            if from < 0 || to < 0 || libc::dup2(from, 3) < 0 || libc::dup2(to, 4) < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = command.spawn()?;
    Ok(Started { child, commands: File::from(commands), answers: File::from(answers) })
}

#[cfg(not(unix))]
pub fn start(_program: &Path, _args: &[String]) -> io::Result<Started> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "Blood Browser can't run page processes on this system yet"))
}
