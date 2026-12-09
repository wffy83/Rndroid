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

#include "ImageDecoder.h"
#include <algorithm>
#include <iterator>

#include <FrontBufferedStream.h>
#include <HardwareBitmapUploader.h>
#include <SkAlphaType.h>
#include <SkAndroidCodec.h>
#include <SkBitmap.h>
#include <SkCodec.h>
#include <SkCodecAnimation.h>
#include <SkColorSpace.h>
#include <SkColorType.h>
#include <SkEncodedImageFormat.h>
#include <SkImageInfo.h>
#include <SkRect.h>
#include <SkSize.h>
#include <SkStream.h>
#include <SkString.h>
#include <androidfw/Asset.h>
#include <fcntl.h>
#include <gui/TraceUtils.h>
#include <hwui/Bitmap.h>
#include <hwui/ImageDecoder.h>
#include <sys/stat.h>

#include "Bitmap.h"
#include "NativeBitmap.h"
#include "BitmapFactory.h"
#include "MimeType.h"
#include "ByteBufferStreamAdaptor.h"
#include "CreateJavaOutputStreamAdaptor.h"
#include "Gainmap.h"
#include "GraphicsJNI.h"
#include "NinePatchPeeker.h"
#include "Utils.h"

using namespace android;

jclass gImageDecoder_class;
jmethodID gImageDecoder_isP010SupportedForHEVCMethodID;
static jclass    gSize_class;
static jclass    gDecodeException_class;
static jclass    gCanvas_class;
static jmethodID gImageDecoder_constructorMethodID;
static jmethodID gImageDecoder_postProcessMethodID;
static jmethodID gSize_constructorMethodID;
static jmethodID gDecodeException_constructorMethodID;
static jmethodID gCallback_onPartialImageMethodID;
static jmethodID gCanvas_constructorMethodID;
static jmethodID gCanvas_releaseMethodID;

// These need to stay in sync with ImageDecoder.java's Allocator constants.
enum Allocator {
    kDefault_Allocator      = 0,
    kSoftware_Allocator     = 1,
    kSharedMemory_Allocator = 2,
    kHardware_Allocator     = 3,
};

// These need to stay in sync with ImageDecoder.java's Error constants.
enum Error {
    kSourceException     = 1,
    kSourceIncomplete    = 2,
    kSourceMalformedData = 3,
};

// These need to stay in sync with PixelFormat.java's Format constants.
enum PixelFormat {
    kUnknown     =  0,
    kTranslucent = -3,
    kOpaque      = -1,
};

// Clear and return any pending exception for handling other than throwing directly.
static jthrowable get_and_clear_exception(JNIEnv* env) {
    jthrowable jexception = env->ExceptionOccurred();
    if (jexception) {
        env->ExceptionClear();
    }
    return jexception;
}

// Throw a new ImageDecoder.DecodeException. Returns null for convenience.
static jobject throw_exception(JNIEnv* env, Error error, const char* msg,
                               jthrowable cause, jobject source) {
    jstring jstr = nullptr;
    if (msg) {
        jstr = env->NewStringUTF(msg);
        if (!jstr) {
            // Out of memory.
            return nullptr;
        }
    }
    jthrowable exception = (jthrowable) env->NewObject(gDecodeException_class,
            gDecodeException_constructorMethodID, error, jstr, cause, source);
    // Only throw if not out of memory.
    if (exception) {
        env->Throw(exception);
    }
    return nullptr;
}

static jobject native_create(JNIEnv* env, std::unique_ptr<SkStream> stream,
        jobject source, jboolean preferAnimation) {
    if (!stream.get()) {
        return throw_exception(env, kSourceMalformedData, "Failed to create a stream",
                               nullptr, source);
    }
    sk_sp<NinePatchPeeker> peeker(new NinePatchPeeker);
    SkCodec::Result result;
    auto codec = SkCodec::MakeFromStream(
            std::move(stream), &result, peeker.get(),
            preferAnimation ? SkCodec::SelectionPolicy::kPreferAnimation
                            : SkCodec::SelectionPolicy::kPreferStillImage);
    if (jthrowable jexception = get_and_clear_exception(env)) {
        return throw_exception(env, kSourceException, "", jexception, source);
    }
    if (!codec) {
        switch (result) {
            case SkCodec::kIncompleteInput:
                return throw_exception(env, kSourceIncomplete, "", nullptr, source);
            default:
                SkString msg;
                msg.printf("Failed to create image decoder with message '%s'",
                           SkCodec::ResultToString(result));
                return throw_exception(env, kSourceMalformedData,  msg.c_str(),
                                       nullptr, source);

        }
    }

    const bool animated = codec->getFrameCount() > 1;
    if (jthrowable jexception = get_and_clear_exception(env)) {
        return throw_exception(env, kSourceException, "", jexception, source);
    }

    auto androidCodec = SkAndroidCodec::MakeFromCodec(std::move(codec));
    if (!androidCodec.get()) {
        return throw_exception(env, kSourceMalformedData, "", nullptr, source);
    }

    const bool isNinePatch = peeker->mPatch != nullptr;
    ImageDecoder* decoder = new ImageDecoder(std::move(androidCodec), std::move(peeker),
                                             SkCodec::kYes_ZeroInitialized);
    return env->NewObject(gImageDecoder_class, gImageDecoder_constructorMethodID,
                          reinterpret_cast<jlong>(decoder), decoder->width(), decoder->height(),
                          animated, isNinePatch);
}

