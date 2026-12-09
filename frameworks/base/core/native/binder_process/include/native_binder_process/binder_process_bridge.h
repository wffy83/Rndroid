// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once

#include <cstdint>

// Original BinderInternal.nGetBinderProxyPerUidCounts snapshot from the platform owner.
// Callback borrows context, runs only after BpBinder releases its tracking lock, and must
// not unwind. Host without platform libbinder returns -ENOSYS, never an invented empty map.
extern "C" int32_t native_binder_internal_proxy_counts(
        void* context, void (*append)(void*, int32_t, int32_t));
// Original BinderInternal JNI operations; callback is resident Framework code, runs on the
// original attached Binder thread, and never unwinds into the mature BpBinder owner.
extern "C" int32_t native_binder_internal_proxy_limit_callback(void (*callback)(int32_t));
extern "C" int32_t native_binder_internal_proxy_watermarks(int32_t high, int32_t low);
extern "C" int32_t native_binder_internal_proxy_count_enabled(bool enabled);

// Narrow access to the existing platform libbinder process owner.
extern "C" int32_t native_binder_process_configure_system_server(uint32_t max_threads);
extern "C" int32_t native_binder_process_configure_application();
extern "C" int32_t native_binder_process_begin_transaction_callback_registration();
extern "C" int32_t native_binder_process_complete_transaction_callback_registration();
extern "C" void native_binder_process_fail_transaction_callback_registration();
extern "C" int32_t native_binder_process_start_thread_pool();
extern "C" int32_t native_binder_process_stop_process();
extern "C" int32_t native_binder_process_ensure_system_server_ready();
extern "C" int32_t native_binder_process_ensure_application_ready();
extern "C" int32_t native_binder_process_ensure_started();
extern "C" bool native_binder_process_background_scheduling_disabled();
extern "C" bool native_binder_process_thread_pool_started();
extern "C" uint32_t native_binder_process_max_total_thread_count();

// Narrow IPCThreadState operations shared by Handler/AsyncTask and Binder service owners.
extern "C" int64_t native_binder_process_clear_calling_identity();
extern "C" void native_binder_process_restore_calling_identity(int64_t token);
extern "C" void native_binder_process_flush_pending_commands();
extern "C" void native_binder_process_block_until_thread_available();
extern "C" uintptr_t native_binder_process_serving_stack_pointer();
extern "C" uint32_t native_binder_process_get_calling_uid();
extern "C" int32_t native_binder_process_get_calling_pid();
// Original Binder JNI/CallerUtils nearer-protocol predicate, without changing identity.
extern "C" bool native_binder_process_is_directly_handling_transaction();
extern "C" int64_t native_binder_process_set_calling_work_source_uid(int32_t uid);
extern "C" void native_binder_process_restore_calling_work_source(int64_t token);
