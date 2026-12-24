use std::time::Duration;

use gpui::{Animation, AnimationExt, ElementId, IntoElement, Styled, px};

const DURATION: Duration = Duration::from_millis(280);

/// Makes `element` rise and fade in when it comes on the screen. It must not be in a list,
/// where this would start again each time it is scrolled to.
pub fn appear<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    element: E,
) -> impl IntoElement {
    let rise = Animation::new(DURATION).with_easing(slow_down);
    element.with_animation(id, rise, |element, progress| {
        element
            .relative()
            .top(px(12.0 * (1.0 - progress)))
            .opacity(progress)
    })
}

/// Fast, then slower and slower.
pub fn slow_down(time: f32) -> f32 {
    1.0 - (1.0 - time.clamp(0.0, 1.0)).powi(4)
}
