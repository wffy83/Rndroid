// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <graphicsenv/GraphicsEnv.h>

// ABI-INTEROP: hintActivityLaunch_native
// GraphicsEnv remains the original libgraphicsenv singleton and lifetime owner.
extern "C" void native_graphics_environment_hint_activity_launch() {
    android::GraphicsEnv::getInstance().hintActivityLaunch();
}
