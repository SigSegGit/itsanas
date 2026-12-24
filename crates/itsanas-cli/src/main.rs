//! The `itsanas` binary: the library's [`itsanas_cli::run`] and nothing else.

/// Windows gives the first thread 1 MiB, and reading the command line of a
/// development build no longer fits in it: every command stopped before it began.
const STACK: usize = 8 << 20;

fn main() -> std::process::ExitCode {
    let run = std::thread::Builder::new().stack_size(STACK);
    match run
        .spawn(itsanas_cli::run)
        .map(std::thread::JoinHandle::join)
    {
        Ok(Ok(code)) => code,
        // It panicked, and said so.
        Ok(Err(_)) => std::process::ExitCode::from(101),
        Err(_) => itsanas_cli::run(),
    }
}
