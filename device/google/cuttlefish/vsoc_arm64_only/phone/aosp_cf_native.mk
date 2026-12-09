# Copyright 2026 The Android Open Source Project
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#      http://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.

AOSP_CF_NATIVE_ONLY := true
$(call soong_config_set,native_android,enabled,true)
$(call soong_config_set,AUTO,native_android,true)
$(call inherit-product, device/google/cuttlefish/vsoc_arm64_only/phone/aosp_cf.mk)
$(call inherit-product, $(SRC_TARGET_DIR)/product/native_android_phone.mk)

PRODUCT_NAME := aosp_cf_arm64_native_phone
PRODUCT_MODEL := Cuttlefish ARM64 Native phone

$(call soong_config_set,native_todo_mvp,preinstalled,true)
$(call soong_config_append,native_android,resource_apps,TodoMvp)
PRODUCT_PACKAGES += TodoMvp
