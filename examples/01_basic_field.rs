use fractal_algebra::FractalField;
use num_complex::Complex;

fn main() {
    let base = FractalField::one();
    let scaled = base.clone() * Complex::new(2.0, 0.5);
    let combined = base.clone() + scaled.clone();

    println!("base edges: {}", base.edges.len());
    println!("scaled edges: {}", scaled.edges.len());
    println!("combined signature: {:?}", combined.signature());
    println!("combined is zero: {}", combined.is_zero());
}
