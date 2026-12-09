// Copyright (C) 2010, 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
#include <input/Input.h>
#include <attestation/HmacKeyManager.h>
#include <algorithm>
#include <array>
#include <vector>
#include <cstdint>
#include <limits>
#include <sstream>
#if defined(__ANDROID__)
#include <android/binder_libbinder.h>
#include <binder/Parcel.h>
#include <memory>
#endif

struct NativeMotionReadout {
    int32_t id, deviceId, source, displayId, action, flags, edgeFlags, metaState;
    int32_t buttonState, actionButton, classification, pointerCount, historySize;
    int64_t downTime, eventTime;
    bool touch;
    float cursorX, cursorY;
};
struct NativeMotionPoint { int32_t id, tool; float x, y, rawX, rawY; };
// ABI-INTEROP: android_view_MotionEvent_nativeCopy
extern "C" void* native_motion_event_copy(void* destination, const void* source, bool history) {
    auto* event = static_cast<android::MotionEvent*>(destination);
    if (event == nullptr) event = new android::MotionEvent();
    const auto* original = static_cast<const android::MotionEvent*>(source);
    if (event == original && !history) {
        // The Frame recycler can select an already-recycled aliased source.
        // copyFrom(false) clears its sample vectors before reading the source.
        android::MotionEvent snapshot;
        snapshot.copyFrom(original, true);
        event->copyFrom(&snapshot, false);
    } else {
        event->copyFrom(original, history);
    }
    return event;
}
// ABI-INTEROP: android_view_MotionEvent_nativeDispose
extern "C" void native_motion_event_release(void* event) {
    delete static_cast<android::MotionEvent*>(event);
}

#if defined(__ANDROID__)
// ABI-INTEROP: android_view_MotionEvent_nativeReadFromParcel
extern "C" int32_t native_motion_event_read_parcel(void* existing, const void* parcel, void** out) {
    auto* event = static_cast<android::MotionEvent*>(existing);
    std::unique_ptr<android::MotionEvent> allocated;
    if (event == nullptr) {
        allocated = std::make_unique<android::MotionEvent>();
        event = allocated.get();
    }
    const android::Parcel* source = AParcel_viewPlatformParcel(static_cast<const AParcel*>(parcel));
    const android::status_t result = event->readFromParcel(const_cast<android::Parcel*>(source));
    if (result == android::OK) {
        *out = event;
        allocated.release();
    }
    return result;
}

