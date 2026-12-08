use crate::prefab::assetrules::{AssetRules, LoadedPrefab};
use crate::prefab::terrainfootprint::Footprint;
use crate::prefab::terrainplacement::bake::{self, Textures};
use crate::prefab::terrainplacement::TerrainPlacement;

use super::objects::{BasicObject, PathObject, SideObject};

/// Every folder any of the stage's objects names, loaded once. `Prefab.Load` caches in-game and
/// draws no randomness, so loading eagerly changes nothing observable.
pub(crate) struct Library {
    folders: std::collections::BTreeMap<String, Vec<LoadedPrefab>>,
}

impl Library {
    pub(super) fn new(
        rules: &AssetRules,
        start: &[BasicObject],
        end: &[BasicObject],
        side: &[SideObject],
        along: &[PathObject],
        config: &crate::runtime::config::WorldConfig,
    ) -> Result<Self, String> {
        let mut folders = std::collections::BTreeMap::new();
        let names = start
            .iter()
            .map(|o| &o.folder)
            .chain(end.iter().map(|o| &o.folder))
            .chain(side.iter().map(|o| &o.folder))
            .chain(along.iter().map(|o| &o.folder));
        for folder in names {
            if folder.is_empty() || folders.contains_key(folder) {
                continue;
            }
            // `PathList.SpawnObject` gates on `ApplyDecorComponents`, `ApplyTerrainAnchors` and (27148878)
            // the height-blend and footprint checks in `spawn.rs`. It never calls ApplyTerrainFilters/Checks/WaterChecks, so a
            // prefab carrying those is fine here. `terrainPlacements` is not a gate at all — it is
            // the texture-backed half of the write, and it goes through the bake.
            let loaded = crate::prefab::assetrules::load_folder(
                rules,
                folder,
                true,
                &[
                    "terrainAnchors",
                    "decorComponents",
                    "terrainPlacements",
                    "terrainFilters",
                    "terrainChecks",
                    "waterChecks",
                    "environmentVolumeChecks",
                ],
                config,
            )?;
            folders.insert(folder.clone(), loaded);
        }
        Ok(Library { folders })
    }

    /// The folders this stage declares, which is how the dump is filtered for its truth.
    pub(crate) fn folders(&self) -> Vec<String> {
        self.folders.keys().map(|f| f.trim_matches('/').to_lowercase()).collect()
    }

    pub(crate) fn get(&self, folder: &str) -> &[LoadedPrefab] {
        self.folders.get(folder).map(Vec::as_slice).unwrap_or(&[])
    }

    /// The `TerrainFootprint` of every prefab that carries one, by id. Refuses without
    /// `MAPX_FOOTPRINTS`, as the placers do.
    pub(super) fn footprints(
        &self,
        bakes: &crate::runtime::inputs::Bakes,
    ) -> Result<std::collections::HashMap<u32, Footprint>, String> {
        let library = crate::prefab::terrainfootprint::bake::load(bakes.footprints.as_deref())?;
        Ok(self
            .folders
            .values()
            .flatten()
            .filter_map(|prefab| Some((prefab.id, library.find(&prefab.name)?.clone())))
            .collect())
    }

    /// The bake, loaded for every texture any prefab this stage can spawn will read.
    ///
    /// Loaded once for the stage rather than per spawn: the substation maps are 1025² and a road
    /// can spawn a dozen of them. A stage whose prefabs are all modifier-only never opens the
    /// artefact at all, which is what keeps the other eight runnable without one.
    pub(super) fn textures(&self, bakes: &crate::runtime::inputs::Bakes) -> Result<Textures, String> {
        let wanted: Vec<(&str, &str)> = self
            .folders
            .values()
            .flatten()
            .flat_map(|prefab| prefab.placements.iter())
            .flat_map(TerrainPlacement::required_guids)
            .collect();
        if wanted.is_empty() {
            return Ok(Textures::default());
        }
        let artefact = bake::artefact(bakes)?;
        if !artefact.exists() {
            return Err(format!(
                "no bake at {} — build one with tools/placementbake, see docs/guides/PLACEMENT-BAKE.md",
                artefact.display()
            ));
        }
        Textures::load(&artefact, &wanted)
    }
}