static jobject ImageDecoder_nCreateFd(JNIEnv* env, jobject /*clazz*/,
        jobject fileDescriptor, jlong length, jboolean preferAnimation, jobject source) {
#ifndef __ANDROID__ // LayoutLib for Windows does not support F_DUPFD_CLOEXEC
    return throw_exception(env, kSourceException, "Only supported on Android", nullptr, source);
#else
    int descriptor = jniGetFDFromFileDescriptor(env, fileDescriptor);

    struct stat fdStat;
    if (fstat(descriptor, &fdStat) == -1) {
        return throw_exception(env, kSourceMalformedData,
                               "broken file descriptor; fstat returned -1", nullptr, source);
    }

    int dupDescriptor = fcntl(descriptor, F_DUPFD_CLOEXEC, 0);
    FILE* file = fdopen(dupDescriptor, "r");
    if (file == NULL) {
        close(dupDescriptor);
        return throw_exception(env, kSourceMalformedData, "Could not open file",
                               nullptr, source);
    }

    std::unique_ptr<SkFILEStream> fileStream;
    if (length == -1) {
        // -1 corresponds to AssetFileDescriptor.UNKNOWN_LENGTH. Pass no length
        // so SkFILEStream will figure out the size of the file on its own.
        fileStream.reset(new SkFILEStream(file));
    } else {
        fileStream.reset(new SkFILEStream(file, length));
    }
    return native_create(env, std::move(fileStream), source, preferAnimation);
#endif
}

static jobject ImageDecoder_nCreateInputStream(JNIEnv* env, jobject /*clazz*/,
        jobject is, jbyteArray storage, jboolean preferAnimation, jobject source) {
    std::unique_ptr<SkStream> stream(CreateJavaInputStreamAdaptor(env, is, storage, false));

    if (!stream.get()) {
        return throw_exception(env, kSourceMalformedData, "Failed to create a stream",
                               nullptr, source);
    }

    std::unique_ptr<SkStream> bufferedStream(
            skia::FrontBufferedStream::Make(std::move(stream), SkCodec::MinBufferedBytesNeeded()));
    return native_create(env, std::move(bufferedStream), source, preferAnimation);
}

static jobject ImageDecoder_nCreateAsset(JNIEnv* env, jobject /*clazz*/,
        jlong assetPtr, jboolean preferAnimation, jobject source) {
    Asset* asset = reinterpret_cast<Asset*>(assetPtr);
    std::unique_ptr<SkStream> stream(new AssetStreamAdaptor(asset));
    return native_create(env, std::move(stream), source, preferAnimation);
}

static jobject ImageDecoder_nCreateByteBuffer(JNIEnv* env, jobject /*clazz*/,
        jobject jbyteBuffer, jint initialPosition, jint limit,
        jboolean preferAnimation, jobject source) {
    std::unique_ptr<SkStream> stream = CreateByteBufferStreamAdaptor(env, jbyteBuffer,
                                                                     initialPosition, limit);
    if (!stream) {
        return throw_exception(env, kSourceMalformedData, "Failed to read ByteBuffer",
                               nullptr, source);
    }
    return native_create(env, std::move(stream), source, preferAnimation);
}

static jobject ImageDecoder_nCreateByteArray(JNIEnv* env, jobject /*clazz*/,
        jbyteArray byteArray, jint offset, jint length,
        jboolean preferAnimation, jobject source) {
    std::unique_ptr<SkStream> stream(CreateByteArrayStreamAdaptor(env, byteArray, offset, length));
    return native_create(env, std::move(stream), source, preferAnimation);
}

jint postProcessAndRelease(JNIEnv* env, jobject jimageDecoder, std::unique_ptr<Canvas> canvas) {
    jobject jcanvas = env->NewObject(gCanvas_class, gCanvas_constructorMethodID,
                                     reinterpret_cast<jlong>(canvas.get()));
    if (!jcanvas) {
        doThrowOOME(env, "Failed to create Java Canvas for PostProcess!");
        return kUnknown;
    }

    // jcanvas now owns canvas.
    canvas.release();

    return env->CallIntMethod(jimageDecoder, gImageDecoder_postProcessMethodID, jcanvas);
}

