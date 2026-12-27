//! The seabed's final height, baked a chunk at a time as the placers ask
//! for it, and forgotten once the boat has left it far behind.
//!
//! [`Seabed::ground_exact`](super::Seabed::ground_exact) works the height
//! out from the heightmap, each sea's depth, relief and floor, the far
//! mountains, the cave's massif and the trench: about a quarter of a
//! microsecond, and a static build asks it thousands of times, most of them
//! over the same ground as the build before. Baked on the lattice of the
//! finest terrain level ([`TEXEL`], as `terrain::SPACING`), its samples are
//! the drawn seabed's own vertices, and a lookup between them is a bilinear
//! blend of four: what is placed stands on what is drawn.
//!
//! The blend of seas the placers read their density from is not baked: it
//! is a few sines and a table, no dearer to work out than to look up, and
//! baked beside the height it made the builds slower (`pipeline-optimization`
//! §74).
//!
//! The chunks are shared between the frame and the thread the static
//! scenery is placed on: a lock round the table, and each thread keeps the
//! chunks it last read, so a run of lookups over the same ground takes no
//! lock at all. Where that thread places, the frame leaves the baking to it
//! ([`leave_baking`]): where a chunk is not baked yet it works out just the
//! four samples round the point, the same blend of the same samples the
//! chunk will hold, rather than bake it in the frame, which cost several
//! chunks' worth in one frame now and then. Only its own placing of the
//! still scenery, when nothing else covers the window, bakes ([`baking`]).
//! Whoever asks, and whether baked yet or not, the seabed is the same.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

/// The lattice: the finest terrain level's spacing.
pub const TEXEL: f32 = 0.06;
/// Cells along a chunk's side: 1.92 units, half a minute of the voyage,
/// and a third of a millisecond to bake. A build bakes only the chunks it
/// reaches into; at twice the side, the first build of a visit baked three
/// or four times the ground it stood anything on.
const CELLS: usize = 32;
const SIDE: usize = CELLS + 1;
/// The most chunks kept, about three megabytes: the widest view's reach
/// around the window, twice over. Past it, those more than [`REACH`]
/// chunks from the one baked go: about 23 units, past the farthest sight,
/// and fewer than `KEPT` in all.
const KEPT: usize = 640;
const REACH: i32 = 12;

/// How many chunks each thread keeps at hand: a placer's cells run across
/// the view a row at a time, and a row crosses three or four chunks.
const RECENT: usize = 4;

type Key = (i32, i32);
type Chunk = Arc<[f32]>;

/// One seabed's baked chunks.
pub struct Baked {
    /// Which seabed it is, for the threads' last chunk to be told apart
    /// from another visit's at the same place.
    id: u64,
    chunks: RwLock<HashMap<Key, Chunk>>,
}

impl Default for Baked {
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            chunks: RwLock::default(),
        }
    }
}

thread_local! {
    /// Whether this thread bakes the chunks it reads that are not baked.
    static BAKES: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };

    /// The chunks this thread read last: which seabed, where, and it,
    /// the latest first.
    static LAST: std::cell::RefCell<[Option<(u64, Key, Chunk)>; RECENT]> =
        const { std::cell::RefCell::new([const { None }; RECENT]) };
}

/// Leave the baking to another thread from now on: a chunk this one reads
/// that is not baked yet is worked out exactly.
pub fn leave_baking() {
    bake_here(false);
}

/// Whether this thread bakes the chunks it reads that are not baked yet.
pub fn bake_here(bakes: bool) {
    BAKES.set(bakes);
}

/// `work`, baking what it reads that is not baked yet, whatever this
/// thread does otherwise.
pub fn baking<T>(work: impl FnOnce() -> T) -> T {
    let was = BAKES.replace(true);
    let done = work();
    BAKES.set(was);
    done
}

impl Baked {
    /// The height at (x, z), blended between the four samples round it, the
    /// chunk there baked from `exact` if it is not yet.
    pub fn height(&self, x: f32, z: f32, exact: impl Fn(f32, f32) -> f32) -> f32 {
        let (u, v) = (x / TEXEL, z / TEXEL);
        let (fu, fv) = (u.floor(), v.floor());
        let (tu, tv) = (u - fu, v - fv);
        let (iu, iv) = (fu as i32, fv as i32);
        let blend = |chunk: &[f32], n: usize| {
            let corners = [chunk[n], chunk[n + 1], chunk[n + SIDE], chunk[n + SIDE + 1]];
            super::super::heightmap::bilerp(corners, tu, tv)
        };
        let n = CELLS as i32;
        let key = (iu.div_euclid(n), iv.div_euclid(n));
        let at = (iv.rem_euclid(n) as usize) * SIDE + iu.rem_euclid(n) as usize;
        let last = LAST.with_borrow(|last| {
            last.iter()
                .flatten()
                .find_map(|(id, k, chunk)| (*id == self.id && *k == key).then(|| blend(chunk, at)))
        });
        if let Some(value) = last {
            return value;
        }
        let kept = self
            .chunks
            .read()
            .expect("a bake panicked")
            .get(&key)
            .cloned();
        let chunk = match kept {
            Some(chunk) => chunk,
            None if BAKES.get() => self.bake(key, exact),
            // The same four samples the chunk would hold, worked out here:
            // the height is the same baked or not, whoever asks, whenever.
            None => {
                let at = |i: i32, j: i32| exact(i as f32 * TEXEL, j as f32 * TEXEL);
                let corners = [
                    at(iu, iv),
                    at(iu + 1, iv),
                    at(iu, iv + 1),
                    at(iu + 1, iv + 1),
                ];
                return super::super::heightmap::bilerp(corners, tu, tv);
            }
        };
        let value = blend(&chunk, at);
        LAST.with_borrow_mut(|last| {
            last.rotate_right(1);
            last[0] = Some((self.id, key, chunk));
        });
        value
    }

    /// Bake the chunk at `key` and keep it, letting the farthest go if too
    /// many are kept. Two threads asking at once each bake it; the first
    /// kept is the one both use from then on, and they are the same.
    fn bake(&self, key: Key, exact: impl Fn(f32, f32) -> f32) -> Chunk {
        let _span = tracing::trace_span!("seabed bake").entered();
        let (x0, z0) = (key.0 * CELLS as i32, key.1 * CELLS as i32);
        let chunk: Chunk = (0..SIDE * SIDE)
            .map(|n| {
                let (i, j) = ((n % SIDE) as i32, (n / SIDE) as i32);
                // As the frame's own four samples are worked out, where
                // it does not bake: from the same whole texel numbers.
                exact((x0 + i) as f32 * TEXEL, (z0 + j) as f32 * TEXEL)
            })
            .collect();
        let mut chunks = self.chunks.write().expect("a bake panicked");
        if chunks.len() >= KEPT {
            chunks.retain(|k, _| (k.0 - key.0).pow(2) + (k.1 - key.1).pow(2) <= REACH * REACH);
        }
        chunks.entry(key).or_insert(chunk).clone()
    }
}
