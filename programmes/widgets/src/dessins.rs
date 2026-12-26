//! Les parties dessinées : cadran, anneaux, courbes.

use cosmic::iced::{Color, Point, Radians, Rectangle, Vector, mouse};
use cosmic::widget::canvas::{Cache, Fill, gradient::Linear, Frame, Geometry, LineCap, LineJoin, Path, Program, Stroke, path::Arc, stroke};
use cosmic::{Renderer, Theme};
use std::cell::RefCell;
use std::f32::consts::{FRAC_PI_2, TAU};

pub fn accent(t: &Theme) -> Color {
    t.cosmic().accent_color().into()
}
pub fn encre(t: &Theme, a: f32) -> Color {
    Color { a, ..t.cosmic().on_bg_color().into() }
}
fn melange(a: Color, b: Color, p: f32) -> Color {
    let m = |x: f32, y: f32| x + (y - x) * p;
    Color::from_rgba(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b), m(a.a, b.a))
}

/// Un dessin gardé tant que rien n'y change. Sans cela, le moteur repeint chaque
/// dessin à chaque image, et il oublie l'épaisseur des traits au bord.
#[derive(Default)]
pub struct Memoire {
    cle: RefCell<Vec<u32>>,
    dessin: Cache,
}

impl Memoire {
    fn rendre(
        &self,
        r: &Renderer,
        b: Rectangle,
        valeurs: impl IntoIterator<Item = f32>,
        couleurs: &[Color],
        dessiner: impl FnOnce(&mut Frame),
    ) -> Vec<Geometry> {
        let cle: Vec<u32> = valeurs
            .into_iter()
            .chain(couleurs.iter().flat_map(|c| [c.r, c.g, c.b, c.a]))
            .map(f32::to_bits)
            .collect();
        if *self.cle.borrow() != cle {
            self.dessin.clear();
            self.cle.replace(cle);
        }
        vec![self.dessin.draw(r, b.size(), dessiner)]
    }
}

pub struct Cadran {
    pub heure: f32,
    pub minute: f32,
    pub seconde: f32,
}

impl<M> Program<M, Theme, Renderer> for Cadran {
    type State = Memoire;
    fn draw(&self, m: &Memoire, r: &Renderer, t: &Theme, b: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        m.rendre(r, b, [self.heure, self.minute, self.seconde], &[encre(t, 1.), accent(t), t.cosmic().warning_color().into()], |f| {
        let c = f.center();
        let rayon = b.width.min(b.height) / 2.;
        let sur = |tour: f32, d: f32| {
            let a = tour * TAU - FRAC_PI_2;
            c + Vector::new(a.cos() * d, a.sin() * d)
        };
        for i in 0..60 {
            let (fort, long) = match i {
                i if i % 15 == 0 => (0.95, 0.13),
                i if i % 5 == 0 => (0.55, 0.09),
                _ => (0.20, 0.045),
            };
            let tour = i as f32 / 60.;
            f.stroke(
                &Path::line(sur(tour, rayon * 0.97), sur(tour, rayon * (0.97 - long))),
                Stroke::default()
                    .with_width(if i % 5 == 0 { rayon * 0.032 } else { rayon * 0.018 })
                    .with_line_cap(LineCap::Round)
                    .with_color(encre(t, fort)),
            );
        }
        let mut aiguille = |tour: f32, arriere: f32, avant: f32, large: f32, couleur: Color| {
            f.stroke(
                &Path::line(sur(tour, -rayon * arriere), sur(tour, rayon * avant)),
                Stroke::default()
                    .with_width(rayon * large)
                    .with_line_cap(LineCap::Round)
                    .with_color(couleur),
            );
        };
        let minute = (self.minute + self.seconde / 60.) / 60.;
        aiguille((self.heure % 12. + self.minute / 60.) / 12., 0., 0.48, 0.085, encre(t, 1.));
        aiguille(minute, 0., 0.74, 0.06, encre(t, 1.));
        aiguille(self.seconde / 60., 0.16, 0.82, 0.024, accent(t));
        f.fill(&Path::circle(c, rayon * 0.065), accent(t));
        f.fill(&Path::circle(c, rayon * 0.025), Color::from(t.cosmic().bg_color()));
        })
    }
}

