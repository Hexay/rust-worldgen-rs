//! Monument list entries and the lab/lake/oasis/canyon sections: the blacklist (class A), the
//! stage and prefab field writes (class B, [`super::super::overrides`]) and the post-ops (class C).

use crate::formats::json::Value;

use super::super::monument::{DistanceRule, Monument};
use super::super::{adapt, biomes};
use super::super::overrides::{folder_of, prefab_addressable, stage_of, Merge};
use super::super::post::{CustomPrefabSwap, IMPLEMENTED};
use super::super::read::pointer;
use super::super::schema::{CustomMapSettings, Lab};
use super::{Translator, CANYONS, LAKES, OASES};

const TIER_BITS: [(&str, i64); 3] = [("Tier0", 1), ("Tier1", 2), ("Tier2", 4)];
const UNDERWATER_LABS: &str = "monument/underwater_lab";

impl Translator<'_> {
    pub(super) fn monument(&mut self, at: &str, m: &Monument) {
        let field = |path: &str| path.split('/').fold(at.to_string(), |at, key| pointer(&at, key));
        let paths = m.kind.as_deref().map(super::super::prefabs::blocking).unwrap_or_default();
        if m.blocked {
            self.reject(&field("blocked"), paths.is_empty());
            paths.iter().for_each(|entry| self.block(entry));
        }
        let addressable = !paths.is_empty() && paths.iter().all(|p| prefab_addressable(p));
        if m.desired {
            self.prefab_write(&field("desired"), addressable, paths, "PrefabParameters", "Priority", Value::String("Highest".into()));
        }
        // Rejections stay in document order: preferences, distanceRules, amount, spacing.
        self.biomes(m, addressable, paths);
        self.tiers(m, addressable, paths);
        self.distance_rules(&m.distance_rules, &|target| Some(target) == m.kind.as_deref(), single_folder(paths).and_then(stage_of));
        if let Some(amount) = m.amount {
            self.prefab_write(&field("amount"), addressable, paths, "PrefabParameters", "Count", Value::Number(amount.into()));
        }
        if let Some(spacing) = m.spacing {
            let stage = single_folder(paths).filter(|f| *f == "monument/roadside" || *f == "monument/lighthouse").and_then(stage_of);
            let written = stage.map(|(kind, folder)| self.writes.stage(kind, folder, "MinDistanceSameType", Value::Number(spacing.into()), Merge::Min));
            self.reject(&field("spacing"), !matches!(written, Some(Ok(()))));
        }
        self.reject(&field("biomePreference/enabled"), m.biome_preference);
        self.reject(&field("position/enabled"), m.position);
        for (i, mode) in m.placements.iter().enumerate() {
            self.reject(&pointer(&field("placements"), &i.to_string()), m.desired && mode != "Anywhere");
        }
        self.post_ops(m, &field);
    }

    fn prefab_write(&mut self, at: &str, addressable: bool, paths: &[&str], component: &str, member: &str, value: Value) {
        self.reject(at, !addressable);
        if addressable {
            paths.iter().for_each(|path| self.writes.prefab(path, component, member, value.clone()));
        }
    }

    /// `MonumentInfo.Tier`: the Wanted tiers when any is Wanted, otherwise every tier but the
    /// NotWanted ones. A mask with no tier left is refused, as is a missing `tierType`.
    fn tiers(&mut self, m: &Monument, addressable: bool, paths: &[&str]) {
        let tiers: Vec<_> = m.preferences.iter().filter(|p| p.tier && p.selection != "NoPreference").collect();
        let Some(first) = tiers.first() else { return };
        let bit = |name: &Option<String>| TIER_BITS.iter().find(|(n, _)| Some(*n) == name.as_deref()).map(|(_, b)| *b);
        let pick = |selection: &str| tiers.iter().filter(|p| p.selection == selection).filter_map(|p| bit(&p.kind)).fold(0, |m, b| m | b);
        let wanted = pick("Wanted");
        let mask = if wanted != 0 { wanted } else { 7 & !pick("NotWanted") };
        let bad = mask == 0 || tiers.iter().any(|p| p.kind.is_none());
        self.prefab_write(&pointer(&first.at, "selection"), addressable && !bad, paths, "MonumentInfo", "Tier", Value::Number(mask as f64));
    }

    /// Every `TerrainFilter`'s `Filter.BiomeType`, see [`biomes`]. Refused, at the first set
    /// preference, wherever a path has no mask to rewrite or a preference names no biome.
    fn biomes(&mut self, m: &Monument, addressable: bool, paths: &[&str]) {
        let set: Vec<_> = m.preferences.iter().filter(|p| !p.tier && p.selection != "NoPreference").collect();
        let Some(first) = set.first() else { return };
        let pick = |selection: &str| set.iter().filter(|p| p.selection == selection).filter_map(|p| p.kind.as_deref().and_then(biomes::bit)).fold(0, |m, b| m | b);
        let (wanted, not_wanted) = (pick("Wanted"), pick("NotWanted"));
        let masks: Option<Vec<_>> = paths.iter().map(|p| biomes::mask(p, folder_of(p), wanted, not_wanted)).collect();
        let at = pointer(&first.at, "selection");
        match masks {
            Some(masks) if addressable && set.iter().all(|p| p.kind.is_some()) => {
                for (path, mask) in paths.iter().zip(masks) {
                    self.writes.prefab(path, "TerrainFilter", "Filter.BiomeType", Value::Number(mask as f64));
                }
            }
            _ => self.reject(&at, true),
        }
    }

    /// Only a rule targeting the entry's own type, with a whole-metre `minDistance` and no
    /// `maxDistance`, has a game field: the stage-wide `MinDistanceSameType`, which also binds every
    /// other monument of that stage to its own folder-mates.
    fn distance_rules(&mut self, rules: &[DistanceRule], own: &dyn Fn(&str) -> bool, stage: Option<(&str, &str)>) {
        for rule in rules {
            let own = rule.target.as_deref().is_some_and(own);
            let min = rule.min.filter(|d| d.fract() == 0.0 && rule.max.is_none());
            let written = match (own, min, stage) {
                (true, Some(min), Some((kind, folder))) => self.writes.stage(kind, folder, "MinDistanceSameType", Value::Number(min), Merge::Equal),
                _ => Err(()),
            };
            self.reject(&rule.at, written.is_err());
        }
    }

    fn post_ops(&mut self, m: &Monument, field: &dyn Fn(&str) -> String) {
        let type_at = field("type");
        for (i, rule) in m.nearby_prefab_rules.iter().enumerate() {
            self.post.thinning.push(rule.clone());
            let at = pointer(&field("nearbyPrefabRules"), &i.to_string());
            if self.post_op(&at, IMPLEMENTED.thinning) {
                self.adapted(&at, &type_at, adapt::thin(rule));
            }
        }
        if let Some(flatten) = &m.flatten {
            self.post.flatten.push(flatten.clone());
            if self.post_op(&field("flattenTerrain/enabled"), IMPLEMENTED.flatten) {
                self.adapted(&field("flattenTerrain"), &type_at, adapt::flatten(flatten));
            }
        }
        if let Some(id) = &m.custom_prefab {
            let swap = CustomPrefabSwap { monument: m.kind.clone().unwrap_or_default(), id: id.clone() };
            if self.post_op(&field("customPrefab/enabled"), IMPLEMENTED.custom_prefabs) {
                let converted = adapt::custom_prefab(&swap, self.ctx.custom_prefabs.as_deref());
                self.adapted(&field("customPrefab"), &type_at, converted);
            }
            self.post.custom_prefabs.push(swap);
        }
    }

    pub(super) fn labs(&mut self, s: &CustomMapSettings) {
        if let Some(lab) = &s.underwater_labs {
            if self.lab(&pointer("", "underwaterLabsConfiguration"), lab, UNDERWATER_LABS) {
                self.raw.underwater_labs = false;
            }
            // The section has no `type`: every lab type is its own, all in the one folder.
            let lab_type = |target: &str| single_folder(super::super::prefabs::blocking(target)) == Some(UNDERWATER_LABS);
            self.distance_rules(&lab.distance_rules, &lab_type, stage_of(UNDERWATER_LABS));
        }
        for (key, lab, folder) in [
            ("/lakesConfiguration", &s.lakes, LAKES),
            ("/oasesConfiguration", &s.oases, OASES),
            ("/canyonsConfiguration", &s.canyons, CANYONS),
        ] {
            if lab.as_ref().is_some_and(|lab| self.lab(key, lab, folder.trim_end_matches('/'))) {
                self.block(folder);
            }
        }
    }

    /// Whether the feature is switched off. `Wanted` places it at any map size (`MinWorldSize 0`)
    /// and, with `minAmount == maxAmount`, exactly that `TargetCount`; a range would be a roll the
    /// game has no field for, and is refused.
    fn lab(&mut self, at: &str, lab: &Lab, folder: &str) -> bool {
        let generate = lab.generate.as_deref().unwrap_or("NoPreference");
        if lab.blocked || generate == "NotWanted" {
            return true;
        }
        if generate == "Wanted" {
            let ok = match (lab.min_amount, lab.max_amount) {
                (None, None) => Ok(()),
                (Some(n), Some(m)) if n == m && n > 0 => self.writes.stage("PlaceMonuments", folder, "TargetCount", Value::Number(n.into()), Merge::Equal),
                _ => Err(()),
            };
            let forced = if folder == UNDERWATER_LABS { Ok(()) } else { self.writes.force("PlaceMonuments", Some(folder)) };
            self.reject(&pointer(at, "minAmount"), ok.is_err() || forced.is_err());
        }
        false
    }
}

/// The one folder every path is in, or `None` when the type spans folders.
fn single_folder<'a>(paths: &[&'a str]) -> Option<&'a str> {
    let first = folder_of(paths.first()?);
    paths.iter().all(|p| folder_of(p) == first).then_some(first)
}
