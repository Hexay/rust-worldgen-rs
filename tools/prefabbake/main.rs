//! Producer for the per-prefab component libraries the port cannot derive from its own state.
//!
//! `--write` emits the `EnvironmentVolume` library (WORKER-PLAN §3); `--write-dungeon` emits the
//! `DungeonVolume`/`DungeonGridLink` one (§7, and see [`dungeon`] for why it is a separate walk
//! rather than another collector on this one). One pass over the bundle serves both.
//!
//! `--write-pathmesh` emits the template meshes the four `Generate*Meshes` stages extrude along a
//! path (§7q). `--find-class` and `--list-nodes` are recon: they answer *which bundle holds this
//! component and what are its fields called* without a guess reaching an artefact.
//!
//! usage: prefabbake <bundle> [--cache dir] [--write out.json]
//!                   [--write-dungeon out.json] [--write-connects out.json] [--write-base out.json]
//!                   [--write-pathmesh out.json] [--content content.bundle] [--only substring]
//!                   [--find-class NAME] [--list-nodes]
//!
//! `env_volumes.json` is the *scene* volume set — what the game accumulated as it placed prefabs —
//! and a worker generating an uncaptured seed has no such file. The set is derived state though:
//! `World.AddPrefab` instantiates every prefab it places, colliders included, so the scene set is
//! each placed prefab's own volumes put at its placement. That makes the missing input a per-prefab
//! library, which is what this emits.
//!
//! **The capture cannot supply it**: `assetrules.json` carries `environmentVolumes` for 4 of its 384
//! prefabs, against 393 distinct roots contributing ~7 100 volumes to a size-4500 scene. Checked
//! before this tool was written, because the same question went the other way for the rule class
//! list — see WORKER-PLAN §3.
//!
//! **This is not part of the `worldgen` build.** It reads Unity bundles through
//! `viewer/crates/rustmap-assets` and emits an artefact; the coupling between producer and port is
//! the artefact, never the crate. `worldgen` has no dependencies and must not acquire one.
//!
//! ```text
//! cargo build --release --manifest-path tools/prefabbake/Cargo.toml
//! ```
//!
//! # What a scene file is, and why the key is a GameObject name
//!
//! `assetscenes.bundle` holds 58 serialized *scenes*, not asset bundles. A scene carries no
//! AssetBundle container object — that class-142 object maps assets and lives in the `.sharedAssets`
//! sibling — so there is no path→object map to look a prefab up in. A scene's prefabs are its root
//! GameObjects, whose `m_Name` is the full asset path, and that is exactly what `env_volumes.json`
//! records as each volume's `root`. The two sources join on this field with nothing to reconcile.

mod ordered;

use rustmap_assets::object::{self, Value};
use rustmap_assets::serialized::{self, SerializedFile};
use rustmap_assets::unityfs::Bundle;
use rustmap_assets::{cache, mesh, transform};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

const CLASS_GAMEOBJECT: i32 = 1;
const CLASS_TRANSFORM: i32 = 4;
const CLASS_MESHCOLLIDER: i32 = 64;
const CLASS_BOXCOLLIDER: i32 = 65;
const CLASS_MONOBEHAVIOUR: i32 = 114;
const CLASS_MONOSCRIPT: i32 = 115;
const CLASS_SPHERECOLLIDER: i32 = 135;
const CLASS_CAPSULECOLLIDER: i32 = 136;

/// `EnvironmentVolumeTrigger` and its two subclasses (build 25675327, by reflection over
/// Assembly-CSharp). Its `Awake` adds an `EnvironmentVolume` when the GameObject has none, copying
/// the trigger's `Center`/`Size` and leaving `Type` at its field default — so the scene holds a
/// volume the authored hierarchy does not.
const VOLUME_TRIGGERS: [&str; 3] =
    ["EnvironmentVolumeTrigger", "TerrainCollisionTrigger", "WaterVisibilityTrigger"];
/// `EnvironmentVolume.Type`'s initialiser, `EnvironmentType.Underground`.
const ENVIRONMENT_TYPE_UNDERGROUND: i64 = 1;

/// The shape PhysX actually queries.
///
/// `EnvironmentVolume.UpdateTrigger` adopts whatever `Collider` is already on the GameObject and
/// writes the component's `Center`/`Size` into it **only** when that collider is a `BoxCollider`.
/// Anything else keeps its authored geometry and the component's fields are dead data, which is why
/// the kind is recorded rather than collapsed — the port's `envvolume::Collider` is a sum type for
/// the same reason.
#[derive(Debug)]
enum Shape {
    /// No collider on the GameObject: the runtime builds the box from the component's own fields.
    FromComponent,
    Box { center: [f32; 3], size: [f32; 3] },
    /// 73 of 221 queryable volumes at size 1000 and 181 of 3 418 at 4500 — the underwater-lab
    /// modules, tubes and oilrigs. Only the AABB is needed: `Scene::check` uses `Collider.bounds`
    /// for the broad phase, a rejection there is sound for any shape, and a mesh that survives it is
    /// reported `Undecided` rather than guessed at — so this tool owes an AABB, not a triangle soup.
    ///
    /// And the AABB needs no vertices: Unity stores `m_LocalAABB` on the Mesh, so the bounds are
    /// that box put through the same transform as the volume.
    /// `mesh` is `(file the reference points into, path id)`. The file matters: path ids are unique
    /// only within one serialized file, so resolving an id against the wrong file silently returns
    /// some other mesh's box.
    Mesh { mesh: Option<(String, i64)>, aabb: Option<([f32; 3], [f32; 3])> },
    Other(i32),
}

