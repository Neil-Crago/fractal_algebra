use fractal_algebra::{
    Cochain, EuclideanHodge, SimplicialComplex, Vec3, implicit_heat_step, solve_poisson_dirichlet,
};
use std::f32::consts::TAU;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut vertices = vec![Vec3::ZERO];
    for index in 0..6 {
        let angle = TAU * index as f32 / 6.0;
        vertices.push(Vec3 {
            x: angle.cos(),
            y: angle.sin(),
            z: 0.0,
        });
    }
    let triangles = (0..6).map(|index| [0, index + 1, (index + 1) % 6 + 1]);
    let complex = SimplicialComplex::from_triangles(vertices, triangles)?;
    let hodge = EuclideanHodge::new(&complex)?;

    println!(
        "cells: {} vertices, {} edges, {} faces; Euler characteristic {}",
        complex.cell_count(0)?,
        complex.cell_count(1)?,
        complex.cell_count(2)?,
        complex.euler_characteristic()
    );
    println!("Betti numbers: {:?}", complex.betti_numbers());

    let boundary: Vec<_> = (1..=6)
        .map(|vertex| {
            let angle = TAU * (vertex - 1) as f32 / 6.0;
            (vertex, f64::from(angle.cos()))
        })
        .collect();
    let harmonic =
        solve_poisson_dirichlet(&complex, &hodge, &Cochain::new(0, vec![0.0; 7]), &boundary)?;
    println!("harmonic center potential: {:.6}", harmonic.values[0]);

    let hot_center = Cochain::new(0, vec![1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    let cooled = implicit_heat_step(
        &complex,
        &hodge,
        &hot_center,
        0.1,
        &(1..=6).map(|vertex| (vertex, 0.0)).collect::<Vec<_>>(),
    )?;
    println!("center after one heat step: {:.6}", cooled.values[0]);
    Ok(())
}
