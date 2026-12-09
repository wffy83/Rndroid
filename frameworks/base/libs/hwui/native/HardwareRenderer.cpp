/* SPDX-License-Identifier: Apache-2.0 */
#include "include/native_hwui_renderer.h"
 #include "../jni/NativeBitmap.h"
 #include "../hwui/Bitmap.h"
 #include "../DeferredLayerUpdater.h"
#include "../renderthread/RenderProxy.h"
#include "../renderthread/RenderThread.h"
#include "../DeviceInfo.h"
#include "../Properties.h"
#include "../RootRenderNode.h"
#include "../FrameMetricsObserver.h"
#include "../pipeline/skia/ShaderCache.h"
#include <private/EGL/cache.h>
#include <minikin/Layout.h>
#include <atomic>
#include <memory>
#include <unistd.h>
#include <utils/Trace.h>
#include <gui/TraceUtils.h>
#include <vector>
#include <algorithm>
#include <android/native_window.h>

namespace {
// HardwareRenderer.sDensityDpi belongs to this shared HWUI owner, not ActivityThread.
std::atomic<int> sReportedDensityDpi{0};
// Bitmap.sDefaultDensity; inherited across the original Zygote fork with libhwui.
std::atomic<int> sBitmapDefaultDensity{-1};
}

void native_hwui_set_rt_animations_enabled(bool enabled) {
    // Same original branch: an existing RenderThread receives its queue operation;
    // otherwise RenderProxy writes the original Properties field without starting a thread.
    android::uirenderer::renderthread::RenderProxy::setRtAnimationsEnabled(enabled);
}

// ABI-INTEROP: original android_graphics_HardwareRenderer.cpp
// android_view_ThreadedRenderer_preload -> RenderProxy::preload.
void native_hwui_hardware_renderer_preload() {
    android::uirenderer::renderthread::RenderProxy::preload();
}

// ABI-INTEROP: android_view_ThreadedRenderer_trimMemory
void native_hwui_hardware_renderer_trim_memory(int level) {
    android::uirenderer::renderthread::RenderProxy::trimMemory(level);
}

// ABI-INTEROP: android_view_ThreadedRenderer_setupShadersDiskCache.
// The original EGL and Skia owners copy both names; no Context or path is retained here.
void native_hwui_hardware_renderer_setup_shader_disk_cache(const char* eglPath, const char* skiaPath) {
    android::egl_set_cache_filename(eglPath);
    android::uirenderer::skiapipeline::ShaderCache::get().setFilename(skiaPath);
}

void native_hwui_send_device_density_for_debugging(int density_dpi) {
    if (density_dpi != 0 && sReportedDensityDpi.exchange(density_dpi) != density_dpi) {
        // Original nSetDisplayDensityDpi in android_graphics_HardwareRenderer.cpp.
        android::uirenderer::DeviceInfo::setDensity(density_dpi / 160.0f);
    }
}

void native_hwui_free_text_layout_caches(void) {
    minikin::Layout::purgeCaches();
}

void native_bitmap_set_default_density(int density_dpi) {
    sBitmapDefaultDensity.store(density_dpi);
}

// Bitmap's original ctor/getDefaultDensity shares the same class field that
// ConfigurationController writes; the Rust ctor resolves DENSITY_DEVICE only
// if this original field is still negative, then uses the existing setter.
// ABI-INTEROP: createBitmap
extern "C" __attribute__((visibility("default"))) int32_t native_bitmap_default_density_value() {
    return sBitmapDefaultDensity.load();
}

using android::uirenderer::Properties;
using android::uirenderer::RootRenderNode;
using android::uirenderer::ContextFactoryImpl;
using android::uirenderer::renderthread::RenderProxy;
using android::TraceUtils;

