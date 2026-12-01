//! Cutting tall pictures into stacked pieces a graphics chip can hold.

/// `(first row, rows)` of each stacked piece of a picture `h` rows tall,
/// at most `tile` rows each.
pub fn tile_rows(h: u32, tile: u32) -> Vec<(u32, u32)> {
    let tile = tile.max(1);
    (0..h.div_ceil(tile)).map(|i| (i * tile, tile.min(h - i * tile))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_pages_are_one_piece() {
        assert_eq!(tile_rows(1450, 4096), vec![(0, 1450)]);
        assert_eq!(tile_rows(4096, 4096), vec![(0, 4096)]);
    }

    #[test]
    fn tall_strips_are_cut_into_stacked_pieces() {
        assert_eq!(tile_rows(10000, 4096), vec![(0, 4096), (4096, 4096), (8192, 1808)]);
    }
}
