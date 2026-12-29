//! 平面上的點與變形。數字的排法、相乘的順序跟 Direct2D 一樣：`a * b` = 先套 a 再套 b。

use std::ops::Mul;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

/// x' = x·m11 + y·m21 + dx、y' = x·m12 + y·m22 + dy。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine {
    pub m11: f32,
    pub m12: f32,
    pub m21: f32,
    pub m22: f32,
    pub dx: f32,
    pub dy: f32,
}

impl Affine {
    pub const IDENTITY: Self = Self::translation(0.0, 0.0);

    pub const fn translation(dx: f32, dy: f32) -> Self {
        Self {
            m11: 1.0,
            m12: 0.0,
            m21: 0.0,
            m22: 1.0,
            dx,
            dy,
        }
    }

    pub fn scale_around(x: f32, y: f32, center: Vec2) -> Self {
        Self {
            m11: x,
            m12: 0.0,
            m21: 0.0,
            m22: y,
            dx: center.x - x * center.x,
            dy: center.y - y * center.y,
        }
    }

    /// 順時針轉（y 往下）。先收進 0～360 度再算，四捨五入的誤差才跟 Direct2D 的旋轉一樣。
    pub fn rotation_around(degrees: f32, center: Vec2) -> Self {
        let (sin, cos) = degrees.rem_euclid(360.0).to_radians().sin_cos();
        Self {
            m11: cos,
            m12: sin,
            m21: -sin,
            m22: cos,
            dx: center.x * (1.0 - cos) + center.y * sin,
            dy: center.y * (1.0 - cos) - center.x * sin,
        }
    }

    pub fn apply(&self, p: Vec2) -> Vec2 {
        Vec2 {
            x: p.x * self.m11 + p.y * self.m21 + self.dx,
            y: p.x * self.m12 + p.y * self.m22 + self.dy,
        }
    }

    /// 反過來的變形；壓成一條線的沒有反過來。
    pub fn inverse(&self) -> Option<Self> {
        let det = self.m11 * self.m22 - self.m12 * self.m21;
        (det.abs() > f32::EPSILON).then(|| Self {
            m11: self.m22 / det,
            m12: -self.m12 / det,
            m21: -self.m21 / det,
            m22: self.m11 / det,
            dx: (self.m21 * self.dy - self.m22 * self.dx) / det,
            dy: (self.m12 * self.dx - self.m11 * self.dy) / det,
        })
    }
}

impl Mul for Affine {
    type Output = Self;

    fn mul(self, b: Self) -> Self {
        Self {
            m11: self.m11 * b.m11 + self.m12 * b.m21,
            m12: self.m11 * b.m12 + self.m12 * b.m22,
            m21: self.m21 * b.m11 + self.m22 * b.m21,
            m22: self.m21 * b.m12 + self.m22 * b.m22,
            dx: self.dx * b.m11 + self.dy * b.m21 + b.dx,
            dy: self.dx * b.m12 + self.dy * b.m22 + b.dy,
        }
    }
}