struct Volume {
    /// Composed from the prefab root down, so the port applies one placement matrix and is done.
    local: [f32; 16],
    name: String,
    type_flags: i64,
    layer: i64,
    active: bool,
    enabled: bool,
    component_center: [f32; 3],
    component_size: [f32; 3],
    shape: Shape,
}

fn base(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

fn xyz(v: Option<&Value>) -> [f32; 3] {
    let at = |k: &str| v.and_then(|v| v.get(k)).and_then(Value::as_f64).unwrap_or(0.0) as f32;
    [at("x"), at("y"), at("z")]
}

/// Every MonoScript class name in the bundle, keyed by holding file and path id.
///
/// Cross-file on purpose: a scene's MonoBehaviours reference MonoScripts in its `.sharedAssets`
/// sibling, so a local-only resolution leaves nearly every component unnamed.
fn scripts(file: &mut File, nodes: &[Node]) -> BTreeMap<(String, i64), String> {
    let mut out = BTreeMap::new();
    for n in nodes {
        let Ok(sf) = serialized::read(file, n.offset, n.size) else { continue };
        for o in sf.objects.iter().filter(|o| o.class_id == CLASS_MONOSCRIPT) {
            let tree = sf.nodes(o);
            if tree.is_empty() {
                continue;
            }
            let Ok(v) = object::read(file, tree, o.start, o.size, sf.base) else { continue };
            if let Some(class) = v.get("m_ClassName").and_then(Value::as_str) {
                out.insert((base(&n.name).to_string(), o.path_id), class.to_string());
            }
        }
    }
    out
}

struct Node {
    name: String,
    offset: u64,
    size: u64,
}

/// Recon: every MonoBehaviour whose script class matches, with its owning file and its fields.
///
/// The four mesh stages hold their template `Mesh` in a serialized `PPtr` field, and nothing else in
/// the corpus says which bundle carries the component or what those fields are called. Guessing the
/// asset path is how a library ends up keyed on the wrong thing — see the monument entrance case in
/// `library-key-is-the-monument`. This prints what is actually there.
fn find_class(
    file: &mut File,
    nodes: &[Node],
    names: &BTreeMap<(String, i64), String>,
    wanted: &str,
) -> std::io::Result<()> {
    let mut found = 0usize;
    let mut printed_externals: BTreeSet<String> = BTreeSet::new();
    for n in nodes {
        let Ok(sf) = serialized::read(file, n.offset, n.size) else { continue };
        for o in sf.objects.iter().filter(|o| o.class_id == CLASS_MONOBEHAVIOUR) {
            let Ok(cv) = object::read(file, sf.nodes(o), o.start, o.size, sf.base) else { continue };
            let Some(r) = cv.get("m_Script").and_then(Value::as_asset_ref) else { continue };
            let home = if r.file_id == 0 {
                base(&n.name).to_string()
            } else {
                sf.externals.get(r.file_id as usize - 1).map(|e| base(e).to_string()).unwrap_or_default()
            };
            let Some(class) = names.get(&(home, r.path_id)) else { continue };
            if !class.contains(wanted) {
                continue;
            }
            if found == 0 || !printed_externals.contains(&n.name) {
                printed_externals.insert(n.name.clone());
                // A PPtr's `file 3` is an INDEX into this table, and the same index means a
                // different bundle in another scene — resolving one against the wrong file returns
                // some other asset silently.
                for (at, external) in sf.externals.iter().enumerate() {
                    println!("{}  external {} = {}", base(&n.name), at + 1, base(external));
                }
            }
            found += 1;
            println!("{} {} path_id {}", base(&n.name), class, o.path_id);
            if let Value::Map(fields) = &cv {
                for (key, value) in fields {
                    println!("    {key} = {}", summarise(value));
                }
            }
        }
    }
    eprintln!("{found} objects of class ~{wanted}");
    Ok(())
}

/// One line per field: enough to see a PPtr's target and an array's length, not its contents.
fn summarise(value: &Value) -> String {
    match value {
        Value::Array(items) => {
            let heads: Vec<String> = items.iter().take(8).map(summarise).collect();
            format!("[{}{}]", heads.join(", "), if items.len() > 8 { ", .." } else { "" })
        }
        Value::Pptr(file_id, path_id) => format!("PPtr(file {file_id} id {path_id})"),
        Value::Map(fields) => {
            format!("{{{}}}", fields.keys().map(String::as_str).collect::<Vec<_>>().join(","))
        }
        other => format!("{other:?}"),
    }
}

fn main() -> std::io::Result<()> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let flag = |n: &str| argv.iter().position(|s| s == n).and_then(|i| argv.get(i + 1)).cloned();
    let Some(input) = argv.first().filter(|s| !s.starts_with("--")) else {
        eprintln!(
            "usage: prefabbake <assetscenes.bundle> [--cache dir] [--write out.json] \
             [--write-dungeon out.json] [--write-connects out.json] \
             [--content content.bundle] [--only substring]"
        );
        std::process::exit(2);
    };
    let cache_dir = PathBuf::from(
        flag("--cache").unwrap_or_else(|| std::env::temp_dir().display().to_string()),
    );
    let only = flag("--only").unwrap_or_default();
    let write = flag("--write").map(PathBuf::from);
    let write_dungeon = flag("--write-dungeon").map(PathBuf::from);
    let write_connects = flag("--write-connects").map(PathBuf::from);
    let write_base = flag("--write-base").map(PathBuf::from);
    let write_heights = flag("--write-heights").map(PathBuf::from);
    let write_footprints = flag("--write-footprints").map(PathBuf::from);

    let mut bundle = Bundle::open(BufReader::new(File::open(input)?))?;
    let nodes: Vec<Node> = bundle
        .nodes
        .iter()
        .filter(|n| !n.name.ends_with(".resS") && !n.name.ends_with(".resource"))
        .map(|n| Node { name: n.name.clone(), offset: n.offset, size: n.size })
        .collect();

    let cached = cache::path(Path::new(input), &cache_dir);
    // A zero-byte file left by a failed unpack satisfies `exists()` and then reads as a bundle with
    // no objects, which is indistinguishable from a real absence — the same trap COVERAGE §4 records
    // for empty fixtures. Treat empty as missing.
    let usable = std::fs::metadata(&cached).map(|m| m.len() > 0).unwrap_or(false);
    if !usable {
        let _ = std::fs::remove_file(&cached);
        let written = bundle.extract_to(&cached)?;
        eprintln!("unpacked {:.2} GB", written as f64 / 1e9);
    }

    let mut file = File::open(&cached)?;
    let names = scripts(&mut file, &nodes);
    eprintln!("{} MonoScripts across {} scenes", names.len(), nodes.len());

    if argv.iter().any(|s| s == "--list-nodes") {
        for n in &nodes {
            println!("{}", n.name);
        }
        return Ok(());
    }
    if let Some(wanted) = flag("--find-class") {
        return find_class(&mut file, &nodes, &names, &wanted);
    }
    if let Some(out) = flag("--write-pathmesh") {
        let content = flag("--content")
            .unwrap_or_else(|| panic!("--write-pathmesh needs --content content.bundle"));
        return write_pathmesh(
            &mut file,
            &nodes,
            &names,
            Path::new(&content),
            &cache_dir,
            Path::new(&out),
        );
    }

    let mut prefabs: Vec<(String, Vec<Volume>)> = Vec::new();
    let mut ordereds: Vec<(String, ordered::Parts)> = Vec::new();
    for n in &nodes {
        let Ok(sf) = serialized::read(&mut file, n.offset, n.size) else { continue };
        let by_id: BTreeMap<i64, usize> =
            sf.objects.iter().enumerate().map(|(i, o)| (o.path_id, i)).collect();
        for t in sf.objects.iter().filter(|o| o.class_id == CLASS_TRANSFORM) {
            let Ok(tv) = object::read(&mut file, sf.nodes(t), t.start, t.size, sf.base) else {
                continue;
            };
            if tv.get("m_Father").and_then(Value::as_pptr).unwrap_or(0) != 0 {
                continue;
            }
            let Some(go_id) = tv.get("m_GameObject").and_then(Value::as_pptr) else { continue };
            let Some(&at) = by_id.get(&go_id) else { continue };
            let Some(go) = sf.objects.get(at) else { continue };
            let Ok(gv) = object::read(&mut file, sf.nodes(go), go.start, go.size, sf.base) else {
                continue;
            };
            let name = gv.get("m_Name").and_then(Value::as_str).unwrap_or_default().to_string();
            if name.is_empty() || !name.contains(&only) {
                continue;
            }
            if write_dungeon.is_some()
                || write_connects.is_some()
                || write_base.is_some()
                || write_heights.is_some()
                || write_footprints.is_some()
            {
                let parts = ordered::walk(&mut file, &sf, &by_id, &names, base(&n.name), go_id);
                if parts.has_dungeon()
                    || !parts.connects.is_empty()
                    || !parts.height_maps.is_empty()
                    || !parts.water_maps.is_empty()
                    || !parts.alpha_maps.is_empty()
                    || !parts.footprints.is_empty()
                    || !parts.blockers.is_empty()
                {
                    ordereds.push((name.clone(), parts));
                }
            }
            let found = walk(&mut file, &sf, &by_id, &names, base(&n.name), go_id);
            if !found.is_empty() {
                prefabs.push((name, found));
            }
        }
    }

    // Second pass: the collider meshes live in content.bundle, not beside the scenes, so their
    // `m_LocalAABB` is resolved from there. Only the referenced ids are read — reading all 19 848
    // meshes would pull every vertex buffer for a box each one already stores.
    if let Some(content) = flag("--content") {
        let resolved = resolve_meshes(&mut prefabs, Path::new(&content), &cache_dir)?;
        eprintln!("resolved {resolved} mesh AABBs from {}", base(&content));
    }

    prefabs.sort_by(|a, b| a.0.cmp(&b.0));
    let total: usize = prefabs.iter().map(|(_, v)| v.len()).sum();
    eprintln!("{} prefabs carry {total} EnvironmentVolume", prefabs.len());
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    for (_, vols) in &prefabs {
        for v in vols {
            *kinds
                .entry(match v.shape {
                    Shape::FromComponent => "component",
                    Shape::Box { .. } => "BoxCollider",
                    Shape::Mesh { aabb: Some(_), .. } => "MeshCollider+aabb",
                    Shape::Mesh { aabb: None, .. } => "MeshCollider-no-aabb",
                    Shape::Other(_) => "other",
                })
                .or_default() += 1;
        }
    }
    eprintln!("shapes: {kinds:?}");

    if let Some(out) = write {
        std::fs::write(&out, render(&prefabs))?;
        eprintln!("wrote {}", out.display());
    }
    ordereds.sort_by(|a, b| a.0.cmp(&b.0));
    if let Some(out) = write_dungeon {
        let volumes = ordereds.iter().filter(|(_, p)| p.volume.is_some()).count();
        let links = ordereds.iter().filter(|(_, p)| p.link.is_some()).count();
        eprintln!(
            "{} prefabs carry a dungeon component — {volumes} DungeonVolume, {links} DungeonGridLink",
            ordereds.iter().filter(|(_, p)| p.has_dungeon()).count()
        );
        std::fs::write(&out, ordered::render_dungeon(&ordereds))?;
        eprintln!("wrote {}", out.display());
    }
    if let Some(out) = write_base {
        let infos: usize = ordereds.iter().map(|(_, p)| p.base_infos.len()).sum();
        let links: usize = ordereds.iter().map(|(_, p)| p.base_links.len()).sum();
        let sockets: usize =
            ordereds.iter().flat_map(|(_, p)| &p.base_links).map(|l| l.sockets.len()).sum();
        eprintln!("{infos} DungeonBaseInfo, {links} DungeonBaseLink, {sockets} sockets");
        std::fs::write(&out, ordered::render_base(&ordereds))?;
        eprintln!("wrote {}", out.display());
    }
    if let Some(out) = write_heights {
        let objects: usize = ordereds.iter().map(|(_, p)| p.height_maps.len()).sum();
        let rows = ordereds.iter().filter(|(_, p)| !p.height_maps.is_empty()).count();
        if let Some(content) = flag("--content") {
            let builtin = flag("--builtin").map(PathBuf::from);
            let (meshes, filled) =
                resolve_height_meshes(&mut ordereds, Path::new(&content), builtin.as_deref(), &cache_dir)?;
            eprintln!("resolved {meshes} distinct meshes into {filled} height colliders");
        } else {
            eprintln!("no --content: height colliders carry no geometry, which the port refuses on");
        }
        let alphas: usize = ordereds.iter().map(|(_, p)| p.alpha_maps.len()).sum();
        let waters: usize = ordereds.iter().map(|(_, p)| p.water_maps.len()).sum();
        eprintln!(
            "{rows} prefabs carry {objects} AddToHeightMap, {waters} AddToWaterMap and {alphas} AddToAlphaMap"
        );
        let rendered = ordered::render_height_maps(&ordereds)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        std::fs::write(&out, rendered)?;
        eprintln!("wrote {}", out.display());
    }
    if let Some(out) = write_footprints {
        let total: usize = ordereds.iter().map(|(_, p)| p.footprints.len()).sum();
        let rows = ordereds.iter().filter(|(_, p)| !p.footprints.is_empty()).count();
        eprintln!("{rows} prefabs carry {total} TerrainFootprint");
        std::fs::write(&out, ordered::render_footprints(&ordereds))?;
        eprintln!("wrote {}", out.display());
    }
    if let Some(out) = write_connects {
        // The prevent-building tags' mesh colliders, when --write-heights has not already resolved them.
        if let Some(content) = flag("--content").filter(|_| !ordered::wanted_meshes(&ordereds).is_empty()) {
            let builtin = flag("--builtin").map(PathBuf::from);
            let (meshes, filled) =
                resolve_height_meshes(&mut ordereds, Path::new(&content), builtin.as_deref(), &cache_dir)?;
            eprintln!("resolved {meshes} distinct meshes into {filled} colliders");
        }
        let rows = ordereds.iter().filter(|(_, p)| !p.connects.is_empty()).count();
        let total: usize = ordereds.iter().map(|(_, p)| p.connects.len()).sum();
        eprintln!("{rows} prefabs carry {total} TerrainPathConnect");
        std::fs::write(&out, ordered::render_connects(&ordereds))?;
        eprintln!("wrote {}", out.display());
    }
    Ok(())
}