/* Original TextureLayer consumer operations on the same RenderProxy. */
// ABI-INTEROP: android_view_ThreadedRenderer_createTextureLayer
void* native_hwui_hardware_renderer_create_texture_layer(void* proxy) {
    return static_cast<RenderProxy*>(proxy)->createTextureLayer();
}
// ABI-INTEROP: android_view_ThreadedRenderer_pushLayerUpdate
void native_hwui_hardware_renderer_push_layer_update(void* proxy, void* layer) {
    static_cast<RenderProxy*>(proxy)->pushLayerUpdate(static_cast<android::uirenderer::DeferredLayerUpdater*>(layer));
}
// ABI-INTEROP: android_view_ThreadedRenderer_cancelLayerUpdate
void native_hwui_hardware_renderer_cancel_layer_update(void* proxy, void* layer) {
    static_cast<RenderProxy*>(proxy)->cancelLayerUpdate(static_cast<android::uirenderer::DeferredLayerUpdater*>(layer));
}
// ABI-INTEROP: android_view_ThreadedRenderer_detachSurfaceTexture
void native_hwui_hardware_renderer_detach_surface_texture(void* proxy, void* layer) {
    static_cast<RenderProxy*>(proxy)->detachSurfaceTexture(static_cast<android::uirenderer::DeferredLayerUpdater*>(layer));
}
// ABI-INTEROP: android_view_ThreadedRenderer_copyLayerInto
bool native_hwui_hardware_renderer_copy_layer_into(void* proxy, void* layer, void* peer) {
    SkBitmap bitmap;
    native_bitmap_peer_bitmap(peer)->getSkBitmap(&bitmap);
    return static_cast<RenderProxy*>(proxy)->copyLayerInto(
        static_cast<android::uirenderer::DeferredLayerUpdater*>(layer), bitmap,
        native_bitmap_peer_pixel_mutex(peer));
}


// ABI-INTEROP: original HardwareRenderer nSetContextPriority.
void native_hwui_set_context_priority(int priority) {
    Properties::contextPriority = priority;
}

// ABI-INTEROP: original nRegisterAnimatingRenderNode, same RootRenderNode authority.
void native_hwui_hardware_renderer_register_animating_node(void* root, void* node) {
    static_cast<RootRenderNode*>(root)->attachAnimatingNode(static_cast<android::uirenderer::RenderNode*>(node));
}
// Original nRegisterVectorDrawableAnimator; RootRenderNode keeps its native sp.
void native_hwui_hardware_renderer_register_vector_drawable_animator(void* root, void* animator) {
    static_cast<RootRenderNode*>(root)->addVectorDrawableAnimator(
            static_cast<android::uirenderer::PropertyValuesAnimatorSet*>(animator));
}

// ABI-INTEROP: original nSetSurface / ANativeWindow_fromSurface result is caller-leased.
void native_hwui_hardware_renderer_set_surface(void* value, void* borrowedWindow, bool discardBuffer) {
    auto* proxy = static_cast<RenderProxy*>(value);
    bool enableTimeout = true;
    if (discardBuffer) {
        enableTimeout = false;
        proxy->setSwapBehavior(android::uirenderer::renderthread::SwapBehavior::kSwap_discardBuffer);
    }
    proxy->setSurface(static_cast<ANativeWindow*>(borrowedWindow), enableTimeout);
}
// ABI-INTEROP: original nAllocateBuffers.
void native_hwui_hardware_renderer_allocate_buffers(void* value) {
    static_cast<RenderProxy*>(value)->allocateBuffers();
}
// ABI-INTEROP: original nSetStopped.
void native_hwui_hardware_renderer_set_stopped(void* value, bool stopped) {
    static_cast<RenderProxy*>(value)->setStopped(stopped);
}
// ABI-INTEROP: original nPause / nIsDrawingEnabled, same mature HWUI owners.
bool native_hwui_hardware_renderer_pause(void* value) {
    return static_cast<RenderProxy*>(value)->pause();
}
bool native_hwui_hardware_renderer_is_drawing_enabled() {
    return Properties::isDrawingEnabled();
}
// ABI-INTEROP: original nFence. Does not borrow final proxy-retirement privilege.
void native_hwui_hardware_renderer_fence(void* value) {
    static_cast<RenderProxy*>(value)->fence();
}
// ABI-INTEROP: original nSetTargetSdrHdrRatio / nForceDrawNextFrame.
void native_hwui_hardware_renderer_set_target_hdr_sdr_ratio(void* value, float ratio) {
    static_cast<RenderProxy*>(value)->setRenderSdrHdrRatio(ratio);
}
void native_hwui_hardware_renderer_force_draw_next_frame(void* value) {
    static_cast<RenderProxy*>(value)->forceDrawNextFrame();
}
// ABI-INTEROP: original nSyncAndDrawFrame.
int32_t native_hwui_hardware_renderer_sync_and_draw_frame(void* value, const int64_t* frame, size_t length) {
    LOG_ALWAYS_FATAL_IF(length != android::uirenderer::UI_THREAD_FRAME_INFO_SIZE,
                       "Mismatched size expectations, given %zu expected %zu", length,
                       android::uirenderer::UI_THREAD_FRAME_INFO_SIZE);
    auto* proxy = static_cast<RenderProxy*>(value);
    std::copy_n(frame, length, proxy->frameInfo());
    return proxy->syncAndDrawFrame();
}

