//! Where the stages' progress lines go. Nothing is printed until a caller installs a sink, so the
//! library is silent by default; both binaries install [`console`] at startup.

use std::fmt::Arguments;
use std::sync::{PoisonError, RwLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Out,
    Err,
}

pub type Sink = fn(Stream, Arguments<'_>);

static SINK: RwLock<Option<Sink>> = RwLock::new(None);

/// Process-wide; `None` silences the stages again.
pub fn install(sink: Option<Sink>) {
    *SINK.write().unwrap_or_else(PoisonError::into_inner) = sink;
}

pub fn console(stream: Stream, line: Arguments<'_>) {
    match stream {
        Stream::Out => println!("{line}"),
        Stream::Err => eprintln!("{line}"),
    }
}

/// Both streams to stdout, for a process whose stderr is reserved for a machine-read protocol.
pub fn stdout_only(_stream: Stream, line: Arguments<'_>) {
    println!("{line}");
}

pub fn emit(stream: Stream, line: Arguments<'_>) {
    let sink = *SINK.read().unwrap_or_else(PoisonError::into_inner);
    if let Some(sink) = sink {
        sink(stream, line);
    }
}

/// `println!` for library code: one line to the installed sink's stdout.
#[macro_export]
macro_rules! say {
    ($($arg:tt)*) => {
        $crate::runtime::report::emit($crate::runtime::report::Stream::Out, format_args!($($arg)*))
    };
}

/// `eprintln!` for library code.
#[macro_export]
macro_rules! say_err {
    ($($arg:tt)*) => {
        $crate::runtime::report::emit($crate::runtime::report::Stream::Err, format_args!($($arg)*))
    };
}

#[cfg(test)]
mod tests;
