//! Discrete exterior calculus on an oriented [`SimplicialComplex`].
//!
//! The implementation uses diagonal Hodge operators. In two dimensions it uses
//! the circumcentric primal/dual construction, so non-Delaunay triangulations
//! are rejected rather than producing unsafe signed edge weights.

use crate::topology::{Cochain, SimplicialComplex, TopologyError};
use crate::vec3::Vec3;
use thiserror::Error;

/// Errors raised by DEC metrics and solvers.
#[derive(Debug, Error)]
pub enum DecError {
    #[error(transparent)]
    Topology(#[from] TopologyError),
    #[error("Hodge weight {weight} for cell {index} of degree {degree} is not positive")]
    NonPositiveHodgeWeight {
        degree: usize,
        index: usize,
        weight: f64,
    },
    #[error("cell geometry is degenerate at degree {degree}, cell {index}")]
    DegenerateGeometry { degree: usize, index: usize },
    #[error("unsupported cochain degree {0}")]
    UnsupportedDegree(usize),
    #[error("fixed vertex {0} is not present")]
    InvalidBoundaryVertex(usize),
    #[error("fixed vertex {0} was specified more than once")]
    DuplicateBoundaryVertex(usize),
    #[error("fixed values must be finite")]
    NonFiniteBoundaryValue,
    #[error("time step must be finite and positive")]
    InvalidTimeStep,
    #[error("solver requires a nonempty free vertex set")]
    NoFreeVertices,
    #[error(
        "conjugate-gradient solver did not converge after {iterations} iterations (relative residual {residual})"
    )]
    ConvergenceFailure { iterations: usize, residual: f64 },
    #[error("DEC operator produced non-finite coefficients")]
    NonFiniteCoefficients,
}

/// A diagonal Hodge star represented by its positive cell weights.
///
/// `star_k` is defined here as multiplication of primal k-cochain values by
/// the corresponding dual/primal measure. [`HodgeStar::inverse`] is therefore
/// elementwise division.
pub trait HodgeStar {
    fn weights(&self, degree: usize) -> Result<&[f64], DecError>;

    fn apply(&self, cochain: &Cochain) -> Result<Cochain, DecError> {
        let weights = self.weights(cochain.degree)?;
        if weights.len() != cochain.values.len() {
            return Err(TopologyError::WrongSize {
                degree: cochain.degree,
                expected: weights.len(),
                found: cochain.values.len(),
            }
            .into());
        }
        Ok(Cochain::new(
            cochain.degree,
            cochain
                .values
                .iter()
                .zip(weights)
                .map(|(value, weight)| value * weight)
                .collect(),
        ))
    }

    fn inverse(&self, cochain: &Cochain) -> Result<Cochain, DecError> {
        let weights = self.weights(cochain.degree)?;
        if weights.len() != cochain.values.len() {
            return Err(TopologyError::WrongSize {
                degree: cochain.degree,
                expected: weights.len(),
                found: cochain.values.len(),
            }
            .into());
        }
        Ok(Cochain::new(
            cochain.degree,
            cochain
                .values
                .iter()
                .zip(weights)
                .map(|(value, weight)| value / weight)
                .collect(),
        ))
    }
}

/// Caller-supplied positive diagonal Hodge weights.
///
/// This is useful for weighted networks, alternate dual meshes, and
/// experimental metrics that do not use Euclidean circumcentric geometry.
#[derive(Clone, Debug)]
pub struct DiagonalHodge {
    weights: [Vec<f64>; 3],
}

impl DiagonalHodge {
    pub fn new(complex: &SimplicialComplex, weights: [Vec<f64>; 3]) -> Result<Self, DecError> {
        for (degree, degree_weights) in weights.iter().enumerate() {
            let expected = complex.cell_count(degree)?;
            if degree_weights.len() != expected {
                return Err(TopologyError::WrongSize {
                    degree,
                    expected,
                    found: degree_weights.len(),
                }
                .into());
            }
            for (index, weight) in degree_weights.iter().enumerate() {
                validate_hodge_weight(degree, index, *weight)?;
            }
        }
        Ok(Self { weights })
    }
}

