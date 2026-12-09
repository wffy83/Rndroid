// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ScreenOnTracker and its ordered listener snapshot.
use super::listener_list::ListenerList;
use super::simple_broadcast_receiver::SimpleBroadcastReceiver;
use native_application_abi::Reference;
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context, Intent};
use native_handler_runtime::CallbackFailure;
use native_view_client::OwnerBackedge;
use std::sync::{Arc, Mutex, MutexGuard};
type Result<T> = std::result::Result<T, CallbackFailure>;

pub trait ScreenOnListener: Send + Sync {
    fn on_screen_on_changed(&self, on: bool) -> Result<()>;
    fn on_user_present(&self) -> Result<()> { Ok(()) }
}
pub struct ScreenOnTracker {
    receiver: SimpleBroadcastReceiver,
    listeners: ListenerList<Option<Arc<dyn ScreenOnListener>>>,
    screen_on: Mutex<bool>,
    source: Mutex<Option<OwnerBackedge>>,
}
impl ScreenOnTracker {
    pub fn new(context: InwardApplicationContext) -> Result<Arc<Self>> {
        let same = Arc::new_cyclic(|owner| Self {
            receiver: SimpleBroadcastReceiver::new_with_outward_reference(owner.clone(), Self::on_receive,
                context.source_binding(), Self::rooted),
            listeners: ListenerList::new(), screen_on: Mutex::new(false),
            source: Mutex::new(None),
        });
        *lock(&same.source) = Some(OwnerBackedge::new(&Arc::downgrade(&same)));
        same.receiver.bind_source(context.source_binding())?;
        // Original constructor body before register, not a query result.
        *lock(&same.screen_on) = true;
        let application = context.rooted()?;
        same.receiver.register(&Context::from(&application), &[
            "android.intent.action.SCREEN_ON", "android.intent.action.SCREEN_OFF",
            "android.intent.action.USER_PRESENT"])?;
        Ok(same)
    }
    pub fn original_source(&self) -> OwnerBackedge { lock(&self.source).as_ref().expect("source before register escape").clone() }
    fn rooted(&self) -> Result<Reference> { self.original_source().rooted() }
    pub fn is_screen_on(&self) -> bool { *lock(&self.screen_on) }
    pub fn add_listener(&self, incoming: Option<Arc<dyn ScreenOnListener>>) -> Result<()> {
        self.listeners.add(incoming)
    }
    pub fn remove_listener(&self, incoming: &Option<Arc<dyn ScreenOnListener>>) -> Result<()> {
        self.listeners.remove_first(|entry| match (entry, incoming) {
            (Some(entry), Some(incoming)) => Arc::ptr_eq(entry, incoming),
            (None, None) => true,
            _ => false,
        })
    }
    fn on_receive(&self, intent: &Intent) -> Result<()> {
        let user_present = match intent.action.as_deref() {
            Some("android.intent.action.SCREEN_ON") => { *lock(&self.screen_on) = true; false },
            Some("android.intent.action.SCREEN_OFF") => { *lock(&self.screen_on) = false; false },
            Some("android.intent.action.USER_PRESENT") => true,
            _ => return Ok(()),
        };
        let snapshot = self.listeners.snapshot();
        for listener in snapshot.iter() {
            let callback = listener.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let result = if user_present { callback.on_user_present() }
                // Original lambda reads the same current field on EACH turn.
                else { callback.on_screen_on_changed(self.is_screen_on()) };
            result?;
        }
        Ok(())
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
