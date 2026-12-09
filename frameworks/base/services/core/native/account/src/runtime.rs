// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AccountManagerService's dedicated I/O-capable foreground ServiceThread and MessageHandler.

use crate::native_account_state::model::{Account, AccountError, AppPermissionChangeListener};
use native_framework::native_handler_runtime::{
    Handler, HandlerError, MessageOptions, ObjectToken, TypedEventDispatcher, TypedHandler,
    THREAD_PRIORITY_FOREGROUND,
};
use crate::native_service_thread::ServiceThread;
use std::sync::{Arc, Weak};

const MESSAGE_TIMED_OUT: i32 = 3;
const MESSAGE_COPY_SHARED_ACCOUNT: i32 = 4;
const MESSAGE_DEBUG_RECORD: i32 = 5;
const MESSAGE_PURGE_PACKAGE: i32 = 6;
const MESSAGE_RESTORE_TIMEOUT: i32 = 7;
const MESSAGE_PACKAGE_ADDED: i32 = 9;
// API-34 posts `syncSharedAccounts` as a Runnable rather than assigning it a public message id.
// The typed Native handler still needs a distinct internal discriminator for the same work.
const MESSAGE_SYNC_SHARED_ACCOUNTS: i32 = 10;
// API-34 posts each AccountManagerInternal permission listener as a Runnable.
const MESSAGE_APP_PERMISSION_CHANGED: i32 = 12;

#[derive(Clone)]
enum AccountEvent {
    SessionTimedOut {
        session_id: u64,
    },
    CopySharedAccount {
        account: Account,
        parent_user_id: u32,
        user_id: u32,
    },
    DebugRecord {
        user_id: u32,
        account_id: i64,
        action: String,
        table_name: String,
        caller_uid: u32,
    },
    PurgePackage {
        user_id: u32,
        package_name: String,
        uid: u32,
    },
    PackageAdded {
        user_id: u32,
        package_name: String,
        uid: u32,
    },
    RestoreTimeout {
        user_id: u32,
        generation: u64,
    },
    SyncSharedAccounts {
        user_id: u32,
    },
    AppPermissionChanged {
        listener: Arc<dyn AppPermissionChangeListener>,
        account: Account,
        uid: u32,
    },
}

pub trait AccountHandlerSink: Send + Sync {
    fn session_timed_out(&self, session_id: u64);
    fn copy_shared_account(self: Arc<Self>, account: Account, parent_user_id: u32, user_id: u32);
    fn write_debug_record(
        &self,
        user_id: u32,
        account_id: i64,
        action: String,
        table_name: String,
        caller_uid: u32,
    );
    fn purge_package(&self, user_id: u32, package_name: String, uid: u32);
    fn package_added(&self, user_id: u32, package_name: String, uid: u32) -> Result<(), AccountError>;
    fn restore_timed_out(&self, user_id: u32, generation: u64);
    fn sync_shared_accounts(self: Arc<Self>, user_id: u32) -> Result<(), AccountError>;
}

struct Dispatcher {
    sink: Weak<dyn AccountHandlerSink>,
}

impl TypedEventDispatcher<AccountEvent> for Dispatcher {
    fn dispatch(&self, _: AccountEvent) {
        unreachable!("Account Handler dispatch uses try_dispatch")
    }

    fn try_dispatch(&self, event: AccountEvent)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // The original permission callback is a posted Runnable retaining the listener and
        // Account itself. It is not conditional on the service sink's weak reference, and an
        // unchecked listener failure escapes through this same Account Handler's Looper.
        let event = match event {
            AccountEvent::AppPermissionChanged { listener, account, uid } =>
                return listener.on_app_permission_changed(&account, uid),
            event => event,
        };
        let Some(sink) = self.sink.upgrade() else {
            return Ok(());
        };
        match event {
            AccountEvent::SessionTimedOut { session_id } => sink.session_timed_out(session_id),
            AccountEvent::CopySharedAccount {
                account,
                parent_user_id,
                user_id,
            } => sink.copy_shared_account(account, parent_user_id, user_id),
            AccountEvent::DebugRecord {
                user_id,
                account_id,
                action,
                table_name,
                caller_uid,
            } => sink.write_debug_record(user_id, account_id, action, table_name, caller_uid),
            AccountEvent::PurgePackage {
                user_id,
                package_name,
                uid,
            } => sink.purge_package(user_id, package_name, uid),
            AccountEvent::PackageAdded {
                user_id,
                package_name,
                uid,
            } => return sink.package_added(user_id, package_name, uid)
                .map_err(AccountError::into_callback_failure),
            AccountEvent::RestoreTimeout {
                user_id,
                generation,
            } => sink.restore_timed_out(user_id, generation),
            AccountEvent::SyncSharedAccounts { user_id } => return sink.sync_shared_accounts(user_id)
                .map_err(AccountError::into_callback_failure),
            AccountEvent::AppPermissionChanged { .. } => unreachable!("handled as Runnable above"),
        }
        Ok(())
    }
}

#[derive(Clone)]
pub struct AccountHandlerHandle {
    handler: TypedHandler<AccountEvent>,
    owner_token: ObjectToken,
}

impl AccountHandlerHandle {
    /// Returns the same AccountManagerService Handler identity for AOSP components such as its
    /// PackageMonitor receiver dispatcher. The caller may post owner callbacks but does not own
    /// or terminate the underlying ServiceThread.
    pub fn handler(&self) -> Handler {
        self.handler.handler().clone()
    }

