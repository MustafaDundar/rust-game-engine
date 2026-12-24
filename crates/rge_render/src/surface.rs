//! What to do when the window has no frame to draw into, and when to make its
//! surface again. Nothing here touches the GPU, so that tests can ask.

use std::time::{Duration, Instant};

/// What to do when the window gave no frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoFrame {
    /// Set up the surface that there is again.
    Configure,
    /// Make a new surface.
    Replace,
    /// Nothing: there will be one later.
    Skip,
    /// Nothing, but say so.
    Report,
}

impl NoFrame {
    /// `None` if there is a frame.
    pub fn of(status: &wgpu::CurrentSurfaceTexture) -> Option<Self> {
        use wgpu::CurrentSurfaceTexture as S;
        match status {
            S::Success(_) | S::Suboptimal(_) => None,
            S::Outdated => Some(Self::Configure),
            S::Lost => Some(Self::Replace),
            S::Timeout | S::Occluded => Some(Self::Skip),
            S::Validation => Some(Self::Report),
        }
    }
}

/// How long to wait after a surface that did no good.
const PAUSE: Duration = Duration::from_secs(1);

/// Makes the window's surface again after it was lost. wgpu calls a surface
/// lost for other failures too, so a new one may fail as well, or be lost before
/// anything was drawn: then it is tried again, but not in every frame.
///
/// `F` makes the surface.
pub(crate) struct SurfaceMaker<F> {
    /// `None` without a window, also while the app is suspended.
    make: Option<F>,
    /// Surfaces were tried since the last frame that was drawn.
    tried: bool,
    /// When, where there is a clock (not in browsers).
    last: Option<Instant>,
    /// A failure was reported since then.
    reported: bool,
}

impl<F> SurfaceMaker<F> {
    pub fn new(make: Option<F>) -> Self {
        Self {
            make,
            tried: false,
            last: None,
            reported: false,
        }
    }

    /// A frame was drawn: the surface is good, and the next loss is a new one.
    pub fn drawn(&mut self) {
        (self.tried, self.reported) = (false, false);
    }

    /// Whether to try it in this frame: at once after a frame that was drawn,
    /// else after a while. Without a clock that is never.
    pub fn is_due(&self, now: Option<Instant>) -> bool {
        let waited = || Some(now?.saturating_duration_since(self.last?) >= PAUSE);
        self.make.is_some() && (!self.tried || waited().unwrap_or(false))
    }

    /// Notes a try and returns what makes the surface, if there is a window.
    pub fn start(&mut self, now: Option<Instant>) -> Option<&F> {
        let make = self.make.as_ref()?;
        (self.tried, self.last) = (true, now);
        Some(make)
    }

    /// Whether to report that it failed: once until something is drawn again.
    pub fn failed(&mut self) -> bool {
        !std::mem::replace(&mut self.reported, true)
    }
}

/// The time, where the standard library has a clock.
pub(crate) fn now() -> Option<Instant> {
    (!cfg!(target_arch = "wasm32")).then(Instant::now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_surface_is_replaced_and_an_outdated_one_is_set_up_again() {
        use wgpu::CurrentSurfaceTexture as S;
        // The two with a frame need a GPU.
        for (status, then) in [
            (S::Outdated, NoFrame::Configure),
            (S::Lost, NoFrame::Replace),
            (S::Timeout, NoFrame::Skip),
            (S::Occluded, NoFrame::Skip),
            (S::Validation, NoFrame::Report),
        ] {
            assert_eq!(NoFrame::of(&status), Some(then), "{status:?}");
        }
    }

    #[test]
    fn a_surface_that_fails_is_tried_again_after_a_second() {
        let start = Instant::now();
        let at = |ms| Some(start + Duration::from_millis(ms));
        let mut maker = SurfaceMaker::new(Some(()));
        // Lost for the first time.
        assert!(maker.is_due(at(0)));
        assert!(maker.start(at(0)).is_some());
        assert!(maker.failed(), "the first failure is told");
        for ms in [0, 16, 999] {
            assert!(!maker.is_due(at(ms)), "{ms}");
        }
        assert!(maker.is_due(at(1000)));
        maker.start(at(1000));
        assert!(!maker.failed(), "the others are not");
        assert!(!maker.is_due(at(1999)));
        assert!(maker.is_due(at(2000)));
        // This one is good. It is lost again right after a frame.
        maker.start(at(2000));
        maker.drawn();
        assert!(maker.is_due(at(2016)));
        // So is the next one, but before anything was drawn.
        maker.start(at(2016));
        assert!(!maker.is_due(at(2032)));
        assert!(maker.failed(), "a new series");
    }

    /// `Renderer::resize` does not ask `is_due`.
    #[test]
    fn a_new_size_tries_at_once() {
        let now = Some(Instant::now());
        let mut maker = SurfaceMaker::new(Some(()));
        maker.start(now);
        assert!(!maker.is_due(now));
        assert!(maker.start(now).is_some());
    }

    #[test]
    fn nothing_is_tried_while_the_app_is_suspended() {
        let mut maker = SurfaceMaker::<()>::new(None);
        assert!(!maker.is_due(Some(Instant::now())));
        assert!(maker.start(Some(Instant::now())).is_none());
    }

    #[test]
    fn without_a_clock_there_is_one_try() {
        let mut maker = SurfaceMaker::new(Some(()));
        assert!(maker.is_due(None));
        maker.start(None);
        assert!(!maker.is_due(None));
        maker.drawn();
        assert!(maker.is_due(None));
    }
}
