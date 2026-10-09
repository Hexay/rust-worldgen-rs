//! Chunked fan-out for the erosion passes, over a process-wide persistent worker pool.
//!
//! Every pass writes only its own index and reads only arrays it does not write, so splitting the
//! index range changes nothing about the arithmetic — results are identical for any thread count.
//! That property is what makes `--threads` safe to flag on for a bit-exactness run.
//!
//! The pool does not weaken that argument: it changes who runs a chunk, never how the chunk is
//! computed. Each worker still gets a disjoint `[start, start + n)` and touches nothing else.
//!
//! The pool exists because the passes are short: at size 1000 one pass is ~1 ms of work, and
//! `thread::scope` + `spawn` per pass costs ~0.5 ms on Windows, once per pass per iteration. See
//! docs/perf/PERF-EROSION.md.

mod pool;
#[cfg(test)]
mod tests;

use std::marker::PhantomData;

use pool::pool;

#[derive(Clone, Copy)]
pub struct Par {
    threads: usize,
}

impl Par {
    pub fn new(threads: usize) -> Self {
        // Serial stays serial and never starts the pool, so a `--threads 1` run spawns nothing.
        if threads == 1 {
            return Par { threads: 1 };
        }
        let requested = if threads == 0 { usize::MAX } else { threads };
        // Capping at the pool size keeps chunk count <= worker count. Chunking changes no
        // arithmetic, so the cap cannot change output.
        Par { threads: requested.min(pool().workers) }
    }

    pub fn threads(&self) -> usize {
        self.threads
    }

    /// Chunk length rounded up to a multiple of `stride`, so a caller working in rows keeps whole
    /// rows in one chunk.
    fn chunk_len(&self, len: usize, stride: usize) -> usize {
        let rough = len.div_ceil(self.threads).max(1);
        rough.div_ceil(stride) * stride
    }

    pub(crate) fn map1<A: Send>(
        &self,
        a: &mut [A],
        stride: usize,
        body: impl Fn(usize, &mut [A]) + Send + Sync,
    ) {
        if self.threads == 1 {
            body(0, a);
            return;
        }
        let (chunk, len, p) = (self.chunk_len(a.len(), stride), a.len(), Ptr(a.as_mut_ptr()));
        pool().run(&|worker| {
            if let Some((start, n)) = span(worker, chunk, len) {
                // SAFETY: `span` gives each worker its own in-bounds `[start, start + n)` of `a`;
                // lifetime per `slice`'s doc.
                body(start, unsafe { slice(p, start, n) });
            }
        });
    }

