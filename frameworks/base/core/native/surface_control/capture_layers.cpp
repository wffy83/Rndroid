// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

#include <android/hardware_buffer.h>
#include <android/gui/BnScreenCaptureListener.h>
#include <gui/SurfaceComposerClient.h>
#include <gui/SurfaceControl.h>
#include <private/android/AHardwareBufferHelpers.h>
#include <chrono>
#include <future>

namespace {
class LayerCaptureListener final : public android::gui::BnScreenCaptureListener {
public:
    android::binder::Status onScreenCaptureCompleted(
            const android::gui::ScreenCaptureResults& result) override {
        // The original JNI listener signals the Java callback only after the buffer fence.
        if (result.fenceResult.ok()) {
            result.fenceResult.value()->waitForever("ScreenCapture");
        }
        mResult.set_value(result);
        return android::binder::Status::ok();
    }

    std::promise<android::gui::ScreenCaptureResults> mResult;
};
}

// ABI-INTEROP: nativeCaptureLayers
extern "C" int32_t native_surface_control_capture_layers(
        void* control, const int32_t* crop, float scale, int32_t format,
        void* const* excluded, size_t excludedCount,
        bool transitionCapture, bool seamlessTransition, void** buffer, int32_t* dataspace,
        bool* containsSecureLayers, bool* containsHdrLayers) {
    android::LayerCaptureArgs args;
    args.layerHandle = static_cast<android::SurfaceControl*>(control)->getHandle();
    args.sourceCrop = android::Rect(crop[0], crop[1], crop[2], crop[3]);
    args.frameScaleX = scale;
    args.frameScaleY = scale;
    args.pixelFormat = static_cast<android::ui::PixelFormat>(format);
    args.childrenOnly = true;
    args.captureSecureLayers = transitionCapture;
    args.allowProtected = transitionCapture;
    args.hintForSeamlessTransition = seamlessTransition;
    for (size_t index = 0; index < excludedCount; ++index) {
        args.excludeHandles.insert(static_cast<android::SurfaceControl*>(excluded[index])->getHandle());
    }
    auto listener = android::sp<LayerCaptureListener>::make();
    auto result = listener->mResult.get_future();
    const auto status = android::ScreenshotClient::captureLayers(args, listener);
    if (status != android::OK) return status;
    if (result.wait_for(std::chrono::seconds(1)) != std::future_status::ready) {
        return android::TIMED_OUT;
    }
    const auto captured = result.get();
    if (!captured.fenceResult.ok()) return captured.fenceResult.error();
    if (!captured.buffer) return android::BAD_VALUE;
    auto* hardware = android::AHardwareBuffer_from_GraphicBuffer(captured.buffer.get());
    AHardwareBuffer_acquire(hardware);
    *buffer = hardware;
    *dataspace = static_cast<int32_t>(captured.capturedDataspace);
    *containsSecureLayers = captured.capturedSecureLayers;
    *containsHdrLayers = captured.capturedHdrLayers;
    return android::OK;
}

// ABI-INTEROP: AHardwareBuffer_describe, AHardwareBuffer_lock, AHardwareBuffer_unlock
extern "C" float native_surface_control_screenshot_border_luma(AHardwareBuffer* buffer) {
    AHardwareBuffer_Desc desc{};
    AHardwareBuffer_describe(buffer, &desc);
    if (desc.format != AHARDWAREBUFFER_FORMAT_R8G8B8A8_UNORM ||
            (desc.usage & AHARDWAREBUFFER_USAGE_PROTECTED_CONTENT)) {
        return 0.0f;
    }
    void* address = nullptr;
    if (AHardwareBuffer_lock(buffer, AHARDWAREBUFFER_USAGE_CPU_READ_OFTEN, -1, nullptr,
                             &address) != android::OK) {
        return 0.0f;
    }
    const auto* pixels = static_cast<const uint8_t*>(address);
    // TransitionAnimation.getBorderLuma counts samples in this order, followed
    // by zero entries for the unused slots of its sampling array.
    constexpr uint32_t step = 10;
    uint32_t count[256]{};
    uint32_t maxCount = 0;
    uint32_t mode = 0;
    uint32_t samples = 0;
    auto sample = [&](uint32_t x, uint32_t y) {
        const auto* rgba = pixels + (static_cast<size_t>(y) * desc.stride + x) * 4;
        const uint32_t luma = (8 * rgba[0] + 22 * rgba[1] + 2 * rgba[2]) >> 5;
        if (++count[luma] > maxCount) {
            maxCount = count[luma];
            mode = luma;
        }
        ++samples;
    };
    for (uint32_t x = 0; x + step < desc.width; x += step) {
        sample(x, 0);
        sample(x, desc.height - 1);
    }
    for (uint32_t y = 0; y + step < desc.height; y += step) {
        sample(0, y);
        sample(desc.width - 1, y);
    }
    AHardwareBuffer_unlock(buffer, nullptr);
    count[0] += ((desc.width + desc.height) * 2 / step) - samples;
    return (count[0] > maxCount ? 0.0f : static_cast<float>(mode)) / 255.0f;
}

// ABI-INTEROP: nativeSetBuffer
extern "C" void native_surface_control_transaction_set_hardware_buffer(
        void* transaction, void* control, void* buffer) {
    auto* surfaceTransaction = static_cast<android::SurfaceComposerClient::Transaction*>(transaction);
    auto* layer = static_cast<android::SurfaceControl*>(control);
    const auto graphic = android::GraphicBuffer::fromAHardwareBuffer(
            static_cast<AHardwareBuffer*>(buffer));
    surfaceTransaction->setBuffer(layer, graphic, std::nullopt, std::nullopt, 0 /* producerId */);
}

// ABI-INTEROP: nativeSetDataSpace
extern "C" void native_surface_control_transaction_set_dataspace(
        void* transaction, void* control, int32_t dataspace) {
    auto* surfaceTransaction = static_cast<android::SurfaceComposerClient::Transaction*>(transaction);
    auto* layer = static_cast<android::SurfaceControl*>(control);
    surfaceTransaction->setDataspace(layer, static_cast<android::ui::Dataspace>(dataspace));
}

// ABI-INTEROP: nativeSetBuffer, nativeSetDataSpace, nativeSetDimmingEnabled
extern "C" void native_surface_control_configure_screenshot_layer(
        void* transaction, void* control, void* buffer, int32_t dataspace, bool hdr) {
    native_surface_control_transaction_set_hardware_buffer(transaction, control, buffer);
    native_surface_control_transaction_set_dataspace(transaction, control, dataspace);
    if (hdr) {
        static_cast<android::SurfaceComposerClient::Transaction*>(transaction)->setDimmingEnabled(
                static_cast<android::SurfaceControl*>(control), false);
    }
}
