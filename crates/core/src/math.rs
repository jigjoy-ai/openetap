//! Guste matrice. Studentske mreže imaju desetine čvorova, pa retke matrice
//! ne bi donele ništa osim složenosti.

use num_complex::Complex64;
use std::ops::{AddAssign, Div, Index, IndexMut, Mul, SubAssign};

pub trait Scalar:
    Copy + Default + AddAssign + SubAssign + Mul<Output = Self> + Div<Output = Self>
{
    fn magnitude(self) -> f64;
}
impl Scalar for f64 {
    fn magnitude(self) -> f64 {
        self.abs()
    }
}
impl Scalar for Complex64 {
    fn magnitude(self) -> f64 {
        self.norm()
    }
}

/// Kvadratna matrica, red po red.
#[derive(Clone, Debug, PartialEq)]
pub struct Matrix<T> {
    n: usize,
    data: Vec<T>,
}

impl<T: Scalar> Matrix<T> {
    pub fn zeros(n: usize) -> Self {
        Self { n, data: vec![T::default(); n * n] }
    }

    pub fn size(&self) -> usize {
        self.n
    }

    /// Rešava A·x = b. `None` za singularnu matricu.
    pub fn solve(self, rhs: Vec<T>) -> Option<Vec<T>> {
        self.solve_all(vec![rhs])?.pop()
    }

    /// Isto za više desnih strana odjednom, uz jednu eliminaciju sa
    /// parcijalnim pivotiranjem.
    pub fn solve_all(mut self, mut rhs: Vec<Vec<T>>) -> Option<Vec<Vec<T>>> {
        let n = self.n;
        assert!(rhs.iter().all(|b| b.len() == n));
        let scale = self.data.iter().map(|v| v.magnitude()).fold(0.0, f64::max);
        for col in 0..n {
            let pivot = (col..n).max_by(|&a, &b| {
                self[(a, col)].magnitude().total_cmp(&self[(b, col)].magnitude())
            })?;
            let size = self[(pivot, col)].magnitude();
            if !size.is_finite() || size <= scale * 1e-14 {
                return None;
            }
            if pivot != col {
                for k in 0..n {
                    self.data.swap(pivot * n + k, col * n + k);
                }
                rhs.iter_mut().for_each(|b| b.swap(pivot, col));
            }
            for row in col + 1..n {
                let factor = self[(row, col)] / self[(col, col)];
                if factor.magnitude() == 0.0 {
                    continue;
                }
                for k in col..n {
                    let above = self[(col, k)];
                    self[(row, k)] -= factor * above;
                }
                for b in &mut rhs {
                    let above = b[col];
                    b[row] -= factor * above;
                }
            }
        }
        for b in &mut rhs {
            for row in (0..n).rev() {
                for k in row + 1..n {
                    let known = b[k];
                    b[row] -= self[(row, k)] * known;
                }
                b[row] = b[row] / self[(row, row)];
            }
        }
        Some(rhs)
    }
}

impl<T> Index<(usize, usize)> for Matrix<T> {
    type Output = T;
    fn index(&self, (row, col): (usize, usize)) -> &T {
        &self.data[row * self.n + col]
    }
}
impl<T> IndexMut<(usize, usize)> for Matrix<T> {
    fn index_mut(&mut self, (row, col): (usize, usize)) -> &mut T {
        &mut self.data[row * self.n + col]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solves_system_that_needs_pivoting() {
        let mut m = Matrix::zeros(2);
        m[(0, 1)] = 2.0;
        m[(1, 0)] = 4.0;
        assert_eq!(m.solve(vec![6.0, 8.0]), Some(vec![2.0, 3.0]));
    }

    #[test]
    fn singular_is_none() {
        assert_eq!(Matrix::<f64>::zeros(2).solve(vec![1.0, 1.0]), None);
    }
}
