// Copyright 2018 Google Inc. All rights reserved.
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
	"fmt"
	"reflect"
	"strings"
	"testing"

	"android/soong/android"
)

func testGenruleContext(config android.Config) *android.TestContext {
	ctx := android.NewTestArchContext(config)
	ctx.RegisterModuleType("java_genrule", GenRuleFactory)
	ctx.Register()

	return ctx
}

func TestGenruleCmd(t *testing.T) {
	fs := map[string][]byte{
		"tool": nil,
		"foo":  nil,
	}
	bp := `
				java_genrule {
					name: "gen",
					tool_files: ["tool"],
					cmd: "$(location tool) $(in) $(out)",
					srcs: ["foo"],
					out: ["out"],
				}
			`
	config := android.TestArchConfig(t.TempDir(), nil, bp, fs)

	ctx := testGenruleContext(config)

	_, errs := ctx.ParseFileList(".", []string{"Android.bp"})
	if errs == nil {
		_, errs = ctx.PrepareBuildActions(config)
	}
	if errs != nil {
		t.Fatal(errs)
	}

	gen := ctx.ModuleForTests("gen", "android_common").Output("out")
	expected := []string{"foo"}
	if !reflect.DeepEqual(expected, gen.Implicits.Strings()[:len(expected)]) {
		t.Errorf(`want arm inputs %v, got %v`, expected, gen.Implicits.Strings())
	}
}

func TestJarGenrules(t *testing.T) {
	ctx, _ := testJava(t, `
		java_library {
			name: "foo",
			srcs: ["a.java"],
		}

		java_genrule {
			name: "jargen",
			tool_files: ["b.java"],
			cmd: "$(location b.java) $(in) $(out)",
			out: ["jargen.jar"],
			srcs: [":foo"],
		}

		java_library {
			name: "bar",
			static_libs: ["jargen"],
			srcs: ["c.java"],
		}

		java_library {
			name: "baz",
			libs: ["jargen"],
			srcs: ["c.java"],
		}
	`)

	foo := ctx.ModuleForTests("foo", "android_common").Output("javac/foo.jar")
	jargen := ctx.ModuleForTests("jargen", "android_common").Output("jargen.jar")
	bar := ctx.ModuleForTests("bar", "android_common").Output("javac/bar.jar")
	baz := ctx.ModuleForTests("baz", "android_common").Output("javac/baz.jar")
	barCombined := ctx.ModuleForTests("bar", "android_common").Output("combined/bar.jar")

	if g, w := jargen.Implicits.Strings(), foo.Output.String(); !android.InList(w, g) {
		t.Errorf("expected jargen inputs [%q], got %q", w, g)
	}

	if !strings.Contains(bar.Args["classpath"], jargen.Output.String()) {
		t.Errorf("bar classpath %v does not contain %q", bar.Args["classpath"], jargen.Output.String())
	}

	if !strings.Contains(baz.Args["classpath"], jargen.Output.String()) {
		t.Errorf("baz classpath %v does not contain %q", baz.Args["classpath"], jargen.Output.String())
	}

	if len(barCombined.Inputs) != 2 ||
		barCombined.Inputs[0].String() != bar.Output.String() ||
		barCombined.Inputs[1].String() != jargen.Output.String() {
		t.Errorf("bar combined jar inputs %v is not [%q, %q]",
			barCombined.Inputs.Strings(), bar.Output.String(), jargen.Output.String())
	}
}

func TestGenruleHostCommonData(t *testing.T) {
	for _, native := range []bool{false, true} {
		t.Run(fmt.Sprint(native), func(t *testing.T) {
			result := android.GroupFixturePreparers(
				prepareForJavaTest,
				android.PrepareForTestWithSoongConfigModuleBuildComponents,
				android.FixtureModifyConfig(func(config android.Config) {
					// The arch fixture constructs Targets directly; CrossHost product
					// variables alone do not add a Windows target to this fixture.
					config.Targets[android.Windows] = []android.Target{{
						Os: android.Windows, Arch: android.Arch{ArchType: android.X86}, HostCross: true,
					}}
				}),
				android.FixtureModifyProductVariables(func(variables android.FixtureProductVariables) {
					variables.VendorVars = map[string]map[string]string{
						"native_android": {"enabled": fmt.Sprint(native)},
					}
				}),
			).RunTestWithBp(t, `
				java_library {
					name: "device-metadata",
					srcs: ["a.java"],
				}
				java_library_host {
					name: "host-metadata",
					srcs: ["a.java"],
					target: { windows: { enabled: true } },
				}
				soong_config_module_type {
					name: "metadata_genrule",
					module_type: "genrule",
					config_namespace: "native_android",
					bool_variables: ["enabled"],
					properties: ["srcs", "host_common_srcs", "cmd"],
				}
				metadata_genrule {
					name: "gen",
					srcs: ["b.java"],
					soong_config_variables: {
						enabled: {
							host_common_srcs: [":host-metadata{.jar}"],
							cmd: "cat $(location :host-metadata{.jar}) $(in) > $(out)",
							conditions_default: {
								srcs: [":device-metadata{.jar}"],
								cmd: "cat $(location :device-metadata{.jar}) $(in) > $(out)",
							},
						},
					},
					out: ["data.json"],
				}
				genrule {
					name: "consumer",
					srcs: [":gen"],
					cmd: "cat $(in) > $(out)",
					out: ["packaged-data.json"],
				}
			`)
			hostVariant := result.Config.BuildOSCommonTarget.String()
			hostJar := result.ModuleForTests("host-metadata", hostVariant).OutputFiles(t, ".jar")[0].RelativeToTop().String()
			deviceJar := result.ModuleForTests("device-metadata", "android_common").OutputFiles(t, ".jar")[0].RelativeToTop().String()
			windowsJar := result.ModuleForTests("host-metadata", "windows_common").OutputFiles(t, ".jar")[0].RelativeToTop().String()
			gen := result.ModuleForTests("gen", "").Output("data.json")
			android.AssertStringListContains(t, "ordinary source retained", gen.Implicits.Strings(), "b.java")
			android.AssertStringListContainsEquals(t, "host data selection", gen.Implicits.Strings(), hostJar, native)
			android.AssertStringListContainsEquals(t, "reference device input", gen.Implicits.Strings(), deviceJar, !native)
			android.AssertStringListDoesNotContain(t, "cross-host data excluded", gen.Implicits.Strings(), windowsJar)
			consumer := result.ModuleForTests("consumer", "").Output("packaged-data.json")
			android.AssertStringListContains(t, "OS-independent output consumption", consumer.Implicits.Strings(), gen.Output.String())
		})
	}
}