const CLASS_MESH: i32 = 43;

/// The template meshes the four `Generate*Meshes` stages extrude along a path.
///
/// `PathMeshTemplate.GenerateImpl` needs exactly three things from the asset — the template's vertex
/// positions, its triangle indices, and `bounds` of the LAST mesh in the array (which sets `min`,
/// `size` and the segment count). Normals, tangents and UVs are generated too and none of them reach
/// the `.map`: the collider is `outputMeshes[0]` and `AddToHeightMap` only raycasts it.
///
/// Every PPtr field is followed rather than the array name being hardcoded, because the field is
/// named per class (`RoadMeshes`, `RailMeshes`, `RiverMesh`) and a class-43 check is what actually
/// decides whether a reference is a mesh.
fn write_pathmesh(
    scenes: &mut File,
    nodes: &[Node],
    names: &BTreeMap<(String, i64), String>,
    content: &Path,
    cache_dir: &Path,
    out: &Path,
) -> std::io::Result<()> {
    let (mut cfile, sections, payload) = cache::open_all(content, cache_dir)?;
    let Some(section) = sections.first() else {
        eprintln!("{} has no serialized section", content.display());
        return Ok(());
    };
    let csf = &section.sf;
    let content_home = base(&section.name).to_string();
    let cby_id: BTreeMap<i64, usize> =
        csf.objects.iter().enumerate().map(|(i, o)| (o.path_id, i)).collect();

    let mut rendered: Vec<String> = Vec::new();
    for n in nodes {
        let Ok(sf) = serialized::read(scenes, n.offset, n.size) else { continue };
        for o in sf.objects.iter().filter(|o| o.class_id == CLASS_MONOBEHAVIOUR) {
            let Ok(cv) = object::read(scenes, sf.nodes(o), o.start, o.size, sf.base) else { continue };
            let Some(r) = cv.get("m_Script").and_then(Value::as_asset_ref) else { continue };
            let home = if r.file_id == 0 {
                base(&n.name).to_string()
            } else {
                sf.externals.get(r.file_id as usize - 1).map(|e| base(e).to_string()).unwrap_or_default()
            };
            let Some(class) = names.get(&(home, r.path_id)) else { continue };
            if !(class.starts_with("Generate") && class.ends_with("Meshes")) {
                continue;
            }
            let Value::Map(fields) = &cv else { continue };
            let mut per_field: Vec<String> = Vec::new();
            for (key, value) in fields {
                let refs: Vec<&Value> = match value {
                    Value::Pptr(..) => vec![value],
                    Value::Array(items) => items.iter().collect(),
                    _ => continue,
                };
                let mut meshes: Vec<String> = Vec::new();
                for item in refs {
                    let Some(r) = item.as_asset_ref() else { continue };
                    if r.path_id == 0 {
                        continue;
                    }
                    let target = if r.file_id == 0 {
                        base(&n.name).to_string()
                    } else {
                        sf.externals
                            .get(r.file_id as usize - 1)
                            .map(|e| base(e).to_string())
                            .unwrap_or_default()
                    };
                    if target != content_home {
                        continue;
                    }
                    let Some(&at) = cby_id.get(&r.path_id) else { continue };
                    let Some(mo) = csf.objects.get(at).filter(|m| m.class_id == CLASS_MESH) else {
                        continue;
                    };
                    let Ok(mv) = object::read(&mut cfile, csf.nodes(mo), mo.start, mo.size, csf.base)
                    else {
                        continue;
                    };
                    let Ok(bytes) = mesh::vertex_bytes(&mut cfile, &mv, payload, csf.skew) else {
                        continue;
                    };
                    let Ok(m) = mesh::parse(&mv, &bytes) else { continue };
                    meshes.push(render_mesh(&m));
                }
                if !meshes.is_empty() {
                    per_field
                        .push(format!("        {key:?}: [\n{}\n        ]", meshes.join(",\n")));
                }
            }
            if per_field.is_empty() {
                continue;
            }
            rendered.push(format!(
                "    {{\n      \"scene\": {:?},\n      \"class\": {:?},\n      \"fields\": {{\n{}\n      }}\n    }}",
                base(&n.name),
                class,
                per_field.join(",\n")
            ));
        }
    }
    eprintln!("{} mesh-stage components carry a template mesh", rendered.len());
    std::fs::write(out, format!("{{\n  \"stages\": [\n{}\n  ]\n}}\n", rendered.join(",\n")))?;
    eprintln!("wrote {}", out.display());
    Ok(())
}

