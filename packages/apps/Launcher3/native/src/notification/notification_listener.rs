// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NotificationListener's reached class statics and add/remove path.
//! No NotificationListenerService instance is created by static listener use.
use crate::{popup::popup_data_provider::PopupDataProvider, util::looper_executor::Runnable};
use native_handler_runtime::{CallbackFailure, Looper};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
type Result<T> = std::result::Result<T, CallbackFailure>;

/// Only an actual constructed/connected NLS service can provide this facet.
/// The cold static path does not manufacture an instance or an empty query.
pub trait ConnectedInstance: Send + Sync {
    fn on_notification_full_refresh(&self) -> Result<()>;
}
/// Original static fields, published in the SAME Application ClassStatics.
pub struct ClassStatics {
    instance: Mutex<Option<Arc<dyn ConnectedInstance>>>,
    listeners: Mutex<Vec<Arc<PopupDataProvider>>>,
    connected: AtomicBool,
}
impl ClassStatics {
    /// Same original static-field issuer and image-only code. The actual Java
    /// active-use initializer runs even when add/remove later receives null.
    pub fn new() -> Self {
        Self {
            instance: Mutex::new(None),
            listeners: Mutex::new(Vec::new()),
            connected: AtomicBool::new(false),
        }
    }
    fn get_instance_if_connected(&self) -> Option<Arc<dyn ConnectedInstance>> {
        if self.connected.load(Ordering::Relaxed) {
            self.instance.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
        } else { None }
    }
    // PopupDataProvider uses Object identity. Retire removed providers outside the lock.
    fn edit(&self, listener: &Arc<PopupDataProvider>, add: bool) {
        let retired = {
            let mut listeners = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let index = listeners.iter().position(|value| Arc::ptr_eq(value, listener));
            match (add, index) {
                (true, None) => { listeners.push(listener.clone()); None }
                (false, Some(index)) => Some(listeners.remove(index)),
                _ => None,
            }
        };
        drop(retired);
    }
}
/// The original static class entry, not an NLS service replacement/constructor.
pub struct NotificationListener;
impl NotificationListener {
    /// Registers the listener on the Launcher main thread.
    pub fn add_notifications_changed_listener(listener: Option<&Arc<PopupDataProvider>>) -> Result<()> {
        if !Looper::is_current_main_thread() {
            return Err(crate::boundary("NotificationListener registration outside Launcher MAIN"));
        }
        let statics = crate::image::class_fields()?;
        let fields = statics.notification_listener()?;
        let Some(listener) = listener else { return Ok(()); };
        fields.edit(listener, true);
        // Duplicate add still evaluates the original branch and submits again.
        if let Some(instance) = fields.get_instance_if_connected() {
            return instance.on_notification_full_refresh();
        }
        // Explicit hold of the enclosing Activity through the queued refresh,
        // as Java's captured listener does; otherwise the Application root.
        let source = match listener.activity_source() {
            Some(activity) => activity.rooted_shared()?,
            None => statics.application_source_binding()?.rooted_shared()
                .ok_or_else(|| crate::boundary("NotificationListener refresh lost its Application"))?,
        };
        let pending = Arc::new(Refresh { listener: listener.clone(), source });
        let executors = statics.executors_static()?;
        let task_source = pending.source.clone();
        let worker = Runnable::new(move || {
            // Original nested MAIN_EXECUTOR.submit, not execute/post or a
            // direct worker callback. Each FutureTask keeps its same capture.
            let statics = crate::image::class_fields()?;
            let main = statics.executors_static()?.main.clone();
            let pending = pending.clone(); let source = pending.source.clone();
            let ui = Runnable::new(move || pending.listener.on_notification_full_refresh(Some(&[])));
            let ignored = main.submit(ui, &source)?; drop(ignored); Ok(())
        });
        let ignored = executors.model.submit(worker, &task_source)?; drop(ignored); Ok(())
    }
    /// Removes the registered listener on the Launcher main thread. Accepted tasks keep their captures.
    pub fn remove_notifications_changed_listener(listener: Option<&Arc<PopupDataProvider>>) -> Result<()> {
        if !Looper::is_current_main_thread() {
            return Err(crate::boundary("NotificationListener registration outside Launcher MAIN"));
        }
        let statics = crate::image::class_fields()?;
        let fields = statics.notification_listener()?;
        if let Some(listener) = listener { fields.edit(listener, false); }
        Ok(())
    }
}
// Explicit native field order: actual listener retires before its complete
// queued Activity/code root. Handler/FutureTask keep that source through the
// APP Runnable's foreign release RETURN, including failed submit/invoke.
struct Refresh { listener: Arc<PopupDataProvider>, source: native_application_abi::SharedReference }
