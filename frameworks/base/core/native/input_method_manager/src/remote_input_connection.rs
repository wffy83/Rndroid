// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RemoteInputConnectionImpl's same fallback object and original Looper fields.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
use crate::native_input_method_manager::InputMethodManager;
use binder::{Interface, SpIBinder, WpIBinder};
use native_handler_runtime::{CallbackFailure, CallbackToken, Handler, MessageQueue};
use crate::native_input_binding::InputConnection;
use crate::native_input_binding::remote_edit::Edit;
use crate::native_view::{QueuedActionRoot, QueuedViewAction, ViewReference};
use std::sync::{Arc, Mutex, Weak, atomic::{AtomicBool, AtomicI32}};
mod receiver;

// Preserve original constructor state until its real editing consumers are paired.
#[allow(dead_code)]
struct Fields {
    input_connection: Option<Arc<dyn InputConnection>>,
    finished: bool,
}

#[allow(dead_code)]
pub(in crate::native_input_method_manager) struct RemoteInputConnection {
    fields: Mutex<Fields>,
    queue: Option<MessageQueue>,
    handler: Handler,
    pub(super) parent_input_method_manager: Weak<InputMethodManager>,
    served_view: Option<Weak<crate::native_view::View>>,
    current_session_id: AtomicI32,
    has_pending_invalidation: AtomicBool,
    is_cursor_anchor_info_monitoring: AtomicBool,
    has_pending_immediate_cursor_anchor_info_update: AtomicBool,
    binder: Mutex<Option<WpIBinder>>,
}

impl RemoteInputConnection {
    pub(super) fn is_associated_with(&self, view: &ViewReference) -> bool {
        self.served_view.as_ref().is_some_and(|served| served.ptr_eq(&Arc::downgrade(view.view())))
    }

    pub(in crate::native_input_method_manager) fn has_pending_invalidation(&self) -> bool {
        self.has_pending_invalidation.load(std::sync::atomic::Ordering::SeqCst)
    }
    pub(in crate::native_input_method_manager) fn deactivate(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if self.is_finished() { return Ok(()); }
        let manager = self.parent_input_method_manager.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.dispatch(Arc::new(ConnectionAction {
            connection: self.clone(), _manager: manager, operation: ConnectionOperation::Close,
        }))
    }

    pub(super) fn dispatch_report_fullscreen_mode(self: &Arc<Self>, enabled: bool) -> Result<(), CallbackFailure> {
        let manager = self.parent_input_method_manager.upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.dispatch(Arc::new(ConnectionAction {
            connection: self.clone(), _manager: manager, operation: ConnectionOperation::ReportFullscreen(enabled),
        }))
    }

    pub(in crate::native_input_method_manager) fn finish_composing_text_from_imm(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let session = self.current_session_id.load(std::sync::atomic::Ordering::SeqCst);
        let trace = native_trace_client::is_tag_enabled(1 << 2);
        let manager = self.parent_input_method_manager.upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.dispatch(Arc::new(ConnectionAction { connection: self.clone(), _manager: manager,
            operation: ConnectionOperation::FinishComposing { session: Some(session), trace, from_imm: true },
        }))
    }
    // IRemoteInputConnection's actual Binder already roots the same parent.
    // Retain that parent with the original Runnable, rather than promoting an
    // inward weak member again when the escaping endpoint is already live.
    fn dispatch_edit(self: &Arc<Self>, session: Option<i32>, edit: Edit,
        method: &'static str, manager: &Arc<InputMethodManager>) -> Result<(), CallbackFailure> {
        let trace = native_trace_client::is_tag_enabled(1 << 2);
        let operation = match edit {
            Edit::FinishComposing => ConnectionOperation::FinishComposing { session, trace, from_imm: false },
            _ => ConnectionOperation::Edit { session, edit, method, trace },
        };
        self.dispatch(Arc::new(ConnectionAction { connection: self.clone(), _manager: manager.clone(),
            operation,
        }))
    }

