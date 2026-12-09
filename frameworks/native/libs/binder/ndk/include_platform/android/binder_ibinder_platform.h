/*
 * Copyright (C) 2020 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */
// Modified for the Native Android port.

#pragma once

#include <android/binder_ibinder.h>

__BEGIN_DECLS

// platform values for binder_flags_t
enum {
    /**
     * The transaction and reply will be cleared by the kernel in read-only
     * binder buffers storing transactions.
     *
     * Introduced in API level 31.
     */
    FLAG_CLEAR_BUF = 0x20,
};

/**
 * Makes calls to AIBinder_getCallingSid work if the kernel supports it. This
 * must be called on a local binder server before it is sent out to any othe
 * process. If this is a remote binder, it will abort. If the kernel doesn't
 * support this feature, you'll always get null from AIBinder_getCallingSid.
 *
 * \param binder local server binder to request security contexts on
 */
__attribute__((weak)) void AIBinder_setRequestingSid(AIBinder* binder, bool requestingSid)
        __INTRODUCED_IN(31);

/**
 * Returns the selinux context of the callee.
 *
 * In order for this to work, the following conditions must be met:
 * - The kernel must be new enough to support this feature.
 * - The server must have called AIBinder_setRequestingSid.
 * - The callee must be a remote process.
 *
 * \return security context or null if unavailable. The lifetime of this context
 * is the lifetime of the transaction.
 */
__attribute__((weak, warn_unused_result)) const char* AIBinder_getCallingSid() __INTRODUCED_IN(31);

/**
 * Sets a minimum scheduler policy for all transactions coming into this
 * AIBinder.
 *
 * This must be called before the object is sent to another process.
 * Aborts on invalid values. Not thread safe.
 *
 * \param binder local server binder to set the policy for
 * \param policy scheduler policy as defined in linux UAPI
 * \param priority priority. [-20..19] for SCHED_NORMAL, [1..99] for RT
 */
void AIBinder_setMinSchedulerPolicy(AIBinder* binder, int policy, int priority) __INTRODUCED_IN(33);

/**
 * Allow the binder to inherit realtime scheduling policies from its caller.
 *
 * This must be called before the object is sent to another process. Not thread
 * safe.
 *
 * \param binder local server binder to set the policy for
 * \param inheritRt whether to inherit realtime scheduling policies (default is
 *     false).
 */
void AIBinder_setInheritRt(AIBinder* binder, bool inheritRt) __INTRODUCED_IN(33);

/**
 * Platform-only transaction scope entered around one local NDK Binder class's interface-token
 * validation. This is intentionally opt-in per class: a class which never installs these hooks
 * keeps libbinder_ndk's normal header validation and transaction behavior.
 *
 * `onBeforeInterfaceHeader` is called before the class interface token is checked. It may return
 * null to leave that transaction entirely on the normal NDK path. A non-null value is returned to
 * the failure or completion callback for the same transaction and is owned by that hook set.
 * `entry_status` is initialized to STATUS_OK by the caller. A non-OK output skips interface-token
 * validation and the class body; a non-null context then reaches onTransactionComplete once,
 * with that same status, before the status is returned. The output is borrowed only for this call.
 */
typedef void* (*AIBinder_Class_onBeforeInterfaceHeader)(transaction_code_t code,
                                                        const AParcel* in,
                                                        AParcel* out,
                                                        binder_flags_t flags,
                                                        binder_status_t* entry_status,
                                                        void* context);

/**
 * Called only when the class interface-token check fails after a non-null before-header result.
 * The callback consumes the transaction context and returns the Binder status to use instead of
 * the default `STATUS_BAD_TYPE` result.
 */
typedef binder_status_t (*AIBinder_Class_onInterfaceHeaderFailure)(void* transaction,
                                                                   transaction_code_t code,
                                                                   const AParcel* in,
                                                                   AParcel* out,
                                                                   binder_flags_t flags,
                                                                   void* context);

/**
 * Called after the normal class transaction callback returns, or after a failed before-header
 * entry, when the before-header hook returned a non-null context. It receives that callback's unpruned status and may release a context which
 * was not consumed by the class callback.
 */
typedef void (*AIBinder_Class_onTransactionComplete)(void* transaction,
                                                      transaction_code_t code,
                                                      const AParcel* in,
                                                      AParcel* out,
                                                      binder_flags_t flags,
                                                      binder_status_t status,
                                                      void* context);

/** Platform-only optional hooks surrounding a local class's token validation. */
typedef struct AIBinder_Class_TransactionHooks {
    AIBinder_Class_onBeforeInterfaceHeader onBeforeInterfaceHeader;
    AIBinder_Class_onInterfaceHeaderFailure onInterfaceHeaderFailure;
    AIBinder_Class_onTransactionComplete onTransactionComplete;
    void* context;
} AIBinder_Class_TransactionHooks;

/**
 * Installs one complete optional token-validation hook set before any instance of `clazz` exists.
 * This is a platform-private class configuration API, not part of the stable NDK surface.
 */
void AIBinder_Class_setTransactionHooks(AIBinder_Class* clazz,
                                        const AIBinder_Class_TransactionHooks* hooks);

__END_DECLS