fn render_mesh(m: &mesh::Mesh) -> String {
    let positions: Vec<String> =
        m.positions.iter().map(|p| format!("[{:?},{:?},{:?}]", p[0], p[1], p[2])).collect();
    let indices: Vec<String> = m.indices.iter().map(u32::to_string).collect();
    format!(
        "          {{\"name\": {:?}, \"centre\": [{:?},{:?},{:?}], \"extent\": [{:?},{:?},{:?}], \
         \"positions\": [{}], \"indices\": [{}]}}",
        m.name,
        m.centre[0], m.centre[1], m.centre[2],
        m.extent[0], m.extent[1], m.extent[2],
        positions.join(","),
        indices.join(",")
    )
}

/// Resolve every mesh an `AddToHeightMap` collider references, geometry included.
///
/// Both halves are needed and for different reasons: `m_LocalAABB` sets `Apply`'s cell rectangle
/// (`Collider.bounds` is that box's eight corners through `localToWorld`), and the triangles are what
/// the per-cell raycast runs against. Resolved once per distinct mesh and then copied into every
/// collider that references it, since one prefab's mesh is shared across its instances.
fn resolve_height_meshes(
    prefabs: &mut [(String, ordered::Parts)],
    content: &Path,
    builtin: Option<&Path>,
    cache_dir: &Path,
) -> std::io::Result<(usize, usize)> {
    let (mut file, sections, payload) = cache::open_all(content, cache_dir)?;
    let mut done = (0, 0);
    let Some(section) = sections.first() else { return Ok(done) };
    done = resolve_meshes_in(prefabs, &mut file, &section.sf, base(&section.name), payload, None);
    // Every `WaterBody` collider is Unity's built-in cylinder, which lives in this file and not in
    // any bundle. A plain serialized file with its type trees stripped, so it is read through
    // content.bundle's Mesh tree — the same Unity version wrote both.
    if let Some(path) = builtin {
        let mesh_tree = section.sf.objects.iter().find(|o| o.class_id == CLASS_MESH).map(|o| section.sf.nodes(o));
        let mut file = File::open(path)?;
        let size = file.metadata()?.len();
        let sf = serialized::read(&mut file, 0, size)?;
        let (m, f) = resolve_meshes_in(prefabs, &mut file, &sf, base(&path.to_string_lossy()), None, mesh_tree);
        done = (done.0 + m, done.1 + f);
    }
    // Unresolved colliders drop out of the mesh table, and the port then refuses the whole library.
    let mut unresolved: BTreeMap<String, usize> = BTreeMap::new();
    for key in ordered::wanted_meshes(prefabs) {
        *unresolved.entry(key.0).or_default() += 1;
    }
    for (home, n) in &unresolved {
        eprintln!("{n} wanted mesh(es) in {home} unresolved");
    }
    Ok(done)
}

