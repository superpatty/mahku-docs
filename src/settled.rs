//! A pane grid whose panes keep their widget state from the first frame.
//!
//! iced 0.14's `pane_grid` remembers the order of its panes to tell which of
//! them are still there when the view is rebuilt, but a new grid starts with
//! that record empty (`Memory::default()` in `pane_grid.rs`) and fills it in
//! only the first time it is compared with a rebuilt view (`diff`). That
//! first comparison therefore takes every pane for a new one and replaces its
//! widget state: whatever the widgets in the panes were told on the first
//! frame is gone on the second. For the editor that was the keyboard focus it
//! is given when a document opens.
//!
//! [`Settled`] wraps a pane grid and makes that first comparison when the
//! grid's state is created, before anything is stored in it. From then on
//! the grid knows its panes and keeps their state.

use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::widget::PaneGrid;
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector};

/// A pane grid that keeps the widget state of its panes from the first
/// frame (see the [module](self)).
#[allow(missing_debug_implementations, reason = "PaneGrid has none")]
pub struct Settled<'a, Message>(PaneGrid<'a, Message>);

/// Wraps `grid` so its panes keep their widget state from the first frame.
#[must_use]
pub fn settled<Message>(grid: PaneGrid<'_, Message>) -> Settled<'_, Message> {
    Settled(grid)
}

/// Tags the state of a [`Settled`], so that it is never taken for the state
/// of another widget: a `Settled` that takes the place of something else in
/// the view always gets a new state, from [`Widget::children`].
struct Marker;

impl<Message> Settled<'_, Message> {
    fn grid(&self) -> &dyn Widget<Message, Theme, Renderer> {
        &self.0
    }
}

impl<Message> Widget<Message, Theme, Renderer> for Settled<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Marker>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Marker)
    }

    /// The grid's state, already compared with the grid once.
    fn children(&self) -> Vec<Tree> {
        let mut grid = Tree::new(self.grid());
        grid.diff(self.grid());
        vec![grid]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.children[0].diff(self.grid());
    }

    fn size(&self) -> Size<Length> {
        self.grid().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.0.layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.0
            .operate(&mut tree.children[0], layout, renderer, operation);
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
        self.0.update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.0.draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.0
            .mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        self.0.overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: 'a> From<Settled<'a, Message>> for Element<'a, Message> {
    fn from(settled: Settled<'a, Message>) -> Self {
        Element::new(settled)
    }
}

#[cfg(test)]
mod tests {
    use iced::widget::{container, pane_grid, text_input};
    use iced::{Point, mouse};
    use iced_test::core::clipboard;
    use iced_test::core::widget::operation::{Outcome, black_box, focusable};
    use iced_test::runtime::user_interface::{Cache, UserInterface};

    use super::*;
    use crate::test_support::headless_renderer;

    const SIZE: Size = Size::new(400.0, 200.0);

