// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
// SurfaceControl's physical-display query boundary. Keep the original ui/gui snapshots intact;
// this layer does not construct logical displays, select modes, cache state, or clear identity.
#define LOG_TAG "SurfaceControl"
#include <android/binder_libbinder.h>
#include <android-base/chrono_utils.h>
#include <binder/Parcel.h>
#include <log/log.h>
#include <gui/SurfaceComposerClient.h>
#include <gui/SurfaceControl.h>
#include <gui/LayerMetadata.h>
#include <gui/LayerState.h>
#include <ui/DynamicDisplayInfo.h>
#include <ui/StaticDisplayInfo.h>
#include <ui/Rect.h>
#include <utils/String8.h>
#include <utils/Errors.h>
#include <memory>
#include <utility>
#include <gui/BLASTBufferQueue.h>
#include <gui/Surface.h>
#include <android/native_window.h>
#include <android/graphics/canvas.h>
#include <system/window.h>
#include <private/android/AHardwareBufferHelpers.h>
#include <gui/view/Surface.h>
#include "include/native_blast_buffer_queue.h"
#include "include/native_input_window_info.h"
#include "include/native_surface_control_parcel.h"
#include "include/native_surface_control_transaction.h"
#include <gui/WindowInfo.h>
#include <utils/Timers.h>
#include <android/os/IInputConstants.h>
#include <atomic>

using android::SurfaceComposerClient;
using android::ui::DynamicDisplayInfo;
using android::ui::StaticDisplayInfo;

/* Original Surface software JNI operations, borrowing the same mature Surface/Canvas. */
// ABI-INTEROP: nativeLockCanvas
extern "C" void* native_surface_lock_canvas(void* window, void* peer, int32_t* dirty, int32_t* failure) {
    android::sp<android::Surface> surface(static_cast<android::Surface*>(static_cast<ANativeWindow*>(window)));
    if (!android::Surface::isValid(surface)) { *failure = android::BAD_VALUE; return nullptr; }
    if (!ACanvas_isSupportedPixelFormat(ANativeWindow_getFormat(surface.get())))
        native_window_set_buffers_format(surface.get(), android::PIXEL_FORMAT_RGBA_8888);
    android::Rect damage(android::Rect::EMPTY_RECT);
    android::Rect* ptr = nullptr;
    if (dirty) { damage = android::Rect(dirty[0], dirty[1], dirty[2], dirty[3]); ptr = &damage; }
    ANativeWindow_Buffer buffer;
    const auto result = surface->lock(&buffer, ptr);
    if (result < 0) { *failure = result; return nullptr; }
    auto* canvas = reinterpret_cast<ACanvas*>(peer);
    ACanvas_setBuffer(canvas, &buffer, static_cast<int32_t>(surface->getBuffersDataSpace()));
    if (ptr) {
        const ARect clip{damage.left, damage.top, damage.right, damage.bottom};
        ACanvas_clipRect(canvas, &clip);
        dirty[0] = damage.left; dirty[1] = damage.top; dirty[2] = damage.right; dirty[3] = damage.bottom;
    }
    ANativeWindow* locked = surface.get();
    ANativeWindow_acquire(locked);
    *failure = 0;
    return locked;
}
// ABI-INTEROP: nativeUnlockCanvasAndPost
extern "C" int32_t native_surface_unlock_canvas_and_post(void* window, void* peer) {
    android::sp<android::Surface> surface(static_cast<android::Surface*>(static_cast<ANativeWindow*>(window)));
    if (!android::Surface::isValid(surface)) return 0;
    ACanvas_setBuffer(reinterpret_cast<ACanvas*>(peer), nullptr, ADATASPACE_UNKNOWN);
    return surface->unlockAndPost();
}


// ABI-INTEROP: nativeGetDefaultApplyToken
extern "C" AIBinder* native_surface_control_transaction_default_apply_token() {
    return AIBinder_fromPlatformBinder(SurfaceComposerClient::Transaction::getDefaultApplyToken());
}

// ABI-INTEROP: nativeSetDefaultApplyToken
extern "C" void native_surface_control_transaction_set_default_apply_token(AIBinder* binder) {
    auto token = AIBinder_toPlatformBinder(binder);
    if (token == nullptr) {
        ALOGE("Null apply token provided.");
        return;
    }
    SurfaceComposerClient::Transaction::setDefaultApplyToken(token);
}

// Original android_view_SurfaceControl.cpp JNI entry; reuse its same mature libgui call.
// ABI-INTEROP: nativeGetGPUContextPriority
extern "C" int32_t native_surface_control_get_gpu_context_priority() {
    // Original same ComposerServiceAIDL IPC, including mature failure/log/default.
    return SurfaceComposerClient::getGpuContextPriority();
}

namespace {
class SurfaceCommittedLease final {
public:
    explicit SurfaceCommittedLease(NativeSurfaceCommittedReference callback)
            : mCallback(callback), mContext(callback.context) {}
    ~SurfaceCommittedLease() {
        if (void* context = mContext.exchange(nullptr)) {
            // Original wrapper getenv/DeleteGlobalRef; no new attachment or thread.
            mCallback.release(context);
        }
    }
    void invoke() {
        void* context = mContext.exchange(nullptr);
        LOG_ALWAYS_FATAL_IF(context == nullptr, "TransactionCommittedListener invoked twice");
        NativeSurfaceCommittedFailure failure{nullptr, nullptr};
        mCallback.invoke(context, &failure);
        if (failure.original != nullptr) {
            // Same original DieIfException; retain source and original owned
            // failure to this fatal, with only secondary printer failures cleared.
            LOG_ALWAYS_FATAL("Uncaught exception in TransactionCommittedListener.\n%s", failure.summary);
        }
        mCallback.release(context); // original callback then DeleteGlobalRef
    }
private:
    const NativeSurfaceCommittedReference mCallback;
    std::atomic<void*> mContext;
};
}
// ABI-INTEROP: nativeAddTransactionCommittedListener
extern "C" void native_surface_control_transaction_add_committed_listener(void* pointer,
        NativeSurfaceCommittedReference callback) {
    auto lease = std::make_shared<SurfaceCommittedLease>(callback);
    static_cast<SurfaceComposerClient::Transaction*>(pointer)->addTransactionCommittedCallback(
            [lease](void*, nsecs_t, const android::sp<android::Fence>&,
                    const std::vector<android::SurfaceControlStats>&) { lease->invoke(); }, nullptr);
}

// ABI-INTEROP: nativeIsValid
extern "C" bool native_surface_is_valid(void* borrowedWindow) {
    android::sp<android::Surface> surface;
    if (borrowedWindow) {
        surface = static_cast<android::Surface*>(static_cast<ANativeWindow*>(borrowedWindow));
    }
    return android::Surface::isValid(surface);
}

