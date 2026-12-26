//! La toile : tient les cartes à leur place sur tout l'écran, et suit la souris quand on
//! en déplace une. Une seule surface couvre l'écran : le geste reste exact à chaque image.

use cosmic::iced::core::{
    Clipboard, Event, Layout, Length, Point, Rectangle, Shell, Size, Transformation, Vector, Widget,
    layout, mouse, overlay, renderer,
    renderer::Renderer as _,
    widget::{Operation, Tree, tree},
};
use cosmic::{Element, Renderer, Theme};

/// Au-delà de cette distance, un clic devient un déplacement.
const SEUIL: f32 = 5.;

pub struct Enfant<'a, M> {
    pub id: u32,
    pub zone: Rectangle,
    pub echelle: f32,
    /// Dessiné par-dessus les autres.
    pub dessus: bool,
    pub mobile: bool,
    pub contenu: Element<'a, M>,
}

#[derive(Clone, Copy, Debug)]
pub enum Geste {
    /// La carte suit la souris : nouvelle position de son coin.
    Deplace(u32, Point),
    Lache(u32),
    Clic(u32),
    Menu(u32, Point),
    /// Clic à côté des cartes.
    Dehors,
}

pub struct Toile<'a, M> {
    enfants: Vec<Enfant<'a, M>>,
    geste: Box<dyn Fn(Geste) -> M + 'a>,
}

#[derive(Default)]
struct Etat {
    prise: Option<Prise>,
}

struct Prise {
    id: u32,
    depart: Point,
    decalage: Vector,
    bouge: bool,
}

impl<'a, M> Toile<'a, M> {
    pub fn new(enfants: Vec<Enfant<'a, M>>, geste: impl Fn(Geste) -> M + 'a) -> Self {
        Self {
            enfants,
            geste: Box::new(geste),
        }
    }

    /// Du plus haut au plus bas.
    fn ordre(&self) -> impl Iterator<Item = usize> + '_ {
        let n = self.enfants.len();
        let dessus = (0..n).rev().filter(|&i| self.enfants[i].dessus);
        dessus.chain((0..n).rev().filter(|&i| !self.enfants[i].dessus))
    }

    fn sous(&self, p: Point) -> Option<usize> {
        self.ordre().find(|&i| self.enfants[i].zone.contains(p))
    }
}