// ABI-INTEROP: android_view_MotionEvent_nativeWriteToParcel
extern "C" int32_t native_motion_event_write_parcel(const void* event, void* parcel) {
    auto* destination = AParcel_viewPlatformParcel(static_cast<AParcel*>(parcel));
    return static_cast<const android::MotionEvent*>(event)->writeToParcel(destination);
}
#endif
// This is a transient set of reads from the original native object, not a
// second event, cache, source of truth or reduced history/pointer representation.
// ABI-INTEROP: android_view_MotionEvent_nativeGetId, android_view_MotionEvent_nativeGetSource
extern "C" void native_motion_event_readout(const void* borrowed, NativeMotionReadout* out) {
    const auto& event = *static_cast<const android::MotionEvent*>(borrowed);
    *out = {event.getId(), event.getDeviceId(), static_cast<int32_t>(event.getSource()), event.getDisplayId(),
        event.getAction(), event.getFlags(), event.getEdgeFlags(), event.getMetaState(),
        event.getButtonState(), event.getActionButton(), static_cast<int32_t>(event.getClassification()),
        static_cast<int32_t>(event.getPointerCount()), static_cast<int32_t>(event.getHistorySize()),
        event.getDownTime(), event.getEventTime(), event.isTouchEvent(),
        event.getXCursorPosition(), event.getYCursorPosition()};
}
static void* validateSample(const android::MotionEvent& event, int32_t index, int32_t history,
                            void* (*exception)(const char*)) {
    if (index < 0 || static_cast<size_t>(index) >= event.getPointerCount()) {
        std::stringstream message;
        message << "invalid pointerIndex " << index << " for " << event;
        return exception(message.str().c_str());
    }
    if (history != std::numeric_limits<int32_t>::min() &&
        (history < 0 || static_cast<size_t>(history) >= event.getHistorySize())) {
        std::stringstream message;
        message << "historyPos " << history << " out of range for " << event;
        return exception(message.str().c_str());
    }
    return nullptr;
}
// ABI-INTEROP: android_view_MotionEvent_nativeGetAxisValue
extern "C" void* native_motion_event_point(const void* borrowed, int32_t index, int32_t history,
        NativeMotionPoint* out, void* (*exception)(const char*)) {
    const auto& event = *static_cast<const android::MotionEvent*>(borrowed);
    if (void* failure = validateSample(event, index, history, exception)) return failure;
    out->id = event.getPointerId(index);
    out->tool = static_cast<int32_t>(event.getToolType(index));
    if (history == std::numeric_limits<int32_t>::min()) {
        out->x = event.getX(index); out->y = event.getY(index);
        out->rawX = event.getRawX(index); out->rawY = event.getRawY(index);
    } else {
        out->x = event.getHistoricalX(index, history); out->y = event.getHistoricalY(index, history);
        out->rawX = event.getHistoricalRawX(index, history);
        out->rawY = event.getHistoricalRawY(index, history);
    }
    return nullptr;
}
// ABI-INTEROP: android_view_MotionEvent_nativeSetSource
extern "C" void native_motion_event_set_source(void* raw, int32_t source) {
    static_cast<android::MotionEvent*>(raw)->setSource(source);
}
// ABI-INTEROP: android_view_MotionEvent_nativeSetDisplayId
extern "C" void native_motion_event_set_display(void* raw, int32_t display) {
    static_cast<android::MotionEvent*>(raw)->setDisplayId(display);
}
// ABI-INTEROP: android_view_MotionEvent_nativeSetAction
extern "C" void native_motion_event_set_action(void* raw, int32_t action) {
    static_cast<android::MotionEvent*>(raw)->setAction(action);
}
// ABI-INTEROP: android_view_MotionEvent_nativeSetFlags
extern "C" void native_motion_event_set_flags(void* raw, int32_t flags) {
    static_cast<android::MotionEvent*>(raw)->setFlags(flags);
}
// ABI-INTEROP: android_view_MotionEvent_nativeSetButtonState
extern "C" void native_motion_event_set_buttons(void* raw, int32_t buttons) {
    static_cast<android::MotionEvent*>(raw)->setButtonState(buttons);
}
// ABI-INTEROP: android_view_MotionEvent_nativeScale
extern "C" void native_motion_event_scale(void* raw, float scale) {
    static_cast<android::MotionEvent*>(raw)->scale(scale);
}
// ABI-INTEROP: android_view_MotionEvent_nativeOffsetLocation
extern "C" void native_motion_event_offset(void* raw, float x, float y) {
    static_cast<android::MotionEvent*>(raw)->offsetLocation(x, y);
}
// ABI-INTEROP: android_view_MotionEvent_nativeSetCursorPosition
extern "C" void native_motion_event_set_cursor(void* raw, float x, float y) {
    static_cast<android::MotionEvent*>(raw)->setCursorPosition(x, y);
}

// ABI-INTEROP: android_view_MotionEvent_nativeInitialize
extern "C" void* native_motion_event_initialize_single(void* destination, int64_t down, int64_t time,
        int32_t action, float x, float y, float pressure, float size, int32_t meta,
        float xPrecision, float yPrecision, int32_t device, int32_t edges, int32_t source,
        int32_t display) {
    auto* event = static_cast<android::MotionEvent*>(destination);
    if (event == nullptr) event = new android::MotionEvent();
    android::PointerProperties properties;
    properties.clear(); properties.id = 0;
    android::PointerCoords coords;
    coords.clear();
    coords.setAxisValue(AMOTION_EVENT_AXIS_X, x);
    coords.setAxisValue(AMOTION_EVENT_AXIS_Y, y);
    coords.setAxisValue(AMOTION_EVENT_AXIS_PRESSURE, pressure);
    coords.setAxisValue(AMOTION_EVENT_AXIS_SIZE, size);
    android::ui::Transform identity;
    event->initialize(android::InputEvent::nextId(), device, source, display, android::INVALID_HMAC,
                      action, 0, 0, edges, meta, 0, android::MotionClassification::NONE, identity,
                      xPrecision, yPrecision, android::AMOTION_EVENT_INVALID_CURSOR_POSITION,
                      android::AMOTION_EVENT_INVALID_CURSOR_POSITION, identity, down, time, 1, &properties, &coords);
    return event;
}