// ABI-INTEROP: nativeGetWidth
extern "C" int32_t native_surface_get_width(void* borrowedWindow) {
    auto* window = static_cast<ANativeWindow*>(borrowedWindow);
    int value = 0;
    window->query(window, NATIVE_WINDOW_WIDTH, &value);
    return value;
}
// ABI-INTEROP: nativeGetHeight
extern "C" int32_t native_surface_get_height(void* borrowedWindow) {
    auto* window = static_cast<ANativeWindow*>(borrowedWindow);
    int value = 0;
    window->query(window, NATIVE_WINDOW_HEIGHT, &value);
    return value;
}

// returned strong; ANativeWindow uses the same Surface RefBase strong counter.
// ABI-INTEROP: nativeGetFromSurfaceControl
extern "C" void* native_surface_get_from_surface_control(void* borrowedWindow, void* control) {
    auto* self = borrowedWindow == nullptr ? nullptr :
            static_cast<android::Surface*>(static_cast<ANativeWindow*>(borrowedWindow));
    android::sp<android::SurfaceControl> ctrl(static_cast<android::SurfaceControl*>(control));
    if (self != nullptr && android::IInterface::asBinder(self->getIGraphicBufferProducer()) ==
            android::IInterface::asBinder(ctrl->getIGraphicBufferProducer())) {
        return borrowedWindow;
    }
    android::sp<android::Surface> surface(ctrl->getSurface());
    ANativeWindow* window = surface.get();
    if (window != nullptr) ANativeWindow_acquire(window);
    return window;
}

// ABI-INTEROP: nativeCreateFromSurfaceTexture
extern "C" void* native_surface_create_from_producer(void* pointer, int32_t* status) {
    android::sp<android::IGraphicBufferProducer> producer(static_cast<android::IGraphicBufferProducer*>(pointer));
    if (!producer) { *status=1; return nullptr; }
    android::sp<android::Surface> surface(new android::Surface(producer,true));
    if (!surface) { *status=2; return nullptr; }
    ANativeWindow* window=surface.get();
    ANativeWindow_acquire(window);
    *status=0;
    return window;
}
// ABI-INTEROP: nativeCreateFromSurfaceControl
extern "C" void* native_surface_create_from_surface_control(void* pointer) {
    android::sp<android::SurfaceControl> control(static_cast<android::SurfaceControl*>(pointer));
    android::sp<android::Surface> surface(control->createSurface());
    ANativeWindow* window=surface.get();
    if (window) ANativeWindow_acquire(window);
    return window;
}
// ABI-INTEROP: nativeGetFromBlastBufferQueue
extern "C" void* native_surface_get_from_blast(void* borrowedWindow, void* pointer) {
    auto* self=borrowedWindow ? static_cast<android::Surface*>(static_cast<ANativeWindow*>(borrowedWindow)) : nullptr;
    android::sp<android::BLASTBufferQueue> queue(static_cast<android::BLASTBufferQueue*>(pointer));
    const auto& producer=queue->getIGraphicBufferProducer();
    if (self && android::IInterface::asBinder(self->getIGraphicBufferProducer())==android::IInterface::asBinder(producer))
        return borrowedWindow;
    android::sp<android::Surface> surface=queue->getSurface(true);
    ANativeWindow* window=surface.get();
    if (window) ANativeWindow_acquire(window);
    return window;
}
// ABI-INTEROP: nativeGetNextFrameNumber
extern "C" int64_t native_surface_next_frame(void* window) {
    return static_cast<android::Surface*>(static_cast<ANativeWindow*>(window))->getNextFrameNumber();
}
// ABI-INTEROP: nativeIsConsumerRunningBehind
extern "C" bool native_surface_consumer_behind(void* window,int32_t* value) {
    android::sp<android::Surface> surface(static_cast<android::Surface*>(static_cast<ANativeWindow*>(window)));
    if (!android::Surface::isValid(surface)) return false;
    auto* native=static_cast<ANativeWindow*>(surface.get());
    native->query(native,NATIVE_WINDOW_CONSUMER_RUNNING_BEHIND,value);
    return true;
}
// ABI-INTEROP: nativeDestroy
extern "C" void native_surface_destroy(void* window) {
    android::sp<android::Surface> surface(static_cast<android::Surface*>(static_cast<ANativeWindow*>(window)));
    surface->destroy();
}
// ABI-INTEROP: nativeAllocateBuffers
extern "C" void native_surface_allocate_buffers(void* window) {
    android::sp<android::Surface> surface(
            static_cast<android::Surface*>(static_cast<ANativeWindow*>(window)));
    if (android::Surface::isValid(surface)) surface->allocateBuffers();
}
// ABI-INTEROP: nativeSetScalingMode
extern "C" int32_t native_surface_set_scaling_mode(void* window,int32_t mode) {
    return static_cast<android::Surface*>(static_cast<ANativeWindow*>(window))->setScalingMode(mode);
}
// ABI-INTEROP: nativeForceScopedDisconnect
extern "C" int32_t native_surface_scoped_disconnect(void* window) {
    return static_cast<android::Surface*>(static_cast<ANativeWindow*>(window))->disconnect(-1,
        android::IGraphicBufferProducer::DisconnectMode::AllLocal);
}
// ABI-INTEROP: nativeAttachAndQueueBufferWithColorSpace
extern "C" int32_t native_surface_attach_buffer(void* window,void* hardwareBuffer,int32_t colorSpace) {
    auto* surface=static_cast<android::Surface*>(static_cast<ANativeWindow*>(window));
    auto* buffer=android::AHardwareBuffer_to_GraphicBuffer(static_cast<AHardwareBuffer*>(hardwareBuffer));
    return android::Surface::attachAndQueueBufferWithDataspace(surface,buffer,
        colorSpace==7 ? android::ui::Dataspace::DISPLAY_P3 : android::ui::Dataspace::V0_SRGB);
}
// ABI-INTEROP: nativeSetSharedBufferModeEnabled
extern "C" int32_t native_surface_shared_buffer_mode(void* window,bool enabled) {
    auto* surface=static_cast<android::Surface*>(static_cast<ANativeWindow*>(window));
    auto* native=static_cast<ANativeWindow*>(surface);
    return native->perform(surface,NATIVE_WINDOW_SET_SHARED_BUFFER_MODE,int(enabled));
}
// ABI-INTEROP: nativeSetAutoRefreshEnabled
extern "C" int32_t native_surface_auto_refresh(void* window,bool enabled) {
    auto* surface=static_cast<android::Surface*>(static_cast<ANativeWindow*>(window));
    auto* native=static_cast<ANativeWindow*>(surface);
    return native->perform(surface,NATIVE_WINDOW_SET_AUTO_REFRESH,int(enabled));
}
// ABI-INTEROP: nativeSetFrameRate
extern "C" int32_t native_surface_frame_rate(void* window,float rate,int32_t compatibility,int32_t strategy) {
    auto* surface=static_cast<android::Surface*>(static_cast<ANativeWindow*>(window));
    auto* native=static_cast<ANativeWindow*>(surface);
    return native->perform(surface,NATIVE_WINDOW_SET_FRAME_RATE,double(rate),compatibility,int(strategy));
}
// ABI-INTEROP: nativeReadFromParcel
extern "C" void* native_surface_read_parcel(void* window,const AParcel* input) {
    const android::Parcel* parcel=AParcel_viewPlatformParcel(input);
    android::view::Surface shim;
    shim.readFromParcel(parcel,true);
    android::sp<android::Surface> self(static_cast<android::Surface*>(static_cast<ANativeWindow*>(window)));
    if (self && android::IInterface::asBinder(self->getIGraphicBufferProducer())
        ==android::IInterface::asBinder(shim.graphicBufferProducer)) return window;
    android::sp<android::Surface> surface;
    if (shim.graphicBufferProducer) {
        surface=new android::Surface(shim.graphicBufferProducer,true,shim.surfaceControlHandle);
        ANativeWindow_acquire(surface.get());
    }
    // Native read already consumes the old Java/native field strong. The Rust
    // setNativeObjectLocked caller must not release that obligation again.
    if (self) ANativeWindow_release(self.get());
    return static_cast<ANativeWindow*>(surface.get());
}
// ABI-INTEROP: nativeWriteToParcel
extern "C" void native_surface_write_parcel(void* window,AParcel* output) {
    android::Parcel* parcel=AParcel_viewPlatformParcel(output);
    android::sp<android::Surface> self(static_cast<android::Surface*>(static_cast<ANativeWindow*>(window)));
    android::view::Surface shim;
    if (self) {
        shim.graphicBufferProducer=self->getIGraphicBufferProducer();
        shim.surfaceControlHandle=self->getSurfaceControlHandle();
    }
    shim.writeToParcel(parcel,true);
}