namespace {
thread_local unsigned sNativeFrameLeaseReleaseDepth = 0;
struct NativeFrameLeaseReleaseScope {
    NativeFrameLeaseReleaseScope() { ++sNativeFrameLeaseReleaseDepth; }
    ~NativeFrameLeaseReleaseScope() { --sNativeFrameLeaseReleaseDepth; }
};

using android::uirenderer::CallbackResult;
using android::uirenderer::renderthread::FrameCallbackResult;
using android::uirenderer::renderthread::FrameCallbackSnapshot;

class NativeFrameCommit final {
public:
    explicit NativeFrameCommit(const NativeHwuiFrameCommitReference& owned) : mCallback(owned) {}
    ~NativeFrameCommit() { releaseObject(); }
    CallbackResult onFrameCommit(bool produced) {
        CallbackResult result;
        if (mCallback.context != nullptr) {
            NativeFrameLeaseReleaseScope callbackScope;
            ATRACE_FORMAT("frameCommit success=%d", produced);
            result = CallbackResult(mCallback.invoke(mCallback.context, produced),
                                    mCallback.release_error, mCallback.report_error);
            releaseObject(); // original one-shot release after call, before completion/report
        }
        return result;
    }
private:
    NativeHwuiFrameCommitReference mCallback;
    void releaseObject() {
        if (mCallback.context != nullptr) {
            const void* context = std::exchange(mCallback.context, nullptr);
            NativeFrameLeaseReleaseScope releaseScope;
            mCallback.release(context);
        }
    }
};

class NativeFrameDrawingCallable final {
    struct Adopt {};
public:
    explicit NativeFrameDrawingCallable(const NativeHwuiFrameDrawingReference& borrowed)
          : mCallback(borrowed) { mCallback.retain(mCallback.context); }
    NativeFrameDrawingCallable(const NativeHwuiFrameDrawingReference& owned, Adopt)
          : mCallback(owned) {}
    NativeFrameDrawingCallable(const NativeFrameDrawingCallable&) = delete;
    NativeFrameDrawingCallable& operator=(const NativeFrameDrawingCallable&) = delete;
    ~NativeFrameDrawingCallable() {
        if (const void* context = std::exchange(mCallback.context, nullptr)) {
            NativeFrameLeaseReleaseScope releaseScope;
            mCallback.release(context);
        }
    }
    FrameCallbackSnapshot snapshot() {
        FrameCallbackSnapshot result;
        NativeFrameLeaseReleaseScope callbackScope;
        const void* outward = nullptr;
        if (void* failure = mCallback.outward(mCallback.context, &outward)) {
            result.failure = CallbackResult(failure, mCallback.release_error, mCallback.report_error);
            return result;
        }
        auto reference = mCallback;
        reference.context = outward;
        auto callback = std::make_shared<NativeFrameDrawingCallable>(reference, Adopt{});
        result.invoke = [callback](int32_t sync, int64_t frame) {
            return callback->invoke(sync, frame);
        };
        return result;
    }
private:
    FrameCallbackResult invoke(int32_t syncResult, int64_t frame) {
        FrameCallbackResult result;
        NativeFrameLeaseReleaseScope callbackScope;
        NativeHwuiFrameCommitReference commit{};
        if (void* failure = mCallback.invoke(mCallback.context, syncResult, frame, &commit)) {
            result.failure = CallbackResult(failure, mCallback.release_error, mCallback.report_error);
            return result;
        }
        if (commit.context != nullptr) {
            auto wrapper = std::make_shared<NativeFrameCommit>(commit);
            result.commit = [wrapper](bool produced) { return wrapper->onFrameCommit(produced); };
        }
        return result;
    }
    NativeHwuiFrameDrawingReference mCallback;
};

// Same independent nested WebViewOverlayProvider object as the original
// GlobalRef: these two slots do not retain their outer ThreadedRenderer/Root.
// The mature RenderProxy queue and CanvasContext own all copies/replacements.
class NativeOverlayPrepare final {
public:
    explicit NativeOverlayPrepare(const NativeHwuiOverlayPrepareReference& owned)
            : mCallback(owned) {}
    ~NativeOverlayPrepare() {
        NativeFrameLeaseReleaseScope releaseScope;
        mCallback.release(mCallback.context);
    }
    void prepare(CallbackResult& result) {
        NativeFrameLeaseReleaseScope callbackScope;
        void* failure = mCallback.invoke(mCallback.context);
        if (failure != nullptr) result = CallbackResult(failure, mCallback.release_error, mCallback.report_error);
    }
private:
    NativeHwuiOverlayPrepareReference mCallback;
};
class NativeOverlayMerge final {
public:
    explicit NativeOverlayMerge(const NativeHwuiOverlayMergeReference& owned)
            : mCallback(owned) {}
    ~NativeOverlayMerge() {
        NativeFrameLeaseReleaseScope releaseScope;
        mCallback.release(mCallback.context);
    }
    bool merge(int64_t transaction, int64_t surface, int64_t frame, CallbackResult& outcome) {
        NativeFrameLeaseReleaseScope callbackScope;
        bool result = false;
        void* failure = mCallback.invoke(mCallback.context,
                reinterpret_cast<void*>(transaction), reinterpret_cast<void*>(surface), frame, &result);
        if (failure != nullptr) outcome = CallbackResult(failure, mCallback.release_error, mCallback.report_error);
        return result;
    }
private:
    NativeHwuiOverlayMergeReference mCallback;
};
}