    /// Fan-out over a list of indices rather than over the array they address.
    ///
    /// The workers share one [`Shared`] and each takes from it only what its own indices address,
    /// so the soundness argument is the caller's: the indices must be DISTINCT. `prepare_height`
    /// builds the ocean list by scanning the grid once and pushing each cell at most once, so no two
    /// workers can reach the same element and the disjointness `map1` gets from slicing still holds.
    pub(crate) fn scatter<T: Send + Sync, I: Sync>(
        &self,
        into: &mut [T],
        indices: &[I],
        body: impl Fn(&Shared<'_, T>, &[I]) + Send + Sync,
    ) {
        let into = Shared::new(into);
        if self.threads == 1 {
            body(&into, indices);
            return;
        }
        let (chunk, len) = (self.chunk_len(indices.len(), 1), indices.len());
        pool().run(&|worker| {
            if let Some((start, n)) = span(worker, chunk, len) {
                body(&into, &indices[start..start + n]);
            }
        });
    }

    /// The `[start, start + n)` spans `map*` hands out for `len` elements at `stride`.
    ///
    /// Exposed because a fused pass has to know where its neighbours' bands begin: `flux_and_adjust`
    /// computes the two rows of each band that the workers either side of it will read, before any
    /// of them start writing water. Deriving that from the same function the maps use is what keeps
    /// the two from disagreeing.
    pub(crate) fn bands(&self, len: usize, stride: usize) -> Vec<(usize, usize)> {
        if self.threads == 1 {
            return vec![(0, len)];
        }
        let chunk = self.chunk_len(len, stride);
        (0..self.threads).filter_map(|worker| span(worker, chunk, len)).collect()
    }

    /// Row bands carrying a similar amount of WORK rather than a similar number of rows.
    ///
    /// [`Par::bands`] splits the index range evenly, which is right while every row costs the same.
    /// Under the erosion freeze (docs/perf/PERF-EROSION.md §18) it is not: a row of open ocean is free and a
    /// row through the island is full price, so an even split leaves the barrier waiting on whichever
    /// worker drew the island.
    ///
    /// `weights[row]` is that row's live cells. Bands stay contiguous and in order, so every
    /// argument the sweep makes about band edges holds unchanged — this moves where the cuts are,
    /// never that they are cuts.
    pub(crate) fn weighted_bands(&self, weights: &[u64], stride: usize) -> Vec<(usize, usize)> {
        let total: u64 = weights.iter().sum();
        if self.threads == 1 || total == 0 {
            return vec![(0, weights.len() * stride)];
        }
        let mut bands: Vec<(usize, usize)> = Vec::with_capacity(self.threads);
        let mut start = 0usize;
        let mut acc = 0u64;
        for (row, weight) in weights.iter().enumerate() {
            acc += weight;
            let filled = bands.len() as u64 + 1;
            if filled < self.threads as u64 && acc * self.threads as u64 >= total * filled {
                bands.push((start * stride, (row + 1 - start) * stride));
                start = row + 1;
            }
        }
        if start < weights.len() {
            bands.push((start * stride, (weights.len() - start) * stride));
        }
        bands
    }

    /// [`Par::map1`] over spans the caller chose. Worker `i` takes `bands[i]` and nothing else, so
    /// the disjointness argument is the same one slicing gives — the caller owes only that the bands
    /// do not overlap.
    pub(crate) fn map1_bands<A: Send>(
        &self,
        bands: &[(usize, usize)],
        a: &mut [A],
        body: impl Fn(usize, &mut [A]) + Send + Sync,
    ) {
        if self.threads == 1 {
            body(0, a);
            return;
        }
        let p = Ptr(a.as_mut_ptr());
        pool().run(&|worker| {
            if let Some(&(start, n)) = bands.get(worker) {
                // SAFETY: worker `i` takes only `bands[i]`. Disjoint and inside `a` because every caller builds
                // them with `passes::bands_for` (`bands`/`weighted_bands`) over `a`'s own rows — unchecked here.
                body(start, unsafe { slice(p, start, n) });
            }
        });
    }

    /// [`Par::map1_bands`] over three slices in lockstep.
    pub(crate) fn map3_bands<A: Send, B: Send, C: Send>(
        &self,
        bands: &[(usize, usize)],
        a: &mut [A],
        b: &mut [B],
        c: &mut [C],
        body: impl Fn(usize, &mut [A], &mut [B], &mut [C]) + Send + Sync,
    ) {
        if self.threads == 1 {
            body(0, a, b, c);
            return;
        }
        let (pa, pb, pc) = (Ptr(a.as_mut_ptr()), Ptr(b.as_mut_ptr()), Ptr(c.as_mut_ptr()));
        pool().run(&|worker| {
            if let Some(&(start, n)) = bands.get(worker) {
                body(
                    start,
                    // SAFETY: as `map1_bands`, with `bands` cut over `a`.
                    unsafe { slice(pa, start, n) },
                    // SAFETY: as `pa`, given `b` is as long as `a` — true at the one caller
                    // (`flux_to_erode_sweep`, every map `res * res`), unchecked here.
                    unsafe { slice(pb, start, n) },
                    // SAFETY: as `pb`, for `c`.
                    unsafe { slice(pc, start, n) },
                );
            }
        });
    }
}

/// A `&mut [T]` handed to several workers that each write a disjoint range of it.
///
/// The same bargain as [`Par::scatter`]: the disjointness is the caller's to guarantee, and the
/// borrow checker cannot see it. `angles_and_erode_pass` satisfies it by giving each worker whole
/// rows, so no two ever address the same cell.
pub(crate) struct Shared<'a, T>(Ptr<T>, usize, PhantomData<&'a mut [T]>);

