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

#define LOG_TAG "InputManager-Native"
#define ATRACE_TAG ATRACE_TAG_INPUT

#include <input/InputDevice.h>
#include <android-base/file.h>
#include <android-base/stringprintf.h>
#include <input/KeyCharacterMap.h>
#include <input/PointerController.h>
#include <gui/SurfaceControl.h>
#include <InputDispatcherPolicyInterface.h>
#include <InputReaderBase.h>
#include <binder/IServiceManager.h>
#include <binder/Parcel.h>
#include <utils/Timers.h>
#include <android/binder_libbinder.h>
#include <InputManager.h>
#include <native_handler/runtime.h>
#include <native_input/native_manager.h>
#include <native_input_application/handle.h>
#include <native_input/policy_state.h>
#include "PowerManagerServiceNative.h"
#include <utils/Log.h>
#include <utils/Looper.h>
#include <utils/String16.h>
#include <utils/String8.h>
#include <utils/Trace.h>

#include <algorithm>
#include <atomic>
#include <cstdlib>
#include <mutex>
#include <cstring>
#include <memory>
#include <string>
#include <vector>

// The original JNI callback materializes independent InputDevice objects before it enters
// InputManagerService. Keep the complete Reader payload (including an independent KCM copy)
// across the C ABI; the Handler's reached notification projects only id/generation today.
struct NativeInputDevicesSnapshot {
    explicit NativeInputDevicesSnapshot(const std::vector<android::InputDeviceInfo>& source)
          : devices(source) {
        for (auto& device : devices) {
            if (const auto map = device.getKeyCharacterMap()) {
                device.setKeyCharacterMap(std::make_shared<android::KeyCharacterMap>(*map));
            }
        }
    }
    std::vector<android::InputDeviceInfo> devices;
};

