use std::ops::{Add, Div, Mul, Sub};

#[derive(Copy, Clone, Debug)]
pub struct Vec2<T> {
    pub x: T,
    pub y: T,
}

impl<T> Vec2<T> {
    pub fn new(x: T, y: T) -> Self {
        Self { x, y }
    }

    // pub fn set(&mut self, x: T, y: T) {
    //     self.x = x;
    //     self.y = y;
    // }
}

// Implement basic arithmetic operations for Vec2<T> where T supports the corresponding operations

impl<T: Add<Output = T> + Copy> Add for Vec2<T> {
    type Output = Vec2<T>;

    fn add(self, other: Vec2<T>) -> Vec2<T> {
        Vec2 {
            x: self.x + other.x,
            y: self.y + other.y,
        }
    }
}

impl<T: Sub<Output = T> + Copy> Sub for Vec2<T> {
    type Output = Vec2<T>;

    fn sub(self, other: Vec2<T>) -> Vec2<T> {
        Vec2 {
            x: self.x - other.x,
            y: self.y - other.y,
        }
    }
}

impl<T: Mul<Output = T> + Copy> Mul for Vec2<T> {
    type Output = Vec2<T>;

    fn mul(self, other: Vec2<T>) -> Vec2<T> {
        Vec2 {
            x: self.x * other.x,
            y: self.y * other.y,
        }
    }
}

impl<T: Div<Output = T> + Copy> Div for Vec2<T> {
    type Output = Vec2<T>;

    fn div(self, other: Vec2<T>) -> Vec2<T> {
        Vec2 {
            x: self.x / other.x,
            y: self.y / other.y,
        }
    }
}

// -------  Scalar operations -------

impl<T: Add<Output = T> + Copy> Add<T> for Vec2<T> {
    type Output = Vec2<T>;

    fn add(self, scalar: T) -> Vec2<T> {
        Vec2 {
            x: self.x + scalar,
            y: self.y + scalar,
        }
    }
}

impl<T: Sub<Output = T> + Copy> Sub<T> for Vec2<T> {
    type Output = Vec2<T>;

    fn sub(self, scalar: T) -> Vec2<T> {
        Vec2 {
            x: self.x - scalar,
            y: self.y - scalar,
        }
    }
}

impl<T: Mul<Output = T> + Copy> Mul<T> for Vec2<T> {
    type Output = Vec2<T>;

    fn mul(self, scalar: T) -> Vec2<T> {
        Vec2 {
            x: self.x * scalar,
            y: self.y * scalar,
        }
    }
}

impl<T: Div<Output = T> + Copy> Div<T> for Vec2<T> {
    type Output = Vec2<T>;

    fn div(self, scalar: T) -> Vec2<T> {
        Vec2 {
            x: self.x / scalar,
            y: self.y / scalar,
        }
    }
}

//iimplement From trait to create a Vec2 from a tuple
impl<T> From<(T, T)> for Vec2<T> {
    fn from(tuple: (T, T)) -> Self {
        Self {
            x: tuple.0,
            y: tuple.1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_new() {
        let pos = Vec2::new(3, 4);
        assert_eq!(pos.x, 3);
        assert_eq!(pos.y, 4);
    }

    #[test]
    fn test_new_float() {
        let pos = Vec2::new(1.5, 2.5);
        assert_eq!(pos.x, 1.5);
        assert_eq!(pos.y, 2.5);
    }

    // fn test_set() {
    //     let mut pos = Vec2::new(1, 1);
    //     pos.set(5, 6);
    //     assert_eq!(pos.x, 5);
    //     assert_eq!(pos.y, 6);
    // }

    #[test]
    fn test_pos_add_pos() {
        let pos1 = Vec2::new(1, 2);
        let pos2 = Vec2::new(3, 4);
        let result = pos1 + pos2;
        assert_eq!(result.x, 4);
        assert_eq!(result.y, 6);
    }

    #[test]
    fn test_pos_sub_pos() {
        let pos1 = Vec2::new(10, 20);
        let pos2 = Vec2::new(3, 5);
        let result = pos1 - pos2;
        assert_eq!(result.x, 7);
        assert_eq!(result.y, 15);
    }

    #[test]
    fn test_pos_mul_pos() {
        let pos1 = Vec2::new(2, 3);
        let pos2 = Vec2::new(4, 5);
        let result = pos1 * pos2;
        assert_eq!(result.x, 8);
        assert_eq!(result.y, 15);
    }

    #[test]
    fn test_pos_div_pos() {
        let pos1 = Vec2::new(20, 30);
        let pos2 = Vec2::new(4, 5);
        let result = pos1 / pos2;
        assert_eq!(result.x, 5);
        assert_eq!(result.y, 6);
    }

    #[test]
    fn test_pos_add_scalar() {
        let pos = Vec2::new(1, 2);
        let result = pos + 5;
        assert_eq!(result.x, 6);
        assert_eq!(result.y, 7);
    }

    #[test]
    fn test_pos_add_scalar_float() {
        let pos = Vec2::new(1.5, 2.5);
        let result = pos + 1.0;
        assert_eq!(result.x, 2.5);
        assert_eq!(result.y, 3.5);
    }

    #[test]
    fn test_pos_sub_scalar() {
        let pos = Vec2::new(10, 20);
        let result = pos - 3;
        assert_eq!(result.x, 7);
        assert_eq!(result.y, 17);
    }

    #[test]
    fn test_pos_mul_scalar() {
        let pos = Vec2::new(2, 3);
        let result = pos * 4;
        assert_eq!(result.x, 8);
        assert_eq!(result.y, 12);
    }

    #[test]
    fn test_pos_mul_scalar_float() {
        let pos = Vec2::new(2.0, 3.0);
        let result = pos * 2.5;
        assert_eq!(result.x, 5.0);
        assert_eq!(result.y, 7.5);
    }

    #[test]
    fn test_pos_div_scalar() {
        let pos = Vec2::new(20, 30);
        let result = pos / 5;
        assert_eq!(result.x, 4);
        assert_eq!(result.y, 6);
    }

    #[test]
    fn test_pos_div_scalar_float() {
        let pos = Vec2::new(10.0, 20.0);
        let result = pos / 2.0;
        assert_eq!(result.x, 5.0);
        assert_eq!(result.y, 10.0);
    }

    #[test]
    fn test_from_tuple() {
        let pos: Vec2<i32> = (5, 10).into();
        assert_eq!(pos.x, 5);
        assert_eq!(pos.y, 10);
    }

    #[test]
    fn test_from_tuple_float() {
        let pos: Vec2<f64> = (1.5, 2.5).into();
        assert_eq!(pos.x, 1.5);
        assert_eq!(pos.y, 2.5);
    }

    #[test]
    fn test_copy_semantics() {
        let pos1 = Vec2::new(3, 4);
        let pos2 = pos1;
        // Both should be usable since Pos derives Copy
        assert_eq!(pos1.x, pos2.x);
        assert_eq!(pos1.y, pos2.y);
    }

    #[test]
    fn test_chained_operations() {
        let pos = Vec2::new(1, 1);
        let result = (pos + 5) * 2;
        // (1 + 5) * 2 = 6 * 2 = 12
        assert_eq!(result.x, 12);
        assert_eq!(result.y, 12);
    }
}