static jobject ImageDecoder_nDecodeBitmap(JNIEnv* env, jobject /*clazz*/, jlong nativePtr,
                                          jobject jdecoder, jboolean jpostProcess,
                                          jint targetWidth, jint targetHeight, jobject jsubset,
                                          jboolean requireMutable, jint allocator,
                                          jboolean requireUnpremul, jboolean preferRamOverQuality,
                                          jboolean asAlphaMask, jlong colorSpaceHandle,
                                          jboolean extended) {
    ATRACE_CALL();
    auto* decoder = reinterpret_cast<ImageDecoder*>(nativePtr);
    if (!decoder->setTargetSize(targetWidth, targetHeight)) {
        doThrowISE(env, "Could not scale to target size!");
        return nullptr;
    }
    if (requireUnpremul && !decoder->setUnpremultipliedRequired(true)) {
        doThrowISE(env, "Cannot scale unpremultiplied pixels!");
        return nullptr;
    }

    SkColorType colorType = kN32_SkColorType;
    if (asAlphaMask && decoder->gray()) {
        // We have to trick Skia to decode this to a single channel.
        colorType = kGray_8_SkColorType;
    } else if (preferRamOverQuality) {
        // FIXME: The post-process might add alpha, which would make a 565
        // result incorrect. If we call the postProcess before now and record
        // to a picture, we can know whether alpha was added, and if not, we
        // can still use 565.
        if (decoder->opaque() && !jpostProcess) {
            // If the final result will be hardware, decoding to 565 and then
            // uploading to the gpu as 8888 will not save memory. This still
            // may save us from using F16, but do not go down to 565.
            if (allocator != kHardware_Allocator &&
               (allocator != kDefault_Allocator || requireMutable)) {
                colorType = kRGB_565_SkColorType;
            }
        }
        // Otherwise, stick with N32
    } else if (extended) {
        colorType = kRGBA_F16_SkColorType;
    } else {
        colorType = decoder->mCodec->computeOutputColorType(colorType);
    }

    const bool isHardware = !requireMutable
        && (allocator == kDefault_Allocator ||
            allocator == kHardware_Allocator)
        && colorType != kGray_8_SkColorType;

    if (colorType == kRGBA_F16_SkColorType && isHardware &&
            !uirenderer::HardwareBitmapUploader::hasFP16Support()) {
        colorType = kN32_SkColorType;
    }

    // b/276879147, fallback to RGBA_8888 when decoding HEIF and P010 is not supported.
    if (colorType == kRGBA_1010102_SkColorType &&
        decoder->mCodec->getEncodedFormat() == SkEncodedImageFormat::kHEIF &&
        env->CallStaticBooleanMethod(gImageDecoder_class,
                                     gImageDecoder_isP010SupportedForHEVCMethodID) == JNI_FALSE) {
        colorType = kN32_SkColorType;
    }

    if (!decoder->setOutColorType(colorType)) {
        doThrowISE(env, "Failed to set out color type!");
        return nullptr;
    }

    {
        sk_sp<SkColorSpace> colorSpace = GraphicsJNI::getNativeColorSpace(colorSpaceHandle);
        colorSpace = decoder->mCodec->computeOutputColorSpace(colorType, colorSpace);
        decoder->setOutColorSpace(std::move(colorSpace));
    }

    if (jsubset) {
        SkIRect subset;
        GraphicsJNI::jrect_to_irect(env, jsubset, &subset);
        if (!decoder->setCropRect(&subset)) {
            doThrowISE(env, "Invalid crop rect!");
            return nullptr;
        }
    }

    SkImageInfo bitmapInfo = decoder->getOutputInfo();
    if (asAlphaMask && colorType == kGray_8_SkColorType) {
        bitmapInfo = bitmapInfo.makeColorType(kAlpha_8_SkColorType);
    }

    SkBitmap bm;
    if (!bm.setInfo(bitmapInfo)) {
        doThrowIOE(env, "Failed to setInfo properly");
        return nullptr;
    }

    sk_sp<Bitmap> nativeBitmap;
    if (allocator == kSharedMemory_Allocator) {
        nativeBitmap = Bitmap::allocateAshmemBitmap(&bm);
    } else {
        nativeBitmap = Bitmap::allocateHeapBitmap(&bm);
    }
    if (!nativeBitmap) {
        SkString msg;
        msg.printf("OOM allocating Bitmap with dimensions %i x %i",
                bitmapInfo.width(), bitmapInfo.height());
        doThrowOOME(env, msg.c_str());
        return nullptr;
    }

    ATRACE_FORMAT("Decoding %dx%d bitmap", bitmapInfo.width(), bitmapInfo.height());
    SkCodec::Result result = decoder->decode(bm.getPixels(), bm.rowBytes());
    jthrowable jexception = get_and_clear_exception(env);
    int onPartialImageError = jexception ? kSourceException : 0;  // No error.

    // Only attempt to extract the gainmap if we're not post-processing, as we can't automatically
    // mimic that to the gainmap and expect it to be meaningful. And also don't extract the gainmap
    // if we're prioritizing RAM over quality, since the gainmap improves quality at the
    // cost of RAM
    if (result == SkCodec::kSuccess && !jpostProcess && !preferRamOverQuality) {
        // The gainmap costs RAM to improve quality, so skip this if we're prioritizing RAM instead
        result = decoder->extractGainmap(nativeBitmap.get(),
                                         allocator == kSharedMemory_Allocator ? true : false);
        jexception = get_and_clear_exception(env);
    }

    switch (result) {
        case SkCodec::kSuccess:
            // Ignore the exception, since the decode was successful anyway.
            jexception = nullptr;
            onPartialImageError = 0;
            break;
        case SkCodec::kIncompleteInput:
            if (!jexception) {
                onPartialImageError = kSourceIncomplete;
            }
            break;
        case SkCodec::kErrorInInput:
            if (!jexception) {
                onPartialImageError = kSourceMalformedData;
            }
            break;
        default:
            SkString msg;
            msg.printf("getPixels failed with error %s", SkCodec::ResultToString(result));
            doThrowIOE(env, msg.c_str());
            return nullptr;
    }

    if (onPartialImageError) {
        env->CallVoidMethod(jdecoder, gCallback_onPartialImageMethodID, onPartialImageError,
                jexception);
        if (env->ExceptionCheck()) {
            return nullptr;
        }
    }

    jbyteArray ninePatchChunk = nullptr;
    jobject ninePatchInsets = nullptr;

    // Ignore ninepatch when post-processing.
    if (!jpostProcess) {
        // FIXME: Share more code with BitmapFactory.cpp.
        auto* peeker = reinterpret_cast<NinePatchPeeker*>(decoder->mPeeker.get());
        if (peeker->mPatch != nullptr) {
            size_t ninePatchArraySize = peeker->mPatch->serializedSize();
            ninePatchChunk = env->NewByteArray(ninePatchArraySize);
            if (ninePatchChunk == nullptr) {
                doThrowOOME(env, "Failed to allocate nine patch chunk.");
                return nullptr;
            }

            env->SetByteArrayRegion(ninePatchChunk, 0, peeker->mPatchSize,
                                    reinterpret_cast<jbyte*>(peeker->mPatch));
        }

        if (peeker->mHasInsets) {
            ninePatchInsets = peeker->createNinePatchInsets(env, 1.0f);
            if (ninePatchInsets == nullptr) {
                doThrowOOME(env, "Failed to allocate nine patch insets.");
                return nullptr;
            }
        }
    }

    if (jpostProcess) {
        std::unique_ptr<Canvas> canvas(Canvas::create_canvas(bm));

        jint pixelFormat = postProcessAndRelease(env, jdecoder, std::move(canvas));
        if (env->ExceptionCheck()) {
            return nullptr;
        }

        SkAlphaType newAlphaType = bm.alphaType();
        switch (pixelFormat) {
            case kUnknown:
                break;
            case kTranslucent:
                newAlphaType = kPremul_SkAlphaType;
                break;
            case kOpaque:
                newAlphaType = kOpaque_SkAlphaType;
                break;
            default:
                SkString msg;
                msg.printf("invalid return from postProcess: %i", pixelFormat);
                doThrowIAE(env, msg.c_str());
                return nullptr;
        }

        if (newAlphaType != bm.alphaType()) {
            if (!bm.setAlphaType(newAlphaType)) {
                SkString msg;
                msg.printf("incompatible return from postProcess: %i", pixelFormat);
                doThrowIAE(env, msg.c_str());
                return nullptr;
            }
            nativeBitmap->setAlphaType(newAlphaType);
        }
    }

    int bitmapCreateFlags = 0x0;
    if (!requireUnpremul) {
        // Even if the image is opaque, setting this flag means that
        // if alpha is added (e.g. by PostProcess), it will be marked as
        // premultiplied.
        bitmapCreateFlags |= bitmap::kBitmapCreateFlag_Premultiplied;
    }

    if (requireMutable) {
        bitmapCreateFlags |= bitmap::kBitmapCreateFlag_Mutable;
    } else {
        if (isHardware) {
            sk_sp<Bitmap> hwBitmap = Bitmap::allocateHardwareBitmap(bm);
            if (hwBitmap) {
                hwBitmap->setImmutable();
                if (nativeBitmap->hasGainmap()) {
                    auto gm = uirenderer::Gainmap::allocateHardwareGainmap(nativeBitmap->gainmap());
                    if (gm) {
                        hwBitmap->setGainmap(std::move(gm));
                    }
                }
                return bitmap::createBitmap(env, hwBitmap.release(), bitmapCreateFlags,
                                            ninePatchChunk, ninePatchInsets);
            }
            if (allocator == kHardware_Allocator) {
                doThrowOOME(env, "failed to allocate hardware Bitmap!");
                return nullptr;
            }
            // If we failed to create a hardware bitmap, go ahead and create a
            // software one.
        }

        nativeBitmap->setImmutable();
    }
    return bitmap::createBitmap(env, nativeBitmap.release(), bitmapCreateFlags, ninePatchChunk,
                                ninePatchInsets);
}