namespace android {
namespace {

[[noreturn]] void unconnectedPolicyCallback(const char* callback) {
    LOG_ALWAYS_FATAL("NativeInputManager policy callback %s is not yet connected", callback);
}

// The original NativeInputManager policy is in system_server, while InputManager,
// Reader and Dispatcher remain AOSP C++ owners. Constructor configuration and the
// reached touch-calibration, configuration and device-list callbacks are wired here.
// Other Reader/Dispatcher callbacks remain explicit fatal gaps until their consumers land.
class NativeInputManager final : public virtual InputReaderPolicyInterface,
                                 public virtual InputDispatcherPolicyInterface,
                                 public PointerControllerPolicyInterface {
public:
    NativeInputManager(const void* owner, const sp<Looper>& looper,
                       NativeInputReaderConfigurationCallback reader,
                       NativeInputDispatcherConfigurationCallback dispatcher,
                       NativeInputTouchCalibrationCallback touchCalibration,
                       NativeInputNotifyConfigurationChangedCallback notifyConfiguration,
                       NativeInputNotifyDevicesChangedCallback notifyDevices,
                       NativeInputNotifySwitchCallback notifySwitch,
                       NativeInputNotifyFocusChangedCallback notifyFocus,
                       NativeInputPointerDownOutsideFocusCallback pointerDownOutsideFocus,
                       NativeInputNotifyChannelBrokenCallback notifyBroken,
                       NativeInputNotifyNoFocusedWindowAnrCallback notifyNoFocusAnr,
                       NativeInputNotifyWindowUnresponsiveCallback notifyUnresponsive,
                       NativeInputNotifyWindowResponsiveCallback notifyResponsive,
                       NativeInputSystemReadyCallback systemReady,
                       NativeInputKeyboardOverlayCallback keyboardOverlay,
                       NativeInputInterceptMotionCallback interceptMotion,
                       NativeInputInterceptKeyCallback interceptKey,
                       NativeInputInterceptKeyBeforeDispatchCallback interceptKeyBeforeDispatch,
                       NativeInputDispatchUnhandledKeyCallback dispatchUnhandledKey,
                       NativeInputPointerCallbacks pointer)
          : mOwner(owner), mLooper(looper), mReader(reader), mDispatcher(dispatcher),
            mTouchCalibration(touchCalibration), mNotifyConfiguration(notifyConfiguration),
            mNotifyDevices(notifyDevices), mNotifySwitch(notifySwitch), mNotifyFocus(notifyFocus), mPointerDownOutsideFocus(pointerDownOutsideFocus),
            mNotifyBroken(notifyBroken), mNotifyNoFocusAnr(notifyNoFocusAnr),
            mNotifyUnresponsive(notifyUnresponsive), mNotifyResponsive(notifyResponsive),
            mSystemReady(systemReady), mKeyboardOverlay(keyboardOverlay),
            mInterceptMotion(interceptMotion), mInterceptKey(interceptKey),
            mInterceptKeyBeforeDispatch(interceptKeyBeforeDispatch),
            mDispatchUnhandledKey(dispatchUnhandledKey), mPointer(pointer), mInteractive(true) {
        // AOSP constructor order: Dispatcher -> Processor -> Blocker -> Reader.
        // Reader calls getReaderConfiguration synchronously from its constructor.
        InputManager* manager = new InputManager(this, *this);
        mInputManager = manager;
        // Original native constructor publishes inputflinger before Java-side
        // InputManagerService constructs its later subowners. It ignores status.
        defaultServiceManager()->addService(String16("inputflinger"), manager);
    }

    void getReaderConfiguration(InputReaderConfiguration* configuration) override {
        ATRACE_CALL();
        mReader(mOwner, configuration, &mPolicyState);
    }
    InputDispatcherConfiguration getDispatcherConfiguration() override {
        ATRACE_CALL();
        InputDispatcherConfiguration configuration;
        mDispatcher(mOwner, &configuration);
        return configuration;
    }

    void setInteractive(bool interactive) {
        mInteractive = interactive;
    }

    bool dumpToFd(int fd) {
        using android::base::StringPrintf;
        auto text = StringPrintf("Input Manager State:\n  Interactive: %s\n",
                                 mInteractive.load() ? "true" : "false");
        {
            std::scoped_lock guard(mPolicyState.mLock);
            const auto& state = mPolicyState.mLocked;
            text += StringPrintf("  System UI Lights Out: %s\n  Pointer Speed: %d\n"
                                 "  Pointer Acceleration: %.3f\n  Pointer Gestures Enabled: %s\n"
                                 "  Show Touches: %s\n  Pointer Capture: %s, seq=%u\n",
                                 state.systemUiLightsOut ? "true" : "false", state.pointerSpeed,
                                 state.pointerAcceleration, state.pointerGesturesEnabled ? "true" : "false",
                                 state.showTouches ? "true" : "false",
                                 state.pointerCaptureRequest.enable ? "Enabled" : "Disabled",
                                 state.pointerCaptureRequest.seq);
            if (const auto controller = state.pointerController.lock()) {
                controller->dump(text);
            }
        }
        text += '\n';
        // Reader and Dispatcher take their own locks. Release the policy lock first.
        mInputManager->dump(text);
        return android::base::WriteStringToFd(text, fd);
    }

    void setStylusButtonMotionEventsEnabled(bool enabled) {
        {
            std::scoped_lock _l(mPolicyState.mLock);
            if (mPolicyState.mLocked.stylusButtonMotionEventsEnabled == enabled) {
                return;
            }
            mPolicyState.mLocked.stylusButtonMotionEventsEnabled = enabled;
        }
        mInputManager->getReader().requestRefreshConfiguration(
                InputReaderConfiguration::Change::STYLUS_BUTTON_REPORTING);
    }

    void setStylusPointerIconEnabled(bool enabled) {
        {
            std::scoped_lock _l(mPolicyState.mLock);
            if (mPolicyState.mLocked.stylusPointerIconEnabled == enabled) {
                return;
            }
            mPolicyState.mLocked.stylusPointerIconEnabled = enabled;
        }
        mInputManager->getReader().requestRefreshConfiguration(
                InputReaderConfiguration::Change::DISPLAY_INFO);
    }

    void setPointerSpeed(int32_t speed) {
        {
            std::scoped_lock _l(mPolicyState.mLock);
            if (mPolicyState.mLocked.pointerSpeed == speed) return;
            ALOGI("Setting pointer speed to %d.", speed);
            mPolicyState.mLocked.pointerSpeed = speed;
        }
        mInputManager->getReader().requestRefreshConfiguration(
                InputReaderConfiguration::Change::POINTER_SPEED);
    }

    void setDisplayViewports(const NativeInputDisplayViewport* values, size_t count) {
        std::vector<DisplayViewport> viewports;
        viewports.reserve(count);
        for (size_t i = 0; i < count; ++i) {
            const NativeInputDisplayViewport& value = values[i];
            DisplayViewport viewport;
            viewport.displayId = value.display_id;
            viewport.orientation = static_cast<ui::Rotation>(value.orientation);
            viewport.logicalLeft = value.logical_frame[0];
            viewport.logicalTop = value.logical_frame[1];
            viewport.logicalRight = value.logical_frame[2];
            viewport.logicalBottom = value.logical_frame[3];
            viewport.physicalLeft = value.physical_frame[0];
            viewport.physicalTop = value.physical_frame[1];
            viewport.physicalRight = value.physical_frame[2];
            viewport.physicalBottom = value.physical_frame[3];
            viewport.deviceWidth = value.device_width;
            viewport.deviceHeight = value.device_height;
            viewport.isActive = value.is_active;
            viewport.uniqueId.assign(reinterpret_cast<const char*>(value.unique_id),
                                     value.unique_id_len);
            if (value.physical_port >= 0) {
                viewport.physicalPort = static_cast<uint8_t>(value.physical_port);
            }
            viewport.type = static_cast<ViewportType>(value.viewport_type);
            ALOGI("Viewport [%zu] to add: %s, isActive: %s", i,
                  viewport.uniqueId.c_str(), viewport.isActive ? "true" : "false");
            viewports.push_back(std::move(viewport));
        }
        {
            std::scoped_lock _l(mPolicyState.mLock);
            mPolicyState.mLocked.viewports = std::move(viewports);
            std::shared_ptr<PointerController> controller =
                    mPolicyState.mLocked.pointerController.lock();
            if (controller != nullptr) {
                controller->onDisplayViewportsUpdated(mPolicyState.mLocked.viewports);
            }
        }
        mInputManager->getReader().requestRefreshConfiguration(
                InputReaderConfiguration::Change::DISPLAY_INFO);
    }

    void setFocusedDisplay(int32_t displayId) {
        // The same native manager/Dispatcher as the original JNI receiver. In
        // particular, the initial default display (0) is not a no-op here.
        mInputManager->getDispatcher().setFocusedDisplay(displayId);
    }

    void setFocusedApplication(int32_t displayId, const void* borrowedApplication) {
        if (borrowedApplication == nullptr) return;
        std::shared_ptr<InputApplicationHandle> handle =
                nativeInputApplicationHandle(borrowedApplication);
        handle->updateInfo();
        mInputManager->getDispatcher().setFocusedApplication(displayId, handle);
    }

    void setSystemUiLightsOut(bool lightsOut) {
        std::scoped_lock _l(mPolicyState.mLock);
        if (mPolicyState.mLocked.systemUiLightsOut == lightsOut) return;
        mPolicyState.mLocked.systemUiLightsOut = lightsOut;
        std::shared_ptr<PointerController> controller = mPolicyState.mLocked.pointerController.lock();
        if (controller == nullptr) return;
        controller->setInactivityTimeout(lightsOut ? InactivityTimeout::SHORT : InactivityTimeout::NORMAL);
    }

    void setPointerDisplayId(int32_t displayId) {
        {
            std::scoped_lock _l(mPolicyState.mLock);
            if (mPolicyState.mLocked.pointerDisplayId == displayId) return;
            ALOGI("Setting pointer display id to %d.", displayId);
            mPolicyState.mLocked.pointerDisplayId = displayId;
        }
        mInputManager->getReader().requestRefreshConfiguration(
                InputReaderConfiguration::Change::DISPLAY_INFO);
    }

    void setTouchpadPointerSpeed(int32_t speed) {
        {
            std::scoped_lock _l(mPolicyState.mLock);
            if (mPolicyState.mLocked.touchpadPointerSpeed == speed) return;
            ALOGI("Setting touchpad pointer speed to %d.", speed);
            mPolicyState.mLocked.touchpadPointerSpeed = speed;
        }
        mInputManager->getReader().requestRefreshConfiguration(
                InputReaderConfiguration::Change::TOUCHPAD_SETTINGS);
    }

    void setTouchpadNaturalScrollingEnabled(bool enabled) {
        {
            std::scoped_lock _l(mPolicyState.mLock);
            if (mPolicyState.mLocked.touchpadNaturalScrollingEnabled == enabled) return;
            ALOGI("Setting touchpad natural scrolling to %s.", enabled ? "true" : "false");
            mPolicyState.mLocked.touchpadNaturalScrollingEnabled = enabled;
        }
        mInputManager->getReader().requestRefreshConfiguration(
                InputReaderConfiguration::Change::TOUCHPAD_SETTINGS);
    }

    void setTouchpadTapToClickEnabled(bool enabled) {
        {
            std::scoped_lock _l(mPolicyState.mLock);
            if (mPolicyState.mLocked.touchpadTapToClickEnabled == enabled) return;
            ALOGI("Setting touchpad tap to click to %s.", enabled ? "true" : "false");
            mPolicyState.mLocked.touchpadTapToClickEnabled = enabled;
        }
        mInputManager->getReader().requestRefreshConfiguration(
                InputReaderConfiguration::Change::TOUCHPAD_SETTINGS);
    }

    void setTouchpadRightClickZoneEnabled(bool enabled) {
        {
            std::scoped_lock _l(mPolicyState.mLock);
            if (mPolicyState.mLocked.touchpadRightClickZoneEnabled == enabled) return;
            ALOGI("Setting touchpad right click zone to %s.", enabled ? "true" : "false");
            mPolicyState.mLocked.touchpadRightClickZoneEnabled = enabled;
        }
        mInputManager->getReader().requestRefreshConfiguration(
                InputReaderConfiguration::Change::TOUCHPAD_SETTINGS);
    }

    void setShowTouches(bool enabled) {
        {
            std::scoped_lock _l(mPolicyState.mLock);
            if (mPolicyState.mLocked.showTouches == enabled) return;
            ALOGI("Setting show touches feature to %s.", enabled ? "enabled" : "disabled");
            mPolicyState.mLocked.showTouches = enabled;
        }
        mInputManager->getReader().requestRefreshConfiguration(
                InputReaderConfiguration::Change::SHOW_TOUCHES);
    }

    void notifyKeyGestureTimeoutsChanged() {
        mInputManager->getDispatcher().requestRefreshConfiguration();
    }

    void setMotionClassifierEnabled(bool enabled) {
        mInputManager->getProcessor().setMotionClassifierEnabled(enabled);
    }

    void setMaximumObscuringOpacityForTouch(float opacity) {
        mInputManager->getDispatcher().setMaximumObscuringOpacityForTouch(opacity);
    }

    void setInputDispatchMode(bool enabled, bool frozen) {
        mInputManager->getDispatcher().setInputDispatchMode(enabled, frozen);
    }

    int32_t injectInputEvent(const InputEvent* event, int32_t targetUid, int32_t mode) {
        const std::optional<int32_t> uid = targetUid == -1 ? std::nullopt
                                                          : std::make_optional(targetUid);
        const auto result = mInputManager->getDispatcher().injectInputEvent(
                event, uid, static_cast<os::InputEventInjectionSync>(mode),
                std::chrono::milliseconds(30000), POLICY_FLAG_DISABLE_KEY_REPEAT);
        return static_cast<int32_t>(result);
    }

    status_t start() { return mInputManager->start(); }

    void monitor() {
        mInputManager->getReader().monitor();
        mInputManager->getDispatcher().monitor();
    }

    void reloadPointerIcons() {
        // AOSP NativeInputManager::reloadPointerIcons keeps mLock across the weak upgrade
        // and PointerController's own resource reload. The controller remains absent until
        // the Reader's original obtainPointerController callback creates it.
        std::scoped_lock _l(mPolicyState.mLock);
        std::shared_ptr<PointerController> controller =
                mPolicyState.mLocked.pointerController.lock();
        if (controller != nullptr) controller->reloadPointerResources();
    }

    void setPointerIconType(PointerIconStyle icon) {
        std::scoped_lock lock(mPolicyState.mLock);
        if (const auto controller = mPolicyState.mLocked.pointerController.lock()) {
            controller->updatePointerIcon(icon);
        }
    }

    void reloadDeviceAliases() {
        mInputManager->getReader().requestRefreshConfiguration(
                InputReaderConfiguration::Change::DEVICE_ALIAS);
    }

    void reloadKeyboardLayouts() {
        mInputManager->getReader().requestRefreshConfiguration(
                InputReaderConfiguration::Change::KEYBOARD_LAYOUTS);
    }

    bool setInTouchMode(bool inTouchMode, int32_t pid, int32_t uid, bool hasPermission,
                        int32_t displayId) {
        return mInputManager->getDispatcher().setInTouchMode(inTouchMode, pid, uid,
                                                             hasPermission, displayId);
    }

    int32_t getSwitchState(int32_t deviceId, uint32_t sourceMask, int32_t sw) {
        return mInputManager->getReader().getSwitchState(deviceId, sourceMask, sw);
    }

    int32_t getKeyCodeState(int32_t deviceId, uint32_t sourceMask, int32_t keyCode) {
        return mInputManager->getReader().getKeyCodeState(deviceId, sourceMask, keyCode);
    }

    int32_t getScanCodeState(int32_t deviceId, uint32_t sourceMask, int32_t scanCode) {
        return mInputManager->getReader().getScanCodeState(deviceId, sourceMask, scanCode);
    }

    bool canDispatchToDisplay(int32_t deviceId, int32_t displayId) {
        return mInputManager->getReader().canDispatchToDisplay(deviceId, displayId);
    }
    bool isInputDeviceEnabled(int32_t deviceId) {
        return mInputManager->getReader().isInputDeviceEnabled(deviceId);
    }

    void getLights(int32_t deviceId, void* context, NativeInputLightsResultCallback complete) {
        const std::vector<InputDeviceLightInfo> lights =
                mInputManager->getReader().getLights(deviceId);
        std::vector<String16> names;
        std::vector<NativeInputLightView> views;
        names.reserve(lights.size());
        views.reserve(lights.size());
        for (const InputDeviceLightInfo& light : lights) {
            int32_t type;
            switch (light.type) {
                case InputDeviceLightType::INPUT: type = 10001; break;
                case InputDeviceLightType::PLAYER_ID: type = 10002; break;
                case InputDeviceLightType::KEYBOARD_BACKLIGHT: type = 10003; break;
                default:
                    ALOGW("Unknown light type %d", static_cast<int>(light.type));
                    continue;
            }
            names.emplace_back(String8(light.name.c_str()));
            int32_t capabilities = 0;
            if (light.capabilityFlags.test(InputDeviceLightCapability::BRIGHTNESS)) {
                capabilities |= 1;
            }
            if (light.capabilityFlags.test(InputDeviceLightCapability::RGB)) {
                capabilities |= 2;
            }
            views.push_back(NativeInputLightView {
                    true, light.id, reinterpret_cast<const uint16_t*>(names.back().string()),
                    names.back().size(), light.ordinal, type, capabilities });
        }
        complete(context, views.data(), views.size());
    }

    void sysfsNodeChanged(const std::string& path) {
        mInputManager->getReader().sysfsNodeChanged(path);
    }

    void setLightColor(int32_t deviceId, int32_t lightId, int32_t color) {
        mInputManager->getReader().setLightColor(deviceId, lightId, color);
    }

    void addKeyRemapping(int32_t deviceId, int32_t fromKey, int32_t toKey) {
        mInputManager->getReader().addKeyRemapping(deviceId, fromKey, toKey);
    }

    base::Result<std::unique_ptr<InputChannel>> createInputChannel(const std::string& name) {
        ATRACE_CALL();
        return mInputManager->getDispatcher().createInputChannel(name);
    }

    status_t removeInputChannel(const sp<IBinder>& connectionToken) {
        ATRACE_CALL();
        return mInputManager->getDispatcher().removeInputChannel(connectionToken);
    }
    status_t pilferPointers(const sp<IBinder>& token) {
        ATRACE_CALL();
        return mInputManager->getDispatcher().pilferPointers(token);
    }

    bool transferTouch(const sp<IBinder>& token, int32_t displayId) {
        ATRACE_CALL();
        return mInputManager->getDispatcher().transferTouch(token, displayId);
    }

    base::Result<std::unique_ptr<InputChannel>> createInputMonitor(
            int32_t displayId, const std::string& name, int32_t pid) {
        return mInputManager->getDispatcher().createInputMonitor(displayId, name, pid);
    }

    // These original callbacks are reached after the constructor boundary.
    // They must not return fabricated defaults while their real Rust/WMS,
    // pointer, sensor and Power consumers are still being translated.
    std::shared_ptr<PointerControllerInterface> obtainPointerController(int32_t) override {
        ATRACE_CALL();
        std::scoped_lock lock(mPolicyState.mLock);
        auto& state = mPolicyState.mLocked;
        auto controller = state.pointerController.lock();
        if (controller) return controller;

        if (!mSpriteController) {
            int32_t layer = -1;
            logAndClearCallbackFailure("getPointerLayer", mPointer.layer(mOwner, &layer));
            mSpriteController = sp<SpriteController>::make(mLooper, layer, [this](int32_t displayId) {
                sp<SurfaceControl> result;
                logAndClearCallbackFailure("getParentSurfaceForPointers",
                        mPointer.parent_surface(mOwner, displayId, &result, [](void* target, void* surface) {
                            *static_cast<sp<SurfaceControl>*>(target) =
                                    sp<SurfaceControl>::fromExisting(static_cast<SurfaceControl*>(surface));
                        }));
                return result;
            });
        }
        controller = PointerController::create(sp<NativeInputManager>::fromExisting(this),
                                               mLooper, mSpriteController);
        state.pointerController = controller;
        controller->setInactivityTimeout(state.systemUiLightsOut ? InactivityTimeout::SHORT
                                                                 : InactivityTimeout::NORMAL);
        return controller;
    }

    void onPointerDisplayIdChanged(int32_t displayId, const FloatPoint& position) override {
        logAndClearCallbackFailure(__func__, mPointer.display_changed(mOwner, displayId,
                                                                     position.x, position.y));
    }

    void loadPointerIcon(SpriteIcon* icon, int32_t displayId) override {
        *icon = loadPointerStyle(displayId, PointerIconStyle::TYPE_ARROW, true);
    }

    void loadPointerResources(PointerResources* resources, int32_t displayId) override {
        resources->spotHover = loadPointerStyle(displayId, PointerIconStyle::TYPE_SPOT_HOVER);
        resources->spotTouch = loadPointerStyle(displayId, PointerIconStyle::TYPE_SPOT_TOUCH);
        resources->spotAnchor = loadPointerStyle(displayId, PointerIconStyle::TYPE_SPOT_ANCHOR);
    }

    void loadAdditionalMouseResources(std::map<PointerIconStyle, SpriteIcon>* icons,
            std::map<PointerIconStyle, PointerAnimation>* animations, int32_t displayId) override {
        for (int32_t id = static_cast<int32_t>(PointerIconStyle::TYPE_CONTEXT_MENU);
                id <= static_cast<int32_t>(PointerIconStyle::TYPE_HANDWRITING); ++id) {
            const auto style = static_cast<PointerIconStyle>(id);
            PointerAnimation animation;
            (*icons)[style] = loadPointerStyle(displayId, style, false, &animation);
            if (animation.animationFrames.size() > 1) {
                (*animations)[style] = std::move(animation);
            }
        }
        (*icons)[PointerIconStyle::TYPE_NULL] = SpriteIcon{};
    }

    PointerIconStyle getDefaultPointerIconId() override { return PointerIconStyle::TYPE_ARROW; }
    PointerIconStyle getDefaultStylusIconId() override { return PointerIconStyle::TYPE_CROSSHAIR; }
    PointerIconStyle getCustomPointerIconId() override { return PointerIconStyle::TYPE_CUSTOM; }

    SpriteIcon loadPointerStyle(int32_t displayId, PointerIconStyle style,
            bool defaultDisplay = false, PointerAnimation* animation = nullptr) {
        ATRACE_CALL();
        std::vector<SpriteIcon> frames;
        uint32_t duration = 0;
        void* failure = mPointer.load_icon(mOwner, displayId, static_cast<int32_t>(style),
                defaultDisplay, &frames, [](void* result, void* bitmap, int32_t type, float x, float y) {
                    auto owner = graphics::Bitmap::retain(static_cast<ABitmap*>(bitmap));
                    static_cast<std::vector<SpriteIcon>*>(result)->emplace_back(
                            owner, static_cast<PointerIconStyle>(type), x, y);
                }, &duration);
        if (failure != nullptr) {
            logAndClearCallbackFailure("loadPointerIcon", failure);
            return {};
        }
        if (frames.empty()) return {};
        SpriteIcon first = frames.front();
        if (animation != nullptr && frames.size() > 1) {
            animation->durationPerFrame = milliseconds_to_nanoseconds(duration);
            animation->animationFrames = std::move(frames);
        }
        return first;
    }
    void notifyInputDevicesChanged(const std::vector<InputDeviceInfo>& inputDevices) override {
        ATRACE_CALL();
        // Ownership transfers to the Rust service. It retains both the previous and current
        // complete snapshots for the original asynchronous Handler delivery.
        auto* snapshot = new NativeInputDevicesSnapshot(inputDevices);
        logAndClearCallbackFailure("notifyInputDevicesChanged", mNotifyDevices(mOwner, snapshot));
    }
    std::shared_ptr<KeyCharacterMap> getKeyboardLayoutOverlay(
            const InputDeviceIdentifier& identifier) override {
        ATRACE_CALL();
        // Java InputManagerService returns null until systemRunning sets mSystemReady. This
        // Reader call can occur during Input.start with physical keyboard devices present.
        if (!mSystemReady(mOwner)) return nullptr;
        std::shared_ptr<KeyCharacterMap> result;
        logAndClearCallbackFailure("getKeyboardLayoutOverlay", mKeyboardOverlay(mOwner,
                identifier.descriptor.c_str(), identifier.vendor, identifier.product, &result,
                [](void* context, const char* filename, const char* contents) {
                    auto parsed = KeyCharacterMap::loadContents(filename, contents,
                            KeyCharacterMap::Format::OVERLAY);
                    if (parsed.ok()) {
                        *static_cast<std::shared_ptr<KeyCharacterMap>*>(context) = *parsed;
                    }
                }));
        return result;
    }
    std::string getDeviceAlias(const InputDeviceIdentifier&) override {
        // API-34 InputManagerService.getDeviceAlias returns null for both the
        // ordinary and its still-TODO Bluetooth branch.
        return {};
    }
    TouchAffineTransformation getTouchAffineTransformation(const std::string& descriptor,
                                                           ui::Rotation rotation) override {
        ATRACE_CALL();
        // Original JNI passes descriptor.c_str() to NewStringUTF, which stops at NUL.
        float matrix[6];
        const bool ok = mTouchCalibration(mOwner,
                reinterpret_cast<const uint8_t*>(descriptor.c_str()),
                std::strlen(descriptor.c_str()), static_cast<int32_t>(rotation), matrix);
        LOG_ALWAYS_FATAL_IF(!ok, "Input touch calibration callback failed");
        return TouchAffineTransformation(matrix[0], matrix[1], matrix[2], matrix[3], matrix[4],
                                         matrix[5]);
    }
    void notifyStylusGestureStarted(int32_t, nsecs_t) override {
        unconnectedPolicyCallback(__func__);
    }
    void notifyConfigurationChanged(nsecs_t when) override {
        ATRACE_CALL();
        logAndClearCallbackFailure("notifyConfigurationChanged", mNotifyConfiguration(mOwner, when));
    }
    void logAndClearCallbackFailure(const char* callback, void* failure) {
        if (failure != nullptr) {
            const size_t length = native_handler_runtime_failure_describe(failure, nullptr, 0);
            std::string description(length, '\0');
            if (length > 0) {
                native_handler_runtime_failure_describe(failure,
                        reinterpret_cast<uint8_t*>(description.data()), length);
            }
            ALOGE("An exception was thrown by callback '%s': %s", callback, description.c_str());
            native_handler_runtime_failure_release(failure);
        }
    }
    void notifyNoFocusedWindowAnr(const std::shared_ptr<InputApplicationHandle>& application) override {
        ATRACE_CALL();
        nativeInputApplicationHandleWithOriginalClass(application, this,
                [](void* context, const void* originalClass) {
                    auto* self = static_cast<NativeInputManager*>(context);
                    // Keep the promoted class through JNI's log/clear/release, not only
                    // the service call. Expired class still enters with a null argument.
                    self->logAndClearCallbackFailure("notifyNoFocusedWindowAnr",
                            self->mNotifyNoFocusAnr(self->mOwner, originalClass));
                });
    }
    void notifyWindowUnresponsive(const sp<IBinder>& token, std::optional<int32_t> pid,
                                  const std::string& reason) override {
        ATRACE_CALL();
        logAndClearCallbackFailure("notifyWindowUnresponsive", mNotifyUnresponsive(mOwner,
                token != nullptr ? AIBinder_fromPlatformBinder(token) : nullptr,
                pid.has_value(), pid.value_or(0), reason.c_str()));
    }
    void notifyWindowResponsive(const sp<IBinder>& token, std::optional<int32_t> pid) override {
        ATRACE_CALL();
        logAndClearCallbackFailure("notifyWindowResponsive", mNotifyResponsive(mOwner,
                token != nullptr ? AIBinder_fromPlatformBinder(token) : nullptr,
                pid.has_value(), pid.value_or(0)));
    }
    void notifyInputChannelBroken(const sp<IBinder>& token) override {
        ATRACE_CALL();
        AIBinder* tokenObject = AIBinder_fromPlatformBinder(token);
        if (tokenObject != nullptr) {
            logAndClearCallbackFailure("notifyInputChannelBroken", mNotifyBroken(mOwner, tokenObject));
        }
    }
    void notifyFocusChanged(const sp<IBinder>& oldToken, const sp<IBinder>& newToken) override {
        ATRACE_CALL();
        // InputDispatcher executes this original command after releasing its
        // own mLock. These wrappers retain the SAME Binder nodes; Rust adopts
        // both nullable strong references even when its callback fails.
        AIBinder* oldTokenObject = AIBinder_fromPlatformBinder(oldToken);
        AIBinder* newTokenObject = AIBinder_fromPlatformBinder(newToken);
        logAndClearCallbackFailure("notifyFocusChanged",
                mNotifyFocus(mOwner, oldTokenObject, newTokenObject));
    }
    void notifySensorEvent(int32_t, InputDeviceSensorType, InputDeviceSensorAccuracy,
                           nsecs_t, const std::vector<float>&) override {
        unconnectedPolicyCallback(__func__);
    }
    void notifySensorAccuracy(int32_t, InputDeviceSensorType,
                              InputDeviceSensorAccuracy) override {
        unconnectedPolicyCallback(__func__);
    }
    void notifyVibratorState(int32_t, bool) override {
        unconnectedPolicyCallback(__func__);
    }
    bool filterInputEvent(const InputEvent&, uint32_t) override {
        unconnectedPolicyCallback(__func__);
    }
    void interceptKeyBeforeQueueing(const KeyEvent& event, uint32_t& policyFlags) override {
        ATRACE_CALL();
        const bool interactive = mInteractive.load();
        if (interactive) policyFlags |= POLICY_FLAG_INTERACTIVE;
        if ((policyFlags & POLICY_FLAG_TRUSTED) == 0) {
            if (interactive) policyFlags |= POLICY_FLAG_PASS_TO_USER;
            return;
        }

        int32_t actions = 0;
        bool handled = false;
        void* failure = mInterceptKey(mOwner, &event, policyFlags, &handled, &actions);
        if (failure != nullptr) {
            logAndClearCallbackFailure("interceptKeyBeforeQueueing", failure);
            return;
        }
        if (!handled) unconnectedPolicyCallback(__func__);
        if (actions & 1) { // WindowManagerPolicy.ACTION_PASS_TO_USER
            policyFlags |= POLICY_FLAG_PASS_TO_USER;
        }
    }
    void interceptMotionBeforeQueueing(int32_t displayId, nsecs_t when,
                                      uint32_t& policyFlags) override {
        ATRACE_CALL();
        const bool interactive = mInteractive.load();
        if (interactive) policyFlags |= POLICY_FLAG_INTERACTIVE;
        // Preserve original incoming flags. Untrusted/injected motion only
        // passes when interactive; trusted physical input uses Window policy
        // only on the original non-interactive branch.
        if ((policyFlags & POLICY_FLAG_TRUSTED) == 0 || (policyFlags & POLICY_FLAG_INJECTED)) {
            if (interactive) policyFlags |= POLICY_FLAG_PASS_TO_USER;
            return;
        }
        if (policyFlags & POLICY_FLAG_INTERACTIVE) {
            policyFlags |= POLICY_FLAG_PASS_TO_USER;
            return;
        }
        int32_t actions = 0;
        void* failure = mInterceptMotion(mOwner, displayId, when, policyFlags, &actions);
        if (failure != nullptr) {
            logAndClearCallbackFailure("interceptMotionBeforeQueueingNonInteractive", failure);
            return;
        }
        if (actions & 1) { // WindowManagerPolicy.ACTION_PASS_TO_USER
            policyFlags |= POLICY_FLAG_PASS_TO_USER;
        }
    }
    nsecs_t interceptKeyBeforeDispatching(const sp<IBinder>& token, const KeyEvent& event,
                                          uint32_t policyFlags) override {
        ATRACE_CALL();
        if ((policyFlags & POLICY_FLAG_TRUSTED) == 0) return 0;
        int64_t delayMillis = 0;
        bool handled = false;
        void* failure = mInterceptKeyBeforeDispatch(mOwner, AIBinder_fromPlatformBinder(token),
                                                   &event, policyFlags, &handled, &delayMillis);
        if (failure != nullptr) {
            logAndClearCallbackFailure("interceptKeyBeforeDispatching", failure);
            return 0;
        }
        if (!handled) unconnectedPolicyCallback(__func__);
        return delayMillis < 0 ? -1 : milliseconds_to_nanoseconds(delayMillis);
    }
    std::optional<KeyEvent> dispatchUnhandledKey(const sp<IBinder>& token, const KeyEvent& event,
                                                 uint32_t policyFlags) override {
        ATRACE_CALL();
        if ((policyFlags & POLICY_FLAG_TRUSTED) == 0) return {};
        void* ownedFallback = nullptr;
        bool handled = false;
        void* failure = mDispatchUnhandledKey(mOwner, AIBinder_fromPlatformBinder(token),
                                              &event, policyFlags, &handled, &ownedFallback);
        std::unique_ptr<KeyEvent> fallback(static_cast<KeyEvent*>(ownedFallback));
        if (failure != nullptr) {
            logAndClearCallbackFailure("dispatchUnhandledKey", failure);
            return {};
        }
        if (!handled) unconnectedPolicyCallback(__func__);
        if (!fallback) return {};
        return *fallback;
    }
    void notifySwitch(nsecs_t when, uint32_t switchValues, uint32_t switchMask,
                      uint32_t /* policyFlags */) override {
        ATRACE_CALL();
        logAndClearCallbackFailure("notifySwitch",
                mNotifySwitch(mOwner, when, switchValues, switchMask));
    }
    void pokeUserActivity(nsecs_t eventTime, int32_t eventType, int32_t displayId) override {
        ATRACE_CALL();
        nativePowerUserActivity(eventTime, eventType, displayId);
    }
    void onPointerDownOutsideFocus(const sp<IBinder>& token) override {
        ATRACE_CALL();
        AIBinder* tokenObject = AIBinder_fromPlatformBinder(token);
        logAndClearCallbackFailure("onPointerDownOutsideFocus",
                mPointerDownOutsideFocus(mOwner, tokenObject));
    }
    void setPointerCapture(const PointerCaptureRequest& request) override {
        { // Original NativeInputManager mLock, shared with Reader configuration.
            std::scoped_lock _l(mPolicyState.mLock);
            if (mPolicyState.mLocked.pointerCaptureRequest == request) return;
            ALOGV("%s pointer capture.", request.enable ? "Enabling" : "Disabling");
            mPolicyState.mLocked.pointerCaptureRequest = request;
        }
        mInputManager->getReader().requestRefreshConfiguration(
                InputReaderConfiguration::Change::POINTER_CAPTURE);
    }
    void notifyDropWindow(const sp<IBinder>&, float, float) override {
        unconnectedPolicyCallback(__func__);
    }

private:
    const void* const mOwner;
    const sp<Looper> mLooper;
    const NativeInputReaderConfigurationCallback mReader;
    const NativeInputDispatcherConfigurationCallback mDispatcher;
    const NativeInputTouchCalibrationCallback mTouchCalibration;
    const NativeInputNotifyConfigurationChangedCallback mNotifyConfiguration;
    const NativeInputNotifyDevicesChangedCallback mNotifyDevices;
    const NativeInputNotifySwitchCallback mNotifySwitch;
    const NativeInputNotifyFocusChangedCallback mNotifyFocus;
    const NativeInputPointerDownOutsideFocusCallback mPointerDownOutsideFocus;
    const NativeInputNotifyChannelBrokenCallback mNotifyBroken;
    const NativeInputNotifyNoFocusedWindowAnrCallback mNotifyNoFocusAnr;
    const NativeInputNotifyWindowUnresponsiveCallback mNotifyUnresponsive;
    const NativeInputNotifyWindowResponsiveCallback mNotifyResponsive;
    const NativeInputSystemReadyCallback mSystemReady;
    const NativeInputKeyboardOverlayCallback mKeyboardOverlay;
    const NativeInputInterceptMotionCallback mInterceptMotion;
    const NativeInputInterceptKeyCallback mInterceptKey;
    const NativeInputInterceptKeyBeforeDispatchCallback mInterceptKeyBeforeDispatch;
    const NativeInputDispatchUnhandledKeyCallback mDispatchUnhandledKey;
    const NativeInputPointerCallbacks mPointer;
    // Original nativeSetInteractive state; input interception remains its existing boundary.
    std::atomic<bool> mInteractive;
    NativeInputPolicyState mPolicyState;
    sp<SpriteController> mSpriteController; // guarded by mPolicyState.mLock
    sp<InputManagerInterface> mInputManager;
};

} // namespace
} // namespace android