/// Fill every wanted mesh whose home is `home` from `sf`, reading through `tree` where `sf` carries
/// none. Returns (meshes, colliders filled).
fn resolve_meshes_in(
    prefabs: &mut [(String, ordered::Parts)],
    file: &mut File,
    sf: &SerializedFile,
    home: &str,
    payload: Option<u64>,
    tree: Option<&[rustmap_assets::typetree::Node]>,
) -> (usize, usize) {
    let by_id: BTreeMap<i64, usize> = sf.objects.iter().enumerate().map(|(i, o)| (o.path_id, i)).collect();
    let (mut meshes, mut filled) = (0, 0);
    for key in ordered::wanted_meshes(prefabs).into_iter().filter(|k| k.0.eq_ignore_ascii_case(home)) {
        let Some(object) = by_id.get(&key.1).and_then(|&at| sf.objects.get(at)) else {
            eprintln!("mesh {} not in {home}", key.1);
            continue;
        };
        let nodes = match (sf.nodes(object), tree) {
            ([], Some(tree)) if object.class_id == CLASS_MESH => tree,
            (own, _) => own,
        };
        let resolved = object::read(file, nodes, object.start, object.size, sf.base).and_then(|value| {
            let b = value.get("m_LocalAABB").ok_or_else(|| std::io::Error::other("no m_LocalAABB"))?;
            let aabb = (xyz(b.get("m_Center")), xyz(b.get("m_Extent")));
            let bytes = mesh::vertex_bytes(file, &value, payload, sf.skew)?;
            Ok((aabb, mesh::parse(&value, &bytes)?))
        });
        match resolved {
            Ok((aabb, m)) => {
                filled += ordered::fill_mesh(prefabs, &key, aabb, &m.positions, &m.indices);
                meshes += 1;
            }
            Err(e) => eprintln!("mesh {} in {home}: {e}", key.1),
        }
    }
    (meshes, filled)
}

