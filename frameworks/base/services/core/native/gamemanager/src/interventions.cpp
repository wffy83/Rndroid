// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// GameManagerService's original JNI effect and FrameworkStatsLog transport.
#include <gui/SurfaceComposerClient.h>
#include <statslog.h>

// ABI-INTEROP: SurfaceComposerClient::setOverrideFrameRate
extern "C" void native_game_manager_override_fps(int32_t uid, float fps) {
    (void)android::SurfaceComposerClient::setOverrideFrameRate(uid, fps);
}

// ABI-INTEROP: stats_write
extern "C" void native_game_manager_mode_changed(int32_t uid, int32_t caller,
                                                 int32_t previous, int32_t mode) {
    (void)android::util::stats_write(android::util::GAME_MODE_CHANGED, uid, caller, previous, mode);
}

// ABI-INTEROP: stats_write
extern "C" void native_game_manager_configuration_changed(int32_t uid, int32_t caller,
                                                          int32_t mode, float previousScale,
                                                          float scale, int32_t previousFps,
                                                          int32_t fps) {
    (void)android::util::stats_write(android::util::GAME_MODE_CONFIGURATION_CHANGED, uid, caller,
                                     mode, previousScale, scale, previousFps, fps);
}

// ABI-INTEROP: stats_write
extern "C" void native_game_manager_state_changed(const char* package, int32_t uid, bool boost,
                                                  int32_t mode, bool loading,
                                                  int32_t label, int32_t quality) {
    (void)android::util::stats_write(android::util::GAME_STATE_CHANGED, package, uid, boost, mode,
                                     loading, label, quality);
}