    fn dispatch_query(self: &Arc<Self>, session: Option<i32>, query: crate::native_input_binding::remote_text::Query,
        target: Option<crate::native_input_method_interface::android_future::ResultTarget>,
        manager: &Arc<InputMethodManager>,
    ) -> Result<(), CallbackFailure> {
        let trace = native_trace_client::is_tag_enabled(1 << 2);
        self.dispatch(Arc::new(ConnectionAction { connection: self.clone(), _manager: manager.clone(),
            operation: ConnectionOperation::Query { session, query, target, trace },
        }))
    }
    fn dispatch(self: &Arc<Self>, source: Arc<ConnectionAction>)
        -> Result<(), CallbackFailure> {
        if self.handler.is_current_thread() {
            return source.run();
        }
        let handler = unsafe { crate::native_handler_runtime_owner::handler_from_owned_native_handle(
            crate::native_handler_runtime_owner::handler_with_source_lease(
                self.handler.clone().into_owned_native_handle(),
                native_application_abi::SourceLease::Rust(source.clone()))) };
        match handler.typed(Arc::new(ConnectionDispatch)).send(source,
            crate::native_handler_runtime_owner::MessageOptions {
                callback_token: Some(crate::native_handler_runtime_owner::CallbackToken::new()),
                ..crate::native_handler_runtime_owner::MessageOptions::default()
            }) {
            Ok(()) | Err(crate::native_handler_runtime_owner::HandlerError::QueueClosed) => Ok(()),
            Err(crate::native_handler_runtime_owner::HandlerError::CallbackFailed(failure)) =>
                Err(unsafe { CallbackFailure::from_owned_handle(failure.into_owned_runtime_handle()) }),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    pub(in crate::native_input_method_manager) fn new(queue: Option<MessageQueue>, connection: Arc<dyn InputConnection>,
        manager: &Arc<InputMethodManager>, served_view: Option<Weak<crate::native_view::View>>)
        -> Result<Arc<Self>, CallbackFailure> {
        // Original new Handler(mLooper), not mParentIMM.mH or Handler.getMain.
        let handler = Handler::new_on_queue(queue.as_ref())?;
        Ok(Arc::new(Self { fields: Mutex::new(Fields {
            input_connection: Some(connection), finished: false }),
            queue, handler, parent_input_method_manager: Arc::downgrade(manager), served_view,
            current_session_id: AtomicI32::new(0),
            has_pending_invalidation: AtomicBool::new(false),
            is_cursor_anchor_info_monitoring: AtomicBool::new(false),
            has_pending_immediate_cursor_anchor_info_update: AtomicBool::new(false),
            binder: Mutex::new(None) }))
    }

    pub(in crate::native_input_method_manager) fn binder_for_owner(self: &Arc<Self>, manager: &Arc<InputMethodManager>)
        -> Result<SpIBinder, CallbackFailure> {
        let owner = self.parent_input_method_manager.upgrade().expect("live original parent IMM");
        assert!(Arc::ptr_eq(&owner, manager), "same original fallback parent IMM");
        let mut field = self.binder.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(binder) = field.as_ref().and_then(WpIBinder::promote) { return Ok(binder); }
        // A weak member never becomes the escaping object's only parent root.
        // This original Binder retains BOTH same connection and same parent
        // until its final remote/local reference and queued dispatch releases.
        let mut binder = receiver::new_binder(Arc::clone(self), Arc::clone(manager)).as_binder();
        *field = Some(binder.downgrade());
        Ok(binder)
    }

    #[allow(dead_code)]
    pub(in crate::native_input_method_manager) fn input_connection(&self) -> Option<Arc<dyn InputConnection>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .input_connection.clone()
    }

    #[allow(dead_code)]
    pub(in crate::native_input_method_manager) fn is_finished(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).finished
    }

}

