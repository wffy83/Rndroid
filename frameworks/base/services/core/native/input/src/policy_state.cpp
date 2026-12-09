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

#include <native_input/policy_state.h>

#include <cmath>

namespace android {

void NativeInputPolicyState::applyReaderConfiguration(InputReaderConfiguration* outConfig) {
    // Original NativeInputManager::getReaderConfiguration tail. Keep the lock
    // around the entire snapshot, including DisplayViewport conversion.
    std::scoped_lock _l(mLock);
    outConfig->pointerVelocityControlParameters.scale = exp2f(mLocked.pointerSpeed * 0.25f);
    outConfig->pointerVelocityControlParameters.acceleration = mLocked.pointerAcceleration;
    outConfig->pointerGesturesEnabled = mLocked.pointerGesturesEnabled;
    outConfig->showTouches = mLocked.showTouches;
    outConfig->pointerCaptureRequest = mLocked.pointerCaptureRequest;
    outConfig->setDisplayViewports(mLocked.viewports);
    outConfig->defaultPointerDisplayId = mLocked.pointerDisplayId;
    outConfig->touchpadPointerSpeed = mLocked.touchpadPointerSpeed;
    outConfig->touchpadNaturalScrollingEnabled = mLocked.touchpadNaturalScrollingEnabled;
    outConfig->touchpadTapToClickEnabled = mLocked.touchpadTapToClickEnabled;
    outConfig->touchpadRightClickZoneEnabled = mLocked.touchpadRightClickZoneEnabled;
    outConfig->disabledDevices = mLocked.disabledInputDevices;
    outConfig->stylusButtonMotionEventsEnabled = mLocked.stylusButtonMotionEventsEnabled;
    outConfig->stylusPointerIconEnabled = mLocked.stylusPointerIconEnabled;
}

} // namespace android