// SurfaceControl.nativeBootFinished returns the mature libgui status comparison as a boolean;
// WMS logs a false result and retains its disabled-screen state for the next attempt.
extern "C" bool native_surface_control_boot_finished() {
    return SurfaceComposerClient::bootFinished() == android::NO_ERROR;
}

// SurfaceControl.Transaction's original Native allocation and final release.
extern "C" void* native_surface_control_transaction_create() {
    return new SurfaceComposerClient::Transaction();
}
extern "C" void native_surface_control_transaction_destroy(void* transaction) {
    delete static_cast<SurfaceComposerClient::Transaction*>(transaction);
}
// ABI-INTEROP: nativeReadTransactionFromParcel
extern "C" void* native_surface_control_transaction_read_from_parcel(void* borrowedParcel) {
    android::Parcel* parcel = AParcel_viewPlatformParcel(static_cast<AParcel*>(borrowedParcel));
    return SurfaceComposerClient::Transaction::createFromParcel(parcel).release();
}
// ABI-INTEROP: nativeWriteTransactionToParcel
extern "C" void native_surface_control_transaction_write_to_parcel(void* transaction,
        void* borrowedParcel, bool clearAfterWrite) {
    android::Parcel* parcel = AParcel_viewPlatformParcel(static_cast<AParcel*>(borrowedParcel));
    auto* self = static_cast<SurfaceComposerClient::Transaction*>(transaction);
    if (self != nullptr) {
        self->writeToParcel(parcel);
        if (clearAfterWrite) self->clear();
    }
}
// ABI-INTEROP: nativeClearTransaction
extern "C" void native_surface_control_transaction_clear(void* transaction) {
    auto* self = static_cast<SurfaceComposerClient::Transaction*>(transaction);
    if (self != nullptr) self->clear();
}
// ABI-INTEROP: nativeSanitize
extern "C" void native_surface_control_transaction_sanitize(void* transaction,
        int32_t pid, int32_t uid) {
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->sanitize(pid, uid);
}
// ABI-INTEROP: nativeUnsetBuffer
extern "C" void native_surface_control_transaction_unset_buffer(void* transaction, void* surface) {
    auto* control = static_cast<android::SurfaceControl*>(surface);
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->unsetBuffer(control);
}

// SurfaceSession.nativeCreate/nativeDestroy: unlike SurfaceControl static
// operations this is a new, per-session SurfaceComposerClient. The RefBase
// strong-reference tag is the same creation entry on both sides.
extern "C" void* native_surface_session_create() {
    SurfaceComposerClient* client = new SurfaceComposerClient();
    client->incStrong((void*)native_surface_session_create);
    return client;
}
extern "C" void native_surface_session_destroy(void* pointer) {
    SurfaceComposerClient* client = static_cast<SurfaceComposerClient*>(pointer);
    client->decStrong((void*)native_surface_session_create);
}
extern "C" void native_surface_session_retain(void* pointer) {
    static_cast<SurfaceComposerClient*>(pointer)->incStrong((void*)native_surface_session_retain);
}
extern "C" void native_surface_session_release_retained(void* pointer) {
    static_cast<SurfaceComposerClient*>(pointer)->decStrong((void*)native_surface_session_retain);
}

// SurfaceControl.Builder.build for WMS's per-DisplayContent SurfaceSession. Flags and parent
// are passed exactly as the Framework Builder evaluates them; the returned strong reference
// uses one paired native tag, independent of the temporary per-session lease.
struct NativeMetadataInt {
    int32_t key;
    int32_t data;
};
extern "C" void* native_surface_control_create_for_session(void* session, const char* name,
        int32_t width, int32_t height, int32_t format, int32_t flags, void* parent,
        const NativeMetadataInt* entries, size_t entryCount,
        int32_t* outStatus, void (*receiveError)(void*, const char*), void* output) {
    android::sp<SurfaceComposerClient> client = session != nullptr
            ? android::sp<SurfaceComposerClient>(static_cast<SurfaceComposerClient*>(session))
            : SurfaceComposerClient::getDefault();
    android::sp<android::SurfaceControl> parentControl =
            static_cast<android::SurfaceControl*>(parent);
    android::sp<android::IBinder> parentHandle = parentControl != nullptr
            ? parentControl->getHandle() : nullptr;
    android::sp<android::SurfaceControl> surface;
    android::LayerMetadata metadata;
    for (size_t index = 0; index < entryCount; ++index) {
        metadata.setInt32(entries[index].key, entries[index].data);
    }
    *outStatus = client->createSurfaceChecked(android::String8(name), width, height,
            static_cast<android::PixelFormat>(format), &surface, flags, parentHandle,
            std::move(metadata));
    if (*outStatus == android::NAME_NOT_FOUND) return nullptr;
    if (*outStatus != android::NO_ERROR) {
        // Same nativeCreate producer/message, copied while this local stays live.
        const auto message = android::statusToString(*outStatus);
        receiveError(output, message.c_str());
        return nullptr;
    }
    if (surface == nullptr) return nullptr;
    surface->incStrong((void*)native_surface_control_create_for_session);
    return surface.get();
}
extern "C" void native_surface_control_release_created(void* pointer) {
    static_cast<android::SurfaceControl*>(pointer)->decStrong(
            (void*)native_surface_control_create_for_session);
}

// ABI-INTEROP: nativeGetHandle
extern "C" uintptr_t native_surface_control_get_layer_handle(void* pointer) {
    return reinterpret_cast<uintptr_t>(static_cast<android::SurfaceControl*>(pointer)->getHandle().get());
}