    /// API-34 retains this message path but does not arm it from Session construction.
    pub fn schedule_session_timeout(
        &self,
        session_id: u64,
        delay_millis: u64,
    ) -> Result<(), AccountError> {
        self.handler
            .send_delayed(
                AccountEvent::SessionTimedOut { session_id },
                delay_millis,
                MessageOptions {
                    what: MESSAGE_TIMED_OUT,
                    object_token: Some(self.owner_token),
                    object_equality_key: Some(session_id),
                    ..MessageOptions::default()
                },
            )
            .map_err(queue_error)
    }

    pub fn cancel_session_timeout(&self, session_id: u64) {
        let _ = self
            .handler
            .handler()
            .remove_equal_messages(MESSAGE_TIMED_OUT, Some(session_id));
    }

    pub fn post_copy_shared_account(
        &self,
        account: Account,
        parent_user_id: u32,
        user_id: u32,
    ) -> Result<(), AccountError> {
        self.send(
            MESSAGE_COPY_SHARED_ACCOUNT,
            AccountEvent::CopySharedAccount {
                account,
                parent_user_id,
                user_id,
            },
        )
    }

    pub fn post_debug_record(
        &self,
        user_id: u32,
        account_id: i64,
        action: impl Into<String>,
        table_name: impl Into<String>,
        caller_uid: u32,
    ) -> Result<(), AccountError> {
        self.send(
            MESSAGE_DEBUG_RECORD,
            AccountEvent::DebugRecord {
                user_id,
                account_id,
                action: action.into(),
                table_name: table_name.into(),
                caller_uid,
            },
        )
    }

    pub fn post_purge_package(
        &self,
        user_id: u32,
        package_name: impl Into<String>,
        uid: u32,
    ) -> Result<(), AccountError> {
        self.send(
            MESSAGE_PURGE_PACKAGE,
            AccountEvent::PurgePackage {
                user_id,
                package_name: package_name.into(),
                uid,
            },
        )
    }

    pub fn post_package_added(
        &self,
        user_id: u32,
        package_name: impl Into<String>,
        uid: u32,
    ) -> Result<(), AccountError> {
        self.send(
            MESSAGE_PACKAGE_ADDED,
            AccountEvent::PackageAdded {
                user_id,
                package_name: package_name.into(),
                uid,
            },
        )
    }

    pub fn schedule_restore_timeout(
        &self,
        user_id: u32,
        generation: u64,
        delay_millis: u64,
    ) -> Result<(), AccountError> {
        self.handler
            .send_delayed(
                AccountEvent::RestoreTimeout {
                    user_id,
                    generation,
                },
                delay_millis,
                MessageOptions {
                    what: MESSAGE_RESTORE_TIMEOUT,
                    object_token: Some(self.owner_token),
                    object_equality_key: Some(generation),
                    ..MessageOptions::default()
                },
            )
            .map_err(queue_error)
    }

    pub fn cancel_restore_timeout(&self, generation: u64) {
        let _ = self
            .handler
            .handler()
            .remove_equal_messages(MESSAGE_RESTORE_TIMEOUT, Some(generation));
    }

    pub fn post_sync_shared_accounts(&self, user_id: u32) -> Result<(), AccountError> {
        self.send(
            MESSAGE_SYNC_SHARED_ACCOUNTS,
            AccountEvent::SyncSharedAccounts { user_id },
        )
    }

    pub fn post_app_permission_changed(
        &self,
        listener: Arc<dyn AppPermissionChangeListener>,
        account: Account,
        uid: u32,
    ) -> Result<(), AccountError> {
        self.send(
            MESSAGE_APP_PERMISSION_CHANGED,
            AccountEvent::AppPermissionChanged {
                listener,
                account,
                uid,
            },
        )
    }

    fn send(&self, what: i32, event: AccountEvent) -> Result<(), AccountError> {
        match self.handler.send(
                event,
                MessageOptions {
                    what,
                    object_token: Some(self.owner_token),
                    ..MessageOptions::default()
                },
            ) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(queue_error(error)),
        }
    }
}

pub struct AccountHandlerQueue {
    thread: Option<ServiceThread>,
    handle: AccountHandlerHandle,
}

impl AccountHandlerQueue {
    pub fn start(sink: Arc<dyn AccountHandlerSink>) -> Result<Self, AccountError> {
        let thread =
            ServiceThread::start("AccountManagerService", THREAD_PRIORITY_FOREGROUND, true)
                .map_err(|error| AccountError::Queue(error.to_string()))?;
        let handler = thread.create_handler(false);
        let dispatcher: Arc<dyn TypedEventDispatcher<AccountEvent>> = Arc::new(Dispatcher {
            sink: Arc::downgrade(&sink),
        });
        Ok(Self {
            thread: Some(thread),
            handle: AccountHandlerHandle {
                handler: handler.typed(dispatcher),
                owner_token: ObjectToken::new(),
            },
        })
    }

    pub fn handle(&self) -> AccountHandlerHandle {
        self.handle.clone()
    }

    pub fn handler(&self) -> Handler {
        self.handle.handler()
    }

    pub fn thread_id(&self) -> i32 {
        self.thread
            .as_ref()
            .map(ServiceThread::thread_id)
            .unwrap_or(-1)
    }

    pub fn shutdown(&mut self) {
        let _ = self
            .handle
            .handler
            .handler()
            .remove_callbacks_and_messages(Some(self.handle.owner_token));
        if let Some(thread) = self.thread.take() {
            let _ = thread.quit(false);
            let _ = thread.join();
        }
    }
}

impl Drop for AccountHandlerQueue {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn queue_error(error: HandlerError) -> AccountError {
    AccountError::Queue(error.to_string())
}