// ABI-INTEROP: original nSetASurfaceTransactionCallback and independent
// nSetPrepareSurfaceControlForWebviewCallback. No callback is replayed here.
void native_hwui_hardware_renderer_set_a_surface_transaction_callback(void* value,
        const NativeHwuiOverlayMergeReference* callback) {
    auto* proxy = static_cast<RenderProxy*>(value);
    if (callback == nullptr) {
        proxy->setASurfaceTransactionCallback(nullptr);
    } else {
        auto lease = std::make_shared<NativeOverlayMerge>(*callback);
        proxy->setASurfaceTransactionCallback([lease](int64_t transaction, int64_t surface, int64_t frame, CallbackResult& result) {
            return lease->merge(transaction, surface, frame, result);
        });
    }
}
void native_hwui_hardware_renderer_set_prepare_surface_control_for_webview_callback(void* value,
        const NativeHwuiOverlayPrepareReference* callback) {
    auto* proxy = static_cast<RenderProxy*>(value);
    if (callback == nullptr) {
        proxy->setPrepareSurfaceControlForWebviewCallback(nullptr);
    } else {
        auto lease = std::make_shared<NativeOverlayPrepare>(*callback);
        proxy->setPrepareSurfaceControlForWebviewCallback([lease](CallbackResult& result) { lease->prepare(result); });
    }
}

// ABI-INTEROP: original android_view_ThreadedRenderer_setFrameCallback.
void native_hwui_hardware_renderer_set_frame_callback(void* value,
        const NativeHwuiFrameDrawingReference* callback) {
    auto* proxy = static_cast<RenderProxy*>(value);
    if (callback == nullptr) {
        proxy->setNativeFrameCallback(nullptr);
    } else {
        auto source = std::make_shared<NativeFrameDrawingCallable>(*callback);
        proxy->setNativeFrameCallback([source] { return source->snapshot(); });
    }
}


namespace {
class NativeRootErrorReporter final : public android::uirenderer::ErrorHandler {
public:
    explicit NativeRootErrorReporter(const NativeHwuiErrorHandlerReference& callback)
            : mCallback(callback) {}

