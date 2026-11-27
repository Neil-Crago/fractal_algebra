# Topology and discrete exterior calculus

`fractal_algebra` separates topology, geometry, and differential forms:

- [`SimplicialComplex`](../src/topology.rs) owns vertices, oriented edges, and oriented triangles.
- [`Cochain`](../src/topology.rs) stores real values on cells of one degree.
- [`EuclideanHodge`](../src/dec.rs) derives positive diagonal metric weights from embedded geometry.
- [`DiagonalHodge`](../src/dec.rs) supplies an explicit weighted metric.

This separation is important: a graph's adjacency is topological, while lengths,
areas, and Hodge stars depend on a metric.

## Construct a mesh

```rust
use fractal_algebra::{SimplicialComplex, Vec3};

let complex = SimplicialComplex::from_triangles(
    vec![
        Vec3 { x: 0.0, y: 0.0, z: 0.0 },
        Vec3 { x: 1.0, y: 0.0, z: 0.0 },
        Vec3 { x: 0.5, y: 0.8660254, z: 0.0 },
    ],
    [[0, 1, 2]],
)?;
# Ok::<(), fractal_algebra::TopologyError>(())
```

Edges are canonically oriented by vertex identifier. Triangle orientation is
the vertex order passed by the caller. Reversing a triangle reverses the signs of
its boundary.

## Chains, cochains, and derivatives

The boundary operator maps k-chains to `(k - 1)`-chains:

```rust
# use fractal_algebra::{Chain, Cochain, SimplicialComplex, Vec3};
# let complex = SimplicialComplex::from_triangles(
#     vec![Vec3::ZERO, Vec3::X, Vec3::Y], [[0, 1, 2]]
# ).unwrap();
let face_boundary = complex.boundary(&Chain::new(2, vec![1.0]))?;
assert!(complex.boundary(&face_boundary)?.coefficients.iter().all(|x| *x == 0.0));

let gradient = complex.exterior_derivative(&Cochain::new(0, vec![1.0, 2.0, 4.0]))?;
# Ok::<(), fractal_algebra::TopologyError>(())
```

The implementation guarantees `boundary(boundary(chain)) = 0` and
`d(d(cochain)) = 0` for compatible dimensions.

## Hodge stars and Laplacians

`EuclideanHodge` uses:

- inverse edge length for one-dimensional edge weights;
- barycentric vertex dual areas for triangular meshes;
- cotangent edge weights for triangular meshes;
- inverse primal face area.

The current circumcentric/cotangent implementation rejects a non-positive edge
weight instead of returning a silently unsafe signed metric. Use
`DiagonalHodge::new` for a weighted-network model or an alternate discretization.

Available operators include:

- `codifferential`
- `hodge_laplacian`
- `inner_product`
- `stiffness_action`

## Solves

The crate provides sparse-matrix-free conjugate-gradient solves:

- `solve_poisson_dirichlet` solves the scalar weak-form Poisson problem with
  explicit fixed vertices.
- `implicit_heat_step` performs an unconditionally stable backward-Euler step.

At least one Dirichlet value is currently required for Poisson solving. Each
disconnected component must have enough fixed data to remove the constant
nullspace.

Run the full 2D example:

```text
cargo run --example 05_dec
```

## Current scope

The implementation supports 0-, 1-, and 2-dimensional real cochains. It does not
yet provide sparse persistent matrices, complex-valued DEC cochains, spectral
solvers, manifold repair, or a general high-dimensional simplicial complex.
