use super::{install, Stream};
use std::fmt::Arguments;
use std::sync::Mutex;

static SEEN: Mutex<Vec<(Stream, String)>> = Mutex::new(Vec::new());

fn capture(stream: Stream, line: Arguments<'_>) {
    SEEN.lock().unwrap().push((stream, line.to_string()));
}

/// One test, because the sink is process-wide and the harness runs tests concurrently.
#[test]
fn lines_reach_the_installed_sink_and_nothing_else() {
    crate::say!("dropped {}", 1);
    install(Some(capture));
    crate::say!("  {} sites, {} placed", 3, 1);
    crate::say_err!("warn");
    install(None);
    crate::say!("dropped {}", 2);

    let seen = SEEN.lock().unwrap();
    let ours: Vec<_> = seen.iter().filter(|(_, line)| !line.starts_with("dropped")).collect();
    assert!(seen.iter().all(|(_, line)| !line.starts_with("dropped")));
    assert!(ours.contains(&&(Stream::Out, "  3 sites, 1 placed".to_string())));
    assert!(ours.contains(&&(Stream::Err, "warn".to_string())));
}
