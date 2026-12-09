// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
// P0 marshalling checks against the actual InputEvent_test.cpp/CTS MotionEvent
// inputs. Link this with production native.cpp and the existing AOSP libinput.
#include <attestation/HmacKeyManager.h>
#include <input/Input.h>
#include <gtest/gtest.h>
#include <memory>
#include <string>

extern "C" void* native_motion_event_initialize_single(void*, int64_t, int64_t, int32_t,
        float, float, float, float, int32_t, float, float, int32_t, int32_t, int32_t, int32_t);
extern "C" void* native_motion_event_subset_sample(void*, const void*, const int32_t*, size_t, int32_t, int32_t);
extern "C" void native_motion_event_transform(void*, const float*);
extern "C" void* native_motion_event_copy(void*, const void*, bool);
extern "C" void* native_motion_event_axis(const void*, int32_t, int32_t, int32_t, float*, void* (*)(const char*));

namespace android {
TEST(NativeMotionEvent, RecycledSourceAliasCopiesCurrentSampleBeforeRemovingHistory) {
    std::unique_ptr<MotionEvent> event(static_cast<MotionEvent*>(native_motion_event_initialize_single(
            nullptr, 1000, 2000, AMOTION_EVENT_ACTION_MOVE, 3, 5, 1, 1,
            0, 1, 1, 0, 0, AINPUT_SOURCE_TOUCHSCREEN, 0)));
    PointerCoords current;
    current.clear();
    current.setAxisValue(AMOTION_EVENT_AXIS_X, 17);
    current.setAxisValue(AMOTION_EVENT_AXIS_Y, 23);
    event->addSample(3000, &current);
    const auto id = event->getId();
    // A recycled source can be picked as the destination by the shared Frame pool.
    // Full-history self-copy is harmless; truncation must preserve the old last sample.
    EXPECT_EQ(event.get(), native_motion_event_copy(event.get(), event.get(), true));
    ASSERT_EQ(1U, event->getHistorySize());
    EXPECT_EQ(event.get(), native_motion_event_copy(event.get(), event.get(), false));
    EXPECT_EQ(0U, event->getHistorySize());
    EXPECT_EQ(id, event->getId());
    EXPECT_EQ(1000, event->getDownTime());
    EXPECT_EQ(3000, event->getEventTime());
    EXPECT_FLOAT_EQ(17, event->getX(0));
    EXPECT_FLOAT_EQ(23, event->getY(0));
}

TEST(NativeMotionEvent, SingleObtainAndTransformPreserveNativeIdentityAndRawPosition) {
    std::unique_ptr<MotionEvent> event(static_cast<MotionEvent*>(native_motion_event_initialize_single(
            nullptr, 1000000, 2000000, AMOTION_EVENT_ACTION_CANCEL, 3, 5, 1, 1,
            AMETA_SHIFT_ON, 1, 1, 0, 0, AINPUT_SOURCE_CLASS_POINTER, 0)));
    ASSERT_NE(nullptr, event);
    EXPECT_EQ(1U, event->getPointerCount());
    EXPECT_EQ(0, event->getPointerId(0));
    EXPECT_EQ(ToolType::UNKNOWN, event->getToolType(0));
    EXPECT_EQ(AMOTION_EVENT_ACTION_CANCEL, event->getAction());
    EXPECT_EQ(1000000, event->getDownTime());
    EXPECT_EQ(2000000, event->getEventTime());
    EXPECT_EQ(AMETA_SHIFT_ON, event->getMetaState());
    EXPECT_FLOAT_EQ(1, event->getPressure(0));
    EXPECT_FLOAT_EQ(1, event->getSize(0));
    const auto id = event->getId();
    const std::array<float, 9> rotate = {0, -1, 0, 1, 0, 0, 0, 0, 1};
    native_motion_event_transform(event.get(), rotate.data());
    EXPECT_EQ(id, event->getId());
    EXPECT_FLOAT_EQ(-5, event->getX(0));
    EXPECT_FLOAT_EQ(3, event->getY(0));
    EXPECT_FLOAT_EQ(3, event->getRawX(0));
    EXPECT_FLOAT_EQ(5, event->getRawY(0));
}

TEST(NativeMotionEvent, SplitMarshallingPreservesSelectedAxesHistoryAndReinitializesNativeFields) {
    PointerProperties properties[] = {{2, ToolType::FINGER}, {9, ToolType::STYLUS}};
    PointerCoords coords[2];
    for (auto& point : coords) {
        point.clear();
        point.setAxisValue(AMOTION_EVENT_AXIS_X, 12);
        point.setAxisValue(AMOTION_EVENT_AXIS_Y, 24);
        point.setAxisValue(AMOTION_EVENT_AXIS_PRESSURE, 0.75);
        point.setAxisValue(AMOTION_EVENT_AXIS_ORIENTATION, 0.2);
        point.setAxisValue(AMOTION_EVENT_AXIS_RELATIVE_X, 3);
        point.setAxisValue(AMOTION_EVENT_AXIS_GENERIC_1, 0.625);
        point.isResampled = true;
    }
    ui::Transform transform;
    transform.set({0, -1, 7, 1, 0, 9, 0, 0, 1});
    ui::Transform identity;
    MotionEvent source;
    source.initialize(123, 17, AINPUT_SOURCE_TOUCHSCREEN, 2, INVALID_HMAC,
            AMOTION_EVENT_ACTION_POINTER_UP | (1 << 8), AMOTION_EVENT_BUTTON_SECONDARY,
            AMOTION_EVENT_FLAG_CANCELED, AMOTION_EVENT_EDGE_FLAG_TOP, AMETA_ALT_ON,
            AMOTION_EVENT_BUTTON_PRIMARY, MotionClassification::AMBIGUOUS_GESTURE,
            transform, 0.5, 0.25, AMOTION_EVENT_INVALID_CURSOR_POSITION,
            AMOTION_EVENT_INVALID_CURSOR_POSITION, identity, 100, 200, 2, properties, coords);
    coords[1].setAxisValue(AMOTION_EVENT_AXIS_X, 17);
    source.addSample(300, coords);
    // The Rust owner selects ids/actions; this checks the real JNI replacement
    // of getPointerCoords -> initialize/addBatch, including the current sample.
    const int32_t indices[] = {1};
    std::unique_ptr<MotionEvent> split;
    for (size_t sample = 0; sample <= source.getHistorySize(); ++sample) {
        auto* result = static_cast<MotionEvent*>(native_motion_event_subset_sample(
                split.get(), &source, indices, 1, AMOTION_EVENT_ACTION_CANCEL, sample));
        if (!split) split.reset(result); else EXPECT_EQ(split.get(), result);
    }
    ASSERT_EQ(1U, split->getPointerCount());
    EXPECT_EQ(9, split->getPointerId(0));
    EXPECT_EQ(ToolType::STYLUS, split->getToolType(0));
    EXPECT_EQ(1U, split->getHistorySize());
    EXPECT_EQ(100, split->getDownTime());
    EXPECT_EQ(300, split->getEventTime());
    EXPECT_EQ(AMOTION_EVENT_ACTION_CANCEL, split->getAction());
    EXPECT_EQ(0, split->getActionButton()); // initialize(), not copyFrom().
    EXPECT_EQ(source.getFlags(), split->getFlags());
    EXPECT_EQ(source.getDeviceId(), split->getDeviceId());
    EXPECT_EQ(source.getDisplayId(), split->getDisplayId());
    EXPECT_EQ(source.getClassification(), split->getClassification());
    EXPECT_EQ(INVALID_HMAC, split->getHmac());
    for (size_t sample = 0; sample <= source.getHistorySize(); ++sample) {
        EXPECT_EQ(source.getHistoricalEventTime(sample), split->getHistoricalEventTime(sample));
        for (int axis : {AMOTION_EVENT_AXIS_X, AMOTION_EVENT_AXIS_Y, AMOTION_EVENT_AXIS_PRESSURE,
                AMOTION_EVENT_AXIS_ORIENTATION, AMOTION_EVENT_AXIS_RELATIVE_X, AMOTION_EVENT_AXIS_GENERIC_1}) {
            EXPECT_FLOAT_EQ(source.getHistoricalAxisValue(axis, 1, sample),
                            split->getHistoricalAxisValue(axis, 0, sample));
        }
        EXPECT_TRUE(split->isResampled(0, sample));
    }
    EXPECT_EQ(123, source.getId());
    EXPECT_EQ(AMOTION_EVENT_ACTION_POINTER_UP | (1 << 8), source.getAction());
    EXPECT_EQ(2U, source.getPointerCount());
}

static std::string exceptionText;
static void* exception(const char* text) { exceptionText = text; return &exceptionText; }
TEST(NativeMotionEvent, InvalidAxisReadPreservesOutputAndChecksPointerBeforeHistory) {
    std::unique_ptr<MotionEvent> event(static_cast<MotionEvent*>(native_motion_event_initialize_single(
            nullptr, 0, 0, 0, 2, 4, 1, 1, 0, 1, 1, 0, 0, AINPUT_SOURCE_TOUCHSCREEN, 0)));
    float output = 77;
    EXPECT_EQ(&exceptionText, native_motion_event_axis(event.get(), 0, -1, -1, &output, exception));
    EXPECT_EQ(0U, exceptionText.find("invalid pointerIndex -1 for "));
    EXPECT_FLOAT_EQ(77, output);
    EXPECT_EQ(&exceptionText, native_motion_event_axis(event.get(), 0, 0, -1, &output, exception));
    EXPECT_EQ(0U, exceptionText.find("historyPos -1 out of range for "));
    EXPECT_FLOAT_EQ(77, output);
    EXPECT_EQ(nullptr, native_motion_event_axis(event.get(), 0, 0, INT32_MIN, &output, exception));
    EXPECT_FLOAT_EQ(2, output);
}
}  // namespace android