/// Fill in every mesh AABB whose reference points into `content.bundle`.
///
/// Keyed on the reference's home file, not on the path id alone: ids are unique only within one
/// serialized file, so an id resolved against the wrong file returns some other mesh's box — which
/// would be worse than leaving it unresolved, since a wrong AABB fails the broad phase silently and
/// turns a rejection into an acceptance.
fn resolve_meshes(
    prefabs: &mut [(String, Vec<Volume>)],
    content: &Path,
    cache_dir: &Path,
) -> std::io::Result<usize> {
    let mut bundle = Bundle::open(BufReader::new(File::open(content)?))?;
    let Some(main) = bundle
        .nodes
        .iter()
        .find(|n| !n.name.ends_with(".resS") && !n.name.ends_with(".resource"))
        .map(|n| (n.name.clone(), n.offset, n.size))
    else {
        return Ok(0);
    };
    let cached = cache::path(content, cache_dir);
    if !std::fs::metadata(&cached).map(|m| m.len() > 0).unwrap_or(false) {
        let _ = std::fs::remove_file(&cached);
        bundle.extract_to(&cached)?;
    }
    let mut file = File::open(&cached)?;
    let sf = serialized::read(&mut file, main.1, main.2)?;
    let by_id: BTreeMap<i64, usize> =
        sf.objects.iter().enumerate().map(|(i, o)| (o.path_id, i)).collect();
    let home = base(&main.0).to_string();

    let mut filled = 0;
    for (_, volumes) in prefabs.iter_mut() {
        for v in volumes.iter_mut() {
            let Shape::Mesh { mesh: Some((source, id)), aabb } = &mut v.shape else { continue };
            if aabb.is_some() || *source != home {
                continue;
            }
            let Some(&at) = by_id.get(id) else { continue };
            let Some(object) = sf.objects.get(at) else { continue };
            let Ok(value) = object::read(&mut file, sf.nodes(object), object.start, object.size, sf.base)
            else {
                continue;
            };
            if let Some(b) = value.get("m_LocalAABB") {
                *aabb = Some((xyz(b.get("m_Center")), xyz(b.get("m_Extent"))));
                filled += 1;
            }
        }
    }
    Ok(filled)
}

