use fractal_algebra::fractaledge::FractalEdge;
use fractal_algebra::resonance::{PhaseShift, Resonance, ResonantTransform};
use num_complex::Complex32;

fn main() {
    let a = FractalEdge {
        amplitude: Complex32::new(1.0, 0.0),
        location: 7,
        phase: 0.1,
    };

    let b = FractalEdge {
        amplitude: Complex32::new(1.2, 0.1),
        location: 9,
        phase: 0.12,
    };

    println!("a law: {}", a.resonance_law());
    println!("a score: {:.4}", a.resonance_score());
    println!("similarity: {:.4}", a.resonance_similarity(&b));

    let shifted = PhaseShift { delta: 0.2 }.apply(&a);
    println!("shifted phase: {:.4}", shifted.phase);
    println!("delta law: {:?}", PhaseShift { delta: 0.2 }.transform_law(&a));
}
