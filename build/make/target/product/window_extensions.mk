#
# Copyright (C) 2022 The Android Open Source Project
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
# Modified for the Native Android port.

# /system_ext packages
ifeq ($(AOSP_CF_NATIVE_ONLY),true)
# Same selected OEM Window Extensions owner, in its independent Native artifact.
PRODUCT_PACKAGES += libnative_window_extensions
else
PRODUCT_PACKAGES += \
    androidx.window.extensions \
    androidx.window.sidecar
endif

# properties
PRODUCT_PRODUCT_PROPERTIES += \
    persist.wm.extensions.enabled=true
