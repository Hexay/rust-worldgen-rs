//! `IntrusiveMinHeap`'s pop order in `O(log n)`, for every A* copy in the port.
//!
//! The game's heap is a sorted singly-linked list, so `Add` is a linear scan and a search that
//! queues a hundred thousand nodes is quadratic. Its `Add`:
//!
//! ```text
//! if (head == null) { head = item; return; }
//! if (head.child == null && item.order <= head.order) { item.child = head; head = item; return; }
//! for (c = head; c.child != null && c.child.order < item.order; c = c.child) {}
//! item.child = c.child; c.child = item;
//! ```
//!
//! The scan starts at `head.child`, so it never compares the head: **the head is pinned** until
//! popped. Behind it the list stays sorted ascending, and the scan stops at the first node whose
//! order is `>=` the item's, so equal orders come out **newest first**. That is a min-heap keyed
//! `(order ascending, sequence descending)` with the head held outside it. The prepend — the only
//! way an arrival displaces the head — fires only while the list holds a single item, and is
//! reproduced by moving the old head into the heap.
//!
//! No arithmetic happens here, so this cannot move a bit the pop order does not already move.
//! `tests` pins the order against a literal transcription of the list.

use std::collections::BinaryHeap;

#[derive(PartialEq, Eq)]
struct Queued {
    order: i32,
    sequence: u64,
    item: usize,
}

/// `BinaryHeap` pops the maximum, so `order` is inverted; `sequence` is not, so the newest of an
/// equal-order run pops first.
impl Ord for Queued {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        other.order.cmp(&self.order).then_with(|| self.sequence.cmp(&other.sequence))
    }
}

impl PartialOrd for Queued {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Default)]
pub(crate) struct Frontier {
    head: Option<(usize, i32)>,
    rest: BinaryHeap<Queued>,
    sequence: u64,
}

impl Frontier {
    pub(crate) fn is_empty(&self) -> bool {
        self.head.is_none()
    }

    /// `IntrusiveMinHeap.Add` of `item`, whose `order` is fixed for as long as it is queued.
    pub(crate) fn add(&mut self, item: usize, order: i32) {
        let Some((top, top_order)) = self.head else {
            self.head = Some((item, order));
            return;
        };
        if self.rest.is_empty() && order <= top_order {
            self.queue(top, top_order);
            self.head = Some((item, order));
            return;
        }
        self.queue(item, order);
    }

    /// `IntrusiveMinHeap.Pop`.
    pub(crate) fn pop(&mut self) -> Option<usize> {
        let (top, _) = self.head?;
        self.head = self.rest.pop().map(|q| (q.item, q.order));
        Some(top)
    }

    fn queue(&mut self, item: usize, order: i32) {
        self.rest.push(Queued { order, sequence: self.sequence, item });
        self.sequence += 1;
    }
}

#[cfg(test)]
mod tests;
