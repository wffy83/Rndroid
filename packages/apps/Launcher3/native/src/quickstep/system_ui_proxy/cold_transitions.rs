// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SystemUiProxy transition/starting/back cold fields. Nullable Shell
//! suppresses only IPC, never original local objects, assignments or map writes.
use super::SystemUiProxy;
use crate::quickstep_transition_manager::StartingWindowListener;
use crate::quickstep::launcher_back_animation_controller::{BackCallback,BackRunner};
use native_handler_runtime::CallbackFailure;
use native_remote_transition_client::{RemoteTransition, TransitionFilter};
use native_shell_transitions_wire as wire;
use native_surface_control_sdk::Transaction;
use std::sync::Arc;
type Result<T>=std::result::Result<T,CallbackFailure>;
impl SystemUiProxy{
    pub fn set_starting_window_listener(&self, listener: Option<&Arc<StartingWindowListener>>) -> Result<()> {
        let endpoint = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .starting_window.clone();
        if let Some(endpoint) = endpoint {
            let binder = listener.map(|listener| listener.binder().as_binder()).transpose()?;
            if let Err(error) = native_wm_shell_starting_window_listener::set_listener(&endpoint, binder.as_ref()) {
                if !error.remote_exception {
                    return Err(error.failure);
                }
                let readout = native_throwable_sdk::failure_throwable(&error.failure)
                    .ok_or_else(|| error.failure.clone())?;
                native_log_output::write_failure_throwable(native_log_output::MAIN, 5,
                    &"SystemUiProxy".encode_utf16().collect::<Vec<_>>(),
                    &"Failed call setStartingWindowListener".encode_utf16().collect::<Vec<_>>(), &readout)?;
            }
        }
        let previous = std::mem::replace(
            &mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)._starting_window_listener,
            listener.cloned(),
        );
        drop(previous);
        Ok(())
    }

    pub(super) fn restore_starting_window_listener(&self) -> Result<()> {
        let listener = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            ._starting_window_listener.clone();
        self.set_starting_window_listener(listener.as_ref())
    }
    pub fn set_back_to_launcher_callback(&self,callback:&Arc<BackCallback>,runner:&Arc<BackRunner>)->Result<()>{
        // Original two assignments precede the nullable endpoint test/RPC.
        let previous = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields._back_to_launcher_callback.replace(callback.clone()),
                fields._back_to_launcher_runner.replace(runner.clone()))
        };
        drop(previous);
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)._back_animation.is_some(){
            return Err(crate::boundary("nonnull IBackAnimation.setBackToLauncherCallback IPC is outside cold Shell input"));
        }Ok(())
    }
    pub fn clear_back_to_launcher_callback(&self,callback:&Arc<BackCallback>)->Result<()>{
        let previous={let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !fields._back_to_launcher_callback.as_ref().map_or(false,|same|same.same_instance(callback)){return Ok(());}
            (fields._back_to_launcher_callback.take(), fields._back_to_launcher_runner.take())};
        drop(previous);
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)._back_animation.is_some(){
            return Err(crate::boundary("nonnull IBackAnimation.clearBackToLauncherCallback IPC is outside cold Shell input"));
        }Ok(())
    }
    pub fn register_remote_transition(&self, transition: &RemoteTransition, filter: &TransitionFilter)
        -> Result<()> {
        self.update_shell_registration(transition, Some(filter))?;
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !fields.remote_transitions.iter().any(|(saved, _)|
            saved.original_identity() == transition.original_identity()) {
            fields.remote_transitions.push((transition.clone(), filter.clone()));
        }
        Ok(())
    }

    pub fn unregister_remote_transition(&self, transition: &RemoteTransition) -> Result<()> {
        self.update_shell_registration(transition, None)?;
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.remote_transitions.iter().position(|(saved, _)|
                saved.original_identity() == transition.original_identity())
                .map(|index| fields.remote_transitions.remove(index))
        };
        drop(retired);
        Ok(())
    }

    fn update_shell_registration(&self, transition: &RemoteTransition, filter: Option<&TransitionFilter>)
        -> Result<()> {
        let shell = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .shell_transitions.clone();
        if let Some(shell) = shell {
            if let Err(error) = wire::update_remote(&shell, transition, filter) {
                if !error.remote_exception { return Err(error.failure); }
                native_log_output::warning(native_log_output::MAIN, "SystemUiProxy",
                    "Failed call registerRemoteTransition");
            }
        }
        Ok(())
    }

    /// setProxy replays the original ordered registrations on the replacement Shell.
    pub(super) fn restore_shell_transitions(&self) -> Result<()> {
        let registrations = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .remote_transitions.clone();
        for (remote, filter) in &registrations {
            self.register_remote_transition(remote, filter)?;
        }
        self.setup_transaction_queue()
    }

    pub fn share_transaction_queue(&self) -> Result<()> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields._original_transaction_token.is_none() {
            fields._original_transaction_token = Transaction::default_apply_token();
        }
        drop(fields);
        self.setup_transaction_queue()
    }

    fn setup_transaction_queue(&self) -> Result<()> {
        let (original, shell) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields._original_transaction_token.clone(), fields.shell_transitions.clone())
        };
        let Some(original) = original else { return Ok(()); };
        let Some(shell) = shell else {
            Transaction::set_default_apply_token(Some(&original));
            return Ok(());
        };
        match wire::get_apply_token(&shell) {
            Ok(Some(token)) => Transaction::set_default_apply_token(Some(&token)),
            Ok(None) => {
                native_log_output::warning(native_log_output::MAIN, "SystemUiProxy",
                    "Didn't receive apply token from Shell");
            }
            Err(error) if error.remote_exception => {
                let readout = native_throwable_sdk::failure_throwable(&error.failure)
                    .ok_or_else(|| error.failure.clone())?;
                native_log_output::write_failure_throwable(native_log_output::MAIN, 6,
                    &"SystemUiProxy".encode_utf16().collect::<Vec<_>>(),
                    &"Error getting Shell's apply token".encode_utf16().collect::<Vec<_>>(), &readout)?;
            }
            Err(error) => return Err(error.failure),
        }
        Ok(())
    }

    pub fn unshare_transaction_queue(&self)->Result<()>{
        let token=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)._original_transaction_token.clone();
        let Some(token)=token else{return Ok(());};
        Transaction::set_default_apply_token(Some(&token));
        let old=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)._original_transaction_token.take();drop(old);Ok(())
    }
}
