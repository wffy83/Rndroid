// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once
#include <stddef.h>
#include <stdint.h>
#include <stdbool.h>
typedef struct AIBinder AIBinder;
#ifdef __cplusplus
extern "C" {
#endif
// Returns one owned strong reference or null. No retry/wait-for-service loop.
AIBinder* native_framework_service_manager_get_service(const char* name);
// Original preloaded class initialization, without resolving the servicemanager Binder proxy.
void native_framework_service_manager_initialize(void);
typedef struct { const char* name; AIBinder* binder; } native_service_cache_entry;
// Borrowed bootstrap entries, one owner cache. Empty initialization is not a completed latch.
int32_t native_framework_service_manager_init_cache(const native_service_cache_entry*, size_t count);

// Borrowed for the synchronous callback only. Keep exception, transport and service-specific
// codes separate, without passing them through NDK's pruned status enums.
typedef struct {
    int32_t exception_code;
    int32_t transaction_error;
    int32_t service_specific_error;
    const uint8_t* message;
    size_t message_length;
} native_service_status;
typedef void (*native_service_declaration_result)(void* context,
        const native_service_status* status, bool declared);
typedef void (*native_service_lookup_result)(void* context,
        const native_service_status* status, AIBinder* service);
typedef void (*native_service_status_result)(void* context, const native_service_status* status);
// Borrows the Binder for this synchronous call. Same shared IServiceManager proxy;
// no cache insertion. Only RemoteException is caught by the Framework owner.
void native_framework_service_manager_add_service(const uint8_t* name, size_t length,
        AIBinder* service, bool allowIsolated, int32_t dumpPriority,
        native_service_status_result callback, void* context);
// One owned Binder reference is transferred on success, including null for genuine absence.
// Errors are borrowed during the callback. Unlike the old pointer-only entry, non-remote
// exceptions remain errors. Both entries use the SAME bootstrap cache, proxy and statistics.
void native_framework_service_manager_get_service_result(const uint8_t* name, size_t length,
        native_service_lookup_result callback, void* context);
// Original Framework isDeclared: RemoteException is logged and becomes false; all other
// failures reach the caller. No bootstrap-cache access, query timing or replacement manager.
void native_framework_service_manager_is_declared(const uint8_t* name, size_t length,
        native_service_declaration_result callback, void* context);
#ifdef __cplusplus
}
#endif
