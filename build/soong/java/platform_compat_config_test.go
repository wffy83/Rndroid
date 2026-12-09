// Copyright 2021 Google Inc. All rights reserved.
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
// Modified for the Native Android port.

package java

import (
	"testing"

	"android/soong/android"
)

func TestPlatformCompatConfig(t *testing.T) {
	result := android.GroupFixturePreparers(
		PrepareForTestWithPlatformCompatConfig,
		android.FixtureMergeMockFs(android.MockFS{
			"compat.jar": nil,
		}),
		android.FixtureWithRootAndroidBp(`
			platform_compat_config {
				name: "myconfig2",
				src: "compat.jar",
			}
			platform_compat_config {
				name: "myconfig1",
				src: "compat.jar",
			}
			platform_compat_config {
				name: "myconfig3",
				src: "compat.jar",
			}
		`),
	).RunTest(t)

	CheckMergedCompatConfigInputs(t, result, "myconfig",
		"out/soong/.intermediates/myconfig1/myconfig1_meta.xml",
		"out/soong/.intermediates/myconfig2/myconfig2_meta.xml",
		"out/soong/.intermediates/myconfig3/myconfig3_meta.xml",
	)
}

func TestNativeCompatMetadataSelection(t *testing.T) {
	result := android.GroupFixturePreparers(
		PrepareForTestWithPlatformCompatConfig,
		android.FixtureModifyProductVariables(func(variables android.FixtureProductVariables) {
			variables.VendorVars = map[string]map[string]string{"native_android": {"enabled": "true"}}
		}),
		android.FixtureMergeMockFs(android.MockFS{"native.xml": []byte("<config/>\n")}),
	).RunTestWithBp(t, `
		platform_compat_config {
			name: "nativeconfig",
			src: ":missing-java-owner",
			native_metadata: "native.xml",
		}
	`)
	CheckMergedCompatConfigInputs(t, result, "native data replaces the Java input",
		"out/soong/.intermediates/nativeconfig/nativeconfig_meta.xml")
}

func TestNativeAppCompatConfigAdmission(t *testing.T) {
	result := android.GroupFixturePreparers(
		prepareForJavaTest,
		PrepareForTestWithPlatformCompatConfig,
		android.FixtureModifyProductVariables(func(variables android.FixtureProductVariables) {
			variables.VendorVars = map[string]map[string]string{
				"native_android": {"enabled": "true", "resource_apps": "framework-res NativeEmptyApp"},
			}
		}),
		android.FixtureMergeMockFs(android.MockFS{"compat.jar": nil}),
	).RunTestWithBp(t, `
		android_app {
			name: "JavaOnlyApp",
			srcs: ["a.java"],
			sdk_version: "current",
		}
		android_app {
			name: "NativeEmptyApp",
			srcs: ["a.java"],
			sdk_version: "current",
		}
		platform_compat_config {
			name: "empty-apk-config",
			src: ":NativeEmptyApp",
		}
		platform_compat_config {
			name: "apk-config",
			src: ":JavaOnlyApp",
		}
		platform_compat_config {
			name: "app-change-ids-config",
			app: "JavaOnlyApp",
			src: "compat.jar",
		}
		platform_compat_config {
			name: "framework-config",
			src: "compat.jar",
		}
	`)
	for _, name := range []string{"apk-config", "app-change-ids-config", "empty-apk-config"} {
		module := result.ModuleForTests(name, "android_common").Module().(*platformCompatConfig)
		if !module.nativeExcluded || module.compatConfigMetadata() != nil {
			t.Fatalf("excluded APP config %s must not reenter the global Native merge", name)
		}
	}
	framework := result.ModuleForTests("framework-config", "android_common").Module().(*platformCompatConfig)
	CheckMergedCompatConfigInputs(t, result, "non-APP Framework data remains", framework.metadataFile.RelativeToTop().String())
}
