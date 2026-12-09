// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once
#include <stdint.h>

struct NativePowerManager;
struct AIBinder;

// The Framework constructor resolves power then thermalservice and retains both handles.
extern "C" int32_t native_power_manager_create(AIBinder* power, AIBinder* thermal,
                                              NativePowerManager** manager);
extern "C" void native_power_manager_destroy(NativePowerManager* manager);
extern "C" int32_t native_power_manager_is_interactive(NativePowerManager* manager,
                                                      uint8_t* interactive);

// One owned original new Binder() token. No WakeLock policy, IPC or second state carrier.
extern "C" AIBinder* native_power_wake_lock_new_token();
