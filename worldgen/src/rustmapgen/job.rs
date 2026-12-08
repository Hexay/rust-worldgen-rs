//! Reads a `job.json` into what [`super::translate`] maps. A key is refused exactly when the mod's
//! patch for it would change the map and the port has no model of that change, so the values
//! `recipe.py` writes for "leave the game alone" pass.

use crate::formats::json::Value;

use super::Refusal;

/// The mod's `StepRule`: a negative member leaves the stage's own value.
#[derive(Clone, Copy, Debug)]
pub(super) struct Step {
    pub count: i64,
    pub min_world_size: i64,
    pub distance_same: i64,
    pub distance_other: i64,
}

const KEEP: Step = Step { count: -1, min_world_size: -1, distance_same: -1, distance_other: -1 };

pub(super) struct Job {
    pub ring: i64,
    pub railside: i64,
    pub road_ring: i64,
    /// Prefab path fragment → `MonumentInfo.MinWorldSize`, in document order.
    pub min_world_size: Vec<(String, i64)>,
    /// Prefab path fragment → raw `PrefabPriority`; `First` is `Highest + 1`.
    pub priority: Vec<(String, i64)>,
    pub steps: Vec<(String, Step)>,
    pub relax: f32,
    pub jungle: f32,
}

impl Job {
    /// The mod's `State.Rule`: the step's own folder, else the first comma-separated part with a rule.
    pub fn step(&self, folder: &str) -> Step {
        let find = |key: &str| self.steps.iter().find(|(k, _)| k == key).map(|(_, s)| *s);
        find(folder).or_else(|| folder.split(',').find_map(find)).unwrap_or(KEEP)
    }
}

const PRIORITIES: [&str; 6] = ["Lowest", "Low", "Default", "High", "Highest", "First"];

/// The job, plus the RFC 6901 pointers of every key the port cannot reproduce.
pub(super) fn parse(root: &Value) -> Result<(Job, Vec<String>), Refusal> {
    let Value::Object(members) = root else { return Err(invalid("", "an object")) };
    let mut job = Job {
        ring: -1,
        railside: -1,
        road_ring: -1,
        min_world_size: Vec::new(),
        priority: Vec::new(),
        steps: Vec::new(),
        relax: 1.0,
        jungle: -1.0,
    };
    let mut unsupported = Vec::new();
    for (key, value) in members {
        let at = format!("/{key}");
        match key.as_str() {
            "Out" => drop(string(value, &at)?),
            "RingMinWorldSize" => job.ring = int(value, &at)?,
            "RailsideMinWorldSize" => job.railside = int(value, &at)?,
            "RoadRingMinWorldSize" => job.road_ring = int(value, &at)?,
            "MonumentMinWorldSize" => {
                job.min_world_size = entries(value, &at)?.map(|(k, v)| Ok((k.clone(), int(v, &child(&at, k))?))).collect::<Result<_, _>>()?;
            }
            "MonumentPriority" => {
                for (fragment, name) in entries(value, &at)? {
                    let name = string(name, &child(&at, fragment))?;
                    match PRIORITIES.iter().position(|p| *p == name) {
                        Some(raw) => job.priority.push((fragment.clone(), raw as i64)),
                        // The mod skips a name `Enum.TryParse` rejects; refusing keeps a typo visible.
                        None => unsupported.push(child(&at, fragment)),
                    }
                }
            }
            "Steps" => {
                for (folder, rule) in entries(value, &at)? {
                    job.steps.push((folder.clone(), step(rule, &child(&at, folder), &mut unsupported)?));
                }
            }
            "RelaxDistances" => job.relax = float(value, &at)?,
            "BiomeJungle" => job.jungle = float(value, &at)?,
            "CentreMonument" => refuse_if(&mut unsupported, key,!string(value, &at)?.is_empty()),
            // Read only for the centre monument, which is refused above.
            "CentreStart" | "CentreGrow" => drop(float(value, &at)?),
            "CentreAnyTier" => drop(boolean(value, &at)?),
            "LandShare" => refuse_if(&mut unsupported, key,float(value, &at)? > 0.0),
            "CoastLift" => refuse_if(&mut unsupported, key,float(value, &at)?.abs() > 0.001),
            "HeightScale" => refuse_if(&mut unsupported, key,!approximately(float(value, &at)?, 1.0)),
            "MiddlePlateau" => refuse_if(&mut unsupported, key,float(value, &at)? > 1.0),
            "HeightProfile" | "SeaDepths" | "SeaShares" => refuse_if(&mut unsupported, key,!floats(value, &at)?.is_empty()),
            // Read only while one of the land keys above changes the height map.
            "CoastFade" | "ReliefRadius" | "ReliefKeep" => drop(float(value, &at)?),
            "LoadTest" => refuse_if(&mut unsupported, key,boolean(value, &at)?),
            _ => refuse_if(&mut unsupported, key,true),
        }
    }
    Ok((job, unsupported))
}

fn refuse_if(unsupported: &mut Vec<String>, key: &str, changes: bool) {
    if changes {
        unsupported.push(format!("/{key}"));
    }
}

fn step(rule: &Value, at: &str, unsupported: &mut Vec<String>) -> Result<Step, Refusal> {
    let mut step = KEEP;
    for (member, value) in entries(rule, at)? {
        let slot = match member.as_str() {
            "Count" => &mut step.count,
            "MinWorldSize" => &mut step.min_world_size,
            "DistanceSame" => &mut step.distance_same,
            "DistanceOther" => &mut step.distance_other,
            _ => {
                unsupported.push(child(at, member));
                continue;
            }
        };
        *slot = int(value, &child(at, member))?;
    }
    Ok(step)
}

/// Unity's `Mathf.Approximately`.
pub(super) fn approximately(a: f32, b: f32) -> bool {
    (b - a).abs() < (1e-6 * a.abs().max(b.abs())).max(f32::from_bits(1) * 8.0)
}

fn entries<'a>(value: &'a Value, at: &str) -> Result<impl Iterator<Item = (&'a String, &'a Value)>, Refusal> {
    match value {
        Value::Object(map) => Ok(map.iter()),
        _ => Err(invalid(at, "an object")),
    }
}

fn int(value: &Value, at: &str) -> Result<i64, Refusal> {
    match value.number() {
        Some(n) if n.fract() == 0.0 && (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&n) => Ok(n as i64),
        _ => Err(invalid(at, "an int")),
    }
}

/// Newtonsoft reads a `float` member as a double and narrows it.
fn float(value: &Value, at: &str) -> Result<f32, Refusal> {
    value.f32().ok_or_else(|| invalid(at, "a number"))
}

fn floats(value: &Value, at: &str) -> Result<Vec<f32>, Refusal> {
    match value {
        Value::Array(items) => items.iter().enumerate().map(|(i, v)| float(v, &format!("{at}/{i}"))).collect(),
        _ => Err(invalid(at, "an array")),
    }
}

fn string<'a>(value: &'a Value, at: &str) -> Result<&'a str, Refusal> {
    value.string().ok_or_else(|| invalid(at, "a string"))
}

fn boolean(value: &Value, at: &str) -> Result<bool, Refusal> {
    value.bool().ok_or_else(|| invalid(at, "a bool"))
}

fn child(at: &str, key: &str) -> String {
    format!("{at}/{}", key.replace('~', "~0").replace('/', "~1"))
}

fn invalid(at: &str, wanted: &str) -> Refusal {
    Refusal::Invalid(format!("{} must be {wanted}", if at.is_empty() { "the document" } else { at }))
}
