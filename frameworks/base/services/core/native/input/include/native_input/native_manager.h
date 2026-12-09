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

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// The configuration callbacks borrow the original C++ configuration and the one policy state
// only until return. They are invoked synchronously by the original inputflinger.
typedef void (*NativeInputReaderConfigurationCallback)(const void* owner,
                                                        void* configuration,
                                                        void* policy_state);
typedef void (*NativeInputDispatcherConfigurationCallback)(const void* owner,
                                                            void* configuration);
// Descriptor bytes are borrowed only through this synchronous policy callback. The six floats
// are output-only and retain AOSP TouchCalibration.getAffineTransform's field order.
typedef bool (*NativeInputTouchCalibrationCallback)(const void* owner,
                                                    const uint8_t* descriptor,
                                                    size_t descriptor_length,
                                                    int32_t rotation,
                                                    float* matrix);
// Synchronous original KeyCharacterMap::loadContents callback. All strings are
// borrowed platform-JNI UTF encodings; no Rust ownership crosses this boundary.
typedef void (*NativeInputKeyboardOverlayResult)(void* context, const char* filename,
                                                const char* contents);
typedef void* (*NativeInputKeyboardOverlayCallback)(const void* owner, const char* descriptor,
        int32_t vendor, int32_t product, void* context, NativeInputKeyboardOverlayResult complete);
// Transfers an owned shared Runtime failure only when the original Java callback threw.
// NativeInputManager logs and clears it like JNI checkAndClearExceptionFromCallback.
typedef void* (*NativeInputNotifyConfigurationChangedCallback)(const void* owner,
                                                                int64_t when_nanos);
// Transfers one complete immutable copy of InputReader's InputDeviceInfo vector. The Rust
// service retains prior/current snapshots through its original Handler delivery.
typedef void* (*NativeInputNotifyDevicesChangedCallback)(const void* owner,
                                                          void* owned_snapshot);
// InputReader's synchronous policy callback passes switch values/mask unchanged. The fourth
// native policyFlags argument is not forwarded by API-34 JNI. An owned Runtime failure is
// logged and cleared by NativeInputManager, matching checkAndClearExceptionFromCallback.
typedef void* (*NativeInputNotifySwitchCallback)(const void* owner, int64_t when_nanos,
                                                 uint32_t switch_values, uint32_t switch_mask);
// Original notifyFocusChanged's two nullable IBinder values. Each non-null
// AIBinder transfers exactly one strong reference; the Rust callback adopts
// both before any service lookup, callback or failure. No pointer is parceled.
typedef void* (*NativeInputNotifyFocusChangedCallback)(const void* owner,
                                                       void* owned_old_token,
                                                       void* owned_new_token);
// Same nullable strong-reference transfer for the original broken-channel
// removal callback; C++ skips the service call for an actual null token.
typedef void* (*NativeInputNotifyChannelBrokenCallback)(const void* owner, void* owned_token);
// Same nullable owned Binder transfer for onPointerDownOutsideFocus.
typedef void* (*NativeInputPointerDownOutsideFocusCallback)(const void* owner, void* owned_token);
// Original three ANR callbacks. The no-focus class is borrowed from the same
// InputApplicationHandle allocator through its promoted independent strong root.
typedef void* (*NativeInputNotifyNoFocusedWindowAnrCallback)(const void* owner,
                                                            const void* borrowed_class);
// Each non-null token transfers one actual AIBinder strong reference. Optional pid
// preserves presence independently of its int32 value; reason is original NewStringUTF input.
typedef void* (*NativeInputNotifyWindowUnresponsiveCallback)(const void* owner,
        void* owned_token, bool has_pid, int32_t pid, const char* reason);
typedef void* (*NativeInputNotifyWindowResponsiveCallback)(const void* owner,
        void* owned_token, bool has_pid, int32_t pid);
// Original getKeyboardLayoutOverlay's pre-systemRunning guard is read on the Reader thread.
typedef bool (*NativeInputSystemReadyCallback)(const void* owner);
// Original JNI callback: out_actions is written only on success. A non-null
// failure transfers to NativeInputManager's original log-and-clear boundary.
typedef void* (*NativeInputInterceptMotionCallback)(const void* owner, int32_t display_id,
        int64_t when_nanos, uint32_t policy_flags, int32_t* out_actions);
// The KeyEvent is borrowed synchronously. False indicates an unported policy branch.
typedef void* (*NativeInputInterceptKeyCallback)(const void* owner, const void* key_event,
        uint32_t policy_flags, bool* handled, int32_t* out_actions);