static jobject ImageDecoder_nGetSampledSize(JNIEnv* env, jobject /*clazz*/, jlong nativePtr,
                                            jint sampleSize) {
    auto* decoder = reinterpret_cast<ImageDecoder*>(nativePtr);
    SkISize size = decoder->getSampledDimensions(sampleSize);
    return env->NewObject(gSize_class, gSize_constructorMethodID, size.width(), size.height());
}

static void ImageDecoder_nGetPadding(JNIEnv* env, jobject /*clazz*/, jlong nativePtr,
                                     jobject outPadding) {
    auto* decoder = reinterpret_cast<ImageDecoder*>(nativePtr);
    reinterpret_cast<NinePatchPeeker*>(decoder->mPeeker.get())->getPadding(env, outPadding);
}

static void ImageDecoder_nClose(JNIEnv* /*env*/, jobject /*clazz*/, jlong nativePtr) {
    delete reinterpret_cast<ImageDecoder*>(nativePtr);
}

static jstring ImageDecoder_nGetMimeType(JNIEnv* env, jobject /*clazz*/, jlong nativePtr) {
    auto* decoder = reinterpret_cast<ImageDecoder*>(nativePtr);
    return getMimeTypeAsJavaString(env, decoder->mCodec->getEncodedFormat());
}

