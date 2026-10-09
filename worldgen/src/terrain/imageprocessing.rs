//! `ImageProcessing` — the map-wide neighbourhood operators the topology stages share.
//!
//! Four stages (cliff, clutter, river, road/rail) each transcribed [`dilate_2d`] independently and
//! `ocean` transcribed [`flood_fill_2d`]; this is the single copy. Two properties are load-bearing
//! and are reproduced rather than corrected — see the docs on each function.

use std::collections::VecDeque;

/// `ImageProcessing.FloodFill2D` — a scanline fill over an explicit LIFO stack.
///
/// Traversal order is load-bearing: `check` reads the map `action` writes, so swapping the stack
/// for a queue changes which spans are already filled when a seed is popped, and therefore the
/// result. Push/pop, never enqueue.
///
/// The downward guard is `y < len1 - 1` where the axis is bounded by `len2` — a real bug in the
/// C#, invisible only because every caller passes a square map. Reproduced, not fixed; `len2` is
/// accepted and ignored so the call sites still read like the original.
pub(crate) fn flood_fill_2d<S, C, A>(
    x: i32,
    y: i32,
    len1: i32,
    len2: i32,
    state: &mut S,
    mut check: C,
    mut action: A,
) where
    C: FnMut(&S, i32, i32) -> bool,
    A: FnMut(&mut S, i32, i32),
{
    let _ = len2;
    let mut stack = vec![(x, y)];
    while let Some((x, y)) = stack.pop() {
        let mut num = x;
        while num >= 0 && check(state, num, y) {
            num -= 1;
        }
        num += 1;
        let mut flag = false;
        let mut flag2 = false;
        while num < len1 && check(state, num, y) {
            action(state, num, y);
            if y > 0 {
                let flag3 = check(state, num, y - 1);
                if !flag2 && flag3 {
                    stack.push((num, y - 1));
                    flag2 = true;
                } else if flag2 && !flag3 {
                    flag2 = false;
                }
            }
            if y < len1 - 1 {
                let flag4 = check(state, num, y + 1);
                if !flag && flag4 {
                    stack.push((num, y + 1));
                    flag = true;
                } else if flag && !flag4 {
                    flag = false;
                }
            }
            num += 1;
        }
    }
}

/// `ImageProcessing.Dilate2D` — a sliding-window maximum of `map & mask`, rows then columns,
/// invoking `action(map, first, second)` wherever the window is non-zero. The cell it names is
/// `map[first * len2 + second]` in both passes.
///
/// Two properties the callers depend on:
///
/// * The window has already read `radius` ahead of the cell `action` writes, so within one pass a
///   cell never sees its own line's new bits.
/// * The column pass runs over what the row pass wrote, so the two passes compose to a
///   `(2*radius+1)` **square**, not the plus that two independent radius passes would give.
///
/// The action and the source are one `&mut` in Rust because the C# aliases them; splitting them
/// would misrepresent exactly the feedback the second bullet describes.
pub(crate) fn dilate_2d(
    map: &mut [i32],
    len1: usize,
    len2: usize,
    mask: i32,
    radius: usize,
    mut action: impl FnMut(&mut [i32], usize, usize),
) {
    for x in 0..len1 {
        let mut queue = MaxQueue::default();
        for i in 0..radius {
            queue.push(map[x * len2 + i] & mask);
        }
        for j in 0..len2 {
            if j > radius {
                queue.pop();
            }
            if j < len2 - radius {
                queue.push(map[x * len2 + j + radius] & mask);
            }
            if queue.max() != 0 {
                action(map, x, j);
            }
        }
    }

    for y in 0..len2 {
        let mut queue = MaxQueue::default();
        for k in 0..radius {
            queue.push(map[k * len2 + y] & mask);
        }
        for l in 0..len1 {
            if l > radius {
                queue.pop();
            }
            if l < len1 - radius {
                queue.push(map[(l + radius) * len2 + y] & mask);
            }
            if queue.max() != 0 {
                action(map, l, y);
            }
        }
    }
}

/// `MaxQueue` from Facepunch.System — a monotone deque beside the value deque, so `max` is O(1).
#[derive(Default)]
pub(crate) struct MaxQueue {
    data: VecDeque<i32>,
    max: VecDeque<i32>,
}

impl MaxQueue {
    /// Drops values strictly smaller than the incoming one (`<`, not `<=`) — duplicates must
    /// survive or `pop` desynchronises from `data`.
    pub(crate) fn push(&mut self, value: i32) {
        self.data.push_back(value);
        while self.max.back().is_some_and(|back| *back < value) {
            self.max.pop_back();
        }
        self.max.push_back(value);
    }

    pub(crate) fn pop(&mut self) {
        if self.max.front() == self.data.front() {
            self.max.pop_front();
        }
        self.data.pop_front();
    }

    pub(crate) fn max(&self) -> i32 {
        self.max.front().copied().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests;