// The nullable AIBinder references are transferred to the callback. The
// fallback callback returns an owned libinput KeyEvent when policy replaces it.
typedef void* (*NativeInputInterceptKeyBeforeDispatchCallback)(const void* owner,
        void* owned_token, const void* key_event, uint32_t policy_flags,
        bool* handled, int64_t* out_delay_millis);
typedef void* (*NativeInputDispatchUnhandledKeyCallback)(const void* owner,
        void* owned_token, const void* key_event, uint32_t policy_flags,
        bool* handled, void** out_owned_event);

// JNI nativeCreateInputMonitor's result. On success `owned_channel` is the sole client
// android::InputChannel* released from InputDispatcher; the callback must adopt it once.
// On failure the message bytes are borrowed only until this synchronous callback returns.
typedef void (*NativeInputMonitorResultCallback)(void* context, void* owned_channel,
                                                 const uint8_t* error_message,
                                                 size_t error_length, int32_t error_status);

// Original createInputChannel transfers its unique endpoint plus its process-lifetime
// NativeInputManager dispose callback. On failure only error_message is owned; free()
// releases that scratch NUL-terminated NewStringUTF message after constructing the error.
typedef struct NativeInputChannelCreateResult {
    void* owned_channel;
    char* error_message;
    void (*dispose)(void* manager, const void* borrowed_shared);
    void* dispose_data;
} NativeInputChannelCreateResult;
// ABI-HOME-INPUT: com.android.server.input.InputManagerService#createInputChannel(String)
NativeInputChannelCreateResult native_input_manager_create_input_channel(
        void* manager, const char* modified_utf8_name);
// ABI-CLEANUP: com.android.server.input.InputManagerService#removeInputChannel(IBinder)
int32_t native_input_manager_remove_input_channel(void* manager, void* borrowed_connection_token);
// ABI-INTEROP: nativePilferPointers
void native_input_manager_pilfer_pointers(void* manager, void* borrowed_connection_token);

// Borrowed API-34 Light value fields from the mature InputReader's getLights result. Names are
// original UTF-16 strings; all pointers remain valid only during the synchronous callback.
typedef struct NativeInputLightView {
    bool present;
    int32_t id;
    const uint16_t* name;
    size_t name_len;
    int32_t ordinal;
    int32_t kind;
    int32_t capabilities;
} NativeInputLightView;
typedef void (*NativeInputLightsResultCallback)(void* context,
                                                 const NativeInputLightView* lights,
                                                 size_t count);

// Borrowed DMS DisplayViewport values at InputManagerInternal.setDisplayViewports. The C++
// NativeInputManager copies strings/frames into its original mLocked.viewports before return.
typedef struct NativeInputDisplayViewport {
    int32_t display_id;
    int32_t orientation;
    int32_t logical_frame[4];
    int32_t physical_frame[4];
    int32_t device_width;
    int32_t device_height;
    bool is_active;
    const uint8_t* unique_id;
    size_t unique_id_len;
    int32_t physical_port; // -1 means absent, otherwise [0,255].
    int32_t viewport_type;
} NativeInputDisplayViewport;

// Consumes one shared Handler Runtime MessageQueue reference even on failure.
// On success, the caller transfers a process-lifetime strong owner reference;
// C++ stores its borrowed pointer without incrementing that reference. This
// matches NativeInputManager's original JNI global-reference lifetime.
// The original nativeInit is process-once.
typedef void (*NativeInputRetainPointerSurface)(void* result, void* borrowed_surface);
typedef void (*NativeInputAppendPointerFrame)(void* result, void* borrowed_bitmap,
                                             int32_t style, float hotspot_x, float hotspot_y);
typedef struct {
    void* (*layer)(const void* owner, int32_t* layer);
    void* (*parent_surface)(const void* owner, int32_t display_id, void* result,
                            NativeInputRetainPointerSurface retain);
    void* (*load_icon)(const void* owner, int32_t display_id, int32_t style, bool default_display,
                       void* frames, NativeInputAppendPointerFrame append, uint32_t* duration_ms);
    void* (*display_changed)(const void* owner, int32_t display_id, float x, float y);
} NativeInputPointerCallbacks;

void* native_input_manager_create(const void* owned_queue, const void* owner,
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
                                  const NativeInputPointerCallbacks* pointer);

// ABI-INTEROP: nativeSetInteractive; borrows the original process-lifetime native owner.
void native_input_manager_set_interactive(void* manager, bool interactive);

void native_input_manager_set_display_viewports(void* manager,
                                                const NativeInputDisplayViewport* viewports,
                                                size_t count);
void native_input_manager_set_pointer_display_id(void* manager, int32_t display_id);

