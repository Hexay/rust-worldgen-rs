//! `worldgen search` — the batch driver: hands seeds to `search-worker` processes, writes hits as
//! they arrive and a summary at the end. Processes, not threads, because `RustNative` state is
//! process-global and seed-dependent (`worldgen::search`).

use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use worldgen::formats::json::{self, Value};

use super::args::{Args, Seeds};
use super::entry::fail;

pub mod pool;
mod summary;
pub mod worker;

use summary::Tally;

pub fn run(args: &Args) -> usize {
    let Some(seeds) = args.search.seeds.clone() else { fail("search needs --seeds A..B") };
    let Some(filter) = &args.search.filter else { fail("search needs --filter FILE.json") };
    if args.schedule.is_none() {
        fail("search needs --schedule TRACEDIR — the stage sequence for this size");
    }
    let parsed = worldgen::search::filter::read(filter, args.size).unwrap_or_else(|e| fail(&e));
    let jobs = pool::jobs(args.size, args.search.jobs).min(seeds.count().max(1) as usize);
    let recycle = args.search.recycle.unwrap_or(pool::DEFAULT_RECYCLE);
    let threads = (pool::cores() / jobs).max(1);
    let mut out = args.out.as_ref().map(|p| File::create(p).unwrap_or_else(|e| fail(&format!("{}: {e}", p.display()))));
    let log = worker_log(args);

    println!("search  size {}  {} seeds  {} terms  {jobs} workers x {threads} threads  recycle {recycle}",
        args.size, seeds.count(), parsed.terms.len());
    let started = Instant::now();
    let cursor = Arc::new(Mutex::new(seeds.iter().collect::<Vec<u32>>().into_iter()));
    let (send, results) = channel();
    let slots: Vec<_> = (0..jobs)
        .map(|_| {
            let (cursor, send, command) = (Arc::clone(&cursor), send.clone(), worker_command(args, threads, &log));
            std::thread::spawn(move || drive(command, recycle, &cursor, &send))
        })
        .collect();
    drop(send);

    let mut tally = Tally::default();
    for line in results {
        tally.add(&line);
        if line.get("hit") == Some(&Value::Bool(true)) {
            println!("  HIT {}", line.to_json());
            if let Some(out) = &mut out {
                let _ = writeln!(out, "{}", line.to_json());
            }
        }
        tally.report_every(std::time::Duration::from_secs(30), started.elapsed());
    }
    for slot in slots {
        let _ = slot.join();
    }
    let summary = tally.summary(started.elapsed(), jobs, seeds_label(&seeds));
    print!("{}", tally.table(started.elapsed()));
    if let Some(out) = &mut out {
        let _ = writeln!(out, "{}", summary.to_json());
    }
    tally.errors
}

fn seeds_label(seeds: &Seeds) -> String {
    seeds.0.iter().map(|(a, b)| if a == b { a.to_string() } else { format!("{a}..{b}") }).collect::<Vec<_>>().join(",")
}

/// Workers' stderr goes here: beside `--out`, else the temp directory.
fn worker_log(args: &Args) -> std::path::PathBuf {
    match &args.out {
        Some(out) => out.with_extension("workers.log"),
        None => std::env::temp_dir().join(format!("mapx-search-{}.workers.log", std::process::id())),
    }
}

struct WorkerCommand {
    exe: std::path::PathBuf,
    argv: Vec<String>,
    log: std::path::PathBuf,
}

fn worker_command(args: &Args, threads: usize, log: &std::path::Path) -> WorkerCommand {
    let mut argv: Vec<String> = vec!["search-worker".into(), "--size".into(), args.size.to_string(),
        "--threads".into(), threads.to_string(), "--position-y".into(), args.position_y.to_string()];
    let mut path = |flag: &str, value: Option<&std::path::PathBuf>| {
        if let Some(value) = value {
            argv.extend([flag.to_string(), value.display().to_string()]);
        }
    };
    path("--schedule", args.schedule.as_ref());
    path("--rules", args.rules.as_ref());
    path("--filter", args.search.filter.as_ref());
    path("--maps", args.search.maps.as_ref());
    if let Some(dll) = &args.dll {
        argv.extend(["--dll".to_string(), dll.clone()]);
    }
    if let Some(timestamp) = args.timestamp {
        argv.extend(["--timestamp".to_string(), timestamp.to_string()]);
    }
    let exe = std::env::current_exe().unwrap_or_else(|e| fail(&format!("cannot find this binary: {e}")));
    WorkerCommand { exe, argv, log: log.to_path_buf() }
}

struct Worker {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

fn spawn(command: &WorkerCommand) -> Result<Worker, String> {
    let log = std::fs::OpenOptions::new().create(true).append(true).open(&command.log)
        .map_err(|e| format!("{}: {e}", command.log.display()))?;
    let mut child = Command::new(&command.exe)
        .args(&command.argv)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(log)
        .spawn()
        .map_err(|e| format!("{}: {e}", command.exe.display()))?;
    let (stdin, stdout) = (child.stdin.take().ok_or("no stdin")?, child.stdout.take().ok_or("no stdout")?);
    Ok(Worker { child, stdin, stdout: BufReader::new(stdout) })
}

/// One worker slot: keep a process fed until the seeds run out, replacing it every `recycle`
/// seeds (0: never) and whenever it dies.
fn drive(command: WorkerCommand, recycle: usize, cursor: &Mutex<std::vec::IntoIter<u32>>, send: &Sender<Value>) {
    let mut worker: Option<(Worker, usize)> = None;
    while let Some(seed) = cursor.lock().ok().and_then(|mut c| c.next()) {
        let (current, walked) = match worker.take() {
            Some(w) => w,
            None => match spawn(&command) {
                Ok(w) => (w, 0),
                Err(message) => {
                    let _ = send.send(error(seed, &message));
                    continue;
                }
            },
        };
        let mut current = current;
        match ask(&mut current, seed) {
            Ok(line) => {
                let _ = send.send(line);
                if recycle == 0 || walked + 1 < recycle {
                    worker = Some((current, walked + 1));
                } else {
                    retire(current);
                }
            }
            Err(message) => {
                let _ = send.send(error(seed, &message));
                let _ = current.child.kill();
                let _ = current.child.wait();
            }
        }
    }
    if let Some((current, _)) = worker {
        retire(current);
    }
}

fn ask(worker: &mut Worker, seed: u32) -> Result<Value, String> {
    writeln!(worker.stdin, "{seed}").and_then(|()| worker.stdin.flush()).map_err(|e| format!("worker stdin: {e}"))?;
    let mut line = String::new();
    loop {
        line.clear();
        if worker.stdout.read_line(&mut line).map_err(|e| format!("worker stdout: {e}"))? == 0 {
            let status = worker.child.wait().map(|s| s.to_string()).unwrap_or_default();
            return Err(format!("worker exited ({status}) — see the workers log"));
        }
        if let Some(result) = line.trim_end().strip_prefix(worker::RESULT) {
            return json::parse(result);
        }
    }
}

fn retire(worker: Worker) {
    let Worker { mut child, stdin, .. } = worker;
    drop(stdin);
    let _ = child.wait();
}

fn error(seed: u32, message: &str) -> Value {
    json::object([("seed", Value::Number(seed as f64)), ("error", Value::String(message.to_string()))])
}