impl HodgeStar for DiagonalHodge {
    fn weights(&self, degree: usize) -> Result<&[f64], DecError> {
        self.weights
            .get(degree)
            .map(Vec::as_slice)
            .ok_or(DecError::UnsupportedDegree(degree))
    }
}

/// Euclidean diagonal Hodge weights derived from embedded cell geometry.
///
/// For a one-dimensional complex, vertex weights are half the incident edge
/// lengths and edge weights are inverse edge lengths. For a triangular complex,
/// vertex weights use barycentric dual areas, edge weights use the cotangent
/// metric, and face weights are inverse primal areas.
#[derive(Clone, Debug)]
pub struct EuclideanHodge {
    weights: [Vec<f64>; 3],
}

impl EuclideanHodge {
    pub fn new(complex: &SimplicialComplex) -> Result<Self, DecError> {
        let mut h0 = vec![0.0; complex.cell_count(0)?];
        let mut h1 = vec![0.0; complex.cell_count(1)?];
        let mut h2 = vec![0.0; complex.cell_count(2)?];

        if complex.cell_count(2)? == 0 {
            for (index, edge) in complex.edges().iter().enumerate() {
                let length = distance(
                    complex.vertex_position(edge.vertices[0])?,
                    complex.vertex_position(edge.vertices[1])?,
                );
                if !length.is_finite() || length <= 0.0 {
                    return Err(DecError::DegenerateGeometry { degree: 1, index });
                }
                h1[index] = 1.0 / length;
                h0[edge.vertices[0].0] += 0.5 * length;
                h0[edge.vertices[1].0] += 0.5 * length;
            }
        } else {
            for (face_index, face) in complex.faces().iter().enumerate() {
                let [a, b, c] = face.vertices.map(|id| complex.vertex_position(id).unwrap());
                let twice_area = twice_area(a, b, c);
                if !twice_area.is_finite() || twice_area <= f64::EPSILON {
                    return Err(DecError::DegenerateGeometry {
                        degree: 2,
                        index: face_index,
                    });
                }
                let area = 0.5 * twice_area;
                h2[face_index] = 1.0 / area;
                for vertex in face.vertices {
                    h0[vertex.0] += area / 3.0;
                }
            }

            for (edge_index, edge) in complex.edges().iter().enumerate() {
                let mut weight = 0.0;
                for (face_index, face) in complex.faces().iter().enumerate() {
                    if edge_on_face(*edge, *face) {
                        let opposite = face
                            .vertices
                            .into_iter()
                            .find(|vertex| {
                                *vertex != edge.vertices[0] && *vertex != edge.vertices[1]
                            })
                            .expect("a nondegenerate face has one opposite vertex");
                        weight += 0.5
                            * cotangent_at(
                                complex.vertex_position(opposite)?,
                                complex.vertex_position(edge.vertices[0])?,
                                complex.vertex_position(edge.vertices[1])?,
                                face_index,
                            )?;
                    }
                }
                h1[edge_index] = weight;
            }
        }

        for (degree, weights) in h0
            .iter()
            .enumerate()
            .map(|(index, weight)| (0, (index, weight)))
            .chain(
                h1.iter()
                    .enumerate()
                    .map(|(index, weight)| (1, (index, weight))),
            )
            .chain(
                h2.iter()
                    .enumerate()
                    .map(|(index, weight)| (2, (index, weight))),
            )
        {
            let (index, weight) = weights;
            validate_hodge_weight(degree, index, *weight)?;
        }

        Ok(Self {
            weights: [h0, h1, h2],
        })
    }
}

impl HodgeStar for EuclideanHodge {
    fn weights(&self, degree: usize) -> Result<&[f64], DecError> {
        self.weights
            .get(degree)
            .map(Vec::as_slice)
            .ok_or(DecError::UnsupportedDegree(degree))
    }
}

