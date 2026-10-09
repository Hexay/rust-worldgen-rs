use super::HeightOp;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

const COLS: usize = 9;

static ENABLED: AtomicBool = AtomicBool::new(false);
static SINK: Mutex<Vec<[f32; COLS]>> = Mutex::new(Vec::new());

pub(crate) fn set_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
}

fn sink() -> Option<&'static Mutex<Vec<[f32; COLS]>>> {
    ENABLED.load(Ordering::Relaxed).then_some(&SINK)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn record(
    x: i32,
    z: i32,
    op: HeightOp,
    target: f32,
    lerp: f32,
    opacity: f32,
    radius: f32,
    existing: f32,
    new: f32,
) {
    let Some(sink) = sink() else { return };
    let code = match op {
        HeightOp::Set => 1.0,
        HeightOp::Raise => 2.0,
        HeightOp::Lower => 3.0,
        HeightOp::Add => 4.0,
    };
    let row = [x as f32, z as f32, code, target, lerp, opacity, radius, existing, new];
    sink.lock().unwrap().push(row);
}

/// Drain the sink. Empty when it is disabled.
pub(crate) fn take() -> Vec<[f32; COLS]> {
    sink().map(|s| std::mem::take(&mut *s.lock().unwrap())).unwrap_or_default()
}