    void onError(const std::string& message, android::uirenderer::CallbackResult& result) override {
        std::vector<uint16_t> units;
        // Original NewStringUTF input is the generated native message, including
        // getName's Android modified UTF-8. Decode long NUL and unpaired units;
        // a valid four-byte pair produces the original two UTF-16 code units.
        const auto* cursor = reinterpret_cast<const uint8_t*>(message.c_str());
        while (*cursor != 0) {
            uint32_t value = *cursor++;
            if ((value & 0xe0) == 0xc0) {
                value = ((value & 0x1f) << 6) | (*cursor++ & 0x3f);
            } else if ((value & 0xf0) == 0xe0) {
                value = ((value & 0x0f) << 12) | ((*cursor & 0x3f) << 6)
                        | (cursor[1] & 0x3f);
                cursor += 2;
            } else if ((value & 0xf8) == 0xf0) {
                value = ((value & 7) << 18) | ((*cursor & 0x3f) << 12)
                        | ((cursor[1] & 0x3f) << 6) | (cursor[2] & 0x3f);
                cursor += 3;
            }
            if (value > 0xffff) {
                value -= 0x10000;
                units.push_back(static_cast<uint16_t>(0xd800 | (value >> 10)));
                units.push_back(static_cast<uint16_t>(0xdc00 | (value & 0x3ff)));
            } else {
                units.push_back(static_cast<uint16_t>(value));
            }
        }
        // Construct message first, then warn/release the previous operation error before
        // creating the replacement. Rendering continues; only its completed task reports.
        mCallback.discard_error(result.take());
        result = android::uirenderer::CallbackResult(
                mCallback.on_error(units.data(), units.size()),
                mCallback.release_error, mCallback.report_error);
    }
private:
    const NativeHwuiErrorHandlerReference mCallback;
};
void* releaseRootRenderNode(void* value, bool retireFields) {
    auto* root = static_cast<RootRenderNode*>(value);
    android::uirenderer::CallbackResult result;
    if (retireFields) root->retireNativeFields(result);
    root->decStrong(nullptr);
    return result.take();
}
}

// ABI-INTEROP: android_view_ThreadedRenderer_createRootRenderNode
NativeRenderNodeInstance native_hwui_hardware_renderer_create_root_render_node(
        const NativeHwuiErrorHandlerReference* callback) {
    auto* node = new RootRenderNode(std::make_unique<NativeRootErrorReporter>(*callback));
    node->incStrong(nullptr);
    node->setName("RootRenderNode");
    return {node, releaseRootRenderNode, RootRenderNode::bindNativeData};
}

// ABI-INTEROP: android_view_ThreadedRenderer_setDebuggingEnabled
void native_hwui_hardware_renderer_set_debugging_enabled(bool enabled) {
    Properties::debuggingEnabled = enabled;
}

// ABI-INTEROP: android_view_ThreadedRenderer_setIsSystemOrPersistent
void native_hwui_hardware_renderer_set_is_system_or_persistent(bool enabled) {
    Properties::setIsSystemOrPersistent(enabled);
}

// ABI-INTEROP: android_view_ThreadedRenderer_createProxy
void* native_hwui_hardware_renderer_create_proxy(bool translucent, void* root) {
    auto* node = static_cast<RootRenderNode*>(root);
    ContextFactoryImpl factory(node);
    return new RenderProxy(translucent, node, &factory);
}

// ABI-INTEROP: android_view_ThreadedRenderer_setName
void native_hwui_hardware_renderer_set_name(
        void* value, const uint16_t* name, size_t length, bool present) {
    auto* proxy = static_cast<RenderProxy*>(value);
    // GetStringUTFChars(null) returns null in this API-34 tree. The original
    // RenderProxy consumes that same native null; no new Java exception is added.
    if (!present) {
        proxy->setName(nullptr);
        return;
    }
    // Same JNI API-34 String encoding: long NUL, four-byte surrogate pairs,
    // unchanged unpaired surrogate units. Not lossy UTF-8 or a new text owner.
    auto convert = [&](auto append) {
        for (size_t i = 0; i < length; ++i) {
            uint32_t unit = name[i];
            if (unit >= 0xd800 && unit <= 0xdbff && i + 1 < length
                    && name[i + 1] >= 0xdc00 && name[i + 1] <= 0xdfff) {
                unit = 0x10000 + ((unit - 0xd800) << 10) + (name[++i] - 0xdc00);
            }
            if (unit != 0 && unit < 0x80) {
                append(static_cast<char>(unit));
            } else if (unit < 0x800) {
                append(static_cast<char>(0xc0 | (unit >> 6)));
                append(static_cast<char>(0x80 | (unit & 0x3f)));
            } else if (unit < 0x10000) {
                append(static_cast<char>(0xe0 | (unit >> 12)));
                append(static_cast<char>(0x80 | ((unit >> 6) & 0x3f)));
                append(static_cast<char>(0x80 | (unit & 0x3f)));
            } else {
                append(static_cast<char>(0xf0 | (unit >> 18)));
                append(static_cast<char>(0x80 | ((unit >> 12) & 0x3f)));
                append(static_cast<char>(0x80 | ((unit >> 6) & 0x3f)));
                append(static_cast<char>(0x80 | (unit & 0x3f)));
            }
        }
    };
    size_t byte_count = 0;
    convert([&](char) { ++byte_count; });
    std::unique_ptr<char[]> text(new char[byte_count + 1]);
    char* output = text.get();
    convert([&](char unit) { *output++ = unit; });
    *output = '\0';
    // Original RT runSync completes before ReleaseStringUTFChars frees the array.
    proxy->setName(text.get());
}