fn render(prefabs: &[(String, Vec<Volume>)]) -> String {
    // The port refuses a library without this key: an older bake is short the VOLUME_TRIGGERS volumes.
    let mut s = String::from("{\n  \"awakeVolumes\": true,\n  \"prefabs\": [\n");
    for (i, (name, vols)) in prefabs.iter().enumerate() {
        s.push_str(&format!("    {{\n      \"name\": {name:?},\n      \"volumes\": [\n"));
        for (j, v) in vols.iter().enumerate() {
            let m = v.local.iter().map(|f| format!("{f:?}")).collect::<Vec<_>>().join(", ");
            let shape = match &v.shape {
                Shape::FromComponent => "\"component\"".to_string(),
                Shape::Box { center, size } => {
                    format!("{{\"kind\":\"BoxCollider\",\"center\":{center:?},\"size\":{size:?}}}")
                }
                // `{:?}` on an Option renders `Some(1234)`, which is not JSON — the artefact parsed
                // as text right up to the first mesh collider and then did not.
                Shape::Mesh { mesh, aabb } => format!(
                    "{{\"kind\":\"MeshCollider\",\"mesh\":{},\"aabb\":{}}}",
                    mesh.as_ref().map(|(_, id)| id.to_string()).unwrap_or_else(|| "null".into()),
                    match aabb {
                        Some((c, e)) => format!("{{\"center\":{c:?},\"extent\":{e:?}}}"),
                        None => "null".into(),
                    }
                ),
                Shape::Other(c) => format!("{{\"kind\":\"class{c}\"}}"),
            };
            s.push_str(&format!(
                "        {{\"name\":{:?},\"typeValue\":{},\"layer\":{},\"active\":{},\"enabled\":{},\
                 \"center\":{:?},\"size\":{:?},\"local\":[{m}],\"collider\":{shape}}}{}\n",
                v.name,
                v.type_flags,
                v.layer,
                v.active,
                v.enabled,
                v.component_center,
                v.component_size,
                if j + 1 == vols.len() { "" } else { "," }
            ));
        }
        s.push_str(&format!("      ]\n    }}{}\n", if i + 1 == prefabs.len() { "" } else { "," }));
    }
    s.push_str("  ]\n}\n");
    s
}

