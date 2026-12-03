use crate::frame_processing::edge_type::EdgeType;
use serde::{Deserialize, Serialize};

/// Named ranges into the flat Top, Bottom, Left, Right sample row.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct SampleLayout {
    pub top_start: usize,
    pub top_end: usize,
    pub bottom_start: usize,
    pub bottom_end: usize,
    pub left_start: usize,
    pub left_end: usize,
    pub right_start: usize,
    pub right_end: usize,
}

impl SampleLayout {
    pub fn from_iterations(iterations_x: i32, iterations_y: i32) -> Self {
        let x = iterations_x.max(0) as usize;
        let y = iterations_y.max(0) as usize;
        Self {
            top_start: 0,
            top_end: x,
            bottom_start: x,
            bottom_end: 2 * x,
            left_start: 2 * x,
            left_end: 2 * x + y,
            right_start: 2 * x + y,
            right_end: 2 * x + 2 * y,
        }
    }

    pub fn len(&self) -> usize {
        self.right_end
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// `start..end` of one edge in the flat sample row.
    pub fn edge_range(&self, edge: EdgeType) -> std::ops::Range<usize> {
        match edge {
            EdgeType::Top => self.top_start..self.top_end,
            EdgeType::Bottom => self.bottom_start..self.bottom_end,
            EdgeType::Left => self.left_start..self.left_end,
            EdgeType::Right => self.right_start..self.right_end,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_matches_legacy_order() {
        let layout = SampleLayout::from_iterations(16, 9);
        assert_eq!(layout.top_start, 0);
        assert_eq!(layout.top_end, 16);
        assert_eq!(layout.bottom_start, 16);
        assert_eq!(layout.bottom_end, 32);
        assert_eq!(layout.left_start, 32);
        assert_eq!(layout.left_end, 41);
        assert_eq!(layout.right_start, 41);
        assert_eq!(layout.right_end, 50);
        assert_eq!(layout.len(), 50);
    }
}
