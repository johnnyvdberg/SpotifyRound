//! Work split across the CPU's cores, for the few places that make a lot
//! of one thing at once: the seabed's tiles and bake, the terrain's tiles.
//! The calling thread takes a share itself rather than waiting idle, so the
//! work uses as many threads as there are cores, never one more.

/// `f` of every item, in order: on this thread when there are fewer than
/// `least`, otherwise in shares across the cores.
pub fn map<T: Sync, R: Send>(items: &[T], least: usize, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    if items.len() < least {
        return items.iter().map(&f).collect();
    }
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let share = items.len().div_ceil(threads).max(1);
    let f = &f;
    std::thread::scope(|scope| {
        let mut shares = items.chunks(share);
        let here = shares.next().unwrap_or_default();
        let others: Vec<_> = shares
            .map(|part| scope.spawn(move || part.iter().map(f).collect::<Vec<_>>()))
            .collect();
        let mut out: Vec<R> = here.iter().map(f).collect();
        for part in others {
            out.extend(part.join().unwrap_or_else(|e| std::panic::resume_unwind(e)));
        }
        out
    })
}

/// `f` of every texel (i, j) of a `size`-square tile, row by row, written
/// into `out`, in bands of rows across the cores.
pub fn texels<T: Send>(out: &mut [T], size: usize, f: impl Fn(usize, usize, &mut T) + Sync) {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let rows = size.div_ceil(threads);
    let f = &f;
    std::thread::scope(|scope| {
        let mut bands = out.chunks_mut(rows * size).enumerate();
        let here = bands.next();
        for (k, band) in bands {
            scope.spawn(move || fill(band, k * rows, size, f));
        }
        if let Some((_, band)) = here {
            fill(band, 0, size, f);
        }
    });
}

fn fill<T>(band: &mut [T], first: usize, size: usize, f: &impl Fn(usize, usize, &mut T)) {
    for (n, texel) in band.iter_mut().enumerate() {
        f(n % size, first + n / size, texel);
    }
}
