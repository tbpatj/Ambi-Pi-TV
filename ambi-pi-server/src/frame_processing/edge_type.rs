/// Represents which edge of the frame the samples are from
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeType {
    Top,
    Bottom,
    Left,
    Right,
}