enum ConnectionOperation {
    FinishComposing { session: Option<i32>, trace: bool, from_imm: bool },
    Edit { session: Option<i32>, edit: Edit, method: &'static str, trace: bool },
    Query {
        session: Option<i32>, query: crate::native_input_binding::remote_text::Query,
        target: Option<crate::native_input_method_interface::android_future::ResultTarget>, trace: bool,
    },
    ReportFullscreen(bool),
    Close,
}

struct ConnectionAction {
    // Callback receiver retires before the actual enclosing parent source.
    connection: Arc<RemoteInputConnection>,
    _manager: Arc<InputMethodManager>,
    operation: ConnectionOperation,
}

struct InputTrace(bool);
impl Drop for InputTrace {
    fn drop(&mut self) {
        if self.0 { native_trace_client::trace_end(1 << 2); }
    }
}

impl ConnectionAction {
    fn run(&self) -> Result<(), CallbackFailure> {
        match &self.operation {
            ConnectionOperation::Close => self.close_connection(),
            ConnectionOperation::ReportFullscreen(enabled) => {
                if let Some(connection) = self.connection.input_connection() {
                    if self.connection.is_active()? {
                        connection.report_fullscreen_mode(*enabled)?;
                    }
                }
                Ok(())
            }
            ConnectionOperation::FinishComposing { session, trace, from_imm } =>
                self.finish_composing(*session, *trace, *from_imm),
            ConnectionOperation::Edit { session, edit, method, trace } =>
                self.apply_edit(*session, edit, method, *trace),
            ConnectionOperation::Query { session, query, target, trace } =>
                self.apply_query(*session, *query, target.as_ref(), *trace),
        }
    }

    fn apply_query(&self, session: Option<i32>, query: crate::native_input_binding::remote_text::Query,
        target: Option<&crate::native_input_method_interface::android_future::ResultTarget>, trace: bool,
    ) -> Result<(), CallbackFailure> {
        let method = query.name();
        if trace { native_trace_client::trace_begin(1 << 2, Some(&format!("InputConnection#{method}"))); }
        let _finally = InputTrace(trace);
        let value = (|| {
            let session = session.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if session != self.connection.current_session_id.load(std::sync::atomic::Ordering::SeqCst) {
                return Ok(query.unavailable());
            }
            if let Some(connection) = self.connection.input_connection() {
                if self.connection.is_active()? {
                    if let Some(length) = query.invalid_length() {
                        crate::native_log_output::info(crate::native_log_output::MAIN, "RemoteInputConnectionImpl",
                            &format!("Returning null to {method} due to an invalid length={length}"));
                        return Ok(query.unavailable());
                    }
                    return connection.query_text(query);
                }
            }
            crate::native_log_output::warning_record(crate::native_log_output::MAIN, "RemoteInputConnectionImpl",
                &format!("{method} on inactive InputConnection"));
            Ok(query.unavailable())
        })();
        let target = target.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match value {
            Ok(value) => target.complete(Ok(value.into_future())),
            Err(failure) => {
                target.complete(Err(failure.clone()))?;
                Err(failure)
            }
        }
    }

    fn apply_edit(&self, session: Option<i32>, edit: &Edit, method: &str, trace: bool)
        -> Result<(), CallbackFailure> {
        if trace { native_trace_client::trace_begin(1 << 2, Some(&format!("InputConnection#{method}"))); }
        let _finally = InputTrace(trace);
        let session = session.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if session != self.connection.current_session_id.load(std::sync::atomic::Ordering::SeqCst) {
            return Ok(());
        }
        let connection = self.connection.input_connection();
        if let Some(connection) = connection {
            if self.connection.is_active()? {
                match edit {
                    Edit::ReplaceText { text, cursor, composing: false } =>
                        connection.commit_text(text.as_ref(), *cursor)?,
                    Edit::ReplaceText { text, cursor, composing: true } =>
                        connection.set_composing_text(text.as_ref(), *cursor)?,
                    Edit::SetSelection { start, end } => connection.set_selection(*start, *end)?,
                    Edit::ComposingRegion { start, end } => connection.set_composing_region(*start, *end)?,
                    Edit::EditorAction(action) => connection.perform_editor_action(*action)?,
                    Edit::Batch { begin: true } => connection.begin_batch_edit()?,
                    Edit::Batch { begin: false } => connection.end_batch_edit()?,
                    Edit::SendKeyEvent(event) => connection.send_key_event(event.clone())?,
                    Edit::DeleteSurrounding { before, after, code_points: false } =>
                        connection.delete_surrounding_text(*before, *after)?,
                    Edit::DeleteSurrounding { before, after, code_points: true } =>
                        connection.delete_surrounding_text_in_code_points(*before, *after)?,
                    Edit::FinishComposing => unreachable!("finishComposingText has its own activity rules"),
                };
                return Ok(());
            }
        }
        crate::native_log_output::warning_record(crate::native_log_output::MAIN, "RemoteInputConnectionImpl",
            &format!("{method} on inactive InputConnection"));
        Ok(())
    }

