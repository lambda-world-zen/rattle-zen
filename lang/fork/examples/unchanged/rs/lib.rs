// A Rust-dialect crate that must compile to the same bytes with and without Gaucho.
pub enum Shape {
    Square(u64),
    Rect(u64, u64),
}

pub fn area(shape: &Shape) -> u64 {
    match shape {
        Shape::Square(side) => side.wrapping_mul(*side),
        Shape::Rect(width, height) => width.wrapping_mul(*height),
    }
}