// ABI-INTEROP: android_view_ThreadedRenderer_getRenderThreadTid
int32_t native_hwui_hardware_renderer_get_render_thread_tid(void* value) {
    return static_cast<RenderProxy*>(value)->getRenderThreadTid();
}

// ABI-INTEROP: android_view_ThreadedRenderer_rotateProcessStatsBuffer
void native_hwui_hardware_renderer_rotate_process_stats_buffer(void) {
    RenderProxy::rotateProcessStatsBuffer();
}

// ABI-INTEROP: android_view_ThreadedRenderer_setProcessStatsBuffer
void native_hwui_hardware_renderer_set_process_stats_buffer(int32_t fd) {
    RenderProxy::setProcessStatsBuffer(fd);
}

// ABI-INTEROP: android_view_ThreadedRenderer_setIsHighEndGfx
void native_hwui_hardware_renderer_set_is_high_end_gfx(bool enabled) {
    Properties::setIsHighEndGfx(enabled);
}

// ABI-INTEROP: android_view_ThreadedRenderer_setIsLowRam
void native_hwui_hardware_renderer_set_is_low_ram(bool enabled) {
    Properties::setIsLowRam(enabled);
}

// ABI-INTEROP: android_view_ThreadedRenderer_setIsolatedProcess
void native_hwui_hardware_renderer_set_isolated(bool enabled) {
    Properties::isolatedProcess = enabled;
}

// ABI-INTEROP: android_view_ThreadedRenderer_initDisplayInfo
void native_hwui_hardware_renderer_init_display_info(int32_t width, int32_t height,
        float refresh_rate, int32_t wide_color_dataspace, int64_t app_vsync_offset,
        int64_t presentation_deadline, bool support_fp16, bool support_mixed_color_spaces) {
    using android::uirenderer::DeviceInfo;
    DeviceInfo::setWidth(width);
    DeviceInfo::setHeight(height);
    DeviceInfo::setRefreshRate(refresh_rate);
    DeviceInfo::setWideColorDataspace(static_cast<ADataSpace>(wide_color_dataspace));
    DeviceInfo::setAppVsyncOffsetNanos(app_vsync_offset);
    DeviceInfo::setPresentationDeadlineNanos(presentation_deadline);
    DeviceInfo::setSupportFp16ForHdr(support_fp16);
    DeviceInfo::setSupportMixedColorSpaces(support_mixed_color_spaces);
}

// ABI-INTEROP: android_view_ThreadedRenderer_notifyFramePending
void native_hwui_hardware_renderer_notify_frame_pending(void* value) {
    static_cast<RenderProxy*>(value)->notifyFramePending();
}

// ABI-INTEROP: android_view_ThreadedRenderer_notifyExpensiveFrame
extern "C" void native_hwui_hardware_renderer_notify_expensive_frame(void* value) {
    static_cast<RenderProxy*>(value)->notifyExpensiveFrame();
}

// ABI-INTEROP: android_view_ThreadedRenderer_notifyCallbackPending
void native_hwui_hardware_renderer_notify_callback_pending(void* value) {
    static_cast<RenderProxy*>(value)->notifyCallbackPending();
}

// ABI-INTEROP: android_view_ThreadedRenderer_setSurfaceControl
void native_hwui_hardware_renderer_set_surface_control(void* value, void* surface_control) {
    static_cast<RenderProxy*>(value)->setSurfaceControl(
            reinterpret_cast<ASurfaceControl*>(surface_control));
}