extern "C" void* native_input_manager_create(
        const void* owned_queue, const void* owner,
        NativeInputReaderConfigurationCallback reader,
        NativeInputDispatcherConfigurationCallback dispatcher,
        NativeInputTouchCalibrationCallback touch_calibration,
        NativeInputNotifyConfigurationChangedCallback notify_configuration,
        NativeInputNotifyDevicesChangedCallback notify_devices,
        NativeInputNotifySwitchCallback notify_switch,
        NativeInputNotifyFocusChangedCallback notify_focus,
        NativeInputPointerDownOutsideFocusCallback pointer_down_outside_focus,
        NativeInputNotifyChannelBrokenCallback notify_broken,
        NativeInputNotifyNoFocusedWindowAnrCallback notify_no_focus_anr,
        NativeInputNotifyWindowUnresponsiveCallback notify_unresponsive,
        NativeInputNotifyWindowResponsiveCallback notify_responsive,
        NativeInputSystemReadyCallback system_ready,
        NativeInputKeyboardOverlayCallback keyboard_overlay,
        NativeInputInterceptMotionCallback intercept_motion,
        NativeInputInterceptKeyCallback intercept_key,
        NativeInputInterceptKeyBeforeDispatchCallback intercept_key_before_dispatch,
        NativeInputDispatchUnhandledKeyCallback dispatch_unhandled_key,
        const NativeInputPointerCallbacks* pointer) {
    if (owned_queue == nullptr) return nullptr;
    void* raw_looper = native_handler_runtime_acquire_platform_looper(owned_queue);
    native_handler_runtime_queue_release(owned_queue);
    if (raw_looper == nullptr) return nullptr;
    android::sp<android::Looper> looper = android::sp<android::Looper>::fromExisting(
            static_cast<android::Looper*>(raw_looper));
    native_handler_runtime_release_platform_looper(raw_looper);
    LOG_ALWAYS_FATAL_IF(owner == nullptr || reader == nullptr || dispatcher == nullptr ||
                        touch_calibration == nullptr || notify_configuration == nullptr ||
                        notify_devices == nullptr || notify_switch == nullptr || notify_focus == nullptr || pointer_down_outside_focus == nullptr ||
                        notify_broken == nullptr || notify_no_focus_anr == nullptr ||
                        notify_unresponsive == nullptr || notify_responsive == nullptr ||
                        system_ready == nullptr || keyboard_overlay == nullptr ||
                        intercept_motion == nullptr || intercept_key == nullptr ||
                        intercept_key_before_dispatch == nullptr || dispatch_unhandled_key == nullptr ||
                        pointer == nullptr || pointer->layer == nullptr || pointer->parent_surface == nullptr ||
                        pointer->load_icon == nullptr || pointer->display_changed == nullptr,
                        "NativeInputManager constructor requires its original policy owner");

    static std::once_flag nativeInitialize;
    android::NativeInputManager* manager = nullptr;
    std::call_once(nativeInitialize, [&]() {
        // The original nativeInit intentionally keeps this owner for process life.
        manager = new android::NativeInputManager(owner, looper, reader, dispatcher,
                                                  touch_calibration, notify_configuration,
                                                  notify_devices, notify_switch, notify_focus, pointer_down_outside_focus, notify_broken,
                                                  notify_no_focus_anr, notify_unresponsive,
                                                  notify_responsive, system_ready, keyboard_overlay,
                                                  intercept_motion, intercept_key,
                                                  intercept_key_before_dispatch,
                                                  dispatch_unhandled_key, *pointer);
        manager->incStrong(owner);
    });
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "NativeInputManager was already initialized.");
    return manager;
}