/// Applies the codifferential `delta = *^-1 d^T *` to a cochain.
pub fn codifferential(
    complex: &SimplicialComplex,
    hodge: &impl HodgeStar,
    cochain: &Cochain,
) -> Result<Cochain, DecError> {
    complex.validate_cochain(cochain)?;
    if cochain.degree == 0 {
        return Err(DecError::UnsupportedDegree(cochain.degree));
    }

    let upper_weights = hodge.weights(cochain.degree)?;
    if upper_weights.len() != cochain.values.len() {
        return Err(TopologyError::WrongSize {
            degree: cochain.degree,
            expected: upper_weights.len(),
            found: cochain.values.len(),
        }
        .into());
    }
    let lower_weights = hodge.weights(cochain.degree - 1)?;
    if lower_weights.len() != complex.cell_count(cochain.degree - 1)? {
        return Err(TopologyError::WrongSize {
            degree: cochain.degree - 1,
            expected: complex.cell_count(cochain.degree - 1)?,
            found: lower_weights.len(),
        }
        .into());
    }
    let mut result = vec![0.0; lower_weights.len()];

    match cochain.degree {
        1 => {
            for (edge_index, edge) in complex.edges().iter().enumerate() {
                let flux = upper_weights[edge_index] * cochain.values[edge_index];
                result[edge.vertices[0].0] -= flux;
                result[edge.vertices[1].0] += flux;
            }
        }
        2 => {
            for (face_index, face) in complex.faces().iter().enumerate() {
                let flux = upper_weights[face_index] * cochain.values[face_index];
                for (edge, sign) in complex.face_boundary_terms(*face) {
                    result[edge.0] += sign * flux;
                }
            }
        }
        _ => return Err(DecError::UnsupportedDegree(cochain.degree)),
    }

    for (value, weight) in result.iter_mut().zip(lower_weights) {
        *value /= weight;
    }
    Ok(Cochain::new(cochain.degree - 1, result))
}

/// Applies the Hodge Laplacian `d delta + delta d`.
pub fn hodge_laplacian(
    complex: &SimplicialComplex,
    hodge: &impl HodgeStar,
    cochain: &Cochain,
) -> Result<Cochain, DecError> {
    complex.validate_cochain(cochain)?;
    let mut result = vec![0.0; cochain.values.len()];

    if cochain.degree > 0 {
        let lower = codifferential(complex, hodge, cochain)?;
        let raised = complex.exterior_derivative(&lower)?;
        add_into(&mut result, &raised.values);
    }
    if cochain.degree < 2 {
        let raised = complex.exterior_derivative(cochain)?;
        let lowered = codifferential(complex, hodge, &raised)?;
        add_into(&mut result, &lowered.values);
    }
    Ok(Cochain::new(cochain.degree, result))
}

/// Returns the Hodge inner product of equal-degree cochains.
pub fn inner_product(
    complex: &SimplicialComplex,
    hodge: &impl HodgeStar,
    left: &Cochain,
    right: &Cochain,
) -> Result<f64, DecError> {
    complex.validate_cochain(left)?;
    complex.validate_cochain(right)?;
    if left.degree != right.degree {
        return Err(DecError::UnsupportedDegree(right.degree));
    }
    let weights = hodge.weights(left.degree)?;
    if weights.len() != left.values.len() {
        return Err(TopologyError::WrongSize {
            degree: left.degree,
            expected: left.values.len(),
            found: weights.len(),
        }
        .into());
    }
    Ok(left
        .values
        .iter()
        .zip(&right.values)
        .zip(weights)
        .map(|((left, right), weight)| left * right * weight)
        .sum())
}

/// Returns the cotangent stiffness energy matrix action `d^T H1 d`.
pub fn stiffness_action(
    complex: &SimplicialComplex,
    hodge: &impl HodgeStar,
    vertex_values: &[f64],
) -> Result<Vec<f64>, DecError> {
    if vertex_values.len() != complex.cell_count(0)? {
        return Err(TopologyError::WrongSize {
            degree: 0,
            expected: complex.cell_count(0)?,
            found: vertex_values.len(),
        }
        .into());
    }
    let edge_weights = hodge.weights(1)?;
    if edge_weights.len() != complex.cell_count(1)? {
        return Err(TopologyError::WrongSize {
            degree: 1,
            expected: complex.cell_count(1)?,
            found: edge_weights.len(),
        }
        .into());
    }
    let mut result = vec![0.0; vertex_values.len()];
    for (edge_index, edge) in complex.edges().iter().enumerate() {
        let difference = vertex_values[edge.vertices[1].0] - vertex_values[edge.vertices[0].0];
        let weighted = edge_weights[edge_index] * difference;
        result[edge.vertices[0].0] -= weighted;
        result[edge.vertices[1].0] += weighted;
    }
    ensure_finite(&result)?;
    Ok(result)
}

