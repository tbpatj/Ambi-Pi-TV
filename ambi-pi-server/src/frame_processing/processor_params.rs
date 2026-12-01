use crate::utils::Vec2;

#[derive(Clone, Debug)]
pub struct ProcessorParams {
    //a sort of offset from the edges of the frame that is used to determine where the edge samples are taken from.
    pub padding: Vec2<i32>,
    //size of the box that is used to sample the colors around the edge
    pub sample_size: Vec2<i32>,
    pub iterations: Vec2<i32>,
}

impl ProcessorParams {
    pub fn new(i: (i32, i32), s: (i32, i32), p: (i32, i32)) -> Self {
        Self {
            iterations: i.into(),
            sample_size: s.into(),
            padding: p.into(),
        }
    }
}
