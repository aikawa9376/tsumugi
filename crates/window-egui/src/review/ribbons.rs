//! The bands across the gutter of an aligned diff: cubic curves with level ends
//! from a run of old lines to the run of new lines that took its place.
use eframe::egui::{Color32, Mesh, Pos2, pos2};

/// The straight pieces each curve is drawn in.
pub(super) const N: usize = 14;
/// How far the control points reach across the gutter, as a share of it.
const REACH: f32 = 0.3;
/// An end without lines is still this tall, so the band does not close to nothing.
const CAP: f32 = 2.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Band {
    pub x0: f32,
    pub x1: f32,
    /// Top and bottom at the left edge.
    pub left: (f32, f32),
    /// Top and bottom at the right edge.
    pub right: (f32, f32),
}

fn capped((top, bottom): (f32, f32)) -> (f32, f32) {
    if bottom > top {
        (top, bottom)
    } else {
        (top - CAP / 2., top + CAP / 2.)
    }
}

impl Band {
    pub fn new(x0: f32, x1: f32, left: (f32, f32), right: (f32, f32)) -> Self {
        Self {
            x0,
            x1,
            left: capped(left),
            right: capped(right),
        }
    }

    /// The point `t` of the way along the edge from `from` to `to`.
    fn curve(&self, from: f32, to: f32, t: f32) -> Pos2 {
        let width = self.x1 - self.x0;
        let (c0, c1) = (self.x0 + REACH * width, self.x1 - REACH * width);
        let u = 1. - t;
        let (a, b, c, d) = (u * u * u, 3. * u * u * t, 3. * u * t * t, t * t * t);
        pos2(
            a * self.x0 + b * c0 + c * c1 + d * self.x1,
            (a + b) * from + (c + d) * to,
        )
    }

    pub fn top(&self) -> [Pos2; N + 1] {
        std::array::from_fn(|i| self.curve(self.left.0, self.right.0, i as f32 / N as f32))
    }

    pub fn bottom(&self) -> [Pos2; N + 1] {
        std::array::from_fn(|i| self.curve(self.left.1, self.right.1, i as f32 / N as f32))
    }

    /// The filled band.
    pub fn mesh(&self, color: Color32) -> Mesh {
        let mut mesh = Mesh::default();
        for (top, bottom) in self.top().into_iter().zip(self.bottom()) {
            mesh.colored_vertex(top, color);
            mesh.colored_vertex(bottom, color);
        }
        for i in 0..N as u32 {
            let at = 2 * i;
            mesh.add_triangle(at, at + 1, at + 2);
            mesh.add_triangle(at + 1, at + 3, at + 2);
        }
        mesh
    }

    /// Whether `at` is on the band.
    pub fn hit(&self, at: Pos2) -> bool {
        if at.x < self.x0 || at.x > self.x1 {
            return false;
        }
        // x only grows along the curve, so halving finds the t at `at.x`.
        let (mut low, mut high) = (0., 1.);
        for _ in 0..20 {
            let middle = (low + high) / 2.;
            if self.curve(0., 0., middle).x < at.x {
                low = middle;
            } else {
                high = middle;
            }
        }
        let top = self.curve(self.left.0, self.right.0, low).y;
        let bottom = self.curve(self.left.1, self.right.1, low).y;
        (top..=bottom).contains(&at.y)
    }
}

/// How strongly a band is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Strength {
    pub fill: f32,
    pub edge: f32,
    pub edge_width: f32,
    /// The line into the pane that has no lines of the change.
    pub hairline: f32,
}

pub(super) fn strength(light: bool, emphasised: bool) -> Strength {
    let pick = |dark: f32, bright: f32| if light { bright } else { dark };
    if emphasised {
        Strength {
            fill: pick(0.26, 0.28),
            edge: pick(0.80, 0.84),
            edge_width: 1.5,
            hairline: 0.78,
        }
    } else {
        Strength {
            fill: pick(0.15, 0.16),
            edge: pick(0.42, 0.44),
            edge_width: 1.,
            hairline: 0.32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_band_is_fourteen_pieces_that_run_level_from_edge_to_edge() {
        let band = Band::new(100., 128., (0., 44.), (66., 88.));
        let top = band.top();
        assert_eq!(top.len(), 15);
        assert_eq!(top[0], pos2(100., 0.));
        assert!((top[N] - pos2(128., 66.)).length() < 0.001);
        assert!(top.windows(2).all(|p| p[0].x < p[1].x && p[0].y <= p[1].y));
        let mesh = band.mesh(Color32::RED);
        assert_eq!(mesh.vertices.len(), 2 * (N + 1));
        assert_eq!(mesh.indices.len(), 6 * N);
        assert!(mesh.vertices.iter().all(|v| v.color == Color32::RED));
    }

    #[test]
    fn a_curve_pulls_three_tenths_across_from_each_edge() {
        // With control points at 8.1 and 18.9, a third of the way along.
        let band = Band::new(0., 27., (0., 1.), (0., 1.));
        assert!((band.curve(0., 0., 1. / 3.).x - 8.8).abs() < 0.001);
    }

    #[test]
    fn a_band_is_drawn_stronger_when_emphasised() {
        let of = |light, emphasised| {
            let s = strength(light, emphasised);
            (s.fill, s.edge, s.edge_width, s.hairline)
        };
        assert_eq!(of(false, false), (0.15, 0.42, 1., 0.32));
        assert_eq!(of(true, false), (0.16, 0.44, 1., 0.32));
        assert_eq!(of(false, true), (0.26, 0.80, 1.5, 0.78));
        assert_eq!(of(true, true), (0.28, 0.84, 1.5, 0.78));
    }

    #[test]
    fn a_side_without_lines_ends_in_a_cap_of_two_pixels() {
        let band = Band::new(0., 28., (40., 62.), (50., 50.));
        assert_eq!(band.left, (40., 62.));
        assert_eq!(band.right, (49., 51.));
    }

    #[test]
    fn a_pointer_is_on_the_band_between_its_two_curves() {
        let band = Band::new(0., 28., (0., 20.), (40., 60.));
        assert!(band.hit(pos2(0., 10.)));
        assert!(band.hit(pos2(14., 30.)));
        assert!(band.hit(pos2(28., 50.)));
        assert!(!band.hit(pos2(14., 5.)));
        assert!(!band.hit(pos2(14., 55.)));
        assert!(!band.hit(pos2(29., 50.)));
    }
}