/// Solves `Δu = source` as a positive-definite Dirichlet Poisson problem.
///
/// `fixed` contains `(vertex_index, value)` boundary constraints. The Hodge
/// Laplacian's constant nullspace is removed by requiring at least one fixed
/// vertex. The solver is the conjugate-gradient method on the free subspace.
pub fn solve_poisson_dirichlet(
    complex: &SimplicialComplex,
    hodge: &impl HodgeStar,
    source: &Cochain,
    fixed: &[(usize, f64)],
) -> Result<Cochain, DecError> {
    complex.validate_cochain(source)?;
    if source.degree != 0 {
        return Err(DecError::UnsupportedDegree(source.degree));
    }
    let boundary = validate_fixed_vertices(complex, fixed)?;
    let h0 = hodge.weights(0)?;
    if h0.len() != complex.cell_count(0)? {
        return Err(TopologyError::WrongSize {
            degree: 0,
            expected: complex.cell_count(0)?,
            found: h0.len(),
        }
        .into());
    }
    let free: Vec<_> = (0..complex.cell_count(0)?)
        .filter(|vertex| !boundary[*vertex].is_some())
        .collect();
    if free.is_empty() {
        return Err(DecError::NoFreeVertices);
    }

    let fixed_vector: Vec<_> = boundary.iter().map(|value| value.unwrap_or(0.0)).collect();
    let fixed_action = stiffness_action(complex, hodge, &fixed_vector)?;
    let rhs_free: Vec<_> = free
        .iter()
        .map(|&vertex| h0[vertex] * source.values[vertex] - fixed_action[vertex])
        .collect();

    let action = |free_values: &[f64]| {
        let mut embedded = vec![0.0; boundary.len()];
        for (slot, &vertex) in free.iter().enumerate() {
            embedded[vertex] = free_values[slot];
        }
        let action = stiffness_action(complex, hodge, &embedded)?;
        Ok(free.iter().map(|&vertex| action[vertex]).collect())
    };
    let free_solution = conjugate_gradient(
        action,
        &rhs_free,
        1.0e-11,
        free.len().saturating_mul(20).max(100),
    )?;
    let mut solution = fixed_vector;
    for (slot, &vertex) in free.iter().enumerate() {
        solution[vertex] = free_solution[slot];
    }
    Ok(Cochain::new(0, solution))
}

/// Advances a scalar cochain by one unconditionally stable implicit heat step.
///
/// The method solves `(H0 + dt A)u_next = H0 u`, with optional fixed Dirichlet
/// values.
pub fn implicit_heat_step(
    complex: &SimplicialComplex,
    hodge: &impl HodgeStar,
    current: &Cochain,
    time_step: f64,
    fixed: &[(usize, f64)],
) -> Result<Cochain, DecError> {
    complex.validate_cochain(current)?;
    if current.degree != 0 {
        return Err(DecError::UnsupportedDegree(current.degree));
    }
    if !time_step.is_finite() || time_step <= 0.0 {
        return Err(DecError::InvalidTimeStep);
    }
    let boundary = validate_fixed_vertices(complex, fixed)?;
    let h0 = hodge.weights(0)?;
    if h0.len() != current.values.len() {
        return Err(TopologyError::WrongSize {
            degree: 0,
            expected: current.values.len(),
            found: h0.len(),
        }
        .into());
    }
    let free: Vec<_> = (0..current.values.len())
        .filter(|vertex| !boundary[*vertex].is_some())
        .collect();
    if free.is_empty() {
        return Ok(Cochain::new(
            0,
            boundary.into_iter().map(Option::unwrap).collect(),
        ));
    }

    let fixed_vector: Vec<_> = boundary.iter().map(|value| value.unwrap_or(0.0)).collect();
    let fixed_stiffness = stiffness_action(complex, hodge, &fixed_vector)?;
    let rhs: Vec<_> = free
        .iter()
        .map(|&vertex| h0[vertex] * current.values[vertex] - time_step * fixed_stiffness[vertex])
        .collect();
    let action = |free_values: &[f64]| {
        let mut embedded = vec![0.0; boundary.len()];
        for (slot, &vertex) in free.iter().enumerate() {
            embedded[vertex] = free_values[slot];
        }
        let stiffness = stiffness_action(complex, hodge, &embedded)?;
        Ok(free
            .iter()
            .map(|&vertex| h0[vertex] * embedded[vertex] + time_step * stiffness[vertex])
            .collect())
    };
    let values = conjugate_gradient(
        action,
        &rhs,
        1.0e-12,
        free.len().saturating_mul(20).max(100),
    )?;
    let mut result = fixed_vector;
    for (slot, &vertex) in free.iter().enumerate() {
        result[vertex] = values[slot];
    }
    Ok(Cochain::new(0, result))
}

