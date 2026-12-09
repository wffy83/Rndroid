// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
// android.window.WindowInfosListener's original libgui identity and finalizer boundary.
#define LOG_TAG "WindowInfosListener"
#include <android/binder_libbinder.h>
#include <gui/SurfaceComposerClient.h>
#include <gui/WindowInfosUpdate.h>
#include <log/log.h>
#include <cstddef>
#include <type_traits>
#include <utility>

namespace {
class NativeWindowInfosListener final : public android::gui::WindowInfosListener {
public:
    NativeWindowInfosListener(void* context,
            bool (*dispatch)(void*, const void*), void (*release)(void*))
          : mContext(context), mDispatch(dispatch), mRelease(release) {}

    void onWindowInfosChanged(const android::gui::WindowInfosUpdate& update) override {
        // The original JNI callback logs and clears a Java exception, then returns to libgui.
        if (!mDispatch(mContext, &update)) {
            ALOGE("WindowInfosListener.onWindowInfosChanged() failed.");
        }
    }

    ~NativeWindowInfosListener() override { mRelease(mContext); }

private:
    void* const mContext;
    bool (*const mDispatch)(void*, const void*);
    void (*const mRelease)(void*);
};

struct Handle {
    android::sp<NativeWindowInfosListener> listener;
};

struct WindowFields {
    AIBinder* windowToken;
    const int32_t* touchableRects;
    size_t rectCount;
    int32_t displayId;
    int32_t type;
    int32_t frame[4];
    float transform[9];
    bool visible;
    bool cloned;
    bool touchable;
    bool trustedOverlay;
    bool watchOutsideTouch;
};

struct DisplayFields {
    int32_t id;
    int32_t width;
    int32_t height;
    float transform[9];
};

static_assert(std::is_standard_layout_v<android::Rect>);
static_assert(sizeof(android::Rect) == 4 * sizeof(int32_t));
static_assert(offsetof(android::Rect, left) == 0);
static_assert(offsetof(android::Rect, top) == sizeof(int32_t));
static_assert(offsetof(android::Rect, right) == 2 * sizeof(int32_t));
static_assert(offsetof(android::Rect, bottom) == 3 * sizeof(int32_t));

void copyTransform(const android::ui::Transform& source, float (&values)[9]) {
    for (int i = 0; i < 9; ++i) {
        values[i] = source[i % 3][i / 3];
    }
}
} // namespace

extern "C" void* native_window_infos_listener_create(
        void* context, bool (*dispatch)(void*, const void*), void (*release)(void*)) {
    auto listener = android::sp<NativeWindowInfosListener>::make(context, dispatch, release);
    return new Handle{std::move(listener)};
}

extern "C" void native_window_infos_listener_destroy(void* raw) {
    auto* handle = static_cast<Handle*>(raw);
    if (handle == nullptr) return;
    // NativeAllocationRegistry's finalizer removes this identity before dropping its strong ref.
    (void)android::SurfaceComposerClient::getDefault()->removeWindowInfosListener(
            handle->listener);
    delete handle;
}

extern "C" size_t native_window_infos_update_window_count(const void* raw) {
    return static_cast<const android::gui::WindowInfosUpdate*>(raw)->windowInfos.size();
}

extern "C" size_t native_window_infos_update_display_count(const void* raw) {
    return static_cast<const android::gui::WindowInfosUpdate*>(raw)->displayInfos.size();
}

// ABI-INTEROP: SurfaceComposerClient::addWindowInfosListener
extern "C" int32_t native_window_infos_listener_register(const void* raw, void* context,
        void (*receive)(void*, const void*)) {
    auto* handle = static_cast<const Handle*>(raw);
    std::pair<std::vector<android::gui::WindowInfo>, std::vector<android::gui::DisplayInfo>> initial;
    const auto status = android::SurfaceComposerClient::getDefault()->addWindowInfosListener(
            handle->listener, &initial);
    if (status != android::OK) return status;
    android::gui::WindowInfosUpdate snapshot(std::move(initial.first), std::move(initial.second), 0, 0);
    receive(context, &snapshot);
    return android::OK;
}

// ABI-INTEROP: SurfaceComposerClient::removeWindowInfosListener
extern "C" int32_t native_window_infos_listener_unregister(const void* raw) {
    return android::SurfaceComposerClient::getDefault()->removeWindowInfosListener(
            static_cast<const Handle*>(raw)->listener);
}

// ABI-INTEROP: android_view_InputWindowHandle_fromWindowInfo, AIBinder_fromPlatformBinder
extern "C" bool native_window_infos_update_read_window(const void* raw, size_t index,
        WindowFields* output) {
    const auto& windows = static_cast<const android::gui::WindowInfosUpdate*>(raw)->windowInfos;
    if (index >= windows.size()) return false;
    const auto& window = windows[index];
    using Config = android::gui::WindowInfo::InputConfig;
    output->windowToken = AIBinder_fromPlatformBinder(window.windowToken);
    const auto* rects = window.touchableRegion.isEmpty() ? nullptr
            : window.touchableRegion.getArray(&output->rectCount);
    output->touchableRects = reinterpret_cast<const int32_t*>(rects);
    if (rects == nullptr) output->rectCount = 0;
    output->displayId = window.displayId;
    output->type = static_cast<int32_t>(window.layoutParamsType);
    output->frame[0] = window.frameLeft;
    output->frame[1] = window.frameTop;
    output->frame[2] = window.frameRight;
    output->frame[3] = window.frameBottom;
    copyTransform(window.transform, output->transform);
    output->visible = !window.inputConfig.test(Config::NOT_VISIBLE);
    output->cloned = window.inputConfig.test(Config::CLONE);
    output->touchable = !window.inputConfig.test(Config::NOT_TOUCHABLE);
    output->trustedOverlay = window.inputConfig.test(Config::TRUSTED_OVERLAY);
    output->watchOutsideTouch = window.inputConfig.test(Config::WATCH_OUTSIDE_TOUCH);
    return true;
}

// ABI-INTEROP: WindowInfosUpdate, DisplayInfo
extern "C" bool native_window_infos_update_read_display(const void* raw, size_t index,
        DisplayFields* output) {
    const auto& displays = static_cast<const android::gui::WindowInfosUpdate*>(raw)->displayInfos;
    if (index >= displays.size()) return false;
    const auto& display = displays[index];
    output->id = display.displayId;
    output->width = display.logicalWidth;
    output->height = display.logicalHeight;
    copyTransform(display.transform, output->transform);
    return true;
}