// ABI-INTEROP: nativeCopyFromSurfaceControl
extern "C" void* native_surface_control_copy_from_surface_control(void* pointer) {
    android::sp<android::SurfaceControl> source = static_cast<android::SurfaceControl*>(pointer);
    if (source == nullptr) return nullptr;
    android::sp<android::SurfaceControl> copy = new android::SurfaceControl(source);
    copy->incStrong((void*)native_surface_control_create_for_session);
    return copy.get();
}

// API: M:android.view.SurfaceControl#readFromParcel(android.os.Parcel)
extern "C" void* native_surface_control_read_from_parcel(void* borrowedParcel) {
    android::Parcel* parcel = AParcel_viewPlatformParcel(static_cast<AParcel*>(borrowedParcel));
    android::sp<android::SurfaceControl> surface;
    android::SurfaceControl::readFromParcel(*parcel, &surface);
    if (surface == nullptr) return nullptr;
    // Use the existing allocation-release pair, not a second native strong
    // protocol. This is the same mature allocation returned by readFromParcel.
    surface->incStrong((void*)native_surface_control_create_for_session);
    return surface.get();
}

// API: M:android.view.SurfaceControl#writeToParcel(android.os.Parcel,int)
extern "C" void native_surface_control_write_to_parcel(void* surface, void* borrowedParcel) {
    android::Parcel* parcel = AParcel_viewPlatformParcel(static_cast<AParcel*>(borrowedParcel));
    if (surface != nullptr) static_cast<android::SurfaceControl*>(surface)->writeToParcel(*parcel);
}

extern "C" void native_surface_control_transaction_set_layer(void* transaction, void* surface,
        int32_t layer) {
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setLayer(
            static_cast<android::SurfaceControl*>(surface), layer);
}
// ABI-INTEROP: nativeSetRelativeLayer
extern "C" void native_surface_control_transaction_set_relative_layer(void* transaction,
        void* surface, void* relative, int32_t layer) {
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setRelativeLayer(
            static_cast<android::SurfaceControl*>(surface),
            static_cast<android::SurfaceControl*>(relative), layer);
}
extern "C" void native_surface_control_transaction_set_layer_stack(void* transaction,
        void* surface, int32_t layerStack) {
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setLayerStack(
            static_cast<android::SurfaceControl*>(surface),
            android::ui::LayerStack::fromValue(layerStack));
}
extern "C" void native_surface_control_transaction_show(void* transaction, void* surface,
        bool visible) {
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setFlags(
            static_cast<android::SurfaceControl*>(surface), visible ? 0 : 0x01, 0x01);
}
// API: M:android.view.SurfaceControl.Transaction#setPosition(android.view.SurfaceControl,float,float)
extern "C" void native_surface_control_transaction_set_position(void* transaction, void* surface,
        float x, float y) {
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setPosition(
            static_cast<android::SurfaceControl*>(surface), x, y);
}

// API: M:android.view.SurfaceControl.Transaction#setScale(android.view.SurfaceControl,float,float)
extern "C" void native_surface_control_transaction_set_scale(void* transaction, void* surface,
        float scaleX, float scaleY) {
    // Original nativeSetScale delegates this diagonal matrix to the same libgui transaction.
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setMatrix(
            static_cast<android::SurfaceControl*>(surface), scaleX, 0, 0, scaleY);
}

// API: M:android.view.SurfaceControl.Transaction#setAlpha(android.view.SurfaceControl,float)
extern "C" void native_surface_control_transaction_set_alpha(void* transaction, void* surface,
        float alpha) {
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setAlpha(
            static_cast<android::SurfaceControl*>(surface), alpha);
}

// ABI-INTEROP: nativeSetDefaultFrameRateCompatibility
extern "C" void native_surface_control_transaction_set_default_frame_rate_compatibility(
        void* transaction, void* surface, int32_t compatibility) {
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setDefaultFrameRateCompatibility(
            static_cast<android::SurfaceControl*>(surface), static_cast<int8_t>(compatibility));
}

// ABI-INTEROP: nativeSetColorSpaceAgnostic
extern "C" void native_surface_control_transaction_set_color_space_agnostic(void* transaction,
        void* surface, bool agnostic) {
    // Keep libgui's own pending state and status, including the false value.
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setColorSpaceAgnostic(
            static_cast<android::SurfaceControl*>(surface), agnostic);
}

// ABI-INTEROP: nativeSetFlags
extern "C" void native_surface_control_transaction_set_secure(void* transaction,
        void* surface, bool secure) {
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setFlags(
            static_cast<android::SurfaceControl*>(surface),
            secure ? android::layer_state_t::eLayerSecure : 0,
            android::layer_state_t::eLayerSecure);
}

// ABI-INTEROP: nativeSetFlags
extern "C" void native_surface_control_transaction_set_opaque(void* transaction,
        void* surface, bool opaque) {
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setFlags(
            static_cast<android::SurfaceControl*>(surface),
            opaque ? android::layer_state_t::eLayerOpaque : 0,
            android::layer_state_t::eLayerOpaque);
}

// ABI-INTEROP: nativeSetTransformHint
extern "C" void native_surface_control_set_transform_hint(void* surface, int32_t hint) {
    android::sp<android::SurfaceControl> control(static_cast<android::SurfaceControl*>(surface));
    if (control != nullptr) control->setTransformHint(hint);
}

// ABI-INTEROP: nativeSetWindowCrop
extern "C" void native_surface_control_transaction_set_crop(void* transaction, void* surface,
        int32_t left, int32_t top, int32_t right, int32_t bottom) {
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setCrop(
            static_cast<android::SurfaceControl*>(surface), android::Rect(left, top, right, bottom));
}

// ABI-INTEROP: nativeSetCornerRadius
extern "C" void native_surface_control_transaction_set_corner_radius(void* transaction,
        void* surface, float radius) {
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setCornerRadius(
            static_cast<android::SurfaceControl*>(surface), radius);
}

// ABI-INTEROP: nativeSetShadowRadius
extern "C" void native_surface_control_transaction_set_shadow_radius(void* transaction,
        void* surface, float radius) {
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setShadowRadius(
            static_cast<android::SurfaceControl*>(surface), radius);
}

// ABI-INTEROP: nativeSetMatrix
extern "C" void native_surface_control_transaction_set_matrix(void* transaction, void* surface,
        float dsdx, float dtdx, float dtdy, float dsdy) {
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setMatrix(
            static_cast<android::SurfaceControl*>(surface), dsdx, dtdx, dtdy, dsdy);
}

// ABI-INTEROP: nativeSetMetadata
extern "C" int32_t native_surface_control_transaction_set_metadata_int(void* transaction,
        void* surface, int32_t key, int32_t value) {
    android::Parcel data;
    const auto status = data.writeInt32(value);
    if (status != android::OK) return status;
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setMetadata(
            static_cast<android::SurfaceControl*>(surface), key, data);
    return android::OK;
}