// ABI-INTEROP: nativeSetInteractive
extern "C" void native_input_manager_set_interactive(void* manager, bool interactive) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputManagerInternal used before nativeInit");
    static_cast<android::NativeInputManager*>(manager)->setInteractive(interactive);
}

extern "C" void native_input_manager_set_stylus_button_motion_events_enabled(
        void* manager, bool enabled) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputManagerInternal used before nativeInit");
    static_cast<android::NativeInputManager*>(manager)->setStylusButtonMotionEventsEnabled(enabled);
}

extern "C" void native_input_manager_set_stylus_pointer_icon_enabled(
        void* manager, bool enabled) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputManagerService used before nativeInit");
    static_cast<android::NativeInputManager*>(manager)->setStylusPointerIconEnabled(enabled);
}

extern "C" void native_input_manager_set_display_viewports(
        void* manager, const NativeInputDisplayViewport* viewports, size_t count) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr || (count != 0 && viewports == nullptr),
                        "InputManagerInternal viewports require the original Input owner");
    static_cast<android::NativeInputManager*>(manager)->setDisplayViewports(viewports, count);
}

extern "C" void native_input_manager_set_pointer_display_id(void* manager,
                                                                 int32_t display_id) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputManager pointer display before nativeInit");
    static_cast<android::NativeInputManager*>(manager)->setPointerDisplayId(display_id);
}

