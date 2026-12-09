// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LockedUserState's startup sample, receiver and same RunnableList.
use super::{runnable_list::RunnableList, simple_broadcast_receiver::SimpleBroadcastReceiver};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context, Intent};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

pub type UnlockAction = Box<dyn Fn() -> Result<(), CallbackFailure> + Send>;
pub struct LockedUserState {
    context: InwardApplicationContext,
    pub is_user_unlocked_at_launcher_startup: bool,
    unlocked: AtomicBool,
    actions: RunnableList<UnlockAction>,
    receiver: SimpleBroadcastReceiver,
}
impl LockedUserState {
    pub fn new(context: InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        let application = context.rooted()?;
        let application_context = Context::from(&application);
        let manager = application_context.user_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let unlocked = manager.is_user_unlocked_for_user(Some(native_process_priority_client::my_user_handle()))
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let state = Arc::new_cyclic(|same| Self {
            context: context.clone(), is_user_unlocked_at_launcher_startup: unlocked,
            unlocked: AtomicBool::new(unlocked), actions: RunnableList::default(),
            receiver: SimpleBroadcastReceiver::new(same.clone(), Self::on_intent, context.source_binding()),
        });
        state.receiver.bind_source(context.source_binding())?;
        if unlocked { state.notify_user_unlocked()?; }
        else { state.receiver.register(&application_context, &["android.intent.action.USER_UNLOCKED"])?; }
        Ok(state)
    }
    pub fn is_user_unlocked(&self) -> bool { self.unlocked.load(Ordering::Relaxed) }
    pub fn run_on_user_unlocked(&self, action: UnlockAction) -> Result<(), CallbackFailure> {
        let _application = self.context.rooted()?;
        self.actions.add(Some(action))
    }
    fn on_intent(&self, intent: &Intent) -> Result<(), CallbackFailure> {
        if intent.action.as_deref() == Some("android.intent.action.USER_UNLOCKED") {
            self.unlocked.store(true, Ordering::Relaxed);
            self.notify_user_unlocked()?;
        }
        Ok(())
    }
    fn notify_user_unlocked(&self) -> Result<(), CallbackFailure> {
        self.actions.execute_all_and_destroy()?;
        self.close()
    }
    pub fn close(&self) -> Result<(), CallbackFailure> {
        let application = self.context.rooted()?;
        // Only a process that started locked registered this receiver.
        if self.is_user_unlocked_at_launcher_startup {
            return Ok(());
        }
        self.receiver.unregister_receiver_safely(&Context::from(&application))
    }
}
