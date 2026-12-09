#
# Copyright 2026 The Android Open Source Project
#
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
#

# Keep the reference phone hardware and product feature graph while selecting Android's
# supported no-ART-Zygote base. D03 installs the mechanically equivalent Native Zygote authority;
# Java product components are migrated and removed by their owning domain.
AOSP_CF_NATIVE_ONLY := true
$(call soong_config_set,native_android,enabled,true)
# platform-bootclasspath's existing product-condition namespace also owns Car selection.
$(call soong_config_set,AUTO,native_android,true)
$(call inherit-product, device/google/cuttlefish/vsoc_x86_64/phone/aosp_cf.mk)

PRODUCT_NAME := aosp_cf_x86_64_native_phone
PRODUCT_MODEL := Cuttlefish x86_64 Native phone

$(call inherit-product, $(SRC_TARGET_DIR)/product/native_android_phone.mk)
