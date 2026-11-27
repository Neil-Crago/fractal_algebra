//! Oriented simplicial topology and discrete differential forms.
//!
//! This module deliberately keeps topology separate from geometry on
//! [`crate::FractalGraph`]. A [`SimplicialComplex`] describes actual cells and
//! orientations, while a cochain stores values on those cells.

use crate::vec3::Vec3;
use thiserror::Error;

const GEOMETRY_EPSILON: f64 = 1.0e-12;

/// The identifier of an oriented vertex.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VertexId(pub usize);

/// The identifier of an edge oriented from its first vertex to its second.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EdgeId(pub usize);

/// The identifier of an oriented triangular face.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FaceId(pub usize);

/// An oriented edge whose vertices are stored in ascending identifier order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub vertices: [VertexId; 2],
}

/// An oriented triangular face.
///
/// The stored vertex order is the face orientation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Face {
    pub vertices: [VertexId; 3],
}

/// Errors produced while constructing or operating on a simplicial complex.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum TopologyError {
    #[error("cell degree {0} is not supported")]
    UnsupportedDegree(usize),
    #[error("vertex index {0} is not present")]
    InvalidVertex(usize),
    #[error("an edge must have two distinct vertices")]
    DegenerateEdge,
    #[error("a face must have three distinct vertices")]
    DegenerateFace,
    #[error("a face has zero geometric area")]
    ZeroAreaFace,
    #[error("duplicate edge ({0}, {1})")]
    DuplicateEdge(usize, usize),
    #[error("duplicate face")]
    DuplicateFace,
    #[error("expected {expected} coefficients for a {degree}-cochain, found {found}")]
    WrongSize {
        degree: usize,
        expected: usize,
        found: usize,
    },
    #[error("the complex does not contain cells of degree {0}")]
    MissingDegree(usize),
}

/// A finite 0/1/2-dimensional simplicial complex.
///
/// Edges have a canonical ascending orientation. Faces preserve the orientation
/// supplied at construction, which makes orientation-dependent calculations
/// explicit and reproducible.
#[derive(Clone, Debug)]
pub struct SimplicialComplex {
    vertices: Vec<Vec3>,
    edges: Vec<Edge>,
    faces: Vec<Face>,
}

impl SimplicialComplex {
    /// Constructs a complex containing only isolated vertices.
    pub fn vertices(vertices: Vec<Vec3>) -> Result<Self, TopologyError> {
        Self::validate_vertices(&vertices)?;
        Ok(Self {
            vertices,
            edges: Vec::new(),
            faces: Vec::new(),
        })
    }

    /// Constructs a one-dimensional complex.
    pub fn from_edges(
        vertices: Vec<Vec3>,
        edges: impl IntoIterator<Item = [usize; 2]>,
    ) -> Result<Self, TopologyError> {
        Self::validate_vertices(&vertices)?;
        let mut stored_edges = Vec::new();
        let mut seen = std::collections::BTreeSet::new();

        for [a, b] in edges {
            Self::validate_vertex_indices(vertices.len(), [a, b])?;
            if a == b {
                return Err(TopologyError::DegenerateEdge);
            }
            let pair = if a < b { (a, b) } else { (b, a) };
            if !seen.insert(pair) {
                return Err(TopologyError::DuplicateEdge(pair.0, pair.1));
            }
            stored_edges.push(Edge {
                vertices: [VertexId(pair.0), VertexId(pair.1)],
            });
        }

        Ok(Self {
            vertices,
            edges: stored_edges,
            faces: Vec::new(),
        })
    }

    /// Constructs a triangulated complex and derives its one-skeleton.
    ///
    /// Duplicate triangles are rejected, including triangles with the same
    /// vertices in the opposite orientation.
    pub fn from_triangles(
        vertices: Vec<Vec3>,
        triangles: impl IntoIterator<Item = [usize; 3]>,
    ) -> Result<Self, TopologyError> {
        Self::validate_vertices(&vertices)?;
        let mut edge_set = std::collections::BTreeSet::new();
        let mut face_set = std::collections::BTreeSet::new();
        let mut faces = Vec::new();

        for [a, b, c] in triangles {
            Self::validate_vertex_indices(vertices.len(), [a, b, c])?;
            if a == b || b == c || c == a {
                return Err(TopologyError::DegenerateFace);
            }

            let mut key = [a, b, c];
            key.sort_unstable();
            if !face_set.insert(key) {
                return Err(TopologyError::DuplicateFace);
            }

            let face = Face {
                vertices: [VertexId(a), VertexId(b), VertexId(c)],
            };
            if face_double_area(&vertices, face).sqrt() <= GEOMETRY_EPSILON {
                return Err(TopologyError::ZeroAreaFace);
            }

            for [u, v] in [[a, b], [b, c], [c, a]] {
                edge_set.insert(if u < v { (u, v) } else { (v, u) });
            }
            faces.push(face);
        }

        let edges = edge_set
            .into_iter()
            .map(|(a, b)| Edge {
                vertices: [VertexId(a), VertexId(b)],
            })
            .collect();

        Ok(Self {
            vertices,
            edges,
            faces,
        })
    }

