/*
 * Copyright (C) 2026 The Android Open Source Project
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
#pragma once

#include <InputReaderBase.h>
#include <android/os/IInputConstants.h>
#include <input/Input.h>
#include <input/DisplayViewport.h>

#include <cstdint>
#include <memory>
#include <mutex>
#include <set>
#include <vector>

namespace android {

class PointerController;

// The Reader-visible mLock/mLocked fields of AOSP NativeInputManager. This state
// belongs to the one C++ policy, not to translated InputManagerService or a
// second inputflinger. Pointer/sprite controllers must later join this same
// monitor when their original callback path becomes active; they are not
// constructed by the Reader's initial configuration callback.
struct NativeInputPolicyState {
    std::mutex mLock;
    struct Locked {
        std::vector<DisplayViewport> viewports{};
        int32_t pointerSpeed{0};
        float pointerAcceleration{os::IInputConstants::DEFAULT_POINTER_ACCELERATION};
        bool pointerGesturesEnabled{true};
        bool showTouches{false};
        PointerCaptureRequest pointerCaptureRequest{};
        int32_t pointerDisplayId{ADISPLAY_ID_DEFAULT};
        int32_t touchpadPointerSpeed{0};
        bool touchpadNaturalScrollingEnabled{true};
        bool touchpadTapToClickEnabled{true};
        bool touchpadRightClickZoneEnabled{false};
        std::set<int32_t> disabledInputDevices{};
        bool stylusButtonMotionEventsEnabled{true};
        bool stylusPointerIconEnabled{false};
        // Original NativeInputManager.mLocked.pointerController: weak, under this same mLock.
        // No controller is constructed merely to refresh an initially empty cache.
        std::weak_ptr<PointerController> pointerController{};
        bool systemUiLightsOut{false};
    } mLocked;

    // Called after the translated Java-side getters and before returning the
    // configuration to the original InputReader constructor/refresh path.
    void applyReaderConfiguration(InputReaderConfiguration* outConfig);
};

} // namespace android