// API: M:android.view.InputDevice#isEnabled()
extern "C" bool native_input_manager_is_device_enabled(void* manager, int32_t device_id) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputManagerService used before nativeInit");
    return static_cast<android::NativeInputManager*>(manager)->isInputDeviceEnabled(device_id);
}

extern "C" void native_input_manager_get_lights(void* manager, int32_t device_id,
                                                  void* context,
                                                  NativeInputLightsResultCallback complete) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr || complete == nullptr,
                        "InputManagerService.getLights requires the original InputReader");
    static_cast<android::NativeInputManager*>(manager)->getLights(device_id, context, complete);
}

extern "C" void native_input_manager_sysfs_node_changed(void* manager,
                                                          const uint8_t* path,
                                                          size_t path_length) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr || path == nullptr,
                        "KeyboardBacklightController requires the original InputReader");
    static_cast<android::NativeInputManager*>(manager)->sysfsNodeChanged(
            std::string(reinterpret_cast<const char*>(path), path_length));
}

extern "C" void native_input_manager_set_light_color(void* manager, int32_t device_id,
                                                        int32_t light_id, int32_t color) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr,
                        "KeyboardBacklightController requires the original InputReader");
    static_cast<android::NativeInputManager*>(manager)->setLightColor(device_id, light_id, color);
}