// ABI-INTEROP: nativeSetExtendedRangeBrightness
extern "C" void native_surface_control_transaction_set_extended_range_brightness(
        void* transaction, void* surface, float currentBufferRatio, float desiredRatio) {
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setExtendedRangeBrightness(
            static_cast<android::SurfaceControl*>(surface), currentBufferRatio, desiredRatio);
}

// ABI-INTEROP: nativeSetFrameTimelineVsync
extern "C" void native_surface_control_transaction_set_frame_timeline_vsync(void* transaction,
        int64_t vsyncId) {
    android::FrameTimelineInfo info;
    info.vsyncId = vsyncId;
    info.inputEventId = android::os::IInputConstants::INVALID_INPUT_EVENT_ID;
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setFrameTimelineInfo(info);
}

// ABI-INTEROP: nativeSetAnimationTransaction
extern "C" void native_surface_control_transaction_set_animation_transaction(void* transaction) {
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setAnimationTransaction();
}

// ABI-INTEROP: nativeSetFocusedWindow
extern "C" void native_surface_control_transaction_set_focused_window(void* transaction,
        AIBinder* token, const char* name, int32_t displayId) {
    if (!token) return;
    android::gui::FocusRequest request;
    request.token = AIBinder_toPlatformBinder(token);
    if (name) request.windowName = name;
    request.timestamp = systemTime(SYSTEM_TIME_MONOTONIC);
    request.displayId = displayId;
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setFocusedWindow(request);
}

// ABI-INTEROP: nativeRemoveCurrentInputFocus
extern "C" void native_surface_control_transaction_remove_current_input_focus(void* transaction,
        int32_t displayId) {
    android::gui::FocusRequest request;
    request.timestamp = systemTime(SYSTEM_TIME_MONOTONIC);
    request.displayId = displayId;
    request.windowName = "<null>";
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setFocusedWindow(request);
}

// ABI-INTEROP: nativeSetFrameRateSelectionPriority
extern "C" void native_surface_control_transaction_set_frame_rate_selection_priority(
        void* transaction, void* surface, int32_t priority) {
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setFrameRateSelectionPriority(
            static_cast<android::SurfaceControl*>(surface), priority);
}

// ABI-INTEROP: nativeSetFrameRate
extern "C" void native_surface_control_transaction_set_frame_rate(void* transaction,
        void* surface, float frameRate, int32_t compatibility, int32_t strategy) {
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setFrameRate(
            static_cast<android::SurfaceControl*>(surface), frameRate,
            static_cast<int8_t>(compatibility), static_cast<int8_t>(strategy));
}

// ABI-INPUT-WINDOW: android.view.SurfaceControl.Transaction#setInputWindowInfo(SurfaceControl,InputWindowHandle)
extern "C" void native_surface_control_transaction_set_input_window_info(void* transaction,
        void* surface, const NativeInputWindowInfo* facts) {
    // NativeInputWindowHandle.updateInfo over the same actual handle. The Java weak
    // reference is a removed VM mechanism; this method borrows that live Rust object.
    // WindowInfoHandle has no independent generated id (the original WindowInfo.id is -1).
    android::gui::WindowInfo info;
    info.name = facts->name_present
            ? std::string(reinterpret_cast<const char*>(facts->name), facts->name_length)
            : "<null>";
    info.dispatchingTimeout = std::chrono::milliseconds(facts->dispatching_timeout_millis);
    info.frameLeft = facts->frame[0];
    info.frameTop = facts->frame[1];
    info.frameRight = facts->frame[2];
    info.frameBottom = facts->frame[3];
    info.surfaceInset = facts->surface_inset;
    info.globalScaleFactor = facts->scale_factor;
    info.touchableRegion.clear();
    for (size_t index = 0; index < facts->touchable_rectangle_count; index++) {
        const auto& rectangle = facts->touchable_rectangles[index];
        info.addTouchableRegion(android::Rect(rectangle[0], rectangle[1], rectangle[2], rectangle[3]));
    }
    info.layoutParamsFlags = android::ftl::Flags<android::gui::WindowInfo::Flag>(
            facts->layout_params_flags);
    info.layoutParamsType = static_cast<android::gui::WindowInfo::Type>(facts->layout_params_type);
    info.inputConfig = static_cast<android::gui::WindowInfo::InputConfig>(facts->input_config);
    info.touchOcclusionMode = static_cast<android::gui::TouchOcclusionMode>(
            facts->touch_occlusion_mode);
    info.ownerPid = facts->owner_pid;
    info.ownerUid = facts->owner_uid;
    info.packageName = facts->package_name_present
            ? std::string(reinterpret_cast<const char*>(facts->package_name), facts->package_name_length)
            : "<null>";
    info.displayId = facts->display_id;
    info.replaceTouchableRegionWithCrop = facts->replace_touchable_region_with_crop;
    const auto binder = [](void* borrowed) -> android::sp<android::IBinder> {
        return borrowed == nullptr ? nullptr :
                AIBinder_toPlatformBinder(static_cast<AIBinder*>(borrowed));
    };
    info.token = binder(facts->token);
    info.windowToken = binder(facts->window_token);
    info.focusTransferTarget = binder(facts->focus_transfer_target);
    if (facts->application_present) {
        info.applicationInfo.name = facts->application_name_present ?
                std::string(reinterpret_cast<const char*>(facts->application_name),
                            facts->application_name_length) : "<null>";
        info.applicationInfo.dispatchingTimeoutMillis = facts->application_dispatching_timeout_millis;
        info.applicationInfo.token = binder(facts->application_token);
    }
    if (facts->crop_surface != nullptr) {
        info.touchableRegionCropHandle = static_cast<android::SurfaceControl*>(facts->crop_surface)
                ->getHandle();
    }
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setInputWindowInfo(
            static_cast<android::SurfaceControl*>(surface), info);
    // Original JNI void ignores the mature transaction's returned status.
}
extern "C" void native_surface_control_transaction_reparent(void* transaction, void* surface,
        void* parent) {
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->reparent(
            static_cast<android::SurfaceControl*>(surface),
            static_cast<android::SurfaceControl*>(parent));
}
extern "C" void native_surface_control_transaction_set_color_transform(void* transaction,
        void* surface, const float* matrix, const float* translation) {
    // Same libgui call and Java float-array layout as SurfaceControl.nativeSetColorTransform.
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setColorTransform(
            static_cast<android::SurfaceControl*>(surface), android::mat3(matrix),
            android::vec3(translation[0], translation[1], translation[2]));
}
// ABI-INTEROP: nativeSetColor
extern "C" void native_surface_control_transaction_set_color(void* transaction,
        void* surface, const float* color) {
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setColor(
            static_cast<android::SurfaceControl*>(surface), android::half3(color[0], color[1], color[2]));
}
// ABI-INTEROP: nativeSetFixedTransformHint
extern "C" void native_surface_control_transaction_set_fixed_transform_hint(void* transaction,
        void* surface, int32_t rotation) {
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setFixedTransformHint(
            static_cast<android::SurfaceControl*>(surface), rotation);
}
extern "C" void native_surface_control_transaction_merge(void* transaction, void* other) {
    // SurfaceControl.Transaction.merge consumes the other transaction's pending
    // composer state while leaving its Java/native object valid for reuse.
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->merge(
            std::move(*static_cast<SurfaceComposerClient::Transaction*>(other)));
}
extern "C" void native_surface_control_transaction_apply(void* transaction) {
    // SurfaceControl.Transaction.apply's JNI return is void and ignores native status.
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->apply(false);
}
extern "C" void native_surface_control_log_unmatched_close() {
    ALOGE("Call to SurfaceControl.closeTransaction without matching openTransaction");
}
extern "C" void native_surface_control_transaction_set_display_layer_stack(
        void* transaction, AIBinder* binder, int32_t layerStack) {
    auto token = AIBinder_toPlatformBinder(binder);
    if (token == nullptr) return;
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setDisplayLayerStack(
            token, android::ui::LayerStack::fromValue(layerStack));
}
extern "C" void native_surface_control_transaction_set_display_flags(
        void* transaction, AIBinder* binder, int32_t flags) {
    auto token = AIBinder_toPlatformBinder(binder);
    if (token == nullptr) return;
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setDisplayFlags(token, flags);
}
extern "C" void native_surface_control_transaction_set_display_projection(
        void* transaction, AIBinder* binder, int32_t orientation,
        const int32_t* layerStackRect, const int32_t* displayRect) {
    auto token = AIBinder_toPlatformBinder(binder);
    if (token == nullptr) return;
    static_cast<SurfaceComposerClient::Transaction*>(transaction)->setDisplayProjection(
            token, static_cast<android::ui::Rotation>(orientation),
            android::Rect(layerStackRect[0], layerStackRect[1], layerStackRect[2], layerStackRect[3]),
            android::Rect(displayRect[0], displayRect[1], displayRect[2], displayRect[3]));
}

