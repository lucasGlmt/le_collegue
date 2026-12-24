use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, ParentElement, Pixels, Style, Styled, Window, div,
    px, relative, size,
};

use super::slow_down;

const DURATION: Duration = Duration::from_millis(420);

/// Between things that come together.
const STEP: Duration = Duration::from_millis(70);

/// When something came on the screen.
#[derive(Clone)]
pub struct Arrival {
    at: Instant,
    /// Of what came, once it is known.
    height: Rc<Cell<Pixels>>,
}

impl Arrival {
    /// The one of something that comes with others, `rank` of them before it.
    pub fn nth(rank: usize) -> Self {
        // Nobody waits for the last ones.
        let rank = u32::try_from(rank.min(5)).unwrap_or(0);
        Self {
            at: Instant::now() + STEP * rank,
            height: Rc::default(),
        }
    }

    /// From 0 to 1, fast then slower and slower.
    fn progress(&self) -> f32 {
        let time = self.at.elapsed().as_secs_f32() / DURATION.as_secs_f32();
        slow_down(time)
    }
}

/// Makes room for `child` little by little while it appears, so that what is
/// around slides instead of jumping. It comes from `side`, and from below. The view is drawn again until this ends.
pub fn entrance(
    arrival: Option<&Arrival>,
    side: Pixels,
    child: AnyElement,
    cx: &App,
) -> AnyElement {
    match arrival {
        Some(arrival) if arrival.progress() < 1.0 && !cx.reduce_motion() => {
            let progress = arrival.progress();
            Entrance {
                progress,
                side,
                height: Rc::clone(&arrival.height),
                child: div()
                    .w_full()
                    .opacity(progress)
                    .child(child)
                    .into_any_element(),
            }
            .into_any_element()
        }
        _ => child,
    }
}

struct Entrance {
    progress: f32,
    side: Pixels,
    height: Rc<Cell<Pixels>>,
    child: AnyElement,
}

impl Element for Entrance {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = (self.height.get() * self.progress).into();
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let width = AvailableSpace::Definite(bounds.size.width);
        let full = self
            .child
            .layout_as_root(size(width, AvailableSpace::MinContent), window, cx);
        self.height.set(full.height);
        window.request_animation_frame();

        let mut origin = bounds.origin;
        origin.x += self.side * (1.0 - self.progress);
        origin.y += px(24.0) * (1.0 - self.progress);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.child.prepaint_at(origin, window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.child.paint(window, cx);
        });
    }
}
