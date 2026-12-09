// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AnimatorListeners.forEndCallback(Consumer<Boolean>) and its same
//! EndStateCallbackWrapper. No APP timing/evaluator or synthetic completion.
use native_handler_runtime::CallbackFailure;
use native_value_animator_client::{AnimationListener, ValueAnimator, ValueListener};
use std::{cell::Cell, rc::Rc};
pub trait EndConsumer{
    fn accept(&self,value:bool)->Result<(),CallbackFailure>;
}
// The wrapper owns the consumer, which owns its own captures.
struct EndStateCallbackWrapper{listener:Rc<dyn EndConsumer>,called:Cell<bool>}
pub fn for_end_callback(listener: Rc<dyn EndConsumer>) -> ValueListener {
    ValueListener::local(Rc::new(EndStateCallbackWrapper { listener, called: Cell::new(false) }))
}

impl AnimationListener<ValueAnimator> for EndStateCallbackWrapper {
    fn cancel(&self, _: &ValueAnimator) -> Result<(), CallbackFailure> {
        if !self.called.replace(true) {
            self.listener.accept(false)?;
        }
        Ok(())
    }

    fn end(&self, animator: &ValueAnimator) -> Result<(), CallbackFailure> {
        if !self.called.replace(true) {
            let success = animator.animated_fraction()? > crate::launcher_anim_utils::SUCCESS_TRANSITION_PROGRESS;
            self.listener.accept(success)?;
        }
        Ok(())
    }
}
