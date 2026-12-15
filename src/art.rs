//! Hakui Koyori traced in single-dot braille strokes at three sizes.
//! Smaller portraits omit fine details to keep the outlines clear.
const LARGE: &str = include_str!("art/koyori-large.txt");
const MEDIUM: &str = include_str!("art/koyori-medium.txt");
const SMALL: &str = include_str!("art/koyori-small.txt");

/// The largest drawing that fits in `width` × `height` cells.
pub fn fit(width: u16, height: u16) -> Option<Vec<&'static str>> {
    [LARGE, MEDIUM, SMALL]
        .into_iter()
        .map(|a| a.lines().collect::<Vec<_>>())
        .find(|rows| {
            rows.len() <= usize::from(height)
                && rows.iter().all(|r| r.chars().count() <= usize::from(width))
        })
}
/// The widest row, for centering.
pub fn width(rows: &[&str]) -> u16 {
    rows.iter().map(|r| r.chars().count()).max().unwrap_or(0) as u16
}
