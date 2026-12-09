// Copyright (C) 2010 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
// Original SurfaceTexture JNI language-state carrier; mature queue/GL code stays in libgui.
#define LOG_TAG "SurfaceTexture"
#include "native_surface_texture.h"
#include <EGL/egl.h>
#include <EGL/eglext.h>
#include <GLES2/gl2.h>
#include <GLES2/gl2ext.h>
#include <gui/BufferQueue.h>
#include <surfacetexture/SurfaceTexture.h>
#include <surfacetexture/surface_texture_platform.h>
#include <cutils/atomic.h>
#include <utils/Log.h>
#include <utils/String8.h>
#include <unistd.h>
#include <cstdint>
#include <memory>

using namespace android;
namespace {
struct WeakPost {
    void* weak;
    void (*post)(void*);
    void (*release)(void*);
    ~WeakPost() { release(weak); }
};
class NativeSurfaceTextureContext : public SurfaceTexture::FrameAvailableListener {
public:
    explicit NativeSurfaceTextureContext(WeakPost* post) : callback(post) {}
    ~NativeSurfaceTextureContext() override { delete callback; }
    void onFrameAvailable(const BufferItem&) override {
        callback->post(callback->weak);
    }
private:
    WeakPost* callback;
};
struct NativeSurfaceTexture {
    sp<SurfaceTexture> consumer;
    sp<IGraphicBufferProducer> producer;
    sp<SurfaceTexture::FrameAvailableListener> listener;
};
static bool isProtectedContext() {
    EGLDisplay dpy = eglGetCurrentDisplay();
    EGLContext ctx = eglGetCurrentContext();
    if (dpy == EGL_NO_DISPLAY || ctx == EGL_NO_CONTEXT) return false;
    EGLint isProtected = EGL_FALSE;
    eglQueryContext(dpy, ctx, EGL_PROTECTED_CONTENT_EXT, &isProtected);
    return isProtected;
}
static int32_t createProcessUniqueId() {
    static volatile int32_t globalCounter = 0;
    return android_atomic_inc(&globalCounter);
}
static const NativeSurfaceTexture* holder(const void* value) {
    return static_cast<const NativeSurfaceTexture*>(value);
}
}
// ABI-INTEROP: SurfaceTexture_init
extern "C" void* native_surface_texture_create(bool detached, int32_t texName, bool single,
        void* weak, void (*post)(void*), void (*release)(void*)) {
    std::unique_ptr<WeakPost> callback(new WeakPost {weak, post, release});
    sp<IGraphicBufferProducer> producer;
    sp<IGraphicBufferConsumer> consumer;
    BufferQueue::createBufferQueue(&producer, &consumer);
    if (single) consumer->setMaxBufferCount(1);
    sp<SurfaceTexture> surfaceTexture;
    if (detached) surfaceTexture = new SurfaceTexture(consumer, GL_TEXTURE_EXTERNAL_OES, true, !single);
    else surfaceTexture = new SurfaceTexture(consumer, texName, GL_TEXTURE_EXTERNAL_OES, true, !single);
    if (!surfaceTexture) return nullptr;
    surfaceTexture->setName(String8::format("SurfaceTexture-%d-%d-%d",
            detached ? 0 : texName, getpid(), createProcessUniqueId()));
    consumer->setConsumerIsProtected(isProtectedContext());
    sp<SurfaceTexture::FrameAvailableListener> context(new NativeSurfaceTextureContext(callback.release()));
    surfaceTexture->setFrameAvailableListener(context);
    return new NativeSurfaceTexture {surfaceTexture, producer, context};
}
// ABI-INTEROP: SurfaceTexture_finalize
extern "C" void native_surface_texture_finalize(void* value) {
    auto* state = static_cast<NativeSurfaceTexture*>(value);
    sp<SurfaceTexture> surfaceTexture(state->consumer);
    surfaceTexture->setFrameAvailableListener(nullptr);
    // The three independent original roots clear in their original order.
    state->listener.clear(); state->consumer.clear(); state->producer.clear();
    delete state;
}
// ABI-INTEROP: SurfaceTexture_setDefaultBufferSize
extern "C" void native_surface_texture_set_default_size(const void* value, int32_t width, int32_t height) {
    holder(value)->consumer->setDefaultBufferSize(width, height);
}
// ABI-INTEROP: SurfaceTexture_updateTexImage
extern "C" int32_t native_surface_texture_update(const void* value) { return holder(value)->consumer->updateTexImage(); }
// ABI-INTEROP: SurfaceTexture_releaseTexImage
extern "C" int32_t native_surface_texture_release_image(const void* value) { return holder(value)->consumer->releaseTexImage(); }
// ABI-INTEROP: SurfaceTexture_detachFromGLContext
extern "C" int32_t native_surface_texture_detach(const void* value) { return holder(value)->consumer->detachFromContext(); }
// ABI-INTEROP: SurfaceTexture_attachToGLContext
extern "C" int32_t native_surface_texture_attach(const void* value, int32_t name) { return holder(value)->consumer->attachToContext(static_cast<GLuint>(name)); }
// ABI-INTEROP: SurfaceTexture_getTransformMatrix
extern "C" void native_surface_texture_matrix(const void* value, float* matrix) { holder(value)->consumer->getTransformMatrix(matrix); }
// ABI-INTEROP: SurfaceTexture_getTimestamp
extern "C" int64_t native_surface_texture_timestamp(const void* value) { return holder(value)->consumer->getTimestamp(); }
// ABI-INTEROP: SurfaceTexture_getDataSpace
extern "C" int32_t native_surface_texture_data_space(const void* value) { return holder(value)->consumer->getCurrentDataSpace(); }
// ABI-INTEROP: SurfaceTexture_release
extern "C" void native_surface_texture_abandon(const void* value) { holder(value)->consumer->abandon(); }
// ABI-INTEROP: SurfaceTexture_isReleased
extern "C" bool native_surface_texture_is_abandoned(const void* value) { return holder(value)->consumer->isAbandoned(); }
// ABI-INTEROP: SurfaceTexture_getProducer
extern "C" void* native_surface_texture_borrow_producer(const void* value) { return holder(value)->producer.get(); }
// ABI-INTEROP: ASurfaceTexture_fromSurfaceTexture
extern "C" void* native_surface_texture_acquire_ndk(const void* value) {
    auto* state = holder(value);
    return android::ASurfaceTexture_fromNative(state->consumer, state->producer);
}