// SurfaceControl.nativeSetGlobalShadowSettings after its validated four-float
// Java arrays: retain the same default libgui client and ignore native status.
extern "C" void native_surface_control_set_global_shadow_settings(
        const float* ambient, const float* spot, float lightPosY, float lightPosZ,
        float lightRadius) {
    android::sp<SurfaceComposerClient> client = SurfaceComposerClient::getDefault();
    android::half4 ambientColor = android::half4(
            ambient[0], ambient[1], ambient[2], ambient[3]);
    android::half4 spotColor = android::half4(spot[0], spot[1], spot[2], spot[3]);
    client->setGlobalShadowSettings(
            ambientColor, spotColor, lightPosY, lightPosZ, lightRadius);
}

extern "C" bool native_surface_control_composition_dataspaces(int32_t* values) {
    android::ui::Dataspace standard, wide;
    android::ui::PixelFormat standardFormat, wideFormat;
    if (SurfaceComposerClient::getCompositionPreference(&standard, &standardFormat,
            &wide, &wideFormat) != android::NO_ERROR) return false;
    values[0] = static_cast<int32_t>(standard);
    values[1] = static_cast<int32_t>(wide);
    return true;
}

extern "C" void* native_surface_control_overlay_support() {
    auto properties = std::make_unique<android::gui::OverlayProperties>();
    if (SurfaceComposerClient::getOverlaySupport(properties.get()) != android::NO_ERROR) {
        return nullptr;
    }
    return properties.release(); // The original OverlayProperties owner releases this allocation.
}

extern "C" bool native_surface_control_boot_mode_support() {
    bool supported = false;
    SurfaceComposerClient::getBootDisplayModeSupport(&supported); // Original ignores status.
    return supported;
}

extern "C" void native_surface_control_set_boot_mode(AIBinder* binder, int32_t mode) {
    auto token = AIBinder_toPlatformBinder(binder);
    if (token != nullptr) SurfaceComposerClient::setBootDisplayMode(token, mode);
}
extern "C" void native_surface_control_clear_boot_mode(AIBinder* binder) {
    auto token = AIBinder_toPlatformBinder(binder);
    if (token != nullptr) SurfaceComposerClient::clearBootDisplayMode(token);
}

extern "C" void native_surface_control_set_power_mode(AIBinder* binder, int32_t mode) {
    auto token = AIBinder_toPlatformBinder(binder);
    if (token == nullptr) return;
    android::base::Timer timer;
    SurfaceComposerClient::setDisplayPowerMode(token, mode); // Original void operation.
    if (timer.duration() > std::chrono::milliseconds(100)) {
        ALOGD("Excessive delay in setPowerMode()");
    }
}

extern "C" void* native_surface_control_static_info(int64_t id) {
    auto info = std::make_unique<StaticDisplayInfo>();
    if (SurfaceComposerClient::getStaticDisplayInfo(id, info.get()) != android::NO_ERROR) {
        return nullptr;
    }
    return info.release();
}

extern "C" void native_surface_control_static_release(void* info) {
    delete static_cast<StaticDisplayInfo*>(info);
}

struct StaticFields {
    bool isInternal;
    float density;
    bool secure;
    int32_t installOrientation;
};

extern "C" StaticFields native_surface_control_static_fields(const void* value) {
    const auto& info = *static_cast<const StaticDisplayInfo*>(value);
    return {info.connectionType == android::ui::DisplayConnectionType::Internal,
            info.density, info.secure, static_cast<int32_t>(info.installOrientation)};
}

struct ProductFields {
    const char *name, *pnp, *product;
    int32_t dateKind, year, week, connection;
};
extern "C" void native_surface_control_product_info(const void* value, void* context,
        void (*accept)(void*, const ProductFields*)) {
    const auto& optional = static_cast<const StaticDisplayInfo*>(value)->deviceProductInfo;
    if (!optional) return;
    const auto& info = *optional;
    ProductFields fields{info.name.c_str(), info.manufacturerPnpId.data(), info.productId.c_str(),
            static_cast<int32_t>(info.manufactureOrModelDate.index()), 0, 0, 0};
    std::visit([&](const auto& date) { fields.year = static_cast<int32_t>(date.year); },
            info.manufactureOrModelDate);
    if (const auto* date = std::get_if<android::DeviceProductInfo::ManufactureWeekAndYear>(
            &info.manufactureOrModelDate)) fields.week = date->week;
    // Original HDMI-relative-address mapping, not raw-address equality.
    if (info.relativeAddress.size() == 4) {
        fields.connection = info.relativeAddress[0] == 0 ? 1 : info.relativeAddress[1] == 0 ? 2 : 3;
    }
    accept(context, &fields);
}

extern "C" void* native_surface_control_dynamic_info(int64_t id) {
    auto info = std::make_unique<DynamicDisplayInfo>();
    if (SurfaceComposerClient::getDynamicDisplayInfoFromId(id, info.get()) != android::NO_ERROR) {
        return nullptr;
    }
    return info.release();
}

extern "C" void native_surface_control_dynamic_release(void* info) {
    delete static_cast<DynamicDisplayInfo*>(info);
}