    fn finish_composing(&self, session: Option<i32>, trace: bool, from_imm: bool)
        -> Result<(), CallbackFailure> {
        if trace { native_trace_client::trace_begin(1 << 2, Some(if from_imm {
            "InputConnection#finishComposingTextFromImm"
        } else { "InputConnection#finishComposingText" })); }
        let _finally = InputTrace(trace);
        if self.connection.is_finished() { return Ok(()); }
        // A null Parcelable header fails only at its original dereference,
        // after the finished short circuit, not during native unmarshalling.
        let session = session.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if session != self.connection.current_session_id.load(std::sync::atomic::Ordering::SeqCst) {
            return Ok(());
        }
        let Some(connection) = self.connection.input_connection() else {
            crate::native_log_output::warning_record(crate::native_log_output::MAIN, "RemoteInputConnectionImpl",
                if from_imm { "finishComposingTextFromImm on inactive InputConnection" }
                else { "finishComposingText on inactive InputConnection" });
            return Ok(());
        };
        // Both original cleanup methods deliberately omit isActive, allowing
        // the old IME's finish after the parent has switched clients.
        connection.finish_composing_text().map(|_| ())
    }

    fn close_connection(&self) -> Result<(), CallbackFailure> {
        if self.connection.is_finished() { return Ok(()); }
        let result = {
            native_trace_client::trace_begin(1 << 2, Some("InputConnection#closeConnection"));
            let _trace = InputTrace(true);
            let connection = self.connection.input_connection();
            let result = connection.as_ref().map(|connection| connection.close_connection()).transpose();
            let retired = {
                let mut fields = self.connection.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.finished = true;
                fields.input_connection.take()
            };
            drop(retired);
            result?
        };
        if result.is_none() { return Ok(()); }
        let Some(view) = self.connection.served_view.as_ref().and_then(Weak::upgrade) else { return Ok(()); };
        let view = view.reference()?;
        if let Some(handler) = view.view().handler()? {
            if handler.is_current_thread() {
                view.input_connection_closed()?;
            } else {
                let action = Arc::new_cyclic(|same| ViewConnectionClosed {
                    same: same.clone(), view: view.clone(), token: CallbackToken::new(),
                });
                unsafe { view.post_queued_action(action, 0)?; }
            }
        }
        if let Some(root) = view.view().get_view_root_impl()? {
            unsafe { root.input_connection_closed(&view.as_reference())?; }
        }
        Ok(())
    }
}
struct ConnectionDispatch;
impl crate::native_handler_runtime_owner::TypedEventDispatcher<Arc<ConnectionAction>> for ConnectionDispatch {
    fn dispatch(&self, _: Arc<ConnectionAction>) { unreachable!("original fallible Runnable dispatch") }
    fn try_dispatch(&self, source: Arc<ConnectionAction>)
        -> Result<(), crate::native_handler_runtime_owner::CallbackFailure> {
        source.run().map_err(|failure| unsafe {
            crate::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(
                failure.into_owned_handle())
        })
    }
}

struct ViewConnectionClosed {
    same: Weak<ViewConnectionClosed>,
    view: ViewReference,
    token: CallbackToken,
}
impl QueuedViewAction for ViewConnectionClosed {
    fn callback_token(&self) -> CallbackToken { self.token }
    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>, CallbackFailure> {
        let action = self.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Some(QueuedActionRoot::new(action, None)))
    }
    unsafe fn run(&self) -> Result<(), CallbackFailure> { self.view.input_connection_closed() }
}