extern "C" void native_input_manager_add_key_remapping(void* manager, int32_t device_id,
                                                          int32_t from_key, int32_t to_key) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr,
                        "KeyRemapper requires the original InputReader");
    static_cast<android::NativeInputManager*>(manager)->addKeyRemapping(
            device_id, from_key, to_key);
}

extern "C" void native_input_manager_set_pointer_speed(void* manager, int32_t speed) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputSettingsObserver used before nativeInit");
    static_cast<android::NativeInputManager*>(manager)->setPointerSpeed(speed);
}

extern "C" void native_input_manager_set_touchpad_pointer_speed(void* manager, int32_t speed) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputSettingsObserver used before nativeInit");
    static_cast<android::NativeInputManager*>(manager)->setTouchpadPointerSpeed(speed);
}

extern "C" void native_input_manager_set_touchpad_natural_scrolling_enabled(
        void* manager, bool enabled) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputSettingsObserver used before nativeInit");
    static_cast<android::NativeInputManager*>(manager)->setTouchpadNaturalScrollingEnabled(enabled);
}

extern "C" void native_input_manager_set_touchpad_tap_to_click_enabled(
        void* manager, bool enabled) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputSettingsObserver used before nativeInit");
    static_cast<android::NativeInputManager*>(manager)->setTouchpadTapToClickEnabled(enabled);
}