    /// A field in the left and one in the right half of the window.
    fn panes() -> pane_grid::State<&'static str> {
        pane_grid::State::with_configuration(pane_grid::Configuration::Split {
            axis: pane_grid::Axis::Vertical,
            ratio: 0.5,
            a: Box::new(pane_grid::Configuration::Pane("left")),
            b: Box::new(pane_grid::Configuration::Pane("right")),
        })
    }

    /// The settled grid of `panes`; dragging its divider says the new ratio.
    fn grid<'a>(panes: &'a pane_grid::State<&'static str>) -> Element<'a, f32> {
        settled(
            pane_grid(panes, |_, id, _| {
                pane_grid::Content::new(text_input("", "").id(*id))
            })
            .on_resize(10, |event| event.ratio),
        )
        .into()
    }

    /// A window's frames: each one rebuilds the view and keeps the widget
    /// state of the one before, as the runtime does.
    struct Frames {
        renderer: Renderer,
        cache: Option<Cache>,
    }

    impl Frames {
        fn new() -> Self {
            Self {
                renderer: headless_renderer(),
                cache: Some(Cache::default()),
            }
        }

        /// Builds a frame showing `view` and runs `f` on it.
        fn frame<T>(
            &mut self,
            view: Element<'_, f32>,
            f: impl FnOnce(&mut UserInterface<'_, f32, Theme, Renderer>, &mut Renderer) -> T,
        ) -> T {
            let cache = self.cache.take().expect("the cache is back");
            let mut ui = UserInterface::build(view, SIZE, cache, &mut self.renderer);
            let output = f(&mut ui, &mut self.renderer);
            self.cache = Some(ui.into_cache());
            output
        }

        /// A frame showing `view` on which the field `id` is given focus.
        fn focus(&mut self, view: Element<'_, f32>, id: &'static str) {
            self.frame(view, |ui, renderer| {
                ui.operate(renderer, &mut focusable::focus::<()>(id.into()));
            });
        }

        /// A frame showing `view`; whether the field `id` has focus on it.
        fn is_focused(&mut self, view: Element<'_, f32>, id: &'static str) -> bool {
            self.frame(view, |ui, renderer| {
                let mut operation = focusable::is_focused(id.into());
                ui.operate(renderer, &mut black_box(&mut operation));
                matches!(operation.finish(), Outcome::Some(true))
            })
        }

        /// A frame showing `view` that gets `events` with the pointer at
        /// `position`; the messages they produce.
        fn events(
            &mut self,
            view: Element<'_, f32>,
            position: Point,
            events: &[Event],
        ) -> Vec<f32> {
            self.frame(view, |ui, renderer| {
                let mut messages = Vec::new();
                let _ = ui.update(
                    events,
                    mouse::Cursor::Available(position),
                    renderer,
                    &mut clipboard::Null,
                    &mut messages,
                );
                messages
            })
        }
    }

    #[test]
    fn what_a_pane_was_told_on_the_first_frame_is_kept() {
        let panes = panes();
        let mut frames = Frames::new();
        frames.focus(grid(&panes), "right");
        for frame in 2..5 {
            assert!(frames.is_focused(grid(&panes), "right"), "frame {frame}");
            assert!(!frames.is_focused(grid(&panes), "left"), "frame {frame}");
        }
    }

    #[test]
    fn a_grid_that_takes_the_place_of_another_widget_starts_settled() {
        let panes = panes();
        let mut frames = Frames::new();
        // A widget without state of its own holding one child, as the
        // wrapper would look to the view if it had no tag.
        let other = || container(text_input("", "").id("other")).into();
        frames.focus(other(), "other");
        assert!(frames.is_focused(other(), "other"));

        // The grid's first frame, in the same place.
        frames.focus(grid(&panes), "left");
        for frame in 2..5 {
            assert!(frames.is_focused(grid(&panes), "left"), "frame {frame}");
        }
    }

    #[test]
    fn the_grid_works_as_without_the_wrapper() {
        let mut panes = panes();
        let mut frames = Frames::new();
        let (width, height) = (SIZE.width, SIZE.height);

        // It fills the space it is given, like the grid.
        assert_eq!(
            grid(&panes).as_widget().size(),
            Size::new(Length::Fill, Length::Fill)
        );

        // Events reach the panes where the grid lays them out: a click in
        // the right half focuses the right field.
        let click = [
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ];
        let inside = Point::new(width * 0.75, 10.0);
        assert_eq!(frames.events(grid(&panes), inside, &click), [0.0; 0]);
        assert!(frames.is_focused(grid(&panes), "right"));

        // The divider can be dragged: press on it, move, release.
        let divider = Point::new(width / 2.0, height / 2.0);
        let target = Point::new(width / 4.0, height / 2.0);
        let press = [
            Event::Mouse(mouse::Event::CursorMoved { position: divider }),
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        ];
        assert_eq!(frames.events(grid(&panes), divider, &press), [0.0; 0]);
        let drag = [Event::Mouse(mouse::Event::CursorMoved { position: target })];
        let ratios = frames.events(grid(&panes), target, &drag);
        assert_eq!(ratios.len(), 1);
        assert!((ratios[0] - 0.25).abs() < 0.01, "{ratios:?}");
        let split = *panes.layout().splits().next().unwrap();
        panes.resize(split, ratios[0]);

        // The pointer over the divider says so, and the grid draws.
        frames.frame(grid(&panes), |ui, renderer| {
            let cursor = mouse::Cursor::Available(target);
            let move_ = [Event::Mouse(mouse::Event::CursorMoved { position: target })];
            let (state, _) = ui.update(&move_, cursor, renderer, &mut clipboard::Null, &mut vec![]);
            let iced_test::runtime::user_interface::State::Updated {
                mouse_interaction, ..
            } = state
            else {
                panic!("the view is up to date");
            };
            assert_eq!(mouse_interaction, mouse::Interaction::ResizingHorizontally);
            ui.draw(renderer, &Theme::Dark, &renderer::Style::default(), cursor);
        });
    }
}
