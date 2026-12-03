use serde::{Deserialize, Serialize};

/// Which edge of the frame samples come from.
///
/// Directions, as seen from the front of the screen:
/// - `Top` / `Bottom` run left to right.
/// - `Left` / `Right` run top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeType {
    Top,
    Bottom,
    Left,
    Right,
}
