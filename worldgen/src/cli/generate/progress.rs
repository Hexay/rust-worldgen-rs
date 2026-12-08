//! `generate --progress jsonl`: one JSON object per line on stderr, for a server driving the run.
//!
//! ```text
//! {"event":"stage","name":"<label>","index":<n>,"total":<m>}   as each stage starts; index from 0
//! {"event":"done","map":"<path>"|null}                        last line of a successful run
//! {"event":"error","message":"..."}                           last line of a failed one
//! ```
//!
//! Rejected settings end in an `error` event too, with exit code [`REJECTED`].
//!
//! `name` is the stage's label, `Class "Description"`, as generate's stdout prints it. While enabled,
//! everything else the run would write to stderr (stage notes, emit refusals, panic text) goes to
//! stdout instead; only the stale-binary banner, printed before arguments are parsed, is not JSON.

use std::path::Path;

use worldgen::formats::json::quote;
use worldgen::pipeline::Boundary;
use worldgen::runtime::report;

use super::super::entry::COULD_NOT_RUN;

#[derive(Clone, Copy)]
pub struct Progress {
    enabled: bool,
}

impl Progress {
    /// When enabled, reserves stderr for the events: re-routes the report sink to stdout and
    /// turns a panic into its text on stdout plus an `error` event.
    pub fn new(enabled: bool) -> Progress {
        if enabled {
            report::install(Some(report::stdout_only));
            std::panic::set_hook(Box::new(move |info| {
                println!("{info}");
                eprintln!("{{\"event\":\"error\",\"message\":{}}}", quote(&format!("panic: {info}")));
            }));
        }
        Progress { enabled }
    }

    pub fn stage(&self, at: &Boundary) {
        if let (true, Some(next)) = (self.enabled, at.next()) {
            eprintln!("{{\"event\":\"stage\",\"name\":{},\"index\":{},\"total\":{}}}",
                quote(&next.label()), at.index, at.total());
        }
    }

    pub fn done(&self, map: Option<&Path>) {
        if self.enabled {
            let map = map.map_or("null".to_string(), |p| quote(&p.display().to_string()));
            eprintln!("{{\"event\":\"done\",\"map\":{map}}}");
        }
    }

    pub fn error(&self, message: &str) {
        if self.enabled {
            eprintln!("{{\"event\":\"error\",\"message\":{}}}", quote(message));
        }
    }

    /// `entry::fail`, with the message as an `error` event (and as text on stdout) when enabled.
    pub fn fail(&self, message: &str) -> ! {
        self.exit(message, COULD_NOT_RUN)
    }

    /// A `--custom`/`--world-config` file this build will not run: exit [`REJECTED`], so a caller
    /// can tell "fix the settings" from "the run broke".
    pub fn reject(&self, message: &str) -> ! {
        self.exit(message, REJECTED)
    }

    fn exit(&self, message: &str, code: i32) -> ! {
        if self.enabled {
            println!("{message}");
            self.error(message.trim());
        } else {
            eprintln!("{message}");
        }
        std::process::exit(code)
    }
}

/// The exit code for rejected settings — part of the contract in docs/guides/CUSTOM-GENERATOR.md.
pub const REJECTED: i32 = 2;
