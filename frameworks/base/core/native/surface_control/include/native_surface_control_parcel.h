// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#pragma once
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
// ABI-INTEROP: nativeGetHandle
// Borrows the same retained libgui control. The return value is comparison-only
// Android mNativeHandle identity; it is never dereferenced or independently owned.
uintptr_t native_surface_control_get_layer_handle(void* surface);
// ABI-INTEROP: nativeCopyFromSurfaceControl
// Borrow a native lease synchronously, producing a distinct libgui control over
// the same layer. Null source yields null; nonnull result transfers one strong
// reference paired with native_surface_control_release_created's existing tag.
void* native_surface_control_copy_from_surface_control(void* surface);
// API: M:android.view.SurfaceControl#readFromParcel(android.os.Parcel)
// Borrows an actual AParcel synchronously. A nonnull result transfers exactly one
// mature libgui SurfaceControl strong reference, paired with the existing
// native_surface_control_release_created tag. libgui read status is ignored as
// in Android 14 JNI; a null result is the actual invalid native object.
void* native_surface_control_read_from_parcel(void* borrowed_parcel);
// API: M:android.view.SurfaceControl#writeToParcel(android.os.Parcel,int)
// Borrows the retained mature control (nullable) and actual AParcel. Does not
// retain either argument or dispose the Framework object; the original caller
// owns the normal-only RETURN_VALUE release after this synchronous call.
void native_surface_control_write_to_parcel(void* surface, void* borrowed_parcel);
#ifdef __cplusplus
}
#endif