fn validate_fixed_vertices(
    complex: &SimplicialComplex,
    fixed: &[(usize, f64)],
) -> Result<Vec<Option<f64>>, DecError> {
    let mut result = vec![None; complex.cell_count(0)?];
    for &(vertex, value) in fixed {
        if vertex >= result.len() {
            return Err(DecError::InvalidBoundaryVertex(vertex));
        }
        if !value.is_finite() {
            return Err(DecError::NonFiniteBoundaryValue);
        }
        if result[vertex].replace(value).is_some() {
            return Err(DecError::DuplicateBoundaryVertex(vertex));
        }
    }
    Ok(result)
}

fn conjugate_gradient(
    action: impl Fn(&[f64]) -> Result<Vec<f64>, DecError>,
    rhs: &[f64],
    tolerance: f64,
    maximum_iterations: usize,
) -> Result<Vec<f64>, DecError> {
    let mut x = vec![0.0; rhs.len()];
    let mut residual = rhs.to_vec();
    let mut direction = residual.clone();
    let rhs_norm = dot(rhs, rhs).sqrt();
    if rhs_norm == 0.0 {
        return Ok(x);
    }
    let mut residual_squared = dot(&residual, &residual);

    for iteration in 0..maximum_iterations {
        let action_direction = action(&direction)?;
        let denominator = dot(&direction, &action_direction);
        if !denominator.is_finite() || denominator <= 0.0 {
            return Err(DecError::NonFiniteCoefficients);
        }
        let alpha = residual_squared / denominator;
        for index in 0..x.len() {
            x[index] += alpha * direction[index];
            residual[index] -= alpha * action_direction[index];
        }
        let next_residual_squared = dot(&residual, &residual);
        let relative_residual = next_residual_squared.sqrt() / rhs_norm;
        if relative_residual <= tolerance {
            return Ok(x);
        }
        let beta = next_residual_squared / residual_squared;
        for index in 0..direction.len() {
            direction[index] = residual[index] + beta * direction[index];
        }
        residual_squared = next_residual_squared;
        if iteration + 1 == maximum_iterations {
            return Err(DecError::ConvergenceFailure {
                iterations: maximum_iterations,
                residual: relative_residual,
            });
        }
    }
    unreachable!()
}

fn edge_on_face(edge: crate::topology::Edge, face: crate::topology::Face) -> bool {
    face.vertices.contains(&edge.vertices[0]) && face.vertices.contains(&edge.vertices[1])
}

fn cotangent_at(
    vertex: Vec3,
    endpoint_a: Vec3,
    endpoint_b: Vec3,
    face_index: usize,
) -> Result<f64, DecError> {
    let a = endpoint_a - vertex;
    let b = endpoint_b - vertex;
    let double_area = cross_norm(a, b);
    if double_area <= f64::EPSILON {
        return Err(DecError::DegenerateGeometry {
            degree: 2,
            index: face_index,
        });
    }
    Ok(f64::from(a.dot(b)) / double_area)
}

fn twice_area(a: Vec3, b: Vec3, c: Vec3) -> f64 {
    cross_norm(b - a, c - a)
}

