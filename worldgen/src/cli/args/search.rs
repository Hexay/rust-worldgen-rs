//! The flags `search`, `generate --progress` and `worldgen-lab reuse` add, kept apart from the
//! common `Args` so the shared parser does not grow a field per command.

use std::path::PathBuf;

pub(super) const SEARCH_USAGE: &str = "  worldgen search  --size N --seeds A..B --schedule TRACEDIR --filter FILE.json [--rules TRACEDIR]
                    [--jobs J] [--out hits.jsonl] [--maps DIR] [--recycle N]

  search runs `generate` over a seed range and keeps the seeds the filter accepts. Each filter term
  is evaluated at the first stage boundary where it is decidable, and a candidate that fails one is
  abandoned there — the funnel is the point. --seeds takes `A..B` (both ends included), a list
  `A,B,C`, or a mix. --jobs worker processes run at once (default: one per ~1 GB of a size-4500 map
  that fits, at most one per core); each worker handles --recycle seeds and then exits, 0 meaning
  never. --out gets one JSON line per hit and a final summary line; --maps writes each hit's .map.
  Filter format and the decision table: docs/guides/SEED-SEARCH.md.

  `generate --progress jsonl` writes one JSON object per line to STDERR: a `stage` event as each
  stage starts, then `done` (with the .map path, or null) or `error`. Other stderr lines are not
  JSON; skip them.";

/// `A..B` is inclusive at both ends — a seed range is a set of candidates, not an iterator bound.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seeds(pub Vec<(u32, u32)>);

impl Seeds {
    pub fn parse(text: &str) -> Result<Seeds, String> {
        let bad = || format!("--seeds {text}: want A..B, A,B,C or a mix");
        let mut ranges = Vec::new();
        for item in text.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let range = match item.split_once("..") {
                Some((a, b)) => {
                    let a: u32 = a.parse().map_err(|_| bad())?;
                    let b: u32 = b.trim_start_matches('=').parse().map_err(|_| bad())?;
                    if b < a {
                        return Err(bad());
                    }
                    (a, b)
                }
                None => {
                    let n = item.parse().map_err(|_| bad())?;
                    (n, n)
                }
            };
            ranges.push(range);
        }
        if ranges.is_empty() {
            return Err(bad());
        }
        Ok(Seeds(ranges))
    }

    pub fn count(&self) -> u64 {
        self.0.iter().map(|(a, b)| u64::from(b - a) + 1).sum()
    }

    pub fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        self.0.iter().flat_map(|&(a, b)| a..=b)
    }
}

#[derive(Default)]
pub struct SearchArgs {
    pub seeds: Option<Seeds>,
    pub filter: Option<PathBuf>,
    /// 0 is "choose from memory and cores".
    pub jobs: usize,
    /// `generate --progress jsonl`.
    pub progress: bool,
    pub maps: Option<PathBuf>,
    /// Seeds per worker process before it exits; `None` takes the default in `search::pool`.
    pub recycle: Option<usize>,
}

impl SearchArgs {
    /// Whether `flag` is one of these; `value` yields its argument.
    pub fn take(&mut self, flag: &str, value: &mut dyn FnMut() -> Result<String, String>) -> Result<bool, String> {
        match flag {
            "--seeds" => self.seeds = Some(Seeds::parse(&value()?)?),
            "--filter" => self.filter = Some(PathBuf::from(value()?)),
            "--jobs" => self.jobs = value()?.parse().map_err(|_| "--jobs must be an integer")?,
            "--maps" => self.maps = Some(PathBuf::from(value()?)),
            "--recycle" => {
                self.recycle = Some(value()?.parse().map_err(|_| "--recycle must be an integer")?)
            }
            "--progress" => match value()?.as_str() {
                "jsonl" => self.progress = true,
                other => return Err(format!("--progress {other}: the only format is jsonl")),
            },
            _ => return Ok(false),
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::Seeds;

    #[test]
    fn ranges_are_inclusive_and_lists_mix() {
        let seeds = Seeds::parse("5..7,12345, 9..=9").unwrap();
        assert_eq!(seeds.iter().collect::<Vec<_>>(), vec![5, 6, 7, 12345, 9]);
        assert_eq!(seeds.count(), 5);
        assert!(Seeds::parse("7..5").is_err());
        assert!(Seeds::parse("").is_err());
    }
}