extern "C" void native_input_manager_set_touchpad_right_click_zone_enabled(
        void* manager, bool enabled) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputSettingsObserver used before nativeInit");
    static_cast<android::NativeInputManager*>(manager)->setTouchpadRightClickZoneEnabled(enabled);
}

extern "C" void native_input_manager_set_show_touches(void* manager, bool enabled) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputSettingsObserver used before nativeInit");
    static_cast<android::NativeInputManager*>(manager)->setShowTouches(enabled);
}

extern "C" void native_input_manager_reload_pointer_icons(void* manager) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputSettingsObserver used before nativeInit");
    static_cast<android::NativeInputManager*>(manager)->reloadPointerIcons();
}

// ABI-INTEROP: nativeSetPointerIconType
extern "C" void native_input_manager_set_pointer_icon_type(void* manager, int32_t icon) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputManagerService used before nativeInit");
    static_cast<android::NativeInputManager*>(manager)->setPointerIconType(
            static_cast<android::PointerIconStyle>(icon));
}

extern "C" void native_input_manager_reload_device_aliases(void* manager) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputManagerHandler used before nativeInit");
    static_cast<android::NativeInputManager*>(manager)->reloadDeviceAliases();
}

extern "C" void native_input_manager_reload_keyboard_layouts(void* manager) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "KeyboardLayoutManager used before nativeInit");
    static_cast<android::NativeInputManager*>(manager)->reloadKeyboardLayouts();
}

extern "C" bool native_input_manager_set_in_touch_mode(void* manager, bool inTouchMode,
        int32_t pid, int32_t uid, bool hasPermission, int32_t displayId) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputManagerService used before nativeInit");
    return static_cast<android::NativeInputManager*>(manager)->setInTouchMode(
            inTouchMode, pid, uid, hasPermission, displayId);
}

extern "C" void native_input_manager_set_input_dispatch_mode(
        void* manager, bool enabled, bool frozen) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputManagerService used before nativeInit");
    static_cast<android::NativeInputManager*>(manager)->setInputDispatchMode(enabled, frozen);
}

// ABI-INTEROP: nativeInjectInputEvent
extern "C" int32_t native_input_manager_inject_event(void* manager, const void* event,
                                                    int32_t targetUid, int32_t mode) {
    return static_cast<android::NativeInputManager*>(manager)->injectInputEvent(
            static_cast<const android::InputEvent*>(event), targetUid, mode);
}

// ABI-INTEROP: nativeSetFocusedDisplay
extern "C" void native_input_manager_set_focused_display(void* manager, int32_t display_id) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputManagerService used before nativeInit");
    static_cast<android::NativeInputManager*>(manager)->setFocusedDisplay(display_id);
}

// ABI-INTEROP: NativeInputManager::setFocusedApplication
extern "C" void native_input_manager_set_focused_application(
        void* manager, int32_t display_id, const void* borrowed_application) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputManagerService used before nativeInit");
    static_cast<android::NativeInputManager*>(manager)->setFocusedApplication(
            display_id, borrowed_application);
}

// ABI-INTEROP: nativeSetSystemUiLightsOut
extern "C" void native_input_manager_set_system_ui_lights_out(void* manager, bool lights_out) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputManagerService used before nativeInit");
    static_cast<android::NativeInputManager*>(manager)->setSystemUiLightsOut(lights_out);
}

extern "C" void native_input_manager_notify_key_gesture_timeouts_changed(void* manager) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputSettingsObserver used before nativeInit");
    static_cast<android::NativeInputManager*>(manager)->notifyKeyGestureTimeoutsChanged();
}

extern "C" void native_input_manager_set_motion_classifier_enabled(void* manager, bool enabled) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputSettingsObserver used before nativeInit");
    static_cast<android::NativeInputManager*>(manager)->setMotionClassifierEnabled(enabled);
}

extern "C" void native_input_manager_set_maximum_obscuring_opacity_for_touch(
        void* manager, float opacity) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputSettingsObserver used before nativeInit");
    static_cast<android::NativeInputManager*>(manager)
            ->setMaximumObscuringOpacityForTouch(opacity);
}

extern "C" int32_t native_input_manager_start(void* manager) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputManager.start before nativeInit");
    return static_cast<android::NativeInputManager*>(manager)->start();
}

extern "C" void native_input_manager_monitor(void* manager) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputManager.monitor before nativeInit");
    static_cast<android::NativeInputManager*>(manager)->monitor();
}

// ABI-INTEROP: nativeDump
extern "C" bool native_input_manager_dump(void* manager, int fd) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputManager.dump before nativeInit");
    return static_cast<android::NativeInputManager*>(manager)->dumpToFd(fd);
}

extern "C" int32_t native_input_manager_get_switch_state(
        void* manager, int32_t device_id, uint32_t source_mask, int32_t sw) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputManager.getSwitchState before nativeInit");
    return static_cast<android::NativeInputManager*>(manager)
            ->getSwitchState(device_id, source_mask, sw);
}

extern "C" int32_t native_input_manager_get_key_code_state(
        void* manager, int32_t device_id, uint32_t source_mask, int32_t key_code) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputManager.getKeyCodeState before nativeInit");
    return static_cast<android::NativeInputManager*>(manager)
            ->getKeyCodeState(device_id, source_mask, key_code);
}

extern "C" int32_t native_input_manager_get_scan_code_state(
        void* manager, int32_t device_id, uint32_t source_mask, int32_t scan_code) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputManager.getScanCodeState before nativeInit");
    return static_cast<android::NativeInputManager*>(manager)
            ->getScanCodeState(device_id, source_mask, scan_code);
}

extern "C" bool native_input_manager_can_dispatch_to_display(
        void* manager, int32_t device_id, int32_t display_id) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "InputManager.canDispatchToDisplay before nativeInit");
    return static_cast<android::NativeInputManager*>(manager)
            ->canDispatchToDisplay(device_id, display_id);
}

extern "C" void native_input_manager_create_monitor(
        void* manager, int32_t display_id, const uint8_t* name, size_t name_length,
        int32_t calling_pid, void* context, NativeInputMonitorResultCallback complete) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr || complete == nullptr ||
                        (name == nullptr && name_length != 0),
                        "InputManager.monitorInput called without its native owner/result");
    const std::string channel_name(reinterpret_cast<const char*>(name), name_length);
    auto result = static_cast<android::NativeInputManager*>(manager)->createInputMonitor(
            display_id, channel_name, calling_pid);
    if (!result.ok()) {
        const std::string message = result.error().message();
        complete(context, nullptr, reinterpret_cast<const uint8_t*>(message.data()),
                 message.size(), static_cast<int32_t>(result.error().code()));
        return;
    }
    complete(context, result->release(), nullptr, 0, android::OK);
}

