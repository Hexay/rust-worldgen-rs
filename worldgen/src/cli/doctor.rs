//! `worldgen doctor [--size N]` — the preflight a trace-free `generate` runs, printed in full: the
//! server install and its build, that build's artefacts and bakes, AVX2, and the size. Exits with
//! the number of missing pieces, each printed with the command that supplies it.

use worldgen::runtime::inputs::Inputs;

use super::args::Args;
use super::artefacts::{self, Check, Verdict};
use super::env::FromEnv;

/// Sizes every capture and the monument curves' keys lie within.
const AUTHORED: std::ops::RangeInclusive<u32> = 1000..=6000;

pub fn run(args: &Args) -> usize {
    let mut inputs = Inputs::from_env(args);
    let (build, mut checks) = artefacts::fill(&mut inputs);
    if let Some(build) = &build {
        checks.extend(schedule(&inputs));
        checks.extend(size(build, args.size));
    }
    checks.push(avx2());
    println!(
        "doctor  RUST_SERVER_DIR {}\n        artefacts {}\n        bakes     {}\n",
        super::env::server_dir(),
        artefacts::artefacts_root().display(),
        artefacts::bakes_root().display()
    );
    print(&checks);
    let missing = checks.iter().filter(|c| c.missing()).count();
    println!(
        "\n  {}",
        if missing == 0 {
            "ready: worldgen generate --seed N --size N --out FILE.map".to_string()
        } else {
            format!("{missing} missing — generate refuses to start a trace-free run until they are present")
        }
    );
    missing
}

pub fn print(checks: &[Check]) {
    for check in checks {
        let (tag, note) = match &check.verdict {
            Verdict::Ok => ("ok", None),
            Verdict::Warn(note) => ("WARN", Some(note)),
            Verdict::Missing(note) => ("MISSING", Some(note)),
        };
        println!("  {tag:8} {}", check.what);
        if let Some(note) = note {
            println!("           {note}");
        }
    }
}

fn schedule(inputs: &Inputs) -> Option<Check> {
    let dir = inputs.schedule.as_ref()?;
    dir.join("stages.jsonl").is_file().then(|| {
        match worldgen::pipeline::schedule::stage_records(dir) {
            Ok(records) => Check::of(format!("schedule  {} stage records", records.len()), None),
            Err(problem) => Check::of("schedule", Some(problem)),
        }
    })
}

fn size(build: &str, size: u32) -> Option<Check> {
    if size == 0 {
        return None;
    }
    let dir = artefacts::artefacts_root().join(build);
    let verified = artefacts::Manifest::read(&dir).map(|m| m.sizes).unwrap_or_default();
    let listed = verified.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
    Some(if !AUTHORED.contains(&size) {
        Check::warn(format!("size {size}"), format!(
            "outside {}..={}, where every capture and the monument count curves lie — the walk runs, \
             nothing has checked it", AUTHORED.start(), AUTHORED.end()))
    } else if verified.contains(&size) {
        Check::of(format!("size {size}  (a capture at this size checked the schedule)"), None)
    } else {
        Check::warn(format!("size {size}"), format!(
            "uncaptured: the schedule is size-independent (identical at sizes {listed}) so the walk is \
             the game's, but no reference .map at this size has scored the result"))
    })
}

fn avx2() -> Check {
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx2") {
        return Check::of("AVX2", None);
    }
    Check::warn("AVX2", "absent: the scalar kernels produce the same bits, erosion runs several times slower".to_string())
}