struct DynamicFields {
    int32_t activeMode;
    float renderFrameRate;
    int32_t activeColorMode;
    bool autoLowLatencyModeSupported;
    bool gameContentTypeSupported;
    int32_t preferredBootDisplayMode;
};

extern "C" DynamicFields native_surface_control_dynamic_fields(const void* value) {
    const auto& info = *static_cast<const DynamicDisplayInfo*>(value);
    return {info.activeDisplayModeId, info.renderFrameRate,
            static_cast<int32_t>(info.activeColorMode), info.autoLowLatencyModeSupported,
            info.gameContentTypeSupported, info.preferredBootDisplayMode};
}

struct ModeFields {
    int32_t id, width, height;
    float xDpi, yDpi, refreshRate;
    int64_t appVsyncOffset, presentationDeadline;
    int32_t group;
};

extern "C" void native_surface_control_modes(const void* value, void* context,
        void (*accept)(void*, ModeFields, const int32_t*, size_t)) {
    const auto& info = *static_cast<const DynamicDisplayInfo*>(value);
    for (const auto& mode : info.supportedDisplayModes) {
        std::vector<int32_t> hdrTypes;
        for (auto type : mode.supportedHdrTypes) hdrTypes.push_back(static_cast<int32_t>(type));
        accept(context, {mode.id, mode.resolution.getWidth(), mode.resolution.getHeight(),
                mode.xDpi, mode.yDpi, mode.refreshRate, mode.appVsyncOffset,
                mode.presentationDeadline, mode.group}, hdrTypes.data(), hdrTypes.size());
    }
}

extern "C" void native_surface_control_color_modes(const void* value, void* context,
        void (*accept)(void*, const int32_t*, size_t)) {
    const auto& info = *static_cast<const DynamicDisplayInfo*>(value);
    std::vector<int32_t> modes;
    for (auto mode : info.supportedColorModes) modes.push_back(static_cast<int32_t>(mode));
    accept(context, modes.data(), modes.size());
}

extern "C" void native_surface_control_hdr_capabilities(const void* value, void* context,
        void (*accept)(void*, const int32_t*, size_t, float, float, float)) {
    const auto& hdr = static_cast<const DynamicDisplayInfo*>(value)->hdrCapabilities;
    std::vector<int32_t> types;
    for (auto type : hdr.getSupportedHdrTypes()) types.push_back(static_cast<int32_t>(type));
    accept(context, types.data(), types.size(), hdr.getDesiredMaxLuminance(),
            hdr.getDesiredMaxAverageLuminance(), hdr.getDesiredMinLuminance());
}

struct ModeSpecs {
    int32_t defaultMode;
    bool allowGroupSwitching;
    float primaryPhysicalMin, primaryPhysicalMax, primaryRenderMin, primaryRenderMax;
    float appPhysicalMin, appPhysicalMax, appRenderMin, appRenderMax;
};

// ABI-INTEROP: nativeSetDesiredDisplayModeSpecs
extern "C" bool native_surface_control_set_desired_mode_specs(AIBinder* binder,
                                                             const ModeSpecs* value) {
    auto token = AIBinder_toPlatformBinder(binder);
    if (token == nullptr) return false;
    android::gui::DisplayModeSpecs specs;
    specs.defaultMode = value->defaultMode;
    specs.allowGroupSwitching = value->allowGroupSwitching;
    specs.primaryRanges.physical.min = value->primaryPhysicalMin;
    specs.primaryRanges.physical.max = value->primaryPhysicalMax;
    specs.primaryRanges.render.min = value->primaryRenderMin;
    specs.primaryRanges.render.max = value->primaryRenderMax;
    specs.appRequestRanges.physical.min = value->appPhysicalMin;
    specs.appRequestRanges.physical.max = value->appPhysicalMax;
    specs.appRequestRanges.render.min = value->appRenderMin;
    specs.appRequestRanges.render.max = value->appRenderMax;
    return SurfaceComposerClient::setDesiredDisplayModeSpecs(token, specs) == android::NO_ERROR;
}
// ABI-INTEROP: nativeSetActiveColorMode
extern "C" bool native_surface_control_set_active_color_mode(AIBinder* binder, int32_t mode) {
    auto token = AIBinder_toPlatformBinder(binder);
    if (token == nullptr) return false;
    return SurfaceComposerClient::setActiveColorMode(token, static_cast<android::ui::ColorMode>(mode))
            == android::NO_ERROR;
}
// ABI-INTEROP: nativeSetAutoLowLatencyMode
extern "C" void native_surface_control_set_auto_low_latency(AIBinder* binder, bool on) {
    auto token = AIBinder_toPlatformBinder(binder);
    if (token != nullptr) SurfaceComposerClient::setAutoLowLatencyMode(token, on);
}
// ABI-INTEROP: nativeSetGameContentType
extern "C" void native_surface_control_set_game_content(AIBinder* binder, bool on) {
    auto token = AIBinder_toPlatformBinder(binder);
    if (token != nullptr) SurfaceComposerClient::setGameContentType(token, on);
}

extern "C" bool native_surface_control_desired_mode_specs(AIBinder* binder, ModeSpecs* out) {
    auto token = AIBinder_toPlatformBinder(binder);
    if (token == nullptr) return false;
    android::gui::DisplayModeSpecs specs;
    if (SurfaceComposerClient::getDesiredDisplayModeSpecs(token, &specs) != android::NO_ERROR) {
        return false;
    }
    *out = {specs.defaultMode, specs.allowGroupSwitching,
            specs.primaryRanges.physical.min, specs.primaryRanges.physical.max,
            specs.primaryRanges.render.min, specs.primaryRanges.render.max,
            specs.appRequestRanges.physical.min, specs.appRequestRanges.physical.max,
            specs.appRequestRanges.render.min, specs.appRequestRanges.render.max};
    return true;
}

extern "C" bool native_surface_control_brightness_support(AIBinder* binder) {
    auto token = AIBinder_toPlatformBinder(binder);
    return token != nullptr && SurfaceComposerClient::getDisplayBrightnessSupport(token);
}
extern "C" bool native_surface_control_set_brightness(AIBinder* binder, float sdr, float sdrNits,
        float value, float nits) {
    auto token = AIBinder_toPlatformBinder(binder);
    if (token == nullptr) return false;
    android::gui::DisplayBrightness brightness;
    brightness.sdrWhitePoint = sdr;
    brightness.sdrWhitePointNits = sdrNits;
    brightness.displayBrightness = value;
    brightness.displayBrightnessNits = nits;
    return SurfaceComposerClient::setDisplayBrightness(token, brightness) == android::OK;
}