// ByteArraySource/default decoder JNI replacement. All codec, peeker, Bitmap,
// gainmap and hardware allocations remain these same mature HWUI owners.
// tags: 1 OOME, 2 IOException, 3 IllegalStateException, 4/5 DecodeException
// SOURCE_INCOMPLETE/SOURCE_MALFORMED_DATA. prefix selects the original JNI
// private message constructor versus Java onPartialImage's error-only constructor.
struct NativeImageError {
    void* context;
    void (*report)(void*, int32_t, bool, const char*);
};
struct NativeImageInfo {
    int32_t width, height;
    const char* mime;
    int32_t color;
    float transform[9];
    double parameters[7];
};
static_assert(sizeof(NativeImageError) == (sizeof(void*) == 8 ? 16 : 8));
constexpr size_t kImageInfoParametersOffset =
        (sizeof(void*) == 8 || alignof(double) == 8) ? 56 : 52;
static_assert(offsetof(NativeImageInfo, parameters) == kImageInfoParametersOffset);
static_assert(sizeof(NativeImageInfo) == kImageInfoParametersOffset + 7 * sizeof(double));
static void nativeImageError(const NativeImageError* error, int32_t tag,
        bool prefix, const char* message) {
    error->report(error->context, tag, prefix, message);
}

static void* nativeImageDecoderCreate(std::unique_ptr<SkStream> stream,
        sk_sp<NinePatchPeeker> peeker, bool preferAnimation, const NativeImageError* error,
        bool* animated = nullptr, bool* ninePatch = nullptr) {
    SkCodec::Result result;
    auto codec = SkCodec::MakeFromStream(std::move(stream), &result, peeker.get(),
            preferAnimation ? SkCodec::SelectionPolicy::kPreferAnimation
                            : SkCodec::SelectionPolicy::kPreferStillImage);
    if (!codec) {
        if (result == SkCodec::kIncompleteInput) nativeImageError(error, 4, true, "");
        else {
            SkString message;
            message.printf("Failed to create image decoder with message '%s'", SkCodec::ResultToString(result));
            nativeImageError(error, 5, true, message.c_str());
        }
        return nullptr;
    }
    // The original header resolves frame count before SkAndroidCodec construction.
    const bool isAnimated = codec->getFrameCount() > 1;
    if (animated) *animated = isAnimated;
    auto androidCodec = SkAndroidCodec::MakeFromCodec(std::move(codec));
    if (!androidCodec) { nativeImageError(error, 5, true, ""); return nullptr; }
    if (ninePatch) *ninePatch = peeker->mPatch != nullptr;
    auto* decoder = new (std::nothrow) ImageDecoder(std::move(androidCodec), std::move(peeker),
            SkCodec::kYes_ZeroInitialized);
    if (!decoder) nativeImageError(error, 1, false, nullptr);
    return decoder;
}
// ABI-INTEROP: ImageDecoder_nCreateByteArray
extern "C" __attribute__((visibility("default"))) void* native_image_decoder_create_bytes(
        const uint8_t* bytes, size_t length, const NativeImageError* error) {
    auto peeker = sk_sp<NinePatchPeeker>(new (std::nothrow) NinePatchPeeker());
    if (!peeker) { nativeImageError(error, 1, false, nullptr); return nullptr; }
    auto stream = std::make_unique<SkMemoryStream>(bytes, length, false);
    return nativeImageDecoderCreate(std::move(stream), std::move(peeker), false, error);
}
// ABI-INTEROP: ImageDecoder_nCreateFd
extern "C" __attribute__((visibility("default"))) void* native_image_decoder_create_fd(
        int descriptor, const NativeImageError* error) {
#ifndef __ANDROID__
    (void) descriptor;
    nativeImageError(error, 2, false, "Only supported on Android");
    return nullptr;
#else
    struct stat info;
    if (fstat(descriptor, &info) == -1) {
        nativeImageError(error, 5, true, "broken file descriptor; fstat returned -1");
        return nullptr;
    }
    const int duplicate = fcntl(descriptor, F_DUPFD_CLOEXEC, 0);
    FILE* file = duplicate < 0 ? nullptr : fdopen(duplicate, "r");
    if (!file) {
        if (duplicate >= 0) close(duplicate);
        nativeImageError(error, 5, true, "Could not open file");
        return nullptr;
    }
    std::unique_ptr<SkStream> stream = std::make_unique<SkFILEStream>(file);
    if (lseek(descriptor, 0, SEEK_CUR) == -1) {
        stream = skia::FrontBufferedStream::Make(std::move(stream),
                SkCodec::MinBufferedBytesNeeded());
    }
    auto peeker = sk_sp<NinePatchPeeker>(new (std::nothrow) NinePatchPeeker());
    if (!peeker) { nativeImageError(error, 1, false, nullptr); return nullptr; }
    return nativeImageDecoderCreate(std::move(stream), std::move(peeker), false, error);
#endif
}

