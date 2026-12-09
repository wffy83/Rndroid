// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Genuine factory in the one UserDictionaryProvider image; no owner or state here.
#include <native_activitythread/native_app_image.h>
extern "C" NativeAndroidAppImageStatusV2 native_user_dictionary_provider_instantiate_provider_v2(
    const NativeAndroidAppImageProviderRequestV1*, NativeAndroidAppImageComponentV2*);
