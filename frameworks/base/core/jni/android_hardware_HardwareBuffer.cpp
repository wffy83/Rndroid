/*
 * Copyright (C) 2017 The Android Open Source Project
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

#define LOG_TAG "HardwareBuffer"

#if !defined(NATIVE_ANDROID_RUNTIME)
#include "jni.h"
#include <nativehelper/JNIHelp.h>
#include "android_os_Parcel.h"
#include <android_runtime/android_graphics_GraphicBuffer.h>
#include <android_runtime/android_hardware_HardwareBuffer.h>
#include <android_runtime/AndroidRuntime.h>
#include <android_runtime/Log.h>
#include "core_jni_helpers.h"
#endif

#include <android/hardware_buffer.h>
#include <private/android/AHardwareBufferHelpers.h>

#include <binder/Parcel.h>
#include <android/binder_libbinder.h>
#include "../native/hardware_buffer/cpp/native_hardware_buffer.h"

#include <private/gui/ComposerService.h>
#include <ui/GraphicBuffer.h>
#include <ui/PixelFormat.h>

#include <hardware/gralloc1.h>
#include <grallocusage/GrallocUsageConversion.h>

#include <log/log.h>
#include <cstdint>
#include <unistd.h>

using namespace android;
namespace android {
uint32_t android_hardware_HardwareBuffer_convertFromPixelFormat(uint32_t);
uint32_t android_hardware_HardwareBuffer_convertToPixelFormat(uint32_t);
uint64_t android_hardware_HardwareBuffer_convertToGrallocUsageBits(uint64_t);
}

// ----------------------------------------------------------------------------
// Defines
// ----------------------------------------------------------------------------

// Debug
static constexpr bool kDebugGraphicBuffer = false;

// ----------------------------------------------------------------------------
// Types
// ----------------------------------------------------------------------------

#if !defined(NATIVE_ANDROID_RUNTIME)
static struct {
    jclass clazz;
    jfieldID mNativeObject;
    jmethodID ctor;
} gHardwareBufferClassInfo;
#endif

class GraphicBufferWrapper {
public:
    explicit GraphicBufferWrapper(const sp<GraphicBuffer>& buffer)
            : buffer(buffer) {}

    sp<GraphicBuffer> buffer;
};

// Native language edges below reuse this SAME wrapper and original factories.
// They are not AHardwareBuffer* / GraphicBuffer* layout reinterpretations.

// ----------------------------------------------------------------------------
// HardwareBuffer lifecycle
// ----------------------------------------------------------------------------

// Same original allocation body, shared by the old JNI wrapper and the Native
// language caller. Native never constructs a JNIEnv or forwards a Java call.
static GraphicBufferWrapper* createHardwareBuffer(int32_t width, int32_t height,
        int32_t format, int32_t layers, uint64_t usage) {

    // TODO: update createGraphicBuffer to take two 64-bit values.
    int pixelFormat = android_hardware_HardwareBuffer_convertToPixelFormat(format);
    if (pixelFormat == 0) {
        if (kDebugGraphicBuffer) {
            ALOGW("createGraphicBufferAlloc() invalid pixel format in HardwareBuffer.create()");
        }
        return nullptr;
    }

    uint64_t grallocUsage = AHardwareBuffer_convertToGrallocUsageBits(usage);
    sp<GraphicBuffer> buffer = new GraphicBuffer(width, height, pixelFormat, layers,
            grallocUsage, std::string("HardwareBuffer pid [") + std::to_string(getpid()) +"]");
    status_t error = buffer->initCheck();
    if (error != OK) {
        if (kDebugGraphicBuffer) {
            ALOGW("createGraphicBuffer() failed in HardwareBuffer.create()");
        }
        return nullptr;
    }

    GraphicBufferWrapper* wrapper = new GraphicBufferWrapper(buffer);
    return wrapper;
}

#if !defined(NATIVE_ANDROID_RUNTIME)
static jlong android_hardware_HardwareBuffer_create(JNIEnv*, jobject,
        jint width, jint height, jint format, jint layers, jlong usage) {
    return reinterpret_cast<jlong>(createHardwareBuffer(width,height,format,layers,usage));
}

static jlong android_hardware_HardwareBuffer_createFromGraphicBuffer(JNIEnv* env, jobject clazz, jobject graphicBuffer) {
    sp<GraphicBuffer> buffer(android_graphics_GraphicBuffer_getNativeGraphicsBuffer(env,
                                                                                    graphicBuffer));
    GraphicBufferWrapper* wrapper = new GraphicBufferWrapper(buffer);
    return reinterpret_cast<jlong>(wrapper);
}
#endif

static void destroyWrapper(GraphicBufferWrapper* wrapper) {
    delete wrapper;
}

#if !defined(NATIVE_ANDROID_RUNTIME)
static jlong android_hardware_HardwareBuffer_getNativeFinalizer(JNIEnv* env, jobject clazz) {
    return static_cast<jlong>(reinterpret_cast<uintptr_t>(&destroyWrapper));
}
#endif

static bool hardwareBufferIsSupported(int32_t width, int32_t height,
        int32_t format, int32_t layers, uint64_t usage) {

    AHardwareBuffer_Desc desc;
    desc.width = width;
    desc.height = height;
    desc.format = format;
    desc.layers = layers;
    desc.usage = usage;
    desc.stride = 0;
    desc.rfu0 = 0;
    desc.rfu1 = 0;
    return AHardwareBuffer_isSupported(&desc);
}

//----------------------------------------------------------------------------
// Accessors
// ----------------------------------------------------------------------------

static inline GraphicBuffer* GraphicBufferWrapper_to_GraphicBuffer(
        uintptr_t nativeObject) {
    return reinterpret_cast<GraphicBufferWrapper*>(nativeObject)->buffer.get();
}

#if !defined(NATIVE_ANDROID_RUNTIME)
static jboolean android_hardware_HardwareBuffer_isSupported(JNIEnv*, jobject,
        jint width, jint height, jint format, jint layers, jlong usage) {
    return hardwareBufferIsSupported(width,height,format,layers,usage);
}

static jint android_hardware_HardwareBuffer_getWidth(JNIEnv* env, jobject clazz,
    jlong nativeObject) {
    GraphicBuffer* buffer = GraphicBufferWrapper_to_GraphicBuffer(nativeObject);
    return static_cast<jint>(buffer->getWidth());
}

static jint android_hardware_HardwareBuffer_getHeight(JNIEnv* env,
    jobject clazz, jlong nativeObject) {
    GraphicBuffer* buffer = GraphicBufferWrapper_to_GraphicBuffer(nativeObject);
    return static_cast<jint>(buffer->getHeight());
}

static jint android_hardware_HardwareBuffer_getFormat(JNIEnv* env,
    jobject clazz, jlong nativeObject) {
    GraphicBuffer* buffer = GraphicBufferWrapper_to_GraphicBuffer(nativeObject);
    return static_cast<jint>(android_hardware_HardwareBuffer_convertFromPixelFormat(
            buffer->getPixelFormat()));
}

static jint android_hardware_HardwareBuffer_getLayers(JNIEnv* env,
    jobject clazz, jlong nativeObject) {
    GraphicBuffer* buffer = GraphicBufferWrapper_to_GraphicBuffer(nativeObject);
    return static_cast<jint>(buffer->getLayerCount());
}

static jlong android_hardware_HardwareBuffer_getUsage(JNIEnv* env,
    jobject clazz, jlong nativeObject) {
    GraphicBuffer* buffer = GraphicBufferWrapper_to_GraphicBuffer(nativeObject);
    return static_cast<jlong>(AHardwareBuffer_convertFromGrallocUsageBits(buffer->getUsage()));
}

static jlong android_hardware_HardwareBuffer_estimateSize(jlong nativeObject) {
    GraphicBuffer* buffer = GraphicBufferWrapper_to_GraphicBuffer(nativeObject);

    uint32_t bpp = bytesPerPixel(buffer->getPixelFormat());
    if (bpp == 0) {
        // If the pixel format is not recognized, use 1 as default.
        bpp = 1;
    }

    const uint32_t bufferStride =
            buffer->getStride() > 0 ? buffer->getStride() : buffer->getWidth();
    return static_cast<jlong>(static_cast<uint64_t>(buffer->getHeight() * bufferStride * bpp));
}

static jlong android_hardware_HardwareBuffer_getId(jlong nativeObject) {
    GraphicBuffer* buffer = GraphicBufferWrapper_to_GraphicBuffer(nativeObject);
    return static_cast<jlong>(buffer->getId());
}

// ----------------------------------------------------------------------------
// Serialization
// ----------------------------------------------------------------------------

static void android_hardware_HardwareBuffer_write(JNIEnv* env, jobject clazz,
        jlong nativeObject, jobject dest) {
    GraphicBuffer* buffer = GraphicBufferWrapper_to_GraphicBuffer(nativeObject);
    Parcel* parcel = parcelForJavaObject(env, dest);
    if (parcel) {
        parcel->write(*buffer);
    }
}

static jlong android_hardware_HardwareBuffer_read(JNIEnv* env, jobject clazz,
        jobject in) {
    Parcel* parcel = parcelForJavaObject(env, in);
    if (parcel) {
        sp<GraphicBuffer> buffer = new GraphicBuffer();
        parcel->read(*buffer);
        return reinterpret_cast<jlong>(new GraphicBufferWrapper(buffer));
    }

    return NULL;
}
#endif

// ABI-INTEROP: android_hardware_HardwareBuffer_create
extern "C" void* native_hardware_buffer_create(int32_t width, int32_t height,
        int32_t format, int32_t layers, uint64_t usage) {
    return createHardwareBuffer(width,height,format,layers,usage);
}
// ABI-INTEROP: android_hardware_HardwareBuffer_isSupported
extern "C" bool native_hardware_buffer_is_supported(int32_t width, int32_t height,
        int32_t format, int32_t layers, uint64_t usage) {
    return hardwareBufferIsSupported(width,height,format,layers,usage);
}
// ABI-INTEROP: android_hardware_HardwareBuffer_createFromGraphicBuffer
extern "C" void* native_hardware_buffer_from_graphic_buffer(void* graphic) {
    return new GraphicBufferWrapper(sp<GraphicBuffer>(static_cast<GraphicBuffer*>(graphic)));
}
// ABI-INTEROP: android_hardware_HardwareBuffer_createFromAHardwareBuffer
extern "C" void* native_hardware_buffer_from_ahardware_buffer(void* buffer) {
    return new GraphicBufferWrapper(AHardwareBuffer_to_GraphicBuffer(
            static_cast<AHardwareBuffer*>(buffer)));
}
// ABI-INTEROP: destroyWrapper
extern "C" void native_hardware_buffer_release(void* wrapper) {
    destroyWrapper(static_cast<GraphicBufferWrapper*>(wrapper));
}
// ABI-INTEROP: android_hardware_HardwareBuffer_getWidth
extern "C" int32_t native_hardware_buffer_width(const void* wrapper) {
    return GraphicBufferWrapper_to_GraphicBuffer(reinterpret_cast<uintptr_t>(wrapper))->getWidth();
}
// ABI-INTEROP: android_hardware_HardwareBuffer_getHeight
extern "C" int32_t native_hardware_buffer_height(const void* wrapper) {
    return GraphicBufferWrapper_to_GraphicBuffer(reinterpret_cast<uintptr_t>(wrapper))->getHeight();
}
// ABI-INTEROP: android_hardware_HardwareBuffer_getLayers
extern "C" int32_t native_hardware_buffer_layers(const void* wrapper) {
    return GraphicBufferWrapper_to_GraphicBuffer(reinterpret_cast<uintptr_t>(wrapper))->getLayerCount();
}
// ABI-INTEROP: android_hardware_HardwareBuffer_getFormat
extern "C" int32_t native_hardware_buffer_format(const void* wrapper) {
    return android_hardware_HardwareBuffer_convertFromPixelFormat(
        GraphicBufferWrapper_to_GraphicBuffer(reinterpret_cast<uintptr_t>(wrapper))->getPixelFormat());
}
// ABI-INTEROP: android_hardware_HardwareBuffer_getUsage
extern "C" uint64_t native_hardware_buffer_usage(const void* wrapper) {
    return AHardwareBuffer_convertFromGrallocUsageBits(
        GraphicBufferWrapper_to_GraphicBuffer(reinterpret_cast<uintptr_t>(wrapper))->getUsage());
}
// ABI-INTEROP: android_hardware_HardwareBuffer_getId
extern "C" uint64_t native_hardware_buffer_id(const void* wrapper) {
    return GraphicBufferWrapper_to_GraphicBuffer(reinterpret_cast<uintptr_t>(wrapper))->getId();
}
// ABI-INTEROP: android_hardware_HardwareBuffer_getNativeHardwareBuffer
extern "C" void* native_hardware_buffer_borrow_ahardware_buffer(const void* wrapper) {
    return AHardwareBuffer_from_GraphicBuffer(GraphicBufferWrapper_to_GraphicBuffer(
            reinterpret_cast<uintptr_t>(wrapper)));
}
// ABI-INTEROP: android_hardware_HardwareBuffer_write
extern "C" void native_hardware_buffer_write(const void* wrapper, AParcel* dest) {
    if (!dest) return;
    Parcel* parcel = AParcel_viewPlatformParcel(dest);
    if (parcel) parcel->write(*GraphicBufferWrapper_to_GraphicBuffer(
            reinterpret_cast<uintptr_t>(wrapper)));
}
// ABI-INTEROP: android_hardware_HardwareBuffer_read
extern "C" void* native_hardware_buffer_read(const AParcel* input) {
    if (!input) return nullptr;
    const Parcel* parcel = AParcel_viewPlatformParcel(input);
    if (!parcel) return nullptr;
    sp<GraphicBuffer> buffer = new GraphicBuffer();
    parcel->read(*buffer);
    return new GraphicBufferWrapper(buffer);
}

// ----------------------------------------------------------------------------
// Public functions
// ----------------------------------------------------------------------------

namespace android {

#if !defined(NATIVE_ANDROID_RUNTIME)
AHardwareBuffer* android_hardware_HardwareBuffer_getNativeHardwareBuffer(
        JNIEnv* env, jobject hardwareBufferObj) {
    if (env->IsInstanceOf(hardwareBufferObj, gHardwareBufferClassInfo.clazz)) {
        GraphicBuffer* buffer = GraphicBufferWrapper_to_GraphicBuffer(
                env->GetLongField(hardwareBufferObj, gHardwareBufferClassInfo.mNativeObject));
        return AHardwareBuffer_from_GraphicBuffer(buffer);

    } else {
        return nullptr;
    }
}

jobject android_hardware_HardwareBuffer_createFromAHardwareBuffer(
        JNIEnv* env, AHardwareBuffer* hardwareBuffer) {
    GraphicBuffer* buffer = AHardwareBuffer_to_GraphicBuffer(hardwareBuffer);
    GraphicBufferWrapper* wrapper = new GraphicBufferWrapper(buffer);
    jobject hardwareBufferObj = env->NewObject(gHardwareBufferClassInfo.clazz,
            gHardwareBufferClassInfo.ctor, reinterpret_cast<jlong>(wrapper));
    if (hardwareBufferObj == NULL) {
        delete wrapper;
        if (env->ExceptionCheck()) {
            ALOGE("Could not create instance of HardwareBuffer from AHardwareBuffer.");
            LOGE_EX(env);
            env->ExceptionClear();
        }
        return nullptr;
    }
    return hardwareBufferObj;
}
#endif

uint32_t android_hardware_HardwareBuffer_convertFromPixelFormat(uint32_t format) {
    return AHardwareBuffer_convertFromPixelFormat(format);
}

uint32_t android_hardware_HardwareBuffer_convertToPixelFormat(uint32_t format) {
    return AHardwareBuffer_convertToPixelFormat(format);
}

uint64_t android_hardware_HardwareBuffer_convertToGrallocUsageBits(uint64_t usage) {
    return AHardwareBuffer_convertToGrallocUsageBits(usage);
}

}  // namespace android

// ----------------------------------------------------------------------------
// JNI Glue
// ----------------------------------------------------------------------------

#if !defined(NATIVE_ANDROID_RUNTIME)
const char* const kClassPathName = "android/hardware/HardwareBuffer";

// clang-format off
static const JNINativeMethod gMethods[] = {
    { "nCreateHardwareBuffer",  "(IIIIJ)J",
            (void*) android_hardware_HardwareBuffer_create },
    { "nCreateFromGraphicBuffer", "(Landroid/graphics/GraphicBuffer;)J",
            (void*) android_hardware_HardwareBuffer_createFromGraphicBuffer },
    { "nGetNativeFinalizer", "()J",
            (void*) android_hardware_HardwareBuffer_getNativeFinalizer },
    { "nWriteHardwareBufferToParcel",  "(JLandroid/os/Parcel;)V",
            (void*) android_hardware_HardwareBuffer_write },
    { "nReadHardwareBufferFromParcel", "(Landroid/os/Parcel;)J",
            (void*) android_hardware_HardwareBuffer_read },
    { "nIsSupported",  "(IIIIJ)Z",
            (void*) android_hardware_HardwareBuffer_isSupported },

    // --------------- @FastNative ----------------------
    { "nGetWidth", "(J)I",      (void*) android_hardware_HardwareBuffer_getWidth },
    { "nGetHeight", "(J)I",     (void*) android_hardware_HardwareBuffer_getHeight },
    { "nGetFormat", "(J)I",     (void*) android_hardware_HardwareBuffer_getFormat },
    { "nGetLayers", "(J)I",     (void*) android_hardware_HardwareBuffer_getLayers },
    { "nGetUsage", "(J)J",      (void*) android_hardware_HardwareBuffer_getUsage },

    // --------------- @CriticalNative ----------------------
    { "nEstimateSize", "(J)J",  (void*) android_hardware_HardwareBuffer_estimateSize },
    { "nGetId", "(J)J",  (void*) android_hardware_HardwareBuffer_getId },
};
// clang-format on

int register_android_hardware_HardwareBuffer(JNIEnv* env) {
    int err = RegisterMethodsOrDie(env, kClassPathName, gMethods,
            NELEM(gMethods));

    jclass clazz = FindClassOrDie(env, "android/hardware/HardwareBuffer");
    gHardwareBufferClassInfo.clazz = MakeGlobalRefOrDie(env, clazz);
    gHardwareBufferClassInfo.mNativeObject = GetFieldIDOrDie(env,
            gHardwareBufferClassInfo.clazz, "mNativeObject", "J");
    gHardwareBufferClassInfo.ctor = GetMethodIDOrDie(env,
            gHardwareBufferClassInfo.clazz, "<init>", "(J)V");

    return err;
}
#endif // !NATIVE_ANDROID_RUNTIME
