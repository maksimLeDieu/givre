//! Grille de cartes : le nombre de colonnes suit la largeur, et les cartes d'une
//! même ligne ont la même hauteur (ce que `Grid` de libcosmic ne sait pas faire).
//!
//! La délégation aux enfants suit `libcosmic/src/widget/grid` (System76, MPL-2.0).

use cosmic::iced::core::event::Event;
use cosmic::iced::core::layout::{Layout, Limits, Node};
use cosmic::iced::core::widget::{Operation, Tree, Widget};
use cosmic::iced::core::{Clipboard, Shell, mouse, overlay, renderer};
use cosmic::iced::{Length, Point, Rectangle, Size, Vector};
use cosmic::{Element, Renderer};

pub struct Grille<'a, Message> {
    cartes: Vec<Element<'a, Message>>,
    /// Largeur sous laquelle une carte passe à la ligne.
    minimum: f32,
    colonnes_max: usize,
    ecart: f32,
}

pub fn grille<Message>(
    cartes: Vec<Element<'_, Message>>,
    minimum: f32,
    colonnes_max: usize,
    ecart: u16,
) -> Grille<'_, Message> {
    Grille {
        cartes,
        minimum,
        colonnes_max,
        ecart: f32::from(ecart),
    }
}

fn nombre_colonnes(largeur: f32, minimum: f32, ecart: f32, max: usize) -> usize {
    (((largeur + ecart) / (minimum + ecart)).floor() as usize).clamp(1, max.max(1))
}

impl<Message: 'static + Clone> Widget<Message, cosmic::Theme, Renderer> for Grille<'_, Message> {
    fn children(&self) -> Vec<Tree> {
        self.cartes.iter().map(Tree::new).collect()
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(self.cartes.as_mut_slice());
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        let largeur = limits.max().width;
        let n = nombre_colonnes(largeur, self.minimum, self.ecart, self.colonnes_max);
        let l = ((largeur - self.ecart * (n - 1) as f32) / n as f32).floor();

        let mut noeuds = Vec::with_capacity(self.cartes.len());
        let mut y = 0.0;
        for (cartes, etats) in self.cartes.chunks_mut(n).zip(tree.children.chunks_mut(n)) {
            // Hauteur naturelle de chaque carte, puis toutes à celle de la plus haute.
            let libre = Limits::with_compression(
                Size::new(l, 0.0),
                Size::new(l, f32::INFINITY),
                Size::new(false, true),
            );
            let h = cartes
                .iter_mut()
                .zip(etats.iter_mut())
                .map(|(c, e)| c.as_widget_mut().layout(e, renderer, &libre).size().height)
                .fold(0.0, f32::max);
            let egale = Limits::new(Size::new(l, h), Size::new(l, h));
            for (i, (c, e)) in cartes.iter_mut().zip(etats.iter_mut()).enumerate() {
                let noeud = c.as_widget_mut().layout(e, renderer, &egale);
                noeuds.push(noeud.move_to(Point::new(i as f32 * (l + self.ecart), y)));
            }
            y += h + self.ecart;
        }
        Node::with_children(Size::new(largeur, (y - self.ecart).max(0.0)), noeuds)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation<()>,
    ) {
        operation.traverse(&mut |operation| {
            self.cartes
                .iter_mut()
                .zip(&mut tree.children)
                .zip(layout.children())
                .for_each(|((child, state), c_layout)| {
                    child.as_widget_mut().operate(
                        state,
                        c_layout.with_virtual_offset(layout.virtual_offset()),
                        renderer,
                        operation,
                    );
                });
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        for ((child, state), c_layout) in self
            .cartes
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            child.as_widget_mut().update(
                state,
                event,
                c_layout.with_virtual_offset(layout.virtual_offset()),
                cursor,
                renderer,
                clipboard,
                shell,
                viewport,
            );
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.cartes
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((child, state), c_layout)| {
                child.as_widget().mouse_interaction(
                    state,
                    c_layout.with_virtual_offset(layout.virtual_offset()),
                    cursor,
                    viewport,
                    renderer,
                )
            })
            .max()
            .unwrap_or_default()
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &cosmic::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        for ((child, state), c_layout) in self
            .cartes
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
        {
            child.as_widget().draw(
                state,
                renderer,
                theme,
                style,
                c_layout.with_virtual_offset(layout.virtual_offset()),
                cursor,
                viewport,
            );
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, cosmic::Theme, Renderer>> {
        overlay::from_children(
            &mut self.cartes,
            tree,
            layout,
            renderer,
            viewport,
            translation,
        )
    }

    fn a11y_nodes(
        &self,
        layout: Layout<'_>,
        state: &Tree,
        p: mouse::Cursor,
    ) -> iced_accessibility::A11yTree {
        use iced_accessibility::A11yTree;
        A11yTree::join(
            self.cartes
                .iter()
                .zip(layout.children())
                .zip(state.children.iter())
                .map(|((c, c_layout), state)| {
                    c.as_widget().a11y_nodes(
                        c_layout.with_virtual_offset(layout.virtual_offset()),
                        state,
                        p,
                    )
                }),
        )
    }

    fn drag_destinations(
        &self,
        state: &Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        dnd_rectangles: &mut cosmic::iced::core::clipboard::DndDestinationRectangles,
    ) {
        for ((e, c_layout), state) in self
            .cartes
            .iter()
            .zip(layout.children())
            .zip(state.children.iter())
        {
            e.as_widget().drag_destinations(
                state,
                c_layout.with_virtual_offset(layout.virtual_offset()),
                renderer,
                dnd_rectangles,
            );
        }
    }
}

impl<'a, Message: 'static + Clone> From<Grille<'a, Message>> for Element<'a, Message> {
    fn from(g: Grille<'a, Message>) -> Self {
        Self::new(g)
    }
}

#[cfg(test)]
mod tests {
    use super::nombre_colonnes;

    #[test]
    fn colonnes_selon_la_place() {
        assert_eq!(nombre_colonnes(200., 320., 12., 4), 1);
        assert_eq!(nombre_colonnes(652., 320., 12., 4), 2);
        assert_eq!(nombre_colonnes(1100., 320., 12., 4), 3);
        assert_eq!(nombre_colonnes(9000., 320., 12., 4), 4);
    }
}
