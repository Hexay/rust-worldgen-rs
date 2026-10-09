//! `worldgen-lab replay` — one `PlaceMonuments` instance against its recorded RNG stream.
//!
//! Everything it needs lives in one trace directory, so it takes `--trace` and finds the parts
//! itself rather than making the caller wire up four paths that must agree on the stage.

mod load;
mod report;
mod setup;
mod verdict;

use worldgen::formats::json::Value;
use worldgen::stagekit::monument::{self, stream};
use worldgen::{terrain::context::Context, prefab::decor_component, terrain, prefab::terrainanchor, unity};

use load::{build_placement, draw_stream, read_filter, read_landmarks, read_stage, snapshot_in};
use report::short_name;

use super::args::Args;
use super::common::fail;

pub fn replay(args: &Args) -> usize {
    let trace = args.trace.clone().unwrap_or_else(|| fail("replay needs --trace TRACEDIR"));
    let order = args.order.unwrap_or_else(|| fail("replay needs --order N"));

    let stage_fields = read_stage(&trace.join("stages.jsonl"), order).unwrap_or_else(|m| fail(&m));
    let folder = stage_fields.path("fields.ResourceFolder").and_then(Value::string).unwrap_or("");
    let description = stage_fields.path("fields.Description").and_then(Value::string).unwrap_or("");
    println!("replay  order {order}  {description:?}  folder {folder:?}");

    let dir = snapshot_in(&trace, order).unwrap_or_else(|| fail("no <order>-PlaceMonuments-in snapshot"));
    println!("  input  {}", dir.display());
    let context = Context::load(args.size, args.position_y, &dir).unwrap_or_else(|m| fail(&m));
    let sampler = context.sampler(args.slerp, args.wide_normals);

    // One instance declares four folders in one ResourceFolder — Main Monuments @43 is
    // "monument/xlarge,monument/large,monument/medium,monument/small" — and the game loads and
    // shuffles each separately before sorting the concatenation once (see `prefab::order::arrange`).
    // A whole-string compare here matched nothing and aborted the replay.
    let names: Vec<&str> =
        folder.split(',').map(str::trim).filter(|name| !name.is_empty()).collect();
    let all = worldgen::prefab::monument::read(&trace.join("monuments.json")).unwrap_or_else(|m| fail(&m));
    let (loaded, per_folder) = setup::prefabs_in_folders(&all, &names);
    // Not a failure: the gates are untested here, which the caller must be able to tell apart from
    // a port that gets them wrong. A monument prefab with nothing in any of the nine rule arrays
    // has not been captured — every one carries at least anchors or decor.
    if loaded.iter().any(|p| !p.rules_captured) {
        println!("  no rule data for {folder:?} — re-capture with MAPX_MONUMENT_DUMP=1 MAPX_MONUMENT_FOLDER={folder}");
        return 0;
    }
    if loaded.iter().any(|p| !p.rank_captured) {
        println!("  monuments.json predates priorityRaw — load order reconstructed, not captured");
    }

    let seed =
        stage_fields.get("seedIn").and_then(Value::i64).unwrap_or_else(|| fail("stage has no seedIn")) as u32;
    // Shuffle draws from the integer overload the trace does not hook, so the recorded stream picks
    // up after it. Reproducing the permutation is what makes a multi-prefab folder replayable at
    // all: each prefab scores against what the earlier ones in the same group already placed.
    let draws = stream::read_draws(&draw_stream(&trace, order)).unwrap_or_else(|m| fail(&m));
    let mut folders = setup::element_slots_per_folder(&loaded, &per_folder, seed, &draws, folder);
    let mut state = seed;
    let arranged = worldgen::prefab::order::arrange(&mut folders, &mut state, |i| loaded[*i].rank);
    println!(
        "  {} elements, load order {}",
        arranged.len(),
        arranged
            .iter()
            .map(|i| short_name(&loaded[*i].name))
            .collect::<Vec<_>>()
            .join(" -> ")
    );

    let decor: Vec<Vec<worldgen::prefab::decor_component::DecorComponent>> = arranged
        .iter()
        .map(|i| decor_component::read(&loaded[*i].rules["decorComponents"]).unwrap_or_else(|m| fail(&m)))
        .collect();
    let elements: Vec<monument::replay::Element> = arranged
        .iter()
        .zip(&decor)
        .map(|(i, decor)| {
            let scale = loaded[*i].local_scale;
            monument::replay::Element { decor, scale: unity::v3(scale[0], scale[1], scale[2]) }
        })
        .collect();
    let anchors: Vec<Vec<terrainanchor::TerrainAnchor>> = arranged
        .iter()
        .map(|i| terrainanchor::read(&loaded[*i].rules["terrainAnchors"]).unwrap_or_else(|m| fail(&m)))
        .collect();

    let stage = monument::replay::Stage {
        seed: state,
        world_seed: args.seed,
        filter: read_filter(&stage_fields).unwrap_or_else(|m| fail(&m)),
        elements: &elements,
    };

    if !monument::replay::check_shuffle(state, draws.first(), arranged.len()) {
        return 1;
    }

    let terrain = terrain::Terrain::new(args.size, args.position_y);
    let score_stream = setup::read_score_stream_and_print_presence(&trace, order);

    // `Monuments` is the `GameObjectRef[]` instance field protocol 287 added along with the
    // relaxation passes; unlike `world.json` it is in every trace, so it is the vintage check here.
    if stage_fields.path("fields.Monuments").is_none() {
        fail("stage fields carry no `Monuments`: a pre-287 capture, which the port no longer replays");
    }

    let scene = setup::read_scene_before_order_and_print(&trace, order);
    // The water map at this boundary, for the Boat gate. Absent is untested, not empty — a costmap
    // built from a missing water map would call the whole world land and reject every candidate,
    // which is the opposite error and would read as the gate working.
    let boat = monument::boatpath::BoatPath::new(context.water.as_deref());
    if context.water.is_none() {
        println!("  no water.bin at this boundary — the Boat reachability gate is untested, the port over-accepts");
    }
    let world = monument::placement::World { env_volumes: scene.as_ref(), boat: Some(&boat) };

    let placement = build_placement(&stage_fields, args.size, &loaded, &arranged, &anchors);
    let landmarks = read_landmarks(&dir);
    // All workers, so the scored stream exercises the same fan-outs a generate run takes.
    let exec = monument::placement::Exec { par: worldgen::runtime::par::Par::new(0), timed: false };
    let mut generator = monument::replay::Generator::new(&stage, &terrain, &sampler, exec.par, draws.len());
    let outcome = monument::placement::run(
        &placement.0,
        &placement.1,
        &landmarks,
        &sampler,
        &stage.filter,
        world,
        args.size as f32,
        // The recorded score stream is what this command exists to diff against.
        true,
        exec,
        &mut generator,
    );
    let report = generator.finish(&draws);
    report.print();

    let replayed = verdict::Replayed {
        loaded: &loaded,
        arranged: &arranged,
        stage: &stage,
        sampler: &sampler,
        outcome: &outcome,
    };
    let mut failures = verdict::draw_stream_failures(&report, &score_stream.caps);

    // --truth points at another trace's prefabs.json: a capture killed after the monument stages
    // never reaches the world dump, so the placements come from a full run of the same seed.
    let dump = args.truth.clone().unwrap_or_else(|| trace.join("prefabs.json"));
    failures += verdict::anchor_failures(&replayed, &dump, &anchors, &report);
    failures += verdict::score_stream_failures(&replayed, &score_stream, &placement.1, &landmarks);
    verdict::print_gate_coverage(&outcome, &boat, &loaded);
    println!("  {} monuments placed by the port", outcome.placed.len());
    failures
}