pub struct Anneau {
    pub valeur: f32,
}

impl<M> Program<M, Theme, Renderer> for Anneau {
    type State = Memoire;
    fn draw(&self, m: &Memoire, r: &Renderer, t: &Theme, b: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        m.rendre(r, b, [self.valeur], &[encre(t, 1.), accent(t), t.cosmic().warning_color().into()], |f| {
        let c = f.center();
        let trait_ = b.width.min(b.height) * 0.095;
        let rayon = b.width.min(b.height) / 2. - trait_ / 2. - 1.;
        let trace = Stroke::default().with_width(trait_).with_line_cap(LineCap::Round);
        f.stroke(&Path::circle(c, rayon), trace.with_color(encre(t, 0.10)));
        let v = self.valeur.clamp(0., 1.);
        if v > 0.004 {
            // Presque plein : la couleur d'alerte.
            let a = if v < 0.9 { accent(t) } else { t.cosmic().warning_color().into() };
            let arc = Path::new(|p| {
                p.arc(Arc {
                    center: c,
                    radius: rayon,
                    start_angle: Radians(-FRAC_PI_2),
                    end_angle: Radians(-FRAC_PI_2 + v * TAU * 0.9999),
                })
            });
            let fondu = Linear::new(Point::new(0., 0.), Point::new(b.width, b.height));
            f.stroke(
                &arc,
                Stroke {
                    style: stroke::Style::Gradient(cosmic::widget::canvas::Gradient::Linear(
                        fondu
                            .add_stop(0., melange(a, Color::WHITE, 0.35))
                            .add_stop(1., a),
                    )),
                    ..trace
                },
            );
        }
        })
    }
}

pub struct Courbe {
    pub points: Vec<f32>,
    /// Nombre de points quand la courbe est pleine : elle avance depuis la droite.
    pub total: usize,
}

impl<M> Program<M, Theme, Renderer> for Courbe {
    type State = Memoire;
    fn draw(&self, m: &Memoire, r: &Renderer, t: &Theme, b: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        m.rendre(r, b, self.points.iter().copied(), &[encre(t, 1.), accent(t), t.cosmic().warning_color().into()], |f| {
        let (l, h) = (b.width, b.height);
        for i in 0..3 {
            let y = (h - 1.) * i as f32 / 2. + 0.5;
            f.stroke(
                &Path::line(Point::new(0., y), Point::new(l, y)),
                Stroke::default().with_width(1.).with_color(encre(t, 0.08)),
            );
        }
        let pas = l / (self.total.max(2) - 1) as f32;
        let debut = l - pas * (self.points.len().max(1) - 1) as f32;
        let v: Vec<Point> = self
            .points
            .iter()
            .enumerate()
            .map(|(i, v)| Point::new(debut + i as f32 * pas, 2. + (h - 4.) * (1. - v.clamp(0., 1.))))
            .collect();
        let [premier, .., dernier] = v[..] else {
            return;
        };
        let trace = |p: &mut cosmic::widget::canvas::path::Builder| {
            for w in v.windows(2) {
                // Tangentes à plat : la courbe est douce et ne dépasse jamais les mesures.
                let m = (w[0].x + w[1].x) / 2.;
                p.bezier_curve_to(Point::new(m, w[0].y), Point::new(m, w[1].y), w[1]);
            }
        };
        let a = accent(t);
        let aire = Path::new(|p| {
            p.move_to(Point::new(premier.x, h));
            p.line_to(premier);
            trace(p);
            p.line_to(Point::new(dernier.x, h));
            p.close();
        });
        f.fill(
            &aire,
            Fill::from(cosmic::widget::canvas::Gradient::Linear(
                Linear::new(Point::ORIGIN, Point::new(0., h))
                    .add_stop(0., Color { a: 0.42, ..a })
                    .add_stop(1., Color { a: 0.02, ..a }),
            )),
        );
        let ligne = Path::new(|p| {
            p.move_to(premier);
            trace(p);
        });
        f.stroke(
            &ligne,
            Stroke::default()
                .with_width(2.)
                .with_line_cap(LineCap::Round)
                .with_line_join(LineJoin::Round)
                .with_color(a),
        );
        })
    }
}