    /// Returns the geometric vertex positions.
    pub fn vertex_positions(&self) -> &[Vec3] {
        &self.vertices
    }

    /// Returns the canonical edges.
    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }

    /// Returns the oriented triangular faces.
    pub fn faces(&self) -> &[Face] {
        &self.faces
    }

    /// Returns the position of a vertex.
    pub fn vertex_position(&self, id: VertexId) -> Result<Vec3, TopologyError> {
        self.vertices
            .get(id.0)
            .copied()
            .ok_or(TopologyError::InvalidVertex(id.0))
    }

    /// Returns the number of cells at a degree.
    pub fn cell_count(&self, degree: usize) -> Result<usize, TopologyError> {
        match degree {
            0 => Ok(self.vertices.len()),
            1 => Ok(self.edges.len()),
            2 => Ok(self.faces.len()),
            _ => Err(TopologyError::UnsupportedDegree(degree)),
        }
    }

    /// Returns the Euler characteristic, `V - E + F`.
    pub fn euler_characteristic(&self) -> isize {
        self.vertices.len() as isize - self.edges.len() as isize + self.faces.len() as isize
    }

    /// Computes Betti numbers using ranks of the boundary matrices over the reals.
    ///
    /// The returned tuple is `(b0, b1, b2)`. This is suitable for finite
    /// complexes of modest size; large meshes should use a sparse implementation.
    pub fn betti_numbers(&self) -> (usize, usize, usize) {
        let rank_d0 = matrix_rank(&self.incidence_matrix_0());
        let rank_d1 = matrix_rank(&self.incidence_matrix_1());
        let b0 = self.vertices.len() - rank_d0;
        let b1 = self.edges.len() - rank_d0 - rank_d1;
        let b2 = self.faces.len() - rank_d1;
        (b0, b1, b2)
    }

    /// Calculates the boundary of a chain.
    pub fn boundary(&self, chain: &Chain) -> Result<Chain, TopologyError> {
        self.validate_chain(chain)?;
        if chain.degree == 0 {
            return Err(TopologyError::MissingDegree(0));
        }

        let lower_degree = chain.degree - 1;
        let mut values = vec![0.0; self.cell_count(lower_degree)?];
        match chain.degree {
            1 => {
                for (edge_index, edge) in self.edges.iter().enumerate() {
                    values[edge.vertices[0].0] -= chain.coefficients[edge_index];
                    values[edge.vertices[1].0] += chain.coefficients[edge_index];
                }
            }
            2 => {
                for (face_index, face) in self.faces.iter().enumerate() {
                    let coefficient = chain.coefficients[face_index];
                    for (edge_index, sign) in self.face_boundary_terms(*face) {
                        values[edge_index.0] += sign * coefficient;
                    }
                }
            }
            _ => return Err(TopologyError::UnsupportedDegree(chain.degree)),
        }
        Ok(Chain::new(lower_degree, values))
    }

    /// Applies the exterior derivative to a real-valued cochain.
    pub fn exterior_derivative(&self, cochain: &Cochain) -> Result<Cochain, TopologyError> {
        self.validate_cochain(cochain)?;
        if cochain.degree >= 2 {
            return Err(TopologyError::UnsupportedDegree(cochain.degree + 1));
        }

        let mut values = vec![0.0; self.cell_count(cochain.degree + 1)?];
        match cochain.degree {
            0 => {
                for (edge_index, edge) in self.edges.iter().enumerate() {
                    values[edge_index] =
                        cochain.values[edge.vertices[1].0] - cochain.values[edge.vertices[0].0];
                }
            }
            1 => {
                for (face_index, face) in self.faces.iter().enumerate() {
                    values[face_index] = self
                        .face_boundary_terms(*face)
                        .map(|(edge, sign)| sign * cochain.values[edge.0])
                        .sum();
                }
            }
            _ => unreachable!(),
        }

        Ok(Cochain::new(cochain.degree + 1, values))
    }

    /// Checks that a cochain is compatible with this complex.
    pub fn validate_cochain(&self, cochain: &Cochain) -> Result<(), TopologyError> {
        let expected = self.cell_count(cochain.degree)?;
        if cochain.values.len() != expected {
            return Err(TopologyError::WrongSize {
                degree: cochain.degree,
                expected,
                found: cochain.values.len(),
            });
        }
        Ok(())
    }

    /// Returns the incidence matrix for `d0` as row-major `edges × vertices`.
    pub fn incidence_matrix_0(&self) -> Vec<Vec<f64>> {
        let mut matrix = vec![vec![0.0; self.vertices.len()]; self.edges.len()];
        for (edge_index, edge) in self.edges.iter().enumerate() {
            matrix[edge_index][edge.vertices[0].0] = -1.0;
            matrix[edge_index][edge.vertices[1].0] = 1.0;
        }
        matrix
    }

    /// Returns the incidence matrix for `d1` as row-major `faces × edges`.
    pub fn incidence_matrix_1(&self) -> Vec<Vec<f64>> {
        let mut matrix = vec![vec![0.0; self.edges.len()]; self.faces.len()];
        for (face_index, face) in self.faces.iter().enumerate() {
            for (edge, sign) in self.face_boundary_terms(*face) {
                matrix[face_index][edge.0] = sign;
            }
        }
        matrix
    }

    pub(crate) fn face_boundary_terms(&self, face: Face) -> impl Iterator<Item = (EdgeId, f64)> {
        let [a, b, c] = face.vertices;
        [(a, b), (b, c), (c, a)].into_iter().map(|(u, v)| {
            let canonical = if u.0 < v.0 { (u, v) } else { (v, u) };
            let edge_index = self
                .edges
                .binary_search_by_key(&canonical, |edge| (edge.vertices[0], edge.vertices[1]))
                .expect("face edges are derived from the same complex");
            (
                EdgeId(edge_index),
                if u == canonical.0 { 1.0 } else { -1.0 },
            )
        })
    }

    fn validate_chain(&self, chain: &Chain) -> Result<(), TopologyError> {
        let expected = self.cell_count(chain.degree)?;
        if chain.coefficients.len() != expected {
            return Err(TopologyError::WrongSize {
                degree: chain.degree,
                expected,
                found: chain.coefficients.len(),
            });
        }
        Ok(())
    }

    fn validate_vertices(vertices: &[Vec3]) -> Result<(), TopologyError> {
        for (index, vertex) in vertices.iter().enumerate() {
            if !vertex.x.is_finite() || !vertex.y.is_finite() || !vertex.z.is_finite() {
                return Err(TopologyError::InvalidVertex(index));
            }
        }
        Ok(())
    }

    fn validate_vertex_indices(
        vertex_count: usize,
        indices: impl IntoIterator<Item = usize>,
    ) -> Result<(), TopologyError> {
        for index in indices {
            if index >= vertex_count {
                return Err(TopologyError::InvalidVertex(index));
            }
        }
        Ok(())
    }
}