impl<'a, T> Shared<'a, T> {
    /// Holds `values` mutably borrowed for `'a`, so no row can outlive the slice it came from.
    pub(crate) fn new(values: &'a mut [T]) -> Shared<'a, T> {
        Shared(Ptr(values.as_mut_ptr()), values.len(), PhantomData)
    }

    /// # Safety
    /// No two live results of this or of [`Shared::cell`] may overlap, on any thread.
    pub(crate) unsafe fn row(&self, start: usize, len: usize) -> &'a mut [T] {
        assert!(start + len <= self.1, "row out of bounds");
        slice(self.0, start, len)
    }

    /// # Safety
    /// As [`Shared::row`], for the one element.
    pub(crate) unsafe fn cell(&self, index: usize) -> &'a mut T {
        assert!(index < self.1, "cell out of bounds");
        &mut *self.0 .0.add(index)
    }

    /// The whole array, read-only — for a pass that writes its own rows through [`Shared::row`] and
    /// reads a neighbourhood spanning rows it does not own. A [`View`] holds no reference to the
    /// elements, so it may exist while other workers hold rows.
    ///
    /// # Safety
    /// No element read through the view may be inside a `row` or `cell` that is live on any thread
    /// at the time of the read.
    pub(crate) unsafe fn view(&self) -> View<'a, T> {
        View(self.0, self.1, PhantomData)
    }
}

/// Read access a kernel takes from a plain slice or from a [`View`].
pub(crate) trait Cells<T: Copy>: Copy {
    fn at(self, index: usize) -> T;
    /// The first element, for kernels that load several at once; in-bounds offsets only.
    fn ptr(self) -> *const T;
}

impl<T: Copy> Cells<T> for &[T] {
    fn at(self, index: usize) -> T {
        self[index]
    }

    fn ptr(self) -> *const T {
        self.as_ptr()
    }
}

/// See [`Shared::view`].
#[derive(Clone, Copy)]
pub(crate) struct View<'a, T>(Ptr<T>, usize, PhantomData<&'a [T]>);

impl<T: Copy> Cells<T> for View<'_, T> {
    fn at(self, index: usize) -> T {
        assert!(index < self.1, "view out of bounds");
        // SAFETY: in bounds by the assert; not being written, by `Shared::view`'s contract.
        unsafe { self.0 .0.add(index).read() }
    }

    fn ptr(self) -> *const T {
        self.0 .0
    }
}

fn span(worker: usize, chunk: usize, len: usize) -> Option<(usize, usize)> {
    let start = worker * chunk;
    (start < len).then(|| (start, chunk.min(len - start)))
}

/// `derive(Clone)` would add an unwanted `T: Clone` bound, which the `[f32; 4]` payloads do satisfy
/// but the generic slices in general do not — hand-written so the newtype is unconditionally `Copy`.
struct Ptr<T>(*mut T);
impl<T> Clone for Ptr<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Ptr<T> {}
// SAFETY: private to this module. `map*`/`scatter` bound the element `Send`; `Shared` adds no bound
// of its own and is sound only over the `f32` maps it is built on. Aliasing is each use site's.
unsafe impl<T> Send for Ptr<T> {}
// SAFETY: as `Send` above — a `Ptr` is only copied into the workers, never dereferenced shared.
unsafe impl<T> Sync for Ptr<T> {}

/// Sound because each worker gets a disjoint `[start, start + n)` and `run` does not return until
/// every worker has finished, so no slice outlives the borrow that produced it.
unsafe fn slice<'a, T>(p: Ptr<T>, start: usize, n: usize) -> &'a mut [T] {
    std::slice::from_raw_parts_mut(p.0.add(start), n)
}
