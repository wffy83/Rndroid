// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#pragma once

#include <gui/InputApplication.h>
#include <cstddef>
#include <cstdint>
#include <memory>

// The original weak Java class reference is a weak reference to that same Rust
// allocation. Promotion owns one strong class reference until updateInfo returns.
struct NativeInputApplicationSource {
    void* (*makeWeak)(const void* borrowedClass);
    const void* (*promote)(const void* weakClass);
    void (*releaseStrong)(const void* ownedClass);
    void (*releaseWeak)(void* ownedWeak);
    void (*read)(const void* borrowedClass, void* context,
                 void (*receive)(void*, const uint8_t*, size_t, bool, int64_t, void*));
};

extern "C" {
// slot is the original ptr field, accessed only under this owner's gHandleMutex.
// acquire returns one owned shared_ptr copy; it never changes the native object
// identity after the class's lazy slot has been published.
void* native_input_application_handle_acquire(void** slot, const void* borrowedClass,
                                             const NativeInputApplicationSource* source);
void native_input_application_handle_dispose(void** slot);
void native_input_application_handle_release(void* ownedHandle);
// The visitor receives an owned AIBinder reference plus borrowed name bytes.
// Like the original InputWindow JNI, updateInfo's bool does not gate the copy.
void native_input_application_handle_snapshot(
        const void* borrowedHandle, void* context,
        void (*receive)(void*, void*, const uint8_t*, size_t, int64_t));
}

// Internal C++ consumer projection: copy this same shared_ptr into Dispatcher.
// No Rust layout or class pointer is interpreted by the mature input owner.
inline const std::shared_ptr<android::InputApplicationHandle>& nativeInputApplicationHandle(
        const void* borrowedHandle) {
    return *static_cast<const std::shared_ptr<android::InputApplicationHandle>*>(borrowedHandle);
}

// Original getInputApplicationHandleObjLocalRef: promote this actual class, not mInfo.
// The visitor receives null for an expired/null class. Its borrowed non-null owner
// remains strongly retained through the visitor, including CF printing/release RETURN.
using NativeInputApplicationClassVisitor = void (*)(void*, const void*);
// A single native handle allocation implements this owner-local projection.
// Virtual dispatch keeps its actual code/weak class inside Framework; Input's
// C++ consumer neither copies that state nor needs a new private SDK export.
class NativeInputApplicationClassSource : public android::InputApplicationHandle {
public:
    virtual void withOriginalClass(void* context,
                                   NativeInputApplicationClassVisitor visitor) const = 0;
};
inline void nativeInputApplicationHandleWithOriginalClass(
        const std::shared_ptr<android::InputApplicationHandle>& handle, void* context,
        NativeInputApplicationClassVisitor visitor) {
    if (handle == nullptr) { visitor(context, nullptr); return; }
    // Original JNI likewise receives handles from this same native allocator.
    static_cast<const NativeInputApplicationClassSource*>(handle.get())
            ->withOriginalClass(context, visitor);
}
