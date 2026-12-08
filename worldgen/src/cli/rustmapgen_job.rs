//! `worldgen rustmapgen-job --job JOB.json [--schedule DIR] [--out FILE]` — see [`worldgen::rustmapgen`].

use worldgen::pipeline::schedule;
use worldgen::runtime::inputs::Inputs;

use super::args::Args;
use super::entry::fail;
use super::{artefacts, generate};

pub fn run(args: &Args) -> usize {
    let job = args.config.job.as_ref().expect("args::parse requires --job");
    let dir = args.schedule.clone().or_else(|| {
        let mut inputs = Inputs::default();
        artefacts::fill(&mut inputs);
        inputs.schedule
    });
    let dir = dir.unwrap_or_else(|| fail("rustmapgen-job: no --schedule, and this build's artefacts are missing — `worldgen doctor`"));
    let records = schedule::stage_records(&dir).unwrap_or_else(|e| fail(&e));
    let text = std::fs::read_to_string(job).unwrap_or_else(|e| fail(&format!("{}: {e}", job.display())));
    let overrides = worldgen::rustmapgen::translate(&text, &records).unwrap_or_else(|refusal| {
        eprintln!("{refusal}");
        std::process::exit(generate::REJECTED)
    });
    let document = overrides.to_value().to_json();
    match &args.out {
        Some(out) => std::fs::write(out, document).unwrap_or_else(|e| fail(&format!("{}: {e}", out.display()))),
        None => println!("{document}"),
    }
    0
}