// ABI-INTEROP: ImageDecoder_nGetSampledSize
extern "C" __attribute__((visibility("default"))) void native_image_decoder_sampled_size(
        void* object, int32_t sample, int32_t* dimensions) {
    const auto size = static_cast<ImageDecoder*>(object)->getSampledDimensions(sample);
    dimensions[0] = size.width();
    dimensions[1] = size.height();
}
// ABI-INTEROP: ImageDecoder_nCreateAsset, ImageDecoder_nCreateInputStream
extern "C" __attribute__((visibility("default"))) void* native_image_decoder_create_asset(
        void* object, const NativeImageError* error, bool preferAnimation,
        bool inputStreamSource, bool* animated, bool* ninePatch) {
    *animated = false;
    *ninePatch = false;
    if (!object) {
        nativeImageError(error, 5, true, "Failed to create a stream");
        return nullptr;
    }
    std::unique_ptr<SkStream> stream =
            std::make_unique<AssetStreamAdaptor>(static_cast<Asset*>(object));
    // The migrated concrete AssetInputStream reads the same Asset here. Its
    // InputStreamSource retains the original front buffer and caller-owned close.
    if (inputStreamSource) {
        std::unique_ptr<SkStream> bufferedStream(
                skia::FrontBufferedStream::Make(std::move(stream), SkCodec::MinBufferedBytesNeeded()));
        stream = std::move(bufferedStream);
    }
    auto peeker = sk_sp<NinePatchPeeker>(new (std::nothrow) NinePatchPeeker());
    if (!peeker) { nativeImageError(error, 1, false, nullptr); return nullptr; }
    return nativeImageDecoderCreate(std::move(stream), std::move(peeker), preferAnimation,
            error, animated, ninePatch);
}
// ABI-INTEROP: ImageDecoder_nGetPadding
extern "C" __attribute__((visibility("default"))) void native_image_decoder_padding(
        void* object, int32_t* padding) {
    auto* patch = static_cast<NinePatchPeeker*>(static_cast<ImageDecoder*>(object)->mPeeker.get())->mPatch;
    if (patch) {
        padding[0] = patch->paddingLeft; padding[1] = patch->paddingTop;
        padding[2] = patch->paddingRight; padding[3] = patch->paddingBottom;
    } else std::fill(padding, padding + 4, -1);
}
// ABI-INTEROP: ImageDecoder_nGetMimeType, ImageDecoder_nGetColorSpace
extern "C" __attribute__((visibility("default"))) NativeImageInfo native_image_decoder_header(void* object) {
    auto* decoder = static_cast<ImageDecoder*>(object);
    NativeImageInfo result{decoder->width(), decoder->height(),
            getMimeType(decoder->mCodec->getEncodedFormat()), -2, {}, {}};
    auto colorType = decoder->mCodec->computeOutputColorType(kN32_SkColorType);
    auto color = decoder->mCodec->computeOutputColorSpace(colorType);
    const auto profile = native_bitmap_color_profile(color.get(), colorType);
    result.color = profile.kind;
    std::copy(std::begin(profile.transform), std::end(profile.transform), result.transform);
    std::copy(std::begin(profile.parameters), std::end(profile.parameters), result.parameters);
    return result;
}
static NativeBitmapResult nativeImageDecoderDecodeBitmap(void* object, bool mutableRequired,
        bool targetSrgb, const NativeImageError* error, int32_t width, int32_t height,
        bool forceSoftware, const SkIRect* crop = nullptr) {
    auto* decoder = static_cast<ImageDecoder*>(object);
    if (!decoder->setTargetSize(width, height)) {
        nativeImageError(error, 3, false, "Could not scale to target size!"); return {nullptr, 0};
    }
    SkColorType type = decoder->mCodec->computeOutputColorType(kN32_SkColorType);
    const bool hardware = !forceSoftware && !mutableRequired && type != kGray_8_SkColorType;
    if (type == kRGBA_F16_SkColorType && hardware
            && !uirenderer::HardwareBitmapUploader::hasFP16Support()) type = kN32_SkColorType;
    if (type == kRGBA_1010102_SkColorType
            && decoder->mCodec->getEncodedFormat() == SkEncodedImageFormat::kHEIF) {
        // Actual Java MediaCodecList capability selection is a separate conditional
        // branch, not a fabricated false/default profile or an extra service owner.
        nativeImageError(error, 6, false, "ImageDecoder HEVC P010 capability is not paired");
        return {nullptr, 0};
    }
    if (!decoder->setOutColorType(type)) {
        nativeImageError(error, 3, false, "Failed to set out color type!"); return {nullptr, 0};
    }
    decoder->setOutColorSpace(decoder->mCodec->computeOutputColorSpace(type,
            targetSrgb ? SkColorSpace::MakeSRGB() : nullptr));
    if (crop && !decoder->setCropRect(crop)) {
        nativeImageError(error, 3, false, "Invalid crop rect!");
        return {nullptr, 0};
    }
    SkBitmap bitmap;
    if (!bitmap.setInfo(decoder->getOutputInfo())) {
        nativeImageError(error, 2, false, "Failed to setInfo properly"); return {nullptr, 0};
    }
    auto storage = Bitmap::allocateHeapBitmap(&bitmap);
    if (!storage) {
        SkString message;
        message.printf("OOM allocating Bitmap with dimensions %i x %i", bitmap.width(), bitmap.height());
        nativeImageError(error, 1, false, message.c_str()); return {nullptr, 0};
    }
    ATRACE_FORMAT("Decoding %dx%d bitmap", bitmap.width(), bitmap.height());
    auto result = decoder->decode(bitmap.getPixels(), bitmap.rowBytes());
    if (result == SkCodec::kSuccess) result = decoder->extractGainmap(storage.get(), false);
    if (result == SkCodec::kIncompleteInput || result == SkCodec::kErrorInInput) {
        // No OnPartialImageListener was set: its original default rejects partial pixels.
        nativeImageError(error, result == SkCodec::kIncompleteInput ? 4 : 5, false, nullptr);
        return {nullptr, 0};
    }
    if (result != SkCodec::kSuccess) {
        SkString message;
        message.printf("getPixels failed with error %s", SkCodec::ResultToString(result));
        nativeImageError(error, 2, false, message.c_str()); return {nullptr, 0};
    }
    if (!mutableRequired) {
        if (hardware) {
            auto hw = Bitmap::allocateHardwareBitmap(bitmap);
            if (hw) {
                hw->setImmutable();
                if (storage->hasGainmap()) {
                    auto gainmap = uirenderer::Gainmap::allocateHardwareGainmap(storage->gainmap());
                    if (gainmap) hw->setGainmap(std::move(gainmap));
                }
                storage = std::move(hw);
            } else storage->setImmutable(); // DEFAULT allocator's original software fallback.
        } else storage->setImmutable();
    }
    auto* peeker = static_cast<NinePatchPeeker*>(decoder->mPeeker.get());
    peeker->ref();
    return native_bitmap_peer_adopt(storage.release(), peeker);
}
// ABI-INTEROP: ImageDecoder_nDecodeBitmap
extern "C" __attribute__((visibility("default"))) NativeBitmapResult native_image_decoder_decode_bitmap(
        void* object, bool mutableRequired, bool targetSrgb, const NativeImageError* error) {
    auto* decoder = static_cast<ImageDecoder*>(object);
    return nativeImageDecoderDecodeBitmap(object, mutableRequired, targetSrgb, error,
            decoder->width(), decoder->height(), false);
}
// ABI-INTEROP: ImageDecoder_nDecodeBitmap
extern "C" __attribute__((visibility("default"))) NativeBitmapResult native_image_decoder_decode_drawable_bitmap(
        void* object, int32_t width, int32_t height, const NativeImageError* error) {
    return nativeImageDecoderDecodeBitmap(object, false, false, error, width, height, true);
}
// ABI-INTEROP: ImageDecoder_nDecodeBitmap
extern "C" __attribute__((visibility("default"))) NativeBitmapResult native_image_decoder_decode_crop(
        void* object, int32_t width, int32_t height, const int32_t* bounds,
        const NativeImageError* error) {
    const auto crop = SkIRect::MakeLTRB(bounds[0], bounds[1], bounds[2], bounds[3]);
    return nativeImageDecoderDecodeBitmap(object, false, false, error, width, height, false, &crop);
}
// ABI-INTEROP: ImageDecoder_nClose
extern "C" __attribute__((visibility("default"))) void native_image_decoder_delete(void* object) {
    delete static_cast<ImageDecoder*>(object);
}