// ABI-INTEROP: android_view_ThreadedRenderer_addObserver
void native_hwui_hardware_renderer_add_observer(void* value, void* observer) {
    static_cast<RenderProxy*>(value)->addFrameMetricsObserver(
            static_cast<android::uirenderer::FrameMetricsObserver*>(observer));
}

// ABI-INTEROP: android_view_ThreadedRenderer_removeObserver
void native_hwui_hardware_renderer_remove_observer(void* value, void* observer) {
    static_cast<RenderProxy*>(value)->removeFrameMetricsObserver(
            static_cast<android::uirenderer::FrameMetricsObserver*>(observer));
}

// ABI-INTEROP: android_view_ThreadedRenderer_setHighContrastText
void native_hwui_hardware_renderer_set_high_contrast_text(bool enabled) {
    Properties::enableHighContrastText = enabled;
}

// ABI-INTEROP: android_view_ThreadedRenderer_deleteProxy
void native_hwui_hardware_renderer_delete_proxy(void* value, void* sameRoot) {
    auto* proxy = static_cast<RenderProxy*>(value);
    if (gettid() == proxy->getRenderThreadTid() || sNativeFrameLeaseReleaseDepth != 0) {
        // Frame callbacks execute in the original RT or its existing frame
        // worker. Neither may synchronously await RT, which can itself be
        // waiting for that worker's frame future. Post without any pool wait
        // or cleanup worker; this packet is after prior work on the same RT.
        proxy->deleteAfterFrameFence(static_cast<RootRenderNode*>(sameRoot));
    } else {
        // Ordinary caller and partial-constructor failures keep the original
        // synchronous RenderProxy destructor/fence, without starting a pool.
        delete proxy;
    }
}

// ABI-INTEROP: android_view_ThreadedRenderer_loadSystemProperties
bool native_hwui_hardware_renderer_load_system_properties(void* value) {
    return static_cast<RenderProxy*>(value)->loadSystemProperties();
}

// ABI-INTEROP: android_view_ThreadedRenderer_setOpaque
void native_hwui_hardware_renderer_set_opaque(void* value, bool opaque) {
    static_cast<RenderProxy*>(value)->setOpaque(opaque);
}

// ABI-INTEROP: android_view_ThreadedRenderer_setLightAlpha
void native_hwui_hardware_renderer_set_light_alpha(void* value, float ambient, float spot) {
    static_cast<RenderProxy*>(value)->setLightAlpha(
            (uint8_t) (255 * ambient), (uint8_t) (255 * spot));
}

// ABI-INTEROP: android_view_ThreadedRenderer_setLightGeometry
void native_hwui_hardware_renderer_set_light_geometry(
        void* value, float x, float y, float z, float radius) {
    static_cast<RenderProxy*>(value)->setLightGeometry(
            (android::uirenderer::Vector3){x, y, z}, radius);
}

// ABI-INTEROP: android_view_ThreadedRenderer_setColorMode
float native_hwui_hardware_renderer_set_color_mode(void* value, int32_t mode) {
    return static_cast<RenderProxy*>(value)->setColorMode(
            static_cast<android::uirenderer::ColorMode>(mode));
}

// ABI-INTEROP: android_view_ThreadedRenderer_setForceDark
void native_hwui_hardware_renderer_set_force_dark(void* value, bool enabled) {
    static_cast<RenderProxy*>(value)->setForceDark(enabled);
}

// ABI-INTEROP: android_view_ThreadedRenderer_isWebViewOverlaysEnabled
bool native_hwui_hardware_renderer_is_webview_overlays_enabled(void) {
    return Properties::enableWebViewOverlays;
}

// ABI-INTEROP: android_view_ThreadedRenderer_destroy
void* native_hwui_hardware_renderer_destroy(void* value, void* root) {
    android::uirenderer::CallbackResult result;
    static_cast<RootRenderNode*>(root)->destroy(result);
    // A pending JNI exception never skipped this second original native call.
    // Its RT task owns/reports its own result; only UI work returns to this caller.
    static_cast<RenderProxy*>(value)->destroy();
    return result.take();
}

// ABI-INTEROP: android_view_ThreadedRenderer_destroyHardwareResources
void native_hwui_hardware_renderer_destroy_hardware_resources(void* value) {
    static_cast<RenderProxy*>(value)->destroyHardwareResources();
}
