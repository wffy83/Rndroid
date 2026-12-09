// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Primary credential exit on the real surfaces supplied by Shell.

use crate::keyguard_view_mediator::KeyguardViewMediator;
use binder::SpIBinder;
use native_application_abi::SourceBinding;
use native_handler_runtime::CallbackFailure;
use native_interpolator_client::Interpolator;
use native_surface_control_sdk::{SurfaceControl, Transaction};
use native_transition_player_sdk::TransitionInfo;
use native_value_animator_client::{AnimationListener, ValueAnimator, ValueListener, ValueUpdateAction, ValueUpdateListener};
use native_wm_shell_sysui::keyguard_transition_handler::{
    KeyguardTransitionFinished, KeyguardTransitionPlayer,
};
use std::sync::{Arc, Weak};

type Result<T = ()> = std::result::Result<T, CallbackFailure>;

const OPEN: i32 = 1;
const TO_FRONT: i32 = 3;
const KEYGUARD_NO_ANIMATION: i32 = 1 << 1;
const KEYGUARD_APPEARING: i32 = 1 << 11;
const FLAG_IS_WALLPAPER: i32 = 1 << 1;
const DURATION_MS: i64 = 200;
const START_DELAY_MS: i64 = 75;

pub(crate) struct ExitRunner(pub Weak<KeyguardViewMediator>);

struct Target {
    leash: SurfaceControl,
    position: [f32; 2],
    size: [f32; 2],
    wallpaper: bool,
}

pub(crate) struct ShellExit {
    pub token: SpIBinder,
    finished: KeyguardTransitionFinished,
    targets: Vec<Target>,
}

impl KeyguardTransitionPlayer for ExitRunner {
    fn start_animation(&self, token: &SpIBinder, info: &TransitionInfo, start: &Transaction,
        finished: KeyguardTransitionFinished) -> Result {
        let fields = info.fields()?;
        let mut targets = Vec::new();
        let no_animation = fields.flags & KEYGUARD_NO_ANIMATION != 0;
        let mut roots = Vec::with_capacity(fields.root_count);
        for index in 0..fields.root_count {
            roots.push(info.root(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?);
        }
        let mediator = self.0.upgrade();
        for index in 0..fields.change_count {
            if !info.is_independent(index)? { continue; }
            let change = info.change(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let opening = matches!(change.mode, OPEN | TO_FRONT);
            let wallpaper = change.flags & FLAG_IS_WALLPAPER != 0;
            let animate = mediator.is_some() && opening && !no_animation
                && (wallpaper || change.task.is_some());
            start.set_alpha(Some(&change.leash), if animate { 0.0 } else { 1.0 })?;
            if !animate { continue; }
            let position = if change.parent.is_some() {
                change.end_offset
            } else {
                let root = roots.iter().find(|root| root.display_id == change.end_display)
                    .or_else(|| roots.iter().find(|root| root.display_id == change.start_display))
                    .or_else(|| roots.first()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                [change.start[0].wrapping_sub(root.offset[0]), change.start[1].wrapping_sub(root.offset[1])]
            };
            targets.push(Target { leash: change.leash, wallpaper,
                position: position.map(|coordinate| coordinate as f32),
                size: [change.start[2].wrapping_sub(change.start[0]) as f32,
                    change.start[3].wrapping_sub(change.start[1]) as f32],
            });
        }
        start.apply()?;
        if let Some(mediator) = mediator {
            mediator.start_shell_exit(Arc::new(ShellExit { token: token.clone(), finished, targets }))
        } else {
            finished(None, None)
        }
    }

    fn merge_animation(&self, _token: &SpIBinder, info: &TransitionInfo, _start: &Transaction,
        playing: &SpIBinder, _finished: KeyguardTransitionFinished) -> Result {
        if let Some(mediator) = self.0.upgrade() {
            mediator.cancel_shell_exit(playing.clone(), info.fields()?.flags & KEYGUARD_APPEARING != 0)?;
        }
        Ok(())
    }
}

impl ShellExit {
    pub(crate) fn has_targets(&self) -> bool { !self.targets.is_empty() }

    pub(crate) fn animator(self: &Arc<Self>, mediator: Weak<KeyguardViewMediator>)
        -> Result<ValueAnimator> {
        let animator = ValueAnimator::of_float_pair(0.0, 1.0)?;
        animator.set_duration(DURATION_MS)?;
        animator.set_start_delay(START_DELAY_MS)?;
        let interpolation = Interpolator::cubic(0.3, 0.0, 0.1, 1.0).map_err(CallbackFailure::new)?;
        animator.set_interpolator(Some(&interpolation))?;
        let callback = Arc::new(AnimationCallback { exit: Arc::downgrade(self), mediator });
        animator.add_update_listener(ValueUpdateListener::shared(callback.clone()))?;
        animator.add_listener(ValueListener::shared(callback))?;
        Ok(animator)
    }

    pub(crate) fn start(&self, animator: &ValueAnimator, source: &SourceBinding) -> Result {
        let root = source.rooted().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        animator.start(&root, source)
    }

    fn apply(&self, transaction: &Transaction, amount: f32, interactive: bool) -> Result {
        for target in &self.targets {
            let leash = &target.leash;
            if !leash.is_valid()? { continue; }
            if !target.wallpaper {
                let [x, y] = target.position;
                let [width, height] = target.size;
                let scale = 0.95 + 0.05 * amount;
                let translate_y = y + height * 0.05 * (1.0 - amount);
                transaction.set_matrix(Some(leash), scale, 0.0, 0.0, scale)?;
                transaction.set_position(Some(leash),
                    x + width * 0.5 * (1.0 - scale),
                    translate_y + height * 0.66 * (1.0 - scale))?;
            }
            transaction.set_alpha(Some(leash), if interactive { amount } else { 0.0 })?;
        }
        Ok(())
    }

    pub(crate) fn finish(&self) -> Result {
        if !self.has_targets() { return (self.finished)(None, None); }
        // Shell may consume the transition before this delivery. The Shell
        // handler uses the original entry identity to discard a late result.
        // End positions and parents are already owned by the finish transaction.
        let appearance = (|| {
            let transaction = Transaction::new()?;
            for target in &self.targets {
                if !target.leash.is_valid()? { continue; }
                if !target.wallpaper {
                    transaction.set_matrix(Some(&target.leash), 1.0, 0.0, 0.0, 1.0)?;
                }
                transaction.set_alpha(Some(&target.leash), 1.0)?;
            }
            Ok::<_, CallbackFailure>(transaction)
        })();
        match appearance {
            Ok(transaction) => (self.finished)(None, Some(transaction)),
            Err(failure) => {
                (self.finished)(None, None)?;
                Err(failure)
            }
        }
    }
}

struct AnimationCallback {
    exit: Weak<ShellExit>,
    mediator: Weak<KeyguardViewMediator>,
}

impl ValueUpdateAction for AnimationCallback {
    fn update(&self, animator: &ValueAnimator) -> Result {
        let (Some(exit), Some(mediator)) = (self.exit.upgrade(), self.mediator.upgrade()) else {
            return Ok(());
        };
        let amount = animator.animated_value()?;
        let transaction = Transaction::new()?;
        exit.apply(&transaction, amount, mediator.is_exit_interactive()?)?;
        transaction.apply()
    }
}

impl AnimationListener<ValueAnimator> for AnimationCallback {
    fn end(&self, _: &ValueAnimator) -> Result {
        match (self.exit.upgrade(), self.mediator.upgrade()) {
            (Some(exit), Some(mediator)) => mediator.shell_exit_animation_ended(&exit.token),
            _ => Ok(()),
        }
    }
}
