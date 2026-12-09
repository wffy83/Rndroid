// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original SystemUI ScreenOnCoordinator, including real animation tasks and main-H posting.
use crate::pending_tasks_container::{PendingTasksContainer, Runnable};
use native_application_abi::{Reference, SourceBinding};
use native_handler_runtime::{
    CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher, TypedHandler,
};
use std::sync::Arc;

const TRACE_TAG_APP: u64 = 1 << 12;

/// The actual optional UnfoldLightRevealOverlayAnimation supplied by SysUIUnfoldComponent.
/// Its original owner must complete this very Runnable; absence is supplied by that component.
pub trait UnfoldLightRevealOverlayAnimation: Send + Sync {
    /// Original Binder-thread onScreenTurningOn.
    fn on_screen_turning_on(&self, completion: Runnable, source: &Reference)
        -> Result<(), CallbackFailure>;
}
/// The actual optional FoldAodAnimationController from the same SysUIUnfoldComponent.
pub trait FoldAodAnimationController: Send + Sync {
    /// Original Binder-thread onScreenTurningOn.
    fn on_screen_turning_on(&self, completion: Runnable, source: &Reference)
        -> Result<(), CallbackFailure>;
    /// Original onScreenTurnedOn after the screen blocker is removed.
    fn on_screen_turned_on(&self) -> Result<(), CallbackFailure>;
}

struct DrawnDispatcher;
impl TypedEventDispatcher<Runnable> for DrawnDispatcher {
    fn dispatch(&self, _event: Runnable) {
        // SDK dispatch_payload and the queue use try_dispatch. A programming misuse of
        // this infallible entry must not become a panic-based Android exception bridge.
        unreachable!("screen-on callback uses the original fallible Handler entry");
    }
    fn try_dispatch(&self, event: Runnable) -> Result<(), CallbackFailure> { event() }
}

/// The original SysUISingleton, not a service-side readiness substitute.
pub struct ScreenOnCoordinator {
    unfold_light_reveal: Option<Arc<dyn UnfoldLightRevealOverlayAnimation>>,
    fold_aod: Option<Arc<dyn FoldAodAnimationController>>,
    main_handler: TypedHandler<Runnable>,
    pending_tasks: Arc<PendingTasksContainer>,
}
impl ScreenOnCoordinator {
    /// Supply the same two nullable component-owned controllers and the ORIGINAL main Handler.
    /// typed() preserves its identity and Looper; no Handler/queue/thread is allocated here.
    pub fn new(
        unfold_light_reveal: Option<Arc<dyn UnfoldLightRevealOverlayAnimation>>,
        fold_aod: Option<Arc<dyn FoldAodAnimationController>>,
        main_handler: &Handler,
    ) -> Self {
        Self {
            unfold_light_reveal, fold_aod,
            main_handler: main_handler.typed(Arc::new(DrawnDispatcher)),
            pending_tasks: PendingTasksContainer::new(),
        }
    }

    /// Original Binder-thread entry. The inward completion retains the owner-issued weak
    /// binding, not its enclosing Application. Controllers must root their actual outward
    /// callbacks with the supplied strong source; already accepted onDrawn objects are
    /// never weak. This prevents an uncompleted animation from pinning its own Application.
    pub fn on_screen_turning_on(&self, on_drawn: Runnable,
        source_binding: &SourceBinding) -> Result<(), CallbackFailure> {
        native_trace_client::trace_begin(TRACE_TAG_APP, Some("ScreenOnCoordinator#onScreenTurningOn"));
        self.pending_tasks.reset();
        if let Some(animation) = &self.unfold_light_reveal {
            let source = root(source_binding)?;
            animation.on_screen_turning_on(self.pending_tasks.register_task("unfold-reveal"),
                &source)?;
        }
        if let Some(animation) = &self.fold_aod {
            let source = root(source_binding)?;
            animation.on_screen_turning_on(self.pending_tasks.register_task("fold-to-aod"),
                &source)?;
        }
        let main_handler = self.main_handler.clone();
        let source_binding = source_binding.clone();
        self.pending_tasks.on_tasks_complete(Arc::new(move || {
            // Its invocation is already protected by the original owner or an accepted
            // controller callback. Upgrade this SAME weak generation before queue acceptance;
            // a retired source is a protocol failure, never a successful dropped callback.
            let source = root(&source_binding)?;
            match main_handler.send_delayed_with_source(
                Arc::clone(&on_drawn), 0, MessageOptions::default(), &source) {
                // Handler.post's false result is ignored in the original. It does NOT
                // invoke onDrawn synchronously or become HandlerExecutor rejection.
                Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
                Err(HandlerError::CallbackFailed(failure)) => Err(failure),
                Err(error) => Err(CallbackFailure::new(error)),
            }
        }))?;
        // This is the original normal-only tail, not a new finally/RAII trace scope.
        native_trace_client::trace_end(TRACE_TAG_APP);
        Ok(())
    }

    /// Original same nullable fold-controller call, not a drawn callback.
    pub fn on_screen_turned_on(&self) -> Result<(), CallbackFailure> {
        if let Some(controller) = &self.fold_aod { controller.on_screen_turned_on()?; }
        Ok(())
    }
    /// Original screen-off cancellation resets both references in their original order.
    pub fn on_screen_turned_off(&self) { self.pending_tasks.reset(); }
}

fn root(binding: &SourceBinding) -> Result<Reference, CallbackFailure> {
    binding.rooted().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "NativeBoundary: ScreenOnCoordinator's original source has retired")))
}
