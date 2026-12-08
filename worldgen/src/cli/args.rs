use std::path::PathBuf;

use worldgen::math::mathx::Trig;
use worldgen::unity::slerp;
use worldgen::stages;
use worldgen::terrain;

// Explicit path: worldgen-lab includes this file via `#[path]`, which would look for `cli/usage.rs`.
#[path = "args/usage.rs"]
mod usage;
use usage::{LAB_USAGE_HEAD, LAB_USAGE_MAPFILE, LAB_USAGE_TAIL, MAIN_USAGE, SHARED_NOTES};
#[path = "args/search.rs"]
mod search;
#[allow(unused_imports)] // worldgen-lab reads SearchArgs only
pub use search::{SearchArgs, Seeds};
#[path = "args/config.rs"]
mod config;
pub use config::ConfigArgs;
#[path = "args/post.rs"]
mod post;
pub use post::PostArgs;

pub fn main_usage() -> String {
    format!("{MAIN_USAGE}\n\n{}\n\n{}\n\n{SHARED_NOTES}", config::CONFIG_USAGE, search::SEARCH_USAGE)
}

pub fn lab_usage() -> String {
    format!("{LAB_USAGE_HEAD}\n\n{LAB_USAGE_MAPFILE}\n\n{}\n\n{SHARED_NOTES}\n\n{LAB_USAGE_TAIL}", post::POST_USAGE)
}

pub struct Args {
    pub seed: u32,
    pub size: u32,
    pub position_y: f32,
    /// `--dll`; absent means the server install's — see `env::dll`.
    pub dll: Option<String>,
    pub out: Option<PathBuf>,
    pub truth: Option<PathBuf>,
    pub input: Option<PathBuf>,
    pub trig: Trig,
    pub slerp: slerp::Model,
    pub wide_normals: bool,
    pub threads: usize,
    /// Whether `--threads` was passed, as opposed to defaulting to 1. `chain` needs the difference:
    /// its default is one worker per core and it cannot tell "I want 1" from "I said nothing"
    /// otherwise.
    pub threads_given: bool,
    pub report: usize,
    pub iter_hashes: Option<PathBuf>,
    pub iter_truth: Option<PathBuf>,
    pub iter_dump_dir: Option<PathBuf>,
    pub dump_iters: Vec<usize>,
    pub quirks: stages::erosion::Quirks,
    pub trace: Option<PathBuf>,
    /// A rules trace (`decor.json`, monument rules). Size-independent, so one capture answers for
    /// every world size — see `inputs::Rules::trace`.
    pub rules: Option<PathBuf>,
    pub order: Option<u32>,
    pub profile: bool,
    /// Scan and report the range of the casts `transport` performs — see `worldgen::runtime::domain`.
    pub domains: bool,
    /// Count and report what each erosion iteration left bit-identical.
    pub activity: bool,
    /// Stop simulating cells this many metres under the ocean — see `stages::erosion::Input::freeze`.
    pub freeze: Option<f32>,
    /// `--erosion cpu|gpu|diff`; defaults to `MAPX_EROSION`. `diff` runs `erosion` on both.
    pub erosion: stages::erosion::Backend,
    pub erosion_diff: bool,
    /// Report the declared per-array footprint, and reconcile it against the tracking allocator
    /// when built with `--features memprofile`.
    pub mem: bool,
    /// Measure the machine's streaming bandwidth and add the `of ceil` column, which says whether
    /// a pass is DRAM-bound. Not implied by `--profile`: the probe allocates 192 MB, so a run also
    /// measuring peak memory must leave it off. See `profile::bandwidth`.
    pub bandwidth: bool,
    /// Write this run's pass table to a file, for a later `--profile-baseline`.
    pub profile_save: Option<PathBuf>,
    /// Compare this run's pass table against a saved one and add a speedup column.
    pub profile_baseline: Option<PathBuf>,
    /// A file of asset guids to answer coverage for, one per line (a trailing tab-separated path is
    /// ignored, so a manifest slice can be passed straight in).
    pub coverage: Option<PathBuf>,
    /// `chain` only: start the walk at this order, seeding from its `-in` boundary instead of the
    /// first record's. A full 4500 walk can be killed before its summary, so the tail is otherwise
    /// only reachable in a second run.
    pub from: Option<u32>,
    /// `chain` only: never re-seed the state from the capture, so one divergence propagates into
    /// every stage after it. Off by default because it makes the report unreadable; on, it is what
    /// shows how far a wrong answer actually reaches — and what lets a poisoned `--input` genesis
    /// survive the first patch, which is how the divergence path is demonstrated at all.
    pub no_patch: bool,
    /// Run the walk without comparing anything to the capture — see `chain::run`.
    pub no_score: bool,
    /// `stage` only: also run the stage's `World.AddPrefab` claim, which `stage` does not score.
    pub claims: bool,
    /// `generate` only: the trace directory whose `stages.jsonl` supplies the stage schedule. Orders
    /// are NOT carried over: they are a per-world record counter (WORKER-PLAN §2a).
    pub schedule: Option<PathBuf>,
    /// `generate` only: a trace's `snapshots/`; reports the first stage whose layers differ.
    pub snapshots: Option<PathBuf>,
    /// `generate` only: write the `.map` even though some stage did not run.
    pub partial: bool,
    /// `generate` only: the `.map`'s `timestamp_ms`, which no seed determines. Zero when unset.
    pub timestamp: Option<i64>,
    pub search: SearchArgs,
    pub config: ConfigArgs,
    pub post: PostArgs,
}