static jobject ImageDecoder_nGetColorSpace(JNIEnv* env, jobject /*clazz*/, jlong nativePtr) {
    auto* codec = reinterpret_cast<ImageDecoder*>(nativePtr)->mCodec.get();
    auto colorType = codec->computeOutputColorType(kN32_SkColorType);
    sk_sp<SkColorSpace> colorSpace = codec->computeOutputColorSpace(colorType);
    return GraphicsJNI::getColorSpace(env, colorSpace.get(), colorType);
}

static const JNINativeMethod gImageDecoderMethods[] = {
    { "nCreate",        "(JZLandroid/graphics/ImageDecoder$Source;)Landroid/graphics/ImageDecoder;",    (void*) ImageDecoder_nCreateAsset },
    { "nCreate",        "(Ljava/nio/ByteBuffer;IIZLandroid/graphics/ImageDecoder$Source;)Landroid/graphics/ImageDecoder;", (void*) ImageDecoder_nCreateByteBuffer },
    { "nCreate",        "([BIIZLandroid/graphics/ImageDecoder$Source;)Landroid/graphics/ImageDecoder;", (void*) ImageDecoder_nCreateByteArray },
    { "nCreate",        "(Ljava/io/InputStream;[BZLandroid/graphics/ImageDecoder$Source;)Landroid/graphics/ImageDecoder;", (void*) ImageDecoder_nCreateInputStream },
    { "nCreate",        "(Ljava/io/FileDescriptor;JZLandroid/graphics/ImageDecoder$Source;)Landroid/graphics/ImageDecoder;", (void*) ImageDecoder_nCreateFd },
    { "nDecodeBitmap",  "(JLandroid/graphics/ImageDecoder;ZIILandroid/graphics/Rect;ZIZZZJZ)Landroid/graphics/Bitmap;",
                                                                 (void*) ImageDecoder_nDecodeBitmap },
    { "nGetSampledSize","(JI)Landroid/util/Size;",               (void*) ImageDecoder_nGetSampledSize },
    { "nGetPadding",    "(JLandroid/graphics/Rect;)V",           (void*) ImageDecoder_nGetPadding },
    { "nClose",         "(J)V",                                  (void*) ImageDecoder_nClose},
    { "nGetMimeType",   "(J)Ljava/lang/String;",                 (void*) ImageDecoder_nGetMimeType },
    { "nGetColorSpace", "(J)Landroid/graphics/ColorSpace;",      (void*) ImageDecoder_nGetColorSpace },
};

