//! usage: manifest <content.bundle> --guids out.tsv --pool out.tsv [--cache dir]
//!
//! Extracts `Assets/manifest.asset` — the game's own guid -> path and StringPool id -> path
//! tables. See `rustmap_assets::manifest`.

use rustmap_assets::manifest::Manifest;
use std::path::{Path, PathBuf};

fn main() -> std::io::Result<()> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let flag = |n: &str| argv.iter().position(|s| s == n).and_then(|i| argv.get(i + 1)).cloned();
    let (Some(bundle), Some(guids), Some(pool)) =
        (argv.first().filter(|s| !s.starts_with("--")), flag("--guids"), flag("--pool"))
    else {
        eprintln!("usage: manifest <content.bundle> --guids out.tsv --pool out.tsv [--cache dir]");
        std::process::exit(2);
    };
    let cache_dir =
        PathBuf::from(flag("--cache").unwrap_or_else(|| std::env::temp_dir().display().to_string()));

    let m = Manifest::read(Path::new(bundle), &cache_dir)?;
    m.write(Path::new(&guids), Path::new(&pool))?;
    println!("{} guid paths -> {guids}\n{} pooled strings -> {pool}", m.guids.len(), m.pool.len());
    Ok(())
}