/// `gjk` constructs its boxes rather than sampling a world, so it has no world size to speak of;
/// `mapfile` and `placements` read a file that carries its own, and `trace` only asks which files a
/// capture contains. `doctor` checks a size only when given one.
const SIZELESS: [&str; 10] =
    ["gjk", "raycast", "mapfile", "placements", "trace", "cook-convex", "doctor", "post", "post-check", "rustmapgen-job"];

/// Commands whose usage line already lists `--seed N` as mandatory. Enforced rather than defaulted
/// because the world seed reaches `decor::apply` through a position-derived stream: omit it and the
/// placers still run, still write maps and still print a near-zero score instead of refusing to
/// start.
const SEEDED: [&str; 3] = ["generate", "layers", "replay"];

pub fn parse(command: &str, mut raw: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut seed = None;
    let mut size = None;
    let mut position_y = terrain::POSITION_Y;
    let mut dll = None;
    let mut out = None;
    let mut truth = None;
    let mut input = None;
    let mut trig = Trig::Burst;
    let mut slerp = slerp::Model::default();
    let mut wide_normals = true;
    let mut threads = 1;
    let mut threads_given = false;
    let mut report = 0;
    let mut iter_hashes = None;
    let mut iter_truth = None;
    let mut iter_dump_dir = None;
    let mut dump_iters = Vec::new();
    let mut quirks = stages::erosion::Quirks::default();
    let mut trace = None;
    let mut rules = None;
    let mut order = None;
    let mut profile = false;
    let mut domains = false;
    let mut activity = false;
    let mut freeze = None;
    let mut erosion = stages::erosion::Backend::from_env();
    let mut erosion_diff = false;
    let mut mem = false;
    let mut bandwidth = false;
    let mut profile_save = None;
    let mut profile_baseline = None;
    let mut coverage = None;
    let mut no_patch = false;
    let mut no_score = false;
    let mut claims = false;
    let mut from = None;
    let mut schedule = None;
    let mut snapshots = None;
    let mut partial = false;
    let mut timestamp = None;
    let mut search = SearchArgs::default();
    let mut config = ConfigArgs::default();
    let mut post = PostArgs::default();

    while let Some(flag) = raw.next() {
        let mut value = || raw.next().ok_or(format!("{flag} needs a value"));
        match flag.as_str() {
            "--seed" => seed = Some(value()?.parse().map_err(|_| "--seed must be a u32")?),
            "--size" => size = Some(value()?.parse().map_err(|_| "--size must be a u32")?),
            "--position-y" => {
                position_y = value()?.parse().map_err(|_| "--position-y must be a float")?
            }
            "--dll" => dll = Some(value()?),
            "--out" => out = Some(PathBuf::from(value()?)),
            "--truth" => truth = Some(PathBuf::from(value()?)),
            "--input" => input = Some(PathBuf::from(value()?)),
            "--trace" => trace = Some(PathBuf::from(value()?)),
            "--coverage" => coverage = Some(PathBuf::from(value()?)),
            "--schedule" => schedule = Some(PathBuf::from(value()?)),
            "--snapshots" => snapshots = Some(PathBuf::from(value()?)),
            "--partial" => partial = true,
            "--timestamp" => {
                timestamp = Some(value()?.parse().map_err(|_| "--timestamp must be an i64")?)
            }
            "--rules" => rules = Some(PathBuf::from(value()?)),
            "--order" => order = Some(value()?.parse().map_err(|_| "--order must be an integer")?),
            "--report" => report = value()?.parse().map_err(|_| "--report must be an integer")?,
            "--quirks" => quirks = stages::erosion::Quirks::parse(&value()?)?,
            "--iter-hashes" => iter_hashes = Some(PathBuf::from(value()?)),
            "--iter-truth" => iter_truth = Some(PathBuf::from(value()?)),
            "--iter-dumps" => iter_dump_dir = Some(PathBuf::from(value()?)),
            "--dump-iters" => {
                for token in value()?.split(',') {
                    dump_iters
                        .push(token.trim().parse().map_err(|_| "--dump-iters must be integers")?);
                }
            }
            "--threads" => {
                threads = value()?.parse().map_err(|_| "--threads must be an integer")?;
                threads_given = true;
            }
            "--narrow-normals" => wide_normals = false,
            "--no-patch" => no_patch = true,
            "--no-score" => no_score = true,
            "--claims" => claims = true,
            "--from" => from = Some(value()?.parse().map_err(|_| "--from must be an integer")?),
            "--profile" => profile = true,
            "--domains" => domains = true,
            "--activity" => activity = true,
            "--freeze" => {
                freeze = Some(value()?.parse().map_err(|_| "--freeze must be a depth in metres")?)
            }
            "--erosion" => match value()?.as_str() {
                "diff" => erosion_diff = true,
                name => {
                    erosion = stages::erosion::Backend::parse(name)
                        .ok_or(format!("--erosion {name}: want cpu|gpu|diff"))?
                }
            },
            "--mem" => mem = true,
            "--bandwidth" => {
                profile = true;
                bandwidth = true;
            }
            "--profile-save" => {
                profile = true;
                profile_save = Some(PathBuf::from(value()?));
            }
            "--profile-baseline" => {
                profile = true;
                profile_baseline = Some(PathBuf::from(value()?));
            }
            "--slerp" => {
                let name = value()?;
                slerp = slerp::Model::parse(&name)
                    .ok_or(format!("--slerp {name}: want native|trig|nlerp plus flag names"))?;
            }
            "--trig" => {
                let name = value()?;
                trig = Trig::parse(&name)
                    .ok_or(format!("--trig {name} is not double|single|burst|burst-fused"))?;
            }
            other => {
                if !search.take(other, &mut value)?
                    && !config.take(other, &mut value)?
                    && !post.take(other, &mut value)?
                {
                    return Err(format!("unknown flag {other}"));
                }
            }
        }
    }
    config.check(command)?;

    Ok(Args {
        seed: match seed {
            Some(seed) => seed,
            None if !SEEDED.contains(&command) || config.validate_only => 0,
            None => return Err("--seed is required".to_string()),
        },
        size: match size {
            Some(size) => size,
            None if SIZELESS.contains(&command) || config.validate_only => 0,
            None => return Err("--size is required".to_string()),
        },
        position_y,
        dll,
        out,
        truth,
        input,
        trig,
        slerp,
        wide_normals,
        threads,
        threads_given,
        report,
        iter_hashes,
        iter_truth,
        iter_dump_dir,
        dump_iters,
        quirks,
        trace,
        rules,
        order,
        profile,
        domains,
        activity,
        freeze,
        erosion,
        erosion_diff,
        mem,
        bandwidth,
        profile_save,
        profile_baseline,
        coverage,
        no_patch,
        no_score,
        claims,
        from,
        schedule,
        snapshots,
        partial,
        timestamp,
        search,
        config,
        post,
    })
}