/// Every `EnvironmentVolume` under `root`, with its transform composed down from the prefab root.
fn walk(
    file: &mut File,
    sf: &SerializedFile,
    by_id: &BTreeMap<i64, usize>,
    names: &BTreeMap<(String, i64), String>,
    node: &str,
    root: i64,
) -> Vec<Volume> {
    let at = |id: i64| by_id.get(&id).and_then(|i| sf.objects.get(*i));
    let mut out = Vec::new();
    // `(id, inherited transform, whether every ancestor is active)`. The third is not optional:
    // `m_IsActive` is Unity's `activeSelf`, and the query filters on `activeInHierarchy` — a volume
    // under an inactive parent is dormant however active its own GameObject is. Recording activeSelf
    // alone marks volumes live that the game does not, and they then reject sites the game accepts.
    let mut stack = vec![(root, transform::IDENTITY, true)];
    // A prefab hierarchy is a tree, but a malformed or self-referencing one would walk forever.
    let mut seen = BTreeSet::new();

    while let Some((id, inherited, ancestors_active)) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(go) = at(id) else { continue };
        if go.class_id != CLASS_GAMEOBJECT {
            continue;
        }
        let Ok(v) = object::read(file, sf.nodes(go), go.start, go.size, sf.base) else { continue };
        let go_name = v.get("m_Name").and_then(Value::as_str).unwrap_or_default().to_string();
        let layer = v.get("m_Layer").and_then(Value::as_i64).unwrap_or(0);
        // activeInHierarchy relative to the PREFAB ROOT, whose own flag is excluded for the same
        // reason its transform is: an asset scene stores its prefabs inactive — that is what the
        // capture's 3651 dormant templates near the origin are — and `World.AddPrefab` activates the
        // root when it instantiates one. Including the root's flag marks all but 7 of 5116 volumes
        // dormant; omitting the ancestor walk entirely marks volumes live that sit under an inactive
        // parent. Both are wrong in opposite directions.
        let active = if id == root {
            true
        } else {
            ancestors_active && v.get("m_IsActive").and_then(Value::as_i64).unwrap_or(0) != 0
        };
        let components: Vec<i64> = v
            .get("m_Component")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|c| c.path("component").and_then(Value::as_pptr)).collect())
            .unwrap_or_default();

        let mut here = inherited;
        let mut volume: Option<(i64, bool, [f32; 3], [f32; 3])> = None;
        let mut trigger: Option<([f32; 3], [f32; 3])> = None;
        let mut shape = Shape::FromComponent;
        for cid in &components {
            let Some(c) = at(*cid) else { continue };
            let Ok(cv) = object::read(file, sf.nodes(c), c.start, c.size, sf.base) else { continue };
            match c.class_id {
                CLASS_TRANSFORM => {
                    // **The prefab root's own Transform is deliberately skipped.** These are asset
                    // SCENES, so each prefab root sits wherever the scene lays it out — composing
                    // that in makes every "local" carry a scene placement, which shows up as a
                    // whole-prefab offset (measured at up to 254 m against a captured lighthouse)
                    // once the port applies a real placement on top. Children of the root start
                    // from identity; every Transform below composes normally.
                    here = if id == root {
                        inherited
                    } else {
                        let local = transform::trs(
                            transform::xyz(cv.get("m_LocalPosition")),
                            transform::xyzw(cv.get("m_LocalRotation")),
                            transform::xyz(cv.get("m_LocalScale")),
                        );
                        transform::multiply(&inherited, &local)
                    };
                    for child in cv.get("m_Children").and_then(Value::as_array).unwrap_or(&[]) {
                        let Some(t) = child.as_pptr() else { continue };
                        let Some(tobj) = at(t) else { continue };
                        let Ok(tv) =
                            object::read(file, sf.nodes(tobj), tobj.start, tobj.size, sf.base)
                        else {
                            continue;
                        };
                        if let Some(child_go) = tv.get("m_GameObject").and_then(Value::as_pptr) {
                            stack.push((child_go, here, active));
                        }
                    }
                }
                CLASS_BOXCOLLIDER => {
                    shape = Shape::Box {
                        center: xyz(cv.get("m_Center")),
                        size: xyz(cv.get("m_Size")),
                    };
                }
                CLASS_MESHCOLLIDER => {
                    let reference = cv.get("m_Mesh").and_then(Value::as_asset_ref);
                    // Only a mesh in THIS file can be resolved here. An external one is left `None`
                    // and the port refuses on it, which is the right way round: a mesh volume with
                    // no bounds is skipped by every query, so guessing would turn a rejection into
                    // an acceptance.
                    let aabb = reference
                        .filter(|r| r.file_id == 0)
                        .and_then(|r| at(r.path_id))
                        .and_then(|m| {
                            let v = object::read(file, sf.nodes(m), m.start, m.size, sf.base).ok()?;
                            let b = v.get("m_LocalAABB")?;
                            Some((xyz(b.get("m_Center")), xyz(b.get("m_Extent"))))
                        });
                    shape = Shape::Mesh {
                        mesh: reference.map(|r| {
                            let home = if r.file_id == 0 {
                                node.to_string()
                            } else {
                                sf.externals
                                    .get(r.file_id as usize - 1)
                                    .map(|e| base(e).to_string())
                                    .unwrap_or_default()
                            };
                            (home, r.path_id)
                        }),
                        aabb,
                    };
                }
                CLASS_SPHERECOLLIDER | CLASS_CAPSULECOLLIDER => shape = Shape::Other(c.class_id),
                CLASS_MONOBEHAVIOUR => {
                    let Some(r) = cv.get("m_Script").and_then(Value::as_asset_ref) else { continue };
                    let home = if r.file_id == 0 {
                        node.to_string()
                    } else {
                        sf.externals
                            .get(r.file_id as usize - 1)
                            .map(|e| base(e).to_string())
                            .unwrap_or_default()
                    };
                    let class = names.get(&(home, r.path_id)).map(String::as_str);
                    if class == Some("EnvironmentVolume") {
                        volume = Some((
                            cv.get("Type").and_then(Value::as_i64).unwrap_or(0),
                            cv.get("m_Enabled").and_then(Value::as_i64).unwrap_or(1) != 0,
                            xyz(cv.get("Center")),
                            xyz(cv.get("Size")),
                        ));
                    } else if class.is_some_and(|c| VOLUME_TRIGGERS.contains(&c)) {
                        trigger = Some((xyz(cv.get("Center")), xyz(cv.get("Size"))));
                    }
                }
                _ => {}
            }
        }
        // See VOLUME_TRIGGERS: Awake runs only on an active GameObject, so a dormant trigger adds nothing.
        let volume = volume.or_else(|| {
            let (center, size) = trigger.filter(|_| active)?;
            Some((ENVIRONMENT_TYPE_UNDERGROUND, true, center, size))
        });
        if let Some((type_flags, enabled, center, size)) = volume {
            out.push(Volume {
                local: here,
                name: go_name,
                type_flags,
                layer,
                active,
                enabled,
                component_center: center,
                component_size: size,
                shape,
            });
        }
    }
    out
}
