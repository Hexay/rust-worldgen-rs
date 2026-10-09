//! `TerrainMap.ForEachInternal(Vector2i v0, v1, v2, v3, …)` — the two-triangle integer edge walk
//! every `ForEach`/`ForEachParallel` quad overload funnels into.
//!
//! Wholly integer: no float reaches it after the four `Index` calls, so there is no rounding
//! question here at all.
//!
//! **The parallel overload is not modelled, on purpose.** `ForEachParallel` splits the bounding box
//! into `thread_count` row bands (`min = base_min + size_y * tid / tc`,
//! `max = base_min + size_y * (tid+1) / tc + size_x - Vector2i.one`) and calls this same
//! `ForEachInternal` per band; the bands' union is exactly the full box with the x range untouched,
//! and the only action is an idempotent constant store. Running one band over the whole box visits
//! the identical cell set, so this is a rewrite of the parallel version, not an approximation of it.

/// `Vector2i`, in the two fields the rasteriser reads. `y` is the map's z axis.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Cell {
    pub(crate) x: i32,
    pub(crate) y: i32,
}

/// One directed edge's incremental evaluator.
///
/// `E(x, y) = (q.x - p.x) * (y - p.y) - (q.y - p.y) * (x - p.x)`, carried forward by
/// `p.y - q.y` per column and `q.x - p.x` per row — which is the C#'s `num3`..`num14` step table
/// written once instead of six times.
#[derive(Clone, Copy)]
struct Edge {
    value: i32,
    per_x: i32,
    per_y: i32,
}

impl Edge {
    fn new(p: Cell, q: Cell, at: Cell) -> Edge {
        Edge {
            value: (q.x - p.x) * (at.y - p.y) - (q.y - p.y) * (at.x - p.x),
            per_x: p.y - q.y,
            per_y: q.x - p.x,
        }
    }
}

fn min4(a: i32, b: i32, c: i32, d: i32) -> i32 {
    a.min(b).min(c).min(d)
}

fn max4(a: i32, b: i32, c: i32, d: i32) -> i32 {
    a.max(b).max(c).max(d)
}

/// `ForEachInternal` with `min`/`max` at their unbounded sentinels — what
/// `ForEach(Vector2i, Vector2i, Vector2i, Vector2i, Action<int, int>)` passes.
///
/// Triangle one is `(v0, v1, v2)` and triangle two is `(v2, v1, v3)`; a cell is visited when either
/// triple's three edge values are all non-negative, tested as `(a | b | c) >= 0` — the sign-bit OR,
/// which differs from three comparisons only on overflow and is kept literal for that reason.
pub(crate) fn for_each(v0: Cell, v1: Cell, v2: Cell, v3: Cell, mut action: impl FnMut(i32, i32)) {
    let x_min = min4(v0.x, v1.x, v2.x, v3.x);
    let x_max = max4(v0.x, v1.x, v2.x, v3.x);
    let y_min = min4(v0.y, v1.y, v2.y, v3.y);
    let y_max = max4(v0.y, v1.y, v2.y, v3.y);

    let start = Cell { x: x_min, y: y_min };
    let mut rows = [
        Edge::new(v1, v2, start),
        Edge::new(v2, v0, start),
        Edge::new(v0, v1, start),
        Edge::new(v2, v1, start),
        Edge::new(v1, v3, start),
        Edge::new(v3, v2, start),
    ];

    let mut y = y_min;
    while y <= y_max {
        let mut edges = rows;
        let mut x = x_min;
        while x <= x_max {
            let first = edges[0].value | edges[1].value | edges[2].value;
            let second = edges[3].value | edges[4].value | edges[5].value;
            if first >= 0 || second >= 0 {
                action(x, y);
            }
            for edge in &mut edges {
                edge.value += edge.per_x;
            }
            x += 1;
        }
        for edge in &mut rows {
            edge.value += edge.per_y;
        }
        y += 1;
    }
}
