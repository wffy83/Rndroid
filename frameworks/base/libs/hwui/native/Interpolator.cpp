/* SPDX-License-Identifier: Apache-2.0 */
#include "include/native_hwui_interpolator.h"
#include "../Interpolator.h"
#include "../SkiaInterpolator.h"
#include <log/log.h>
#include <vector>

using namespace android::uirenderer;

void* native_hwui_interpolator_accelerate_decelerate() {
    return new AccelerateDecelerateInterpolator();
}
void* native_hwui_interpolator_decelerate(float factor) {
    return new DecelerateInterpolator(factor);
}
// ABI-INTEROP: createAccelerateInterpolator
void* native_hwui_interpolator_accelerate(float factor) {
    return new AccelerateInterpolator(factor);
}
// ABI-INTEROP: createAnticipateInterpolator
extern "C" void* native_hwui_interpolator_anticipate(float tension) {
    return new AnticipateInterpolator(tension);
}
// ABI-INTEROP: createOvershootInterpolator
extern "C" void* native_hwui_interpolator_overshoot(float tension) {
    return new OvershootInterpolator(tension);
}
// ABI-INTEROP: createAnticipateOvershootInterpolator
extern "C" void* native_hwui_interpolator_anticipate_overshoot(float tension) {
    return new AnticipateOvershootInterpolator(tension);
}
// ABI-INTEROP: createCycleInterpolator
extern "C" void* native_hwui_interpolator_cycle(float cycles) {
    return new CycleInterpolator(cycles);
}
// ABI-INTEROP: createBounceInterpolator
extern "C" void* native_hwui_interpolator_bounce() {
    return new BounceInterpolator();
}
void* native_hwui_interpolator_linear() {
    return new LinearInterpolator();
}
void* native_hwui_interpolator_path(const float* x, const float* y, size_t count) {
    LOG_ALWAYS_FATAL_IF(count == 0, "Invalid path interpolator, x size: %zu, y size: %zu", count, count);
    std::vector<float> nativeX(x, x + count);
    std::vector<float> nativeY(y, y + count);
    return new PathInterpolator(std::move(nativeX), std::move(nativeY));
}

// ABI-INTEROP: the original android.graphics.Interpolator JNI peer operations.
void* native_hwui_graphics_interpolator_new(int values, int frames) {
    return new SkiaInterpolator(values, frames);
}
void native_hwui_graphics_interpolator_delete(void* interpolator) {
    delete static_cast<SkiaInterpolator*>(interpolator);
}
bool native_hwui_graphics_interpolator_set_key_frame(
        void* interpolator, int index, int32_t time, const float* values) {
    return static_cast<SkiaInterpolator*>(interpolator)->setKeyFrame(
            index, static_cast<uint32_t>(time), values, nullptr);
}
int native_hwui_graphics_interpolator_time_to_values(
        const void* interpolator, int32_t time, float* values) {
    return static_cast<int>(static_cast<const SkiaInterpolator*>(interpolator)->timeToValues(
            static_cast<uint32_t>(time), values));
}