int register_android_graphics_ImageDecoder(JNIEnv* env) {
    gImageDecoder_class = MakeGlobalRefOrDie(env, FindClassOrDie(env, "android/graphics/ImageDecoder"));
    gImageDecoder_constructorMethodID = GetMethodIDOrDie(env, gImageDecoder_class, "<init>", "(JIIZZ)V");
    gImageDecoder_postProcessMethodID = GetMethodIDOrDie(env, gImageDecoder_class, "postProcessAndRelease", "(Landroid/graphics/Canvas;)I");
    gImageDecoder_isP010SupportedForHEVCMethodID =
            GetStaticMethodIDOrDie(env, gImageDecoder_class, "isP010SupportedForHEVC", "()Z");

    gSize_class = MakeGlobalRefOrDie(env, FindClassOrDie(env, "android/util/Size"));
    gSize_constructorMethodID = GetMethodIDOrDie(env, gSize_class, "<init>", "(II)V");

    gDecodeException_class = MakeGlobalRefOrDie(env, FindClassOrDie(env, "android/graphics/ImageDecoder$DecodeException"));
    gDecodeException_constructorMethodID = GetMethodIDOrDie(env, gDecodeException_class, "<init>", "(ILjava/lang/String;Ljava/lang/Throwable;Landroid/graphics/ImageDecoder$Source;)V");

    gCallback_onPartialImageMethodID = GetMethodIDOrDie(env, gImageDecoder_class, "onPartialImage", "(ILjava/lang/Throwable;)V");

    gCanvas_class = MakeGlobalRefOrDie(env, FindClassOrDie(env, "android/graphics/Canvas"));
    gCanvas_constructorMethodID = GetMethodIDOrDie(env, gCanvas_class, "<init>", "(J)V");
    gCanvas_releaseMethodID = GetMethodIDOrDie(env, gCanvas_class, "release", "()V");

    return android::RegisterMethodsOrDie(env, "android/graphics/ImageDecoder", gImageDecoderMethods,
                                         NELEM(gImageDecoderMethods));
}
