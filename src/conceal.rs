//! Builds the mosaic shown by the blur brush and the blur box.
//!
//! Every block of pixels becomes one average color, so the detail inside it is gone. Short text in
//! a known font can still be guessed from the colors; the solid box is the tool for secrets.

/// Fills `out` with a mosaic of `source`. Both are `width` pixels per row.
pub fn build(source: &[u32], out: &mut [u32], width: usize, block: usize) {
    assert!(width > 0 && block > 0 && source.len() == out.len() && source.len().is_multiple_of(width));
    let mut sums = vec![[0u32; 3]; width.div_ceil(block)];
    for (band, target) in source.chunks(block * width).zip(out.chunks_mut(block * width)) {
        sums.fill([0; 3]);
        for row in band.chunks(width) {
            for (sum, pixels) in sums.iter_mut().zip(row.chunks(block)) {
                for p in pixels {
                    sum[0] += (p >> 16) & 0xFF;
                    sum[1] += (p >> 8) & 0xFF;
                    sum[2] += p & 0xFF;
                }
            }
        }
        let (first, rest) = target.split_at_mut(width);
        let lines = band.len() / width;
        for (sum, cell) in sums.iter().zip(first.chunks_mut(block)) {
            // Blocks at the right and bottom edges can be smaller.
            let count = (lines * cell.len()) as u32;
            let [r, g, b] = sum.map(|s| (s + count / 2) / count);
            cell.fill(r << 16 | g << 8 | b);
        }
        rest.chunks_mut(width).for_each(|row| row.copy_from_slice(first));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &[u32], width: usize, block: usize) -> Vec<u32> {
        let mut out = vec![0; source.len()];
        build(source, &mut out, width, block);
        out
    }

    #[test]
    fn flat_colors_do_not_change() {
        for color in [0xFFFFFF, 0, 0x4666FF, 0x010203] {
            for (w, h) in [(1, 1), (5, 40), (97, 31), (120, 60)] {
                assert!(run(&vec![color; w * h], w, 12).iter().all(|p| *p == color), "{color:06X} {w}x{h}");
            }
        }
    }

    #[test]
    fn detail_inside_a_block_is_gone() {
        // Two pictures that differ only in how the pixels are arranged inside each block.
        let (w, h) = (240, 120);
        let stripes: Vec<u32> = (0..w * h).map(|i| if i % w % 4 < 2 { 0xFFFFFF } else { 0 }).collect();
        let checks: Vec<u32> = (0..w * h).map(|i| if (i % w / 2 + i / w / 2) % 2 == 0 { 0xFFFFFF } else { 0 }).collect();
        assert_ne!(stripes, checks);
        assert_eq!(run(&stripes, w, 12), run(&checks, w, 12));
    }

    #[test]
    fn every_block_is_one_average_color() {
        // 5 x 3 pixels with blocks of 2: the right and bottom blocks are cut off.
        let source: Vec<u32> = (0..15).map(|i| i * 10).collect();
        let row = [30, 30, 50, 50, 65];
        let last = [105, 105, 125, 125, 140];
        assert_eq!(run(&source, 5, 2), [row, row, last].concat());
    }

    #[test]
    #[ignore = "timing; run with --release"]
    fn speed() {
        let s = vec![0x123456; 3840 * 1200];
        let mut out = vec![0; s.len()];
        let t = std::time::Instant::now();
        build(&s, &mut out, 3840, 14);
        println!("3840x1200 concealed: {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
    }
}