// The original JNI getPointerCoords -> initialize/addBatch marshalling. The
// eleven named axes come from transformed event getters; other packed axes and
// the resampled bit come from the same raw sample. Reusing raw coords wholesale
// would lose rotation/orientation semantics when Java reconstructs a split.
static android::PointerCoords subsetCoords(const android::MotionEvent& source, size_t index,
                                          size_t sample) {
    const auto* raw = source.getHistoricalRawPointerCoords(index, sample);
    android::PointerCoords coords;
    coords.clear();
    android::BitSet64 packed(raw->bits);
    constexpr std::array<int32_t, 11> axes = {AMOTION_EVENT_AXIS_X, AMOTION_EVENT_AXIS_Y,
            AMOTION_EVENT_AXIS_PRESSURE, AMOTION_EVENT_AXIS_SIZE, AMOTION_EVENT_AXIS_TOUCH_MAJOR,
            AMOTION_EVENT_AXIS_TOUCH_MINOR, AMOTION_EVENT_AXIS_TOOL_MAJOR, AMOTION_EVENT_AXIS_TOOL_MINOR,
            AMOTION_EVENT_AXIS_ORIENTATION, AMOTION_EVENT_AXIS_RELATIVE_X, AMOTION_EVENT_AXIS_RELATIVE_Y};
    for (int32_t axis : axes) {
        float value = source.getHistoricalAxisValue(axis, index, sample);
        if (axis == AMOTION_EVENT_AXIS_X) value -= source.getXOffset();
        if (axis == AMOTION_EVENT_AXIS_Y) value -= source.getYOffset();
        coords.setAxisValue(axis, value);
        packed.clearBit(axis);
    }
    coords.isResampled = raw->isResampled;
    while (!packed.isEmpty()) {
        const uint32_t axis = packed.clearFirstMarkedBit();
        coords.setAxisValue(axis, raw->getAxisValue(axis));
    }
    return coords;
}
// ABI-INTEROP: android_view_MotionEvent_nativeGetPointerCoords, android_view_MotionEvent_nativeInitialize, android_view_MotionEvent_nativeAddBatch
extern "C" void* native_motion_event_subset_sample(void* destination, const void* borrowed,
        const int32_t* indices, size_t count, int32_t action, int32_t sample) {
    const auto& source = *static_cast<const android::MotionEvent*>(borrowed);
    auto* event = static_cast<android::MotionEvent*>(destination);
    if (event == nullptr) event = new android::MotionEvent();
    std::vector<android::PointerCoords> coords(count);
    for (size_t index = 0; index < count; ++index) {
        coords[index] = subsetCoords(source, indices[index], sample);
    }
    const auto time = source.getHistoricalEventTime(sample);
    if (sample == 0) {
        std::vector<android::PointerProperties> properties(count);
        for (size_t index = 0; index < count; ++index) properties[index] = *source.getPointerProperties(indices[index]);
        android::ui::Transform transform;
        transform.set(source.getXOffset(), source.getYOffset());
        android::ui::Transform identity;
        event->initialize(android::InputEvent::nextId(), source.getDeviceId(), source.getSource(),
                source.getDisplayId(), android::INVALID_HMAC, action, 0, source.getFlags(),
                source.getEdgeFlags(), source.getMetaState(), source.getButtonState(),
                source.getClassification(), transform, source.getXPrecision(), source.getYPrecision(),
                android::AMOTION_EVENT_INVALID_CURSOR_POSITION, android::AMOTION_EVENT_INVALID_CURSOR_POSITION,
                identity, source.getDownTime(), time, count, properties.data(), coords.data());
    } else {
        event->addSample(time, coords.data()); // nativeAddBatch's metaState argument is zero.
    }
    return event;
}
// ABI-INTEROP: android_view_MotionEvent_nativeTransform
extern "C" void native_motion_event_transform(void* event, const float* values) {
    std::array<float, 9> matrix;
    std::copy_n(values, matrix.size(), matrix.begin());
    static_cast<android::MotionEvent*>(event)->transform(matrix);
}
// ABI-INTEROP: android_view_MotionEvent_nativeApplyTransform
extern "C" void native_motion_event_apply_transform(void* event, const float* values) {
    std::array<float, 9> matrix;
    std::copy_n(values, matrix.size(), matrix.begin());
    static_cast<android::MotionEvent*>(event)->applyTransform(matrix);
}
// ABI-INTEROP: android_view_MotionEvent_nativeGetSurfaceRotation
extern "C" int32_t native_motion_event_surface_rotation(const void* event) {
    const auto rotation = static_cast<const android::MotionEvent*>(event)->getSurfaceRotation();
    return rotation ? static_cast<int32_t>(*rotation) : -1;
}
// ABI-INTEROP: android_view_MotionEvent_nativeGetAxisValue
extern "C" void* native_motion_event_axis(const void* borrowed, int32_t axis, int32_t index,
        int32_t history, float* out, void* (*exception)(const char*)) {
    const auto& event = *static_cast<const android::MotionEvent*>(borrowed);
    if (void* failure = validateSample(event, index, history, exception)) return failure;
    *out = history == std::numeric_limits<int32_t>::min() ? event.getAxisValue(axis, index)
                                                       : event.getHistoricalAxisValue(axis, index, history);
    return nullptr;
}
// ABI-INTEROP: android_view_MotionEvent_nativeFindPointerIndex
extern "C" int32_t native_motion_event_find_pointer(const void* event, int32_t id) {
    return static_cast<const android::MotionEvent*>(event)->findPointerIndex(id);
}
