#[cfg(feature = "physx")]
const INCLUDES: &[&str] = &[
    "pxshared/include",
    "physx/include",
    "physx/source/common/src",
    "physx/source/geomutils/src/intersection",
    "physx/source/foundation/include",
    "physx/source/common/include",
    "physx/source/physxcooking/src",
];

const TEST_INPUTS: &[(&str, &[&str])] = &[
    ("traces", &["MAPX_TRACES"]),
    (
        "bakes",
        &[
            "MAPX_HEIGHT_MAPS",
            "MAPX_PATH_MESHES",
            "MAPX_FOOTPRINTS",
            "MAPX_ENV_VOLUMES",
            "MAPX_DUNGEON_PARTS",
            "MAPX_PATH_CONNECTS",
        ],
    ),
    ("procobj_replay", &["MAPX_PROCOBJ_REPLAY"]),
    ("procobj_water", &["MAPX_PROCOBJ_WATER_CAPTURE"]),
];

fn main() {
    // Where the sources live, so a run can tell whether the binary predates them. See
    // `src/freshness.rs`. Without the rerun-if-changed the stamp survives a source edit and the
    // check reads its own stale value — the failure it exists to catch.
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    println!("cargo:rustc-env=MAPX_SRC_DIR={}", src.display());
    println!("cargo:rerun-if-changed=src");

    // A test that reads one of these is `ignore`d unless it is named at build time; see `src/testkit.rs`.
    for (cfg, vars) in TEST_INPUTS {
        println!("cargo:rustc-check-cfg=cfg({cfg})");
        for var in *vars {
            println!("cargo:rerun-if-env-changed={var}");
        }
        if vars.iter().all(|var| std::env::var_os(var).is_some()) {
            println!("cargo:rustc-cfg={cfg}");
        }
    }

    println!("cargo:rerun-if-changed=physx/convex.cpp");
    println!("cargo:rerun-if-env-changed=PHYSX_SRC");

    #[cfg(feature = "physx")]
    {
        let src = std::env::var("PHYSX_SRC")
            .expect("--features physx needs PHYSX_SRC=<checkout of NVIDIAGameWorks/PhysX @ 4.1>");
        let root = std::path::Path::new(&src);

        // Convex cooking, `physx/convex.cpp`. `PX_COOKING` is required by the cooking headers;
        // PxPreprocessor.h refuses to compile unless exactly one of NDEBUG/_DEBUG is set.
        let mut convex = cc::Build::new();
        for dir in INCLUDES.iter().chain(CONVEX_INCLUDES) {
            convex.include(root.join(dir));
        }
        convex.cpp(true).file("physx/convex.cpp");
        for file in CONVEX_SOURCES {
            convex.file(root.join(file));
        }
        convex
            .define("NDEBUG", None)
            .define("PX_PHYSX_STATIC_LIB", None)
            .define("PX_COOKING", None)
            // PhysX's own source is not warning-clean under /W4 and it is not ours to fix.
            .warnings(false)
            .compile("physxconvex");
    }
}

#[cfg(feature = "physx")]
const CONVEX_INCLUDES: &[&str] = &[
    "physx/source/physxcooking/src/convex",
    "physx/source/physxcooking/src/mesh",
    "physx/source/geomutils/include",
    "physx/source/geomutils/src",
    "physx/source/geomutils/src/convex",
    "physx/source/geomutils/src/common",
    "physx/source/geomutils/src/hf",
    "physx/source/geomutils/src/mesh",
    "physx/source/geomutils/src/gjk",
    "physx/source/geomutils/src/pcm",
    "physx/source/geomutils/src/contact",
    "physx/source/geomutils/src/distance",
    "physx/source/geomutils/src/sweep",
    "physx/source/geomutils/src/ccd",
    "physx/source/foundation/include",
    "physx/source/foundation/include/windows",
];

#[cfg(feature = "physx")]
const CONVEX_SOURCES: &[&str] = &[
    "physx/source/physxcooking/src/convex/QuickHullConvexHullLib.cpp",
    "physx/source/physxcooking/src/convex/ConvexHullLib.cpp",
    "physx/source/physxcooking/src/convex/ConvexHullUtils.cpp",
    "physx/source/physxcooking/src/convex/ConvexHullBuilder.cpp",
    "physx/source/physxcooking/src/convex/ConvexPolygonsBuilder.cpp",
    "physx/source/physxcooking/src/convex/ConvexMeshBuilder.cpp",
    "physx/source/physxcooking/src/convex/BigConvexDataBuilder.cpp",
    "physx/source/physxcooking/src/convex/VolumeIntegration.cpp",
    "physx/source/physxcooking/src/MeshCleaner.cpp",
    "physx/source/physxcooking/src/Quantizer.cpp",
    "physx/source/physxcooking/src/CookingUtils.cpp",
    "physx/source/physxcooking/src/Adjacencies.cpp",
    "physx/source/physxcooking/src/EdgeList.cpp",
    "physx/source/geomutils/src/GuSerialize.cpp",
    "physx/source/geomutils/src/GuBox.cpp",
    "physx/source/geomutils/src/GuInternal.cpp",
    "physx/source/geomutils/src/convex/GuBigConvexData.cpp",
    "physx/source/common/src/CmRadixSort.cpp",
    "physx/source/common/src/CmRadixSortBuffered.cpp",
    "physx/source/foundation/src/PsAllocator.cpp",
    "physx/source/foundation/src/PsAssert.cpp",
    "physx/source/foundation/src/PsFoundation.cpp",
    "physx/source/foundation/src/PsMathUtils.cpp",
    "physx/source/foundation/src/PsString.cpp",
    "physx/source/foundation/src/PsTempAllocator.cpp",
    "physx/source/foundation/src/PsUtilities.cpp",
    "physx/source/foundation/src/windows/PsWindowsAtomic.cpp",
    "physx/source/foundation/src/windows/PsWindowsCpu.cpp",
    "physx/source/foundation/src/windows/PsWindowsFPU.cpp",
    "physx/source/foundation/src/windows/PsWindowsMutex.cpp",
    "physx/source/foundation/src/windows/PsWindowsPrintString.cpp",
    "physx/source/foundation/src/windows/PsWindowsSList.cpp",
    "physx/source/foundation/src/windows/PsWindowsSync.cpp",
    "physx/source/foundation/src/windows/PsWindowsThread.cpp",
    "physx/source/foundation/src/windows/PsWindowsTime.cpp",
];