fn cross_norm(a: Vec3, b: Vec3) -> f64 {
    let cross = Vec3 {
        x: a.y * b.z - a.z * b.y,
        y: a.z * b.x - a.x * b.z,
        z: a.x * b.y - a.y * b.x,
    };
    f64::from(cross.norm())
}

fn distance(a: Vec3, b: Vec3) -> f64 {
    f64::from((a - b).norm())
}

fn validate_hodge_weight(degree: usize, index: usize, weight: f64) -> Result<(), DecError> {
    if !weight.is_finite() || weight <= 0.0 {
        return Err(DecError::NonPositiveHodgeWeight {
            degree,
            index,
            weight,
        });
    }
    Ok(())
}

fn add_into(target: &mut [f64], source: &[f64]) {
    for (target, source) in target.iter_mut().zip(source) {
        *target += source;
    }
}

fn dot(left: &[f64], right: &[f64]) -> f64 {
    left.iter()
        .zip(right)
        .map(|(left, right)| left * right)
        .sum()
}

fn ensure_finite(values: &[f64]) -> Result<(), DecError> {
    if values.iter().all(|value| value.is_finite()) {
        Ok(())
    } else {
        Err(DecError::NonFiniteCoefficients)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::topology::Chain;

    fn triangle() -> SimplicialComplex {
        let root_three = 3.0_f32.sqrt();
        SimplicialComplex::from_triangles(
            vec![
                Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                Vec3 {
                    x: 1.0,
                    y: 0.0,
                    z: 0.0,
                },
                Vec3 {
                    x: 0.5,
                    y: root_three / 2.0,
                    z: 0.0,
                },
            ],
            [[0, 1, 2]],
        )
        .unwrap()
    }

    #[test]
    fn boundary_squared_is_zero() {
        let complex = triangle();
        let boundary = complex.boundary(&Chain::new(2, vec![1.0])).unwrap();
        let twice_boundary = complex.boundary(&boundary).unwrap();
        assert!(
            twice_boundary
                .coefficients
                .iter()
                .all(|value| value.abs() < 1.0e-12)
        );
    }

    #[test]
    fn exterior_derivative_squared_is_zero() {
        let complex = triangle();
        let form = Cochain::new(0, vec![1.0, 2.0, -3.0]);
        let squared = complex
            .exterior_derivative(&complex.exterior_derivative(&form).unwrap())
            .unwrap();
        assert!(squared.values.iter().all(|value| value.abs() < 1.0e-12));
    }

    #[test]
    fn single_triangle_has_disk_topology() {
        let complex = triangle();
        assert_eq!(complex.euler_characteristic(), 1);
        assert_eq!(complex.betti_numbers(), (1, 0, 0));
    }

    #[test]
    fn laplacian_annihilates_constants() {
        let complex = triangle();
        let hodge = EuclideanHodge::new(&complex).unwrap();
        let result = hodge_laplacian(&complex, &hodge, &Cochain::new(0, vec![4.0; 3])).unwrap();
        assert!(result.values.iter().all(|value| value.abs() < 1.0e-10));
    }

    #[test]
    fn stiffness_action_is_positive_semidefinite() {
        let complex = triangle();
        let hodge = EuclideanHodge::new(&complex).unwrap();
        let values = [1.0, -2.0, 3.5];
        let action = stiffness_action(&complex, &hodge, &values).unwrap();
        let energy: f64 = values.iter().zip(action).map(|(a, b)| a * b).sum();
        assert!(energy >= -1.0e-12);
    }

    #[test]
    fn dirichlet_poisson_solves_linear_potential() {
        let complex = triangle();
        let hodge = EuclideanHodge::new(&complex).unwrap();
        let solution = solve_poisson_dirichlet(
            &complex,
            &hodge,
            &Cochain::new(0, vec![0.0; 3]),
            &[(0, 0.0), (1, 1.0), (2, 0.5)],
        );
        assert!(matches!(solution, Err(DecError::NoFreeVertices)));
        let solved = solve_poisson_dirichlet(
            &complex,
            &hodge,
            &Cochain::new(0, vec![0.0; 3]),
            &[(0, 0.0), (1, 1.0)],
        )
        .unwrap();
        assert!((solved.values[2] - 0.5).abs() < 1.0e-10);
    }

    #[test]
    fn implicit_heat_step_preserves_constant() {
        let complex = triangle();
        let hodge = EuclideanHodge::new(&complex).unwrap();
        let next = implicit_heat_step(
            &complex,
            &hodge,
            &Cochain::new(0, vec![2.0; 3]),
            0.1,
            &[(0, 2.0)],
        )
        .unwrap();
        assert!(
            next.values
                .iter()
                .all(|value| (*value - 2.0).abs() < 1.0e-10)
        );
    }

    #[test]
    fn obtuse_triangulation_rejects_negative_circumcentric_weight() {
        let complex = SimplicialComplex::from_triangles(
            vec![
                Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                Vec3 {
                    x: 10.0,
                    y: 0.0,
                    z: 0.0,
                },
                Vec3 {
                    x: 0.5,
                    y: 0.1,
                    z: 0.0,
                },
            ],
            [[0, 1, 2]],
        )
        .unwrap();
        assert!(matches!(
            EuclideanHodge::new(&complex),
            Err(DecError::NonPositiveHodgeWeight { degree: 1, .. })
        ));
    }

    #[test]
    fn line_graph_supports_harmonic_interpolation() {
        let complex = SimplicialComplex::from_edges(
            vec![
                Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                Vec3 {
                    x: 1.0,
                    y: 0.0,
                    z: 0.0,
                },
                Vec3 {
                    x: 2.0,
                    y: 0.0,
                    z: 0.0,
                },
            ],
            [[0, 1], [1, 2]],
        )
        .unwrap();
        let hodge = EuclideanHodge::new(&complex).unwrap();
        let solved = solve_poisson_dirichlet(
            &complex,
            &hodge,
            &Cochain::new(0, vec![0.0; 3]),
            &[(0, 0.0), (2, 2.0)],
        )
        .unwrap();
        assert!((solved.values[1] - 1.0).abs() < 1.0e-10);
    }

    #[test]
    fn exterior_derivative_is_adjoint_to_codifferential() {
        let complex = triangle();
        let hodge = EuclideanHodge::new(&complex).unwrap();
        let scalar = Cochain::new(0, vec![0.5, -1.0, 3.0]);
        let edge_form = Cochain::new(1, vec![-2.0, 0.25, 1.5]);
        let gradient = complex.exterior_derivative(&scalar).unwrap();
        let codifferential = codifferential(&complex, &hodge, &edge_form).unwrap();
        let lhs = inner_product(&complex, &hodge, &gradient, &edge_form).unwrap();
        let rhs = inner_product(&complex, &hodge, &scalar, &codifferential).unwrap();
        assert!((lhs - rhs).abs() < 1.0e-12);
    }

    #[test]
    fn reversing_face_orientation_reverses_circulation() {
        let forward = SimplicialComplex::from_triangles(
            vec![
                Vec3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                Vec3 {
                    x: 1.0,
                    y: 0.0,
                    z: 0.0,
                },
                Vec3 {
                    x: 0.0,
                    y: 1.0,
                    z: 0.0,
                },
            ],
            [[0, 1, 2]],
        )
        .unwrap();
        let reverse =
            SimplicialComplex::from_triangles(forward.vertex_positions().to_vec(), [[0, 2, 1]])
                .unwrap();
        let form = Cochain::new(1, vec![1.0, 2.0, 3.0]);
        let forward_circulation = forward.exterior_derivative(&form).unwrap().values[0];
        let reverse_circulation = reverse.exterior_derivative(&form).unwrap().values[0];
        assert_eq!(forward_circulation, -reverse_circulation);
    }

    #[test]
    fn diagonal_hodge_accepts_explicit_weighted_metrics() {
        let complex =
            SimplicialComplex::from_edges(vec![Vec3::ZERO, Vec3::X, Vec3::Y], [[0, 1], [0, 2]])
                .unwrap();
        let hodge =
            DiagonalHodge::new(&complex, [vec![1.0, 2.0, 3.0], vec![4.0, 5.0], vec![]]).unwrap();
        assert_eq!(hodge.weights(1).unwrap(), &[4.0, 5.0]);
    }
}