void native_input_manager_create_monitor(void* manager, int32_t display_id,
                                         const uint8_t* name, size_t name_length,
                                         int32_t calling_pid, void* context,
                                         NativeInputMonitorResultCallback complete);

// InputManagerService.getLights -> the same NativeInputManager/InputReader, no device cache.
bool native_input_manager_is_device_enabled(void* manager, int32_t device_id);
void native_input_manager_get_lights(void* manager, int32_t device_id, void* context,
                                     NativeInputLightsResultCallback complete);

// KeyboardBacklightController's validated UEvent node reaches the same InputReader/EventHub.
void native_input_manager_sysfs_node_changed(void* manager, const uint8_t* path,
                                             size_t path_length);

// KeyboardBacklightController.updateBacklightState -> same mature Reader light authority.
void native_input_manager_set_light_color(void* manager, int32_t device_id, int32_t light_id,
                                          int32_t color);

// KeyRemapper.onInputDeviceAdded applies each stored mapping to this same mature Reader.
void native_input_manager_add_key_remapping(void* manager, int32_t device_id, int32_t from_key,
                                            int32_t to_key);

// InputManagerInternal's original stylus-policy mutation. The one C++
// NativeInputManager owns the Reader-visible lock and refresh notification.
void native_input_manager_set_stylus_button_motion_events_enabled(void* manager, bool enabled);

// InputManagerService.systemRunning's final InputManager.isStylusPointerIconEnabled value.
// The same C++ policy lock and Reader DISPLAY_INFO refresh remain in their original owner.
void native_input_manager_set_stylus_pointer_icon_enabled(void* manager, bool enabled);

// InputSettingsObserver's original NativeInputManager mutations. Reader-visible fields are
// updated under the one native mLock and requestRefreshConfiguration runs after releasing it;
// Dispatcher/Processor operations retain their original mature owners and call order.
void native_input_manager_set_pointer_speed(void* manager, int32_t speed);
void native_input_manager_set_touchpad_pointer_speed(void* manager, int32_t speed);
void native_input_manager_set_touchpad_natural_scrolling_enabled(void* manager, bool enabled);
void native_input_manager_set_touchpad_tap_to_click_enabled(void* manager, bool enabled);
void native_input_manager_set_touchpad_right_click_zone_enabled(void* manager, bool enabled);
void native_input_manager_set_show_touches(void* manager, bool enabled);
// InputSettingsObserver's nativeReloadPointerIcons locks the original policy mLock and
// refreshes the currently live weak PointerController, if one has been created.
void native_input_manager_reload_pointer_icons(void* manager);
// InputManagerHandler's MSG_RELOAD_DEVICE_ALIASES uses the mature Reader configuration path.
void native_input_manager_reload_device_aliases(void* manager);
// KeyboardLayoutManager's MSG_UPDATE_KEYBOARD_LAYOUTS uses the same Reader change bit as JNI.
void native_input_manager_reload_keyboard_layouts(void* manager);
// InputManagerService.setInTouchMode's local WMS constructor call, preserving caller PID/UID.
bool native_input_manager_set_in_touch_mode(void* manager, bool in_touch_mode, int32_t pid,
        int32_t uid, bool has_permission, int32_t display_id);
// ABI-HOME-SURFACE-FOCUS: com.android.server.input.InputManagerService#setFocusedDisplay(int)
// Synchronously borrows the existing manager and its mature InputDispatcher.
void native_input_manager_set_focused_display(void* manager, int32_t display_id);
// Borrowed original shared_ptr box, copied into the same Dispatcher on this call.
void native_input_manager_set_focused_application(void* manager, int32_t display_id,
                                                  const void* borrowed_application);
void native_input_manager_set_system_ui_lights_out(void* manager, bool lights_out);
void native_input_manager_notify_key_gesture_timeouts_changed(void* manager);
void native_input_manager_set_motion_classifier_enabled(void* manager, bool enabled);
void native_input_manager_set_maximum_obscuring_opacity_for_touch(void* manager, float opacity);

// Original mature InputDeviceInfo payload stays in the Input owner, retaining every field.
// These getters are the currently reached Handler's id/generation projection.
void native_input_devices_snapshot_release(void* snapshot);
size_t native_input_devices_snapshot_count(const void* snapshot);
bool native_input_devices_snapshot_id_generation(const void* snapshot, size_t index,
                                                 int32_t* id, int32_t* generation);
// Writes InputDevice.writeToParcel's payload (not AIDL's nullable presence int) to the
// supplied borrowed AParcel. Returns the underlying libbinder status_t.
int32_t native_input_devices_snapshot_write_parcel(const void* snapshot, size_t index,
                                                   void* borrowed_parcel);

#ifdef __cplusplus
}
#endif
