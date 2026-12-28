//! Builds the backdrop for everything outside the selection: half brightness, lightly blurred.
//!
//! The default blur is deliberately weak. The whole screen is blurred until a selection starts, so
//! people still need to recognize what they are aiming at.

/// Close to a Gaussian with a sigma of 1.6 pixels. The weights add up to 16.
const KERNEL: [u32; 7] = [1, 2, 3, 4, 3, 2, 1];
const REACH: usize = KERNEL.len() / 2;

/// Fills `out` with a half-bright copy of `source`, blurred by `strength` (0 is sharp).
/// Both are `width` pixels per row.
pub fn build(source: &[u32], out: &mut [u32], width: usize, strength: u32) {
    // Each level blurs about 1.4 times as far as the one before.
    let passes = if strength == 0 { 0 } else { 1 << (strength - 1) };
    if passes == 0 {
        assert_eq!(source.len(), out.len());
        for (o, p) in out.iter_mut().zip(source) {
            *o = (p >> 1) & 0x007F_7F7F;
        }
        return;
    }
    if passes == 1 {
        return pass(source, out, width, 5);
    }
    let mut other = vec![0; out.len()];
    pass(source, &mut other, width, 4);
    for n in 2..=passes {
        // The last pass also halves the brightness. The even number of passes ends in `out`.
        let shift = if n == passes { 5 } else { 4 };
        if n % 2 == 0 { pass(&other, out, width, shift) } else { pass(out, &mut other, width, shift) }
    }
}

/// One blur step. A `shift` of 4 keeps the brightness; 5 halves it.
fn pass(source: &[u32], out: &mut [u32], width: usize, shift: u32) {
    let height = source.len() / width;
    assert!(width > 0 && source.len() == out.len() && source.len() == width * height);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
    let rows = height.div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (i, part) in out.chunks_mut(rows * width).enumerate() {
            scope.spawn(move || {
                let mut blended = vec![0; width];
                for (n, target) in part.chunks_mut(width).enumerate() {
                    let y = i * rows + n;
                    // Rows past the top or bottom repeat the edge row.
                    let lines = std::array::from_fn(|k| {
                        let row = (y + k).saturating_sub(REACH).min(height - 1);
                        &source[row * width..][..width]
                    });
                    blend_rows(lines, &mut blended);
                    blend_columns(&blended, target, shift);
                }
            });
        }
    });
}

/// Weighted sum of seven pixels, divided by `1 << shift`. Red and blue share one integer with
/// 16 bits each, which the largest sum (255 * 16) cannot overflow.
#[inline(always)]
fn weigh(pixels: [u32; 7], shift: u32) -> u32 {
    let (mut rb, mut g) = (0, 0);
    for (p, k) in pixels.iter().zip(KERNEL) {
        rb += (p & 0x00FF_00FF) * k;
        g += ((p >> 8) & 0xFF) * k;
    }
    ((rb >> shift) & 0x00FF_00FF) | (((g >> shift) & 0xFF) << 8)
}

fn blend_rows(lines: [&[u32]; 7], out: &mut [u32]) {
    let n = out.len();
    let [a, b, c, d, e, f, g] = lines.map(|l| &l[..n]);
    for x in 0..n {
        out[x] = weigh([a[x], b[x], c[x], d[x], e[x], f[x], g[x]], 4);
    }
}

fn blend_columns(row: &[u32], out: &mut [u32], shift: u32) {
    let last = row.len() - 1;
    let edge = |x: usize| weigh(std::array::from_fn(|k| row[(x + k).saturating_sub(REACH).min(last)]), shift);
    let inner = REACH..row.len().saturating_sub(REACH).max(REACH);
    for x in (0..row.len()).filter(|x| !inner.contains(x)) {
        out[x] = edge(x);
    }
    if !inner.is_empty() {
        for (w, o) in row.windows(7).zip(&mut out[inner]) {
            *o = weigh([w[0], w[1], w[2], w[3], w[4], w[5], w[6]], shift);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &[u32], width: usize) -> Vec<u32> {
        let mut out = vec![0; source.len()];
        build(source, &mut out, width, 1);
        out
    }

    #[test]
    fn flat_colors_are_halved_without_a_tint() {
        for (color, want) in [(0xFFFFFF, 0x7F7F7F), (0x000000, 0), (0x808080, 0x404040), (0xFF0000, 0x7F0000)] {
            assert!(run(&vec![color; 40 * 30], 40).iter().all(|&p| p == want), "{color:06X}");
        }
    }

    #[test]
    fn gray_stays_gray_and_blur_is_symmetric() {
        let mut s = vec![0; 21 * 21];
        s[10 * 21 + 10] = 0xFFFFFF;
        let out = run(&s, 21);
        for y in 0..21 {
            for x in 0..21 {
                let p = out[y * 21 + x];
                assert_eq!((p >> 16, (p >> 8) & 0xFF), (p & 0xFF, p & 0xFF));
                assert_eq!(p, out[y * 21 + 20 - x]);
                assert_eq!(p, out[(20 - y) * 21 + x]);
                assert!(p == 0 || (x.abs_diff(10) <= REACH && y.abs_diff(10) <= REACH));
            }
        }
        assert!(out[10 * 21 + 10] > 0 && out[10 * 21 + 12] > 0);
    }

    #[test]
    fn stronger_levels_spread_further_without_a_tint() {
        let mut s = vec![0; 101 * 101];
        s[50 * 101 + 50] = 0xFFFFFF;
        for y in 40..61 {
            s[y * 101 + 40..y * 101 + 61].fill(0xFFFFFF);
        }
        let mut reach = 0;
        for strength in 0..=4 {
            let mut out = vec![0; s.len()];
            build(&s, &mut out, 101, strength);
            assert!(out.iter().all(|p| p >> 16 == p & 0xFF && (p >> 8) & 0xFF == p & 0xFF));
            let lit = out.iter().filter(|p| **p != 0).count();
            assert!(lit > reach, "strength {strength}");
            reach = lit;
        }
    }

    #[test]
    fn tiny_pictures_work() {
        for (w, h) in [(1, 1), (2, 9), (6, 1), (7, 7), (8, 2)] {
            assert!(run(&vec![0xFFFFFF; w * h], w).iter().all(|&p| p == 0x7F7F7F), "{w}x{h}");
        }
    }

    #[test]
    #[ignore = "timing; run with --release"]
    fn speed() {
        let s = vec![0x123456; 3840 * 1200];
        let mut out = vec![0; s.len()];
        for strength in [0, 1, 2, 3, 4] {
            let t = std::time::Instant::now();
            build(&s, &mut out, 3840, strength);
            println!("3840x1200, strength {strength}: {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
        }
    }
}