/// A real-valued chain on cells of one degree.
#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    pub degree: usize,
    pub coefficients: Vec<f64>,
}

impl Chain {
    pub fn new(degree: usize, coefficients: Vec<f64>) -> Self {
        Self {
            degree,
            coefficients,
        }
    }
}

/// A real-valued cochain on cells of one degree.
#[derive(Clone, Debug, PartialEq)]
pub struct Cochain {
    pub degree: usize,
    pub values: Vec<f64>,
}

impl Cochain {
    pub fn new(degree: usize, values: Vec<f64>) -> Self {
        Self { degree, values }
    }

    /// Returns the number of cell values in the cochain.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

fn face_double_area(vertices: &[Vec3], face: Face) -> f64 {
    let a = vertices[face.vertices[0].0];
    let b = vertices[face.vertices[1].0];
    let c = vertices[face.vertices[2].0];
    let ab = b - a;
    let ac = c - a;
    let cross = Vec3 {
        x: ab.y * ac.z - ab.z * ac.y,
        y: ab.z * ac.x - ab.x * ac.z,
        z: ab.x * ac.y - ab.y * ac.x,
    };
    f64::from(cross.norm().abs())
}

fn matrix_rank(matrix: &[Vec<f64>]) -> usize {
    if matrix.is_empty() || matrix.first().is_some_and(Vec::is_empty) {
        return 0;
    }
    let mut matrix = matrix.to_vec();
    let rows = matrix.len();
    let columns = matrix[0].len();
    let mut rank = 0;

    for column in 0..columns {
        let Some(pivot_row) = (rank..rows).find(|&row| matrix[row][column].abs() > 1.0e-10) else {
            continue;
        };
        matrix.swap(rank, pivot_row);
        let pivot = matrix[rank][column];
        for value in matrix[rank].iter_mut().skip(column) {
            *value /= pivot;
        }
        for row in 0..rows {
            if row == rank {
                continue;
            }
            let factor = matrix[row][column];
            for entry in column..columns {
                matrix[row][entry] -= factor * matrix[rank][entry];
            }
        }
        rank += 1;
        if rank == rows {
            break;
        }
    }
    rank
}