impl<M> Widget<M, Theme, Renderer> for Toile<'_, M> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Etat>()
    }
    fn state(&self) -> tree::State {
        tree::State::new(Etat::default())
    }
    fn children(&self) -> Vec<Tree> {
        self.enfants.iter().map(|e| Tree::new(&e.contenu)).collect()
    }
    fn diff(&mut self, tree: &mut Tree) {
        let mut v: Vec<_> = self.enfants.iter_mut().map(|e| &mut e.contenu).collect();
        tree.diff_children(&mut v);
    }
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, tree: &mut Tree, r: &Renderer, limits: &layout::Limits) -> layout::Node {
        let nodes = self
            .enfants
            .iter_mut()
            .zip(&mut tree.children)
            .map(|(e, t)| {
                let l = layout::Limits::new(Size::ZERO, e.zone.size());
                e.contenu
                    .as_widget_mut()
                    .layout(t, r, &l)
                    .move_to(e.zone.position())
            })
            .collect();
        layout::Node::with_children(limits.max(), nodes)
    }

    fn operate(&mut self, tree: &mut Tree, l: Layout<'_>, r: &Renderer, op: &mut dyn Operation) {
        for ((e, t), l) in self.enfants.iter_mut().zip(&mut tree.children).zip(l.children()) {
            e.contenu.as_widget_mut().operate(t, l, r, op);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        l: Layout<'_>,
        cursor: mouse::Cursor,
        r: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let etat = tree.state.downcast_mut::<Etat>();

        if let Some(prise) = &mut etat.prise {
            match event {
                Event::Mouse(mouse::Event::CursorMoved { position }) => {
                    prise.bouge |= position.distance(prise.depart) > SEUIL;
                    if prise.bouge {
                        shell.publish((self.geste)(Geste::Deplace(
                            prise.id,
                            *position - prise.decalage,
                        )));
                    }
                    shell.capture_event();
                    return;
                }
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                    let g = if prise.bouge {
                        Geste::Lache(prise.id)
                    } else {
                        Geste::Clic(prise.id)
                    };
                    shell.publish((self.geste)(g));
                    etat.prise = None;
                    shell.capture_event();
                    return;
                }
                _ => {}
            }
        }

        let ici = cursor.position().and_then(|p| Some((self.sous(p)?, p)));
        if let (Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)), Some((i, p))) =
            (event, ici)
            && self.enfants[i].mobile
        {
            shell.publish((self.geste)(Geste::Menu(self.enfants[i].id, p)));
            shell.capture_event();
            return;
        }

        // La carte du dessous ne voit pas la souris.
        let dessus = ici.map(|(i, _)| i);
        for (i, ((e, t), l)) in self
            .enfants
            .iter_mut()
            .zip(&mut tree.children)
            .zip(l.children())
            .enumerate()
        {
            let c = if dessus.is_none_or(|d| d == i) {
                cursor
            } else {
                mouse::Cursor::Unavailable
            };
            e.contenu
                .as_widget_mut()
                .update(t, event, l, c, r, clipboard, shell, viewport);
        }
        if shell.is_event_captured() {
            return;
        }

        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event {
            match ici {
                Some((i, p)) if self.enfants[i].mobile => {
                    let e = &self.enfants[i];
                    etat.prise = Some(Prise {
                        id: e.id,
                        depart: p,
                        decalage: p - e.zone.position(),
                        bouge: false,
                    });
                }
                Some(_) => {}
                None => shell.publish((self.geste)(Geste::Dehors)),
            }
            shell.capture_event();
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        l: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        r: &Renderer,
    ) -> mouse::Interaction {
        let etat = tree.state.downcast_ref::<Etat>();
        if etat.prise.as_ref().is_some_and(|p| p.bouge) {
            return mouse::Interaction::Grabbing;
        }
        let Some(i) = cursor.position().and_then(|p| self.sous(p)) else {
            return mouse::Interaction::default();
        };
        let Some(l) = l.children().nth(i) else {
            return mouse::Interaction::default();
        };
        self.enfants[i]
            .contenu
            .as_widget()
            .mouse_interaction(&tree.children[i], l, cursor, viewport, r)
    }

    fn draw(
        &self,
        tree: &Tree,
        r: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        l: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let places: Vec<_> = l.children().collect();
        let mut ordre: Vec<_> = self.ordre().collect();
        ordre.reverse();
        for i in ordre {
            let e = &self.enfants[i];
            let Some(vue) = e.zone.intersection(viewport) else {
                continue;
            };
            let dessin = |r: &mut Renderer| {
                r.with_layer(vue, |r| {
                    e.contenu
                        .as_widget()
                        .draw(&tree.children[i], r, theme, style, places[i], cursor, &vue);
                });
            };
            if (e.echelle - 1.).abs() < 0.002 {
                dessin(r);
            } else {
                let c = e.zone.center();
                let t = Transformation::translate(c.x, c.y)
                    * Transformation::scale(e.echelle)
                    * Transformation::translate(-c.x, -c.y);
                r.with_transformation(t, dessin);
            }
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        l: Layout<'b>,
        r: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, Theme, Renderer>> {
        let v: Vec<_> = self
            .enfants
            .iter_mut()
            .zip(&mut tree.children)
            .zip(l.children())
            .filter_map(|((e, t), l)| {
                e.contenu
                    .as_widget_mut()
                    .overlay(t, l, r, viewport, translation)
            })
            .collect();
        (!v.is_empty()).then(|| overlay::Group::with_children(v).overlay())
    }
}

impl<'a, M: 'a> From<Toile<'a, M>> for Element<'a, M> {
    fn from(t: Toile<'a, M>) -> Self {
        Element::new(t)
    }
}
