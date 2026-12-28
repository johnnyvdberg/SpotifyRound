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

/// Whether this thread bakes the chunks it reads that are not baked yet.
pub fn bakes_here() -> bool {
    BAKES.get()
}

/// `work`, baking what it reads that is not baked yet, whatever this
/// thread does otherwise.
pub fn baking<T>(work: impl FnOnce() -> T) -> T {
    let was = BAKES.replace(true);
    let done = work();
    BAKES.set(was);
    done
}

/// The exact height the bake samples.
pub trait Exact: Sync {
    /// The height at (x, z).
    fn at(&self, x: f32, z: f32) -> f32;

    /// The heights at `zs` down the column at `x`, into `out`: the same as
    /// each alone, but able to share what depends on `x` only.
    fn column(&self, x: f32, zs: &[f32], out: &mut [f32]) {
        for (z, o) in zs.iter().zip(out) {
            *o = self.at(x, *z);
        }
    }
}

impl Baked {
    /// The height at (x, z), blended between the four samples round it, the
    /// chunk there baked from `exact` if it is not yet.
    pub fn height(&self, x: f32, z: f32, exact: &impl Exact) -> f32 {
        let (u, v) = (x / TEXEL, z / TEXEL);
        let (fu, fv) = (u.floor(), v.floor());
        let (tu, tv) = (u - fu, v - fv);
        let (iu, iv) = (fu as i32, fv as i32);
        let blend = |chunk: &[f32], n: usize| {
            let corners = [chunk[n], chunk[n + 1], chunk[n + SIDE], chunk[n + SIDE + 1]];
            super::super::heightmap::bilerp(corners, tu, tv)
        };
        let (key, at) = locate(iu, iv);
        if let Some(value) = self.with_kept(key, |chunk| blend(chunk, at)) {
            return value;
        }
        if BAKES.get() {
            return blend(&self.bake(key, exact), at);
        }
        // The same four samples the chunk would hold, worked out here: the
        // height is the same baked or not, whoever asks, whenever.
        let at = |i: i32, j: i32| exact.at(i as f32 * TEXEL, j as f32 * TEXEL);
        let corners = [
            at(iu, iv),
            at(iu + 1, iv),
            at(iu, iv + 1),
            at(iu + 1, iv + 1),
        ];
        super::super::heightmap::bilerp(corners, tu, tv)
    }

    /// The height at lattice point (i, j) (at `TEXEL` times each): baked,
    /// or worked out from `exact` where it is not, without baking it. The
    /// terrain's vertices, whose every level's spacing is a whole number of
    /// texels, are these points.
    pub fn sample(&self, i: i32, j: i32, exact: &impl Exact) -> f32 {
        let (key, at) = locate(i, j);
        self.with_kept(key, |chunk| chunk[at])
            .unwrap_or_else(|| exact.at(i as f32 * TEXEL, j as f32 * TEXEL))
    }

    /// `read` of the chunk at `key`, if it is baked: from this thread's
    /// last few, or from the table, which then becomes the latest of them.
    fn with_kept<R>(&self, key: Key, read: impl Fn(&[f32]) -> R) -> Option<R> {
        let last = LAST.with_borrow(|last| {
            last.iter()
                .flatten()
                .find_map(|(id, k, chunk)| (*id == self.id && *k == key).then(|| read(chunk)))
        });
        if last.is_some() {
            return last;
        }
        let chunk = self
            .chunks
            .read()
            .expect("a bake panicked")
            .get(&key)
            .cloned()?;
        let value = read(&chunk);
        LAST.with_borrow_mut(|last| {
            last.rotate_right(1);
            last[0] = Some((self.id, key, chunk));
        });
        Some(value)
    }

    /// Bake every chunk within `reach` of (x, z) that is not baked yet:
    /// across the cores when there are many, as for the first build of a
    /// visit, which would otherwise bake two hundred one after another;
    /// here when there are a few, as for each build after.
    pub fn prefetch(&self, x: f32, z: f32, reach: f32, exact: &impl Exact) {
        let side = TEXEL * CELLS as f32;
        let span =
            |c: f32| ((c - reach) / side).floor() as i32..=((c + reach) / side).floor() as i32;
        let missing: Vec<Key> = {
            let chunks = self.chunks.read().expect("a bake panicked");
            span(x)
                .flat_map(|i| span(z).map(move |j| (i, j)))
                .filter(|k| !chunks.contains_key(k))
                .collect()
        };
        if missing.is_empty() {
            return;
        }
        let _span = tracing::trace_span!("seabed prefetch").entered();
        let baked = super::super::par::map(&missing, 8, |&k| (k, fill(k, exact)));
        let centre = ((x / side).floor() as i32, (z / side).floor() as i32);
        let mut chunks = self.chunks.write().expect("a bake panicked");
        for (key, chunk) in baked {
            keep(&mut chunks, centre, key, chunk);
        }
    }

    /// Bake the chunk at `key` and keep it. Two threads asking at once each
    /// bake it; the first kept is the one both use from then on, and they
    /// are the same.
    fn bake(&self, key: Key, exact: &impl Exact) -> Chunk {
        let chunk = fill(key, exact);
        let mut chunks = self.chunks.write().expect("a bake panicked");
        keep(&mut chunks, key, key, chunk)
    }
}

/// The chunk holding lattice point (i, j), and the point's place in it.
fn locate(i: i32, j: i32) -> (Key, usize) {
    let n = CELLS as i32;
    let key = (i.div_euclid(n), j.div_euclid(n));
    (
        key,
        (j.rem_euclid(n) as usize) * SIDE + i.rem_euclid(n) as usize,
    )
}

/// The chunk at `key`, worked out from `exact` a column at a time.
fn fill(key: Key, exact: &impl Exact) -> Chunk {
    let _span = tracing::trace_span!("seabed bake").entered();
    let (x0, z0) = (key.0 * CELLS as i32, key.1 * CELLS as i32);
    // As the frame's own samples are worked out, where it does not bake:
    // from the same whole texel numbers.
    let zs: [f32; SIDE] = std::array::from_fn(|j| (z0 + j as i32) as f32 * TEXEL);
    let mut chunk = vec![0.0; SIDE * SIDE];
    let mut column = [0.0; SIDE];
    for i in 0..SIDE {
        exact.column((x0 + i as i32) as f32 * TEXEL, &zs, &mut column);
        for (j, h) in column.iter().enumerate() {
            chunk[j * SIDE + i] = *h;
        }
    }
    chunk.into()
}

/// Keep `chunk` at `key`, letting those farther than [`REACH`] from
/// `centre` go if too many are kept; the one kept there, which is `chunk`
/// unless another thread kept its own first.
fn keep(chunks: &mut HashMap<Key, Chunk>, centre: Key, key: Key, chunk: Chunk) -> Chunk {
    if chunks.len() >= KEPT {
        chunks.retain(|k, _| (k.0 - centre.0).pow(2) + (k.1 - centre.1).pow(2) <= REACH * REACH);
    }
    chunks.entry(key).or_insert(chunk).clone()
}
