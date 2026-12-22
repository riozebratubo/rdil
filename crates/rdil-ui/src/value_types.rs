//! DIL's value types that a .dil can hold (dil.h): `point`, `vector2d` .. `vector4d`,
//! `font`, `image` and the MouseEvent a handler is handed. `rect`, `size`, `color` and
//! `matrix4x4` are [`crate::Rect`], [`crate::Size`], [`crate::Color`] and
//! [`crate::Matrix4x4`]. `Dil.point(x, y)` and its kin are struct literals of these.

use crate::paint::Matrix4x4;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vector2D {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vector3D {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vector4D {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

/// What text is drawn with. A weight of 0 means none was given.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Font {
    pub family: String,
    pub pixel_size: f32,
    pub weight: i32,
    pub italic: bool,
}

/// What a property of type `image` holds: where an image comes from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImageSource {
    pub source: String,
}

/// MouseEvent: where the pointer was, in the area's own dp, and which button.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MouseEvent {
    pub x: f32,
    pub y: f32,
    pub button: i32,
    pub modifiers: i32,
    /// kept for code that writes it; a MouseArea takes what it handles
    pub accepted: bool,
}

impl Default for MouseEvent {
    fn default() -> MouseEvent {
        MouseEvent { x: 0.0, y: 0.0, button: 0, modifiers: 0, accepted: true }
    }
}

impl Matrix4x4 {
    /// `Dil.matrix4x4(m11, m12, ..., m44)`: a row at a time.
    pub fn from_rows(v: [f32; 16]) -> Matrix4x4 {
        let mut m = Matrix4x4::default();
        for (r, row) in m.m.iter_mut().enumerate() {
            row.copy_from_slice(&v[r * 4..r * 4 + 4]);
        }
        m
    }
}

/// The same matrix for coordinates `s` times larger -- dp to device pixels: what it moves
/// grows, what it divides by shrinks.
impl std::ops::Mul<f32> for Matrix4x4 {
    type Output = Matrix4x4;
    fn mul(mut self, s: f32) -> Matrix4x4 {
        for row in self.m.iter_mut().take(3) {
            row[3] *= s;
        }
        if s != 0.0 {
            for v in self.m[3].iter_mut().take(3) {
                *v /= s;
            }
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_matrix_scales_with_its_coordinates() {
        let mut v = [0.0; 16];
        for (i, x) in v.iter_mut().enumerate() {
            *x = i as f32 + 1.0;
        }
        let m = Matrix4x4::from_rows(v) * 2.0;
        assert_eq!(m.m, [[1.0, 2.0, 3.0, 8.0], [5.0, 6.0, 7.0, 16.0], [9.0, 10.0, 11.0, 24.0], [6.5, 7.0, 7.5, 16.0]]);
    }
}
