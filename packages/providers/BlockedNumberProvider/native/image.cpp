// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Original BlockedNumberProvider factory in its own APP image.
#include <native_activitythread/native_app_image.h>
extern "C" NativeAndroidAppImageStatusV2 native_blocked_number_provider_instantiate_provider_v2(
    const NativeAndroidAppImageProviderRequestV1*, NativeAndroidAppImageComponentV2*);