// The approved first-frame BLAST interoperability. libgui retains all original queue,
// consumer, transaction and locking state. No JNI/VM, extra executor or queue state lives here.
namespace {
template <typename Callback> class BlastCallbackLease {
public:
    explicit BlastCallbackLease(Callback callback) : callback(callback) {}
    ~BlastCallbackLease() {
        callback.release(callback.context);
    }
    const Callback callback;
};
void dieIfBlastHangException(const NativeBlastHangFailure& error) {
    if (error.original == nullptr) return;
    // Same original owned error, with the shared GetStackTraceOrSummary result. The Rust
    // callback discarded only secondary printing errors, preserving cause/suppression and
    // the original error until this fatal, just as JNI restores its pending exception.
    LOG_ALWAYS_FATAL("Uncaught exception in TransactionHangCallback.\n%s", error.summary);
}
} // namespace

// ABI-BLAST: android.graphics.BLASTBufferQueue#<init>(String,boolean)
extern "C" void* native_blast_buffer_queue_create(const char* name, bool updateDestinationFrame) {
    android::sp<android::BLASTBufferQueue> queue =
            new android::BLASTBufferQueue(name, updateDestinationFrame);
    queue->incStrong((void*)native_blast_buffer_queue_create);
    return queue.get();
}
// ABI-BLAST: android.graphics.BLASTBufferQueue#destroy()
extern "C" void native_blast_buffer_queue_destroy(void* pointer) {
    android::sp<android::BLASTBufferQueue> queue =
            static_cast<android::BLASTBufferQueue*>(pointer);
    queue->decStrong((void*)native_blast_buffer_queue_create);
}
// A Rust argument loan may span entry into C++, but is not the create strong
// consumed by nativeDestroy. No wrapper allocation/state or callback runs here.
// ABI-INTEROP: nativeDestroy
extern "C" void native_blast_buffer_queue_retain_borrow(void* pointer) {
    static_cast<android::BLASTBufferQueue*>(pointer)->incStrong(
            (void*)native_blast_buffer_queue_retain_borrow);
}
// ABI-INTEROP: nativeDestroy
extern "C" void native_blast_buffer_queue_release_borrow(void* pointer) {
    static_cast<android::BLASTBufferQueue*>(pointer)->decStrong(
            (void*)native_blast_buffer_queue_retain_borrow);
}
// ABI-BLAST: android.graphics.BLASTBufferQueue#update(SurfaceControl,int,int,int)
extern "C" void native_blast_buffer_queue_update(void* pointer, void* surfaceControl,
                                                int32_t width, int32_t height, int32_t format) {
    android::sp<android::BLASTBufferQueue> queue =
            static_cast<android::BLASTBufferQueue*>(pointer);
    queue->update(static_cast<android::SurfaceControl*>(surfaceControl), width, height, format);
}
// ABI-BLAST: android.graphics.BLASTBufferQueue#isSameSurfaceControl(SurfaceControl)
extern "C" bool native_blast_buffer_queue_is_same_surface_control(void* pointer,
                                                                 void* surfaceControl) {
    android::sp<android::BLASTBufferQueue> queue =
            static_cast<android::BLASTBufferQueue*>(pointer);
    return queue->isSameSurfaceControl(static_cast<android::SurfaceControl*>(surfaceControl));
}
// ABI-BLAST: android.graphics.BLASTBufferQueue#getSurface(false)
extern "C" void native_blast_buffer_queue_get_surface(void* pointer, void* context,
        bool (*construct)(void*, void*)) {
    android::sp<android::BLASTBufferQueue> queue =
            static_cast<android::BLASTBufferQueue*>(pointer);
    android::sp<android::Surface> surface = queue->getSurface(false);
    // The C++ base conversion is required; a Surface address is not an ANativeWindow address.
    ANativeWindow* window = surface.get();
    // android_view_Surface_createFromSurface constructs FIRST, then incStrong. A failed
    // Surface(long) construction logs/clears and returns null without taking this strong.
    if (construct(context, window)) ANativeWindow_acquire(window);
}
// ABI-BLAST: android.graphics.BLASTBufferQueue#syncNextTransaction(Consumer)
extern "C" bool native_blast_buffer_queue_sync_next_transaction(
        void* pointer, NativeBlastSyncCallback callback) {
    LOG_ALWAYS_FATAL_IF(callback.context == nullptr || callback.invoke == nullptr ||
                        callback.release == nullptr,
                        "callback passed in to syncNextTransaction must not be NULL");
    android::sp<android::BLASTBufferQueue> queue =
            static_cast<android::BLASTBufferQueue*>(pointer);
    auto holder = std::make_shared<BlastCallbackLease<NativeBlastSyncCallback>>(callback);
    return queue->syncNextTransaction(
            [holder](SurfaceComposerClient::Transaction* transaction) {
                // Ownership is the original new Transaction pointer; the reader adopts once.
                holder->callback.invoke(holder->callback.context, transaction);
                // JNI's Consumer callback leaves a failure pending, unlike the hang callback.
            }, true);
}
// ABI-INTEROP: nativeMergeWithNextTransaction
extern "C" void native_blast_buffer_queue_merge_with_next_transaction(
        void* pointer, void* transaction, int64_t frame) {
    android::sp<android::BLASTBufferQueue> queue = static_cast<android::BLASTBufferQueue*>(pointer);
    queue->mergeWithNextTransaction(static_cast<SurfaceComposerClient::Transaction*>(transaction),
                                   frame < 0 ? 0 : frame);
}
// ABI-INTEROP: nativeApplyPendingTransactions
extern "C" void native_blast_buffer_queue_apply_pending_transactions(void* pointer, int64_t frame) {
    android::sp<android::BLASTBufferQueue> queue = static_cast<android::BLASTBufferQueue*>(pointer);
    queue->applyPendingTransactions(frame);
}
// ABI-INTEROP: nativeGatherPendingTransactions
extern "C" void* native_blast_buffer_queue_gather_pending_transactions(void* pointer, int64_t frame) {
    android::sp<android::BLASTBufferQueue> queue = static_cast<android::BLASTBufferQueue*>(pointer);
    return queue->gatherPendingTransactions(frame);
}
// ABI-INTEROP: nativeClearSyncTransaction
extern "C" void native_blast_buffer_queue_clear_sync_transaction(void* pointer) {
    android::sp<android::BLASTBufferQueue> queue = static_cast<android::BLASTBufferQueue*>(pointer);
    queue->clearSyncTransaction();
}
// ABI-BLAST: android.graphics.BLASTBufferQueue#setTransactionHangCallback(TransactionHangCallback)
extern "C" void native_blast_buffer_queue_set_transaction_hang_callback(
        void* pointer, const NativeBlastHangCallback* callback) {
    android::sp<android::BLASTBufferQueue> queue =
            static_cast<android::BLASTBufferQueue*>(pointer);
    if (callback == nullptr) {
        queue->setTransactionHangCallback(nullptr);
    } else {
        auto holder = std::make_shared<BlastCallbackLease<NativeBlastHangCallback>>(*callback);
        queue->setTransactionHangCallback([holder](const std::string& reason) {
            NativeBlastHangFailure failure{nullptr, nullptr};
            holder->callback.invoke(holder->callback.context, reason.c_str(), &failure);
            dieIfBlastHangException(failure);
        });
    }
}