// Same original handleInputChannelDisposed callback. Its data is the already
// process-lifetime NativeInputManager, not another owner or an adopted channel.
static void handleInputChannelDisposed(void* manager, const void* borrowed_shared) {
    const auto& channel = *static_cast<const std::shared_ptr<android::InputChannel>*>(
            borrowed_shared);
    ALOG(LOG_WARN, "InputManager-JNI", "Input channel object '%s' was disposed without first being removed with "
          "the input manager!", channel->getName().c_str());
    static_cast<android::NativeInputManager*>(manager)->removeInputChannel(
            channel->getConnectionToken());
}

// ABI-INTEROP: nativeCreateInputChannel
extern "C" NativeInputChannelCreateResult native_input_manager_create_input_channel(
        void* manager, const char* modified_utf8_name) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr || modified_utf8_name == nullptr,
                        "createInputChannel requires its original owner and name");
    auto result = static_cast<android::NativeInputManager*>(manager)->createInputChannel(
            std::string(modified_utf8_name));
    if (!result.ok()) {
        const std::string message = result.error().message() +
                android::base::StringPrintf(" Status=%d", static_cast<int>(result.error().code()));
        char* error = ::strdup(message.c_str());
        LOG_ALWAYS_FATAL_IF(error == nullptr, "Input channel error allocation failed");
        return {nullptr, error, nullptr, nullptr};
    }
    return {result->release(), nullptr, handleInputChannelDisposed, manager};
}

// ABI-INTEROP: nativeRemoveInputChannel
extern "C" int32_t native_input_manager_remove_input_channel(
        void* manager, void* borrowed_connection_token) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr || borrowed_connection_token == nullptr,
                        "removeInputChannel requires its original owner and connection token");
    return static_cast<android::NativeInputManager*>(manager)->removeInputChannel(
            AIBinder_toPlatformBinder(static_cast<AIBinder*>(borrowed_connection_token)));
}

// ABI-INTEROP: nativePilferPointers
extern "C" void native_input_manager_pilfer_pointers(
        void* manager, void* borrowed_connection_token) {
    LOG_ALWAYS_FATAL_IF(manager == nullptr, "pilferPointers requires its original owner");
    // Original JNI ignores the Dispatcher status and permits a nullable token.
    static_cast<android::NativeInputManager*>(manager)->pilferPointers(
            AIBinder_toPlatformBinder(static_cast<AIBinder*>(borrowed_connection_token)));
}

// ABI-INTEROP: nativeTransferTouch
extern "C" bool native_input_manager_transfer_touch(
        void* manager, void* borrowed_connection_token, int32_t display_id) {
    auto* input = static_cast<android::NativeInputManager*>(manager);
    return input->transferTouch(
            AIBinder_toPlatformBinder(static_cast<AIBinder*>(borrowed_connection_token)),
            display_id);
}

extern "C" void native_input_devices_snapshot_release(void* snapshot) {
    delete static_cast<NativeInputDevicesSnapshot*>(snapshot);
}

extern "C" size_t native_input_devices_snapshot_count(const void* snapshot) {
    return static_cast<const NativeInputDevicesSnapshot*>(snapshot)->devices.size();
}

extern "C" bool native_input_devices_snapshot_id_generation(const void* snapshot, size_t index,
                                                               int32_t* id, int32_t* generation) {
    if (snapshot == nullptr || id == nullptr || generation == nullptr) return false;
    const auto& devices = static_cast<const NativeInputDevicesSnapshot*>(snapshot)->devices;
    if (index >= devices.size()) return false;
    *id = devices[index].getId();
    *generation = devices[index].getGeneration();
    return true;
}

extern "C" int32_t native_input_devices_snapshot_write_parcel(const void* snapshot, size_t index,
                                                               void* borrowed_parcel) {
    if (snapshot == nullptr || borrowed_parcel == nullptr) return android::BAD_VALUE;
    const auto& devices = static_cast<const NativeInputDevicesSnapshot*>(snapshot)->devices;
    if (index >= devices.size()) return android::BAD_VALUE;
    const auto& device = devices[index];
    android::Parcel* parcel = AParcel_viewPlatformParcel(static_cast<AParcel*>(borrowed_parcel));
    if (parcel == nullptr) return android::BAD_VALUE;

    // API-34 InputDevice.writeToParcel: KeyCharacterMap.writeToParcel first. The map in the
    // snapshot was independently copied at Reader callback time, as in the original JNI.
    android::status_t status = parcel->writeInt32(device.getId());
    if (status != android::OK) return status;
    const auto map = device.getKeyCharacterMap();
    status = parcel->writeBool(map != nullptr);
    if (status != android::OK) return status;
    if (map != nullptr) map->writeToParcel(parcel);

    const auto& identifier = device.getIdentifier();
    if ((status = parcel->writeInt32(device.getId())) != android::OK ||
        (status = parcel->writeInt32(device.getGeneration())) != android::OK ||
        (status = parcel->writeInt32(device.getControllerNumber())) != android::OK ||
        (status = parcel->writeString16(android::String16(device.getDisplayName().c_str()))) != android::OK ||
        (status = parcel->writeInt32(identifier.vendor)) != android::OK ||
        (status = parcel->writeInt32(identifier.product)) != android::OK ||
        (status = parcel->writeString16(android::String16(identifier.descriptor.c_str()))) != android::OK ||
        (status = parcel->writeInt32(device.isExternal() ? 1 : 0)) != android::OK ||
        (status = parcel->writeInt32(device.getSources())) != android::OK ||
        (status = parcel->writeInt32(device.getKeyboardType())) != android::OK) return status;

    const auto& layout = device.getKeyboardLayoutInfo();
    const char* language = layout ? layout->languageTag.c_str() : nullptr;
    const char* type = layout ? layout->layoutType.c_str() : nullptr;
    if ((status = parcel->writeString8(language, language ? std::strlen(language) : 0)) != android::OK ||
        (status = parcel->writeString8(type, type ? std::strlen(type) : 0)) != android::OK ||
        (status = parcel->writeInt32(device.hasVibrator() ? 1 : 0)) != android::OK ||
        (status = parcel->writeInt32(device.hasMic() ? 1 : 0)) != android::OK ||
        (status = parcel->writeInt32(device.hasButtonUnderPad() ? 1 : 0)) != android::OK ||
        (status = parcel->writeInt32(device.hasSensor() ? 1 : 0)) != android::OK ||
        (status = parcel->writeInt32(device.hasBattery() ? 1 : 0)) != android::OK) return status;

    const auto usi = device.getUsiVersion().value_or(android::InputDeviceUsiVersion{-1, -1});
    if ((status = parcel->writeInt32(usi.majorVersion)) != android::OK ||
        (status = parcel->writeInt32(usi.minorVersion)) != android::OK ||
        (status = parcel->writeInt32(device.getAssociatedDisplayId())) != android::OK) return status;

    const auto& ranges = device.getMotionRanges();
    const size_t count = std::min(ranges.size(), size_t(1000)); // InputDevice.MAX_RANGES.
    if ((status = parcel->writeInt32(static_cast<int32_t>(count))) != android::OK) return status;
    for (size_t i = 0; i < count; ++i) {
        const auto& range = ranges[i];
        if ((status = parcel->writeInt32(range.axis)) != android::OK ||
            (status = parcel->writeInt32(range.source)) != android::OK ||
            (status = parcel->writeFloat(range.min)) != android::OK ||
            (status = parcel->writeFloat(range.max)) != android::OK ||
            (status = parcel->writeFloat(range.flat)) != android::OK ||
            (status = parcel->writeFloat(range.fuzz)) != android::OK ||
            (status = parcel->writeFloat(range.resolution)) != android::OK) return status;
    }
    return android::OK;
}
