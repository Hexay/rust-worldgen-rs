//! `worldgen-lab cook-convex --input BAKE/height_maps.json` — PhysX's own convex cooking (`--features
//! physx`) over every mesh a convex `MeshCollider` uses, written beside the bake as
//! `convex_hulls.json`. The stage reads only that file; see `worldgen::unity::physx::convex`.

use std::fmt::Write as _;

use worldgen::formats::bake::fields;
use worldgen::formats::json::{self, Value};
use worldgen::unity::physx::convex::{self, Cooking};
use worldgen::unity::Vec3;

use super::args::Args;
use super::common::fail;

pub fn run(args: &Args) -> usize {
    let Some(path) = args.input.clone() else { fail("cook-convex needs --input BAKE/height_maps.json") };
    if !cfg!(feature = "physx") {
        fail("cook-convex compiles PhysX's cooking: build with --features physx and PHYSX_SRC set");
    }
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| fail(&format!("{}: {e}", path.display())));
    let root = json::parse(&text).unwrap_or_else(|e| fail(&format!("{}: {e}", path.display())));

    let mut ids: Vec<String> = Vec::new();
    for prefab in root.get("prefabs").map(Value::array).unwrap_or_default() {
        for key in ["objects", "waterObjects"] {
            for object in prefab.get(key).map(Value::array).unwrap_or_default() {
                let Some(collider) = object.get("collider") else { continue };
                if !matches!(collider.get("convex"), Some(Value::Bool(true))) {
                    continue;
                }
                if let Some(id) = collider.get("mesh").and_then(Value::string) {
                    if !ids.iter().any(|known| known == id) {
                        ids.push(id.to_string());
                    }
                }
            }
        }
    }

    let mut out = String::from("{");
    let mut failures = 0;
    for (n, id) in ids.iter().enumerate() {
        let Some(entry) = root.get("meshes").and_then(|m| m.get(id)) else {
            eprintln!("mesh {id}: not in the bake's mesh table");
            failures += 1;
            continue;
        };
        let points: Vec<Vec3> = entry.get("vertices").map(Value::array).unwrap_or_default().iter().map(|v| fields::vec3(Some(v))).collect();
        let Some(hull) = convex::cook_physx(&points, Cooking::default()) else {
            eprintln!("mesh {id}: PhysX refused to cook {} points", points.len());
            failures += 1;
            continue;
        };
        println!("mesh {id}: {} points -> {} planes, {} hull vertices", points.len(), hull.planes.len(), hull.vertices.len());
        let planes: Vec<String> = hull.planes.iter().map(|p| format!("[{:?},{:?},{:?},{:?}]", p[0], p[1], p[2], p[3])).collect();
        let vertices: Vec<String> = hull.vertices.iter().map(|v| format!("[{:?},{:?},{:?}]", v.x, v.y, v.z)).collect();
        let _ = write!(
            out,
            "{}\n\"{id}\":{{\"planes\":[{}],\"vertices\":[{}]}}",
            if n == 0 { "" } else { "," },
            planes.join(","),
            vertices.join(",")
        );
    }
    out.push_str("\n}\n");
    let target = path.with_file_name("convex_hulls.json");
    std::fs::write(&target, out).unwrap_or_else(|e| fail(&format!("{}: {e}", target.display())));
    println!("{} convex meshes -> {}", ids.len() - failures, target.display());
    failures
}
