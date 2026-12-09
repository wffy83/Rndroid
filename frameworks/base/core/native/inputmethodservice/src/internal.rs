// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InputMethodServiceInternal view and IME-side RemoteInputConnection fields.
//! These are instance-local original class objects, not another input authority.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use crate::native_context_theme_wrapper::ApplicationContextReference;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
use crate::native_abstract_input_method_service::cancellation_group::{CancellationFuture, CancellationGroup};
use crate::native_abstract_input_method_service::references::WeakInternalReference;
use crate::native_input_binding::remote_edit::Edit;
use crate::native_input_binding::remote_text::{Query, Reply};
use crate::native_input_method_interface::android_future::PendingFuture;

/// Actual Service Context selected by getContext, retaining the whole Service
/// while its virtual getters run. An Application/base Context is not substituted.
pub trait ServiceContext: Send + Sync {
    /// Original virtual getApplicationContext used by the wrapper constructor.
    fn application_context(&self) -> Result<Option<ApplicationContextReference>, CallbackFailure>;
    /// Original virtual getApplicationInfo.targetSdkVersion, from the actual Context.
    fn target_sdk_version(&self) -> Result<i32, CallbackFailure>;
}

/// Same mInputMethodServiceInternal object resident in AbstractInputMethodService.
pub trait InputMethodServiceInternal: Send + Sync {
    /// Original getContext, not a newly allocated service facade.
    fn context(&self) -> Result<Arc<dyn ServiceContext>, CallbackFailure>;
    /// InputMethodService's original destroyed field; default Abstract behavior
    /// belongs to its actual implementation, not the wrapper or Binder state.
    fn is_service_destroyed(&self) -> bool;
    /// Original Object.toString of the actual retained internal allocation.
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure>;
}

/// Original IME-side RemoteInputConnection, distinct from the client's
/// RemoteInputConnectionImpl. Binding/start retain the same remote Binder and
/// per-binding cancellation group; construction sends no editing operation.
pub struct RemoteInputConnection {
    service: WeakInternalReference,
    connection: binder::SpIBinder,
    session_id: i32,
    cancellation_group: Arc<CancellationGroup>,
}
impl RemoteInputConnection {
    pub(crate) fn new(service: WeakInternalReference,
        connection: Option<binder::SpIBinder>, cancellation_group: Arc<CancellationGroup>)
        -> Result<Arc<Self>, CallbackFailure> {
        // IRemoteInputConnectionInvoker.create uses Objects.requireNonNull.
        let connection = connection.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Arc::new(Self { service, connection, session_id: 0, cancellation_group }))
    }
    /// Original identity test compares the invoker's same Binder, not token values.
    pub fn is_same_connection(&self, connection: &binder::SpIBinder) -> bool {
        self.connection == *connection
    }
    /// Same original group signaled synchronously before unbindInput is queued.
    pub fn is_canceled(&self) -> bool { self.cancellation_group.is_canceled() }
    /// Original cloneWithSessionId keeps service/group/Binder and changes only header id.
    pub fn with_session_id(&self, session_id: i32) -> Arc<Self> {
        Arc::new(Self { service: self.service.clone(), connection: self.connection.clone(),
            session_id, cancellation_group: self.cancellation_group.clone() })
    }
    /// The original command session id, not an IMMS start sequence or PID.
    pub fn session_id(&self) -> i32 { self.session_id }
}
impl crate::native_input_binding::InputConnection for RemoteInputConnection {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn report_fullscreen_mode(&self, _enabled: bool) -> Result<bool, CallbackFailure> {
        // Fullscreen reports travel through the IME service's privileged operations.
        Ok(false)
    }
    fn close_connection(&self) -> Result<(), CallbackFailure> {
        // Closing the application's editor is owned by its own IMM, not the IME client.
        Ok(())
    }
    fn finish_composing_text(&self) -> Result<bool, CallbackFailure> {
        // RemoteInputConnection delegates directly to its original invoker. It
        // deliberately does not use the cancellation/isActive read paths.
        Edit::FinishComposing.send(&self.connection, self.session_id)
    }

    fn commit_text(&self, text: Option<&crate::native_spannable::TextRef>, cursor: i32)
        -> Result<bool, CallbackFailure> {
        Edit::ReplaceText { text: text.cloned(), cursor, composing: false }.send(&self.connection, self.session_id)
    }

    fn set_composing_text(&self, text: Option<&crate::native_spannable::TextRef>, cursor: i32)
        -> Result<bool, CallbackFailure> {
        Edit::ReplaceText { text: text.cloned(), cursor, composing: true }.send(&self.connection, self.session_id)
    }

    fn set_selection(&self, start: i32, end: i32) -> Result<bool, CallbackFailure> {
        Edit::SetSelection { start, end }.send(&self.connection, self.session_id)
    }

    fn set_composing_region(&self, start: i32, end: i32) -> Result<bool, CallbackFailure> {
        Edit::ComposingRegion { start, end }.send(&self.connection, self.session_id)
    }

    fn perform_editor_action(&self, action: i32) -> Result<bool, CallbackFailure> {
        Edit::EditorAction(action).send(&self.connection, self.session_id)
    }

    fn query_text(&self, query: Query) -> Result<Reply, CallbackFailure> {
        if self.is_canceled() { return Ok(query.unavailable()); }
        let future = Arc::new(PendingFuture::new());
        if !query.send(&self.connection, self.session_id, &future)? {
            return Ok(query.unavailable());
        }
        let pending: Arc<dyn CancellationFuture> = future.clone();
        let registered = self.cancellation_group.try_register_future_or_cancel_immediately(pending.clone())?;
        let completion = future.wait(Some(std::time::Duration::from_millis(2000)));
        if registered { self.cancellation_group.unregister_future(&pending); }
        match completion {
            Some(Ok(value)) => query.reply(value),
            Some(Err(error)) => {
                crate::native_log_output::warning(crate::native_log_output::MAIN, "RemoteInputConnection",
                    &format!("{} failed: {error}", query.name()));
                Ok(query.unavailable())
            }
            None => Ok(query.unavailable()),
        }
    }

    fn begin_batch_edit(&self) -> Result<bool, CallbackFailure> {
        Edit::Batch { begin: true }.send(&self.connection, self.session_id)
    }

    fn end_batch_edit(&self) -> Result<bool, CallbackFailure> {
        Edit::Batch { begin: false }.send(&self.connection, self.session_id)
    }

    fn send_key_event(&self, event: Option<Arc<crate::native_key_event::KeyEvent>>)
        -> Result<bool, CallbackFailure> {
        Edit::SendKeyEvent(event).send(&self.connection, self.session_id)
    }

    fn delete_surrounding_text(&self, before: i32, after: i32) -> Result<bool, CallbackFailure> {
        Edit::DeleteSurrounding { before, after, code_points: false }.send(&self.connection, self.session_id)
    }

    fn delete_surrounding_text_in_code_points(&self, before: i32, after: i32) -> Result<bool, CallbackFailure> {
        Edit::DeleteSurrounding { before, after, code_points: true }.send(&self.connection, self.session_id)
    }
}

impl CancellationFuture for PendingFuture {
    fn cancel(&self, _may_interrupt_if_running: bool) -> Result<bool, CallbackFailure> {
        Ok(self.cancel())
    }
}
