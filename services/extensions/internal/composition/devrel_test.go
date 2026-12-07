// Copyright (C) 2026 LIghtJUNction. SPDX-License-Identifier: AGPL-3.0-or-later.
package composition

import (
	"context"
	"reflect"
	"testing"
)

func TestDevRelRequiresExplicitPublicDatasetAndNoCoreOrStorage(t *testing.T) {
	base := Config{Selected: []string{"devrel"}, DevRel: DevRelConfig{
		SiteURL: "https://example.github.io/devrel/", Repository: "https://github.com/example/devrel",
	}}
	for _, tc := range []struct {
		name   string
		change func(*Config)
	}{
		{"unselected", func(c *Config) { c.Selected = nil }},
		{"unconfigured", func(c *Config) { c.DevRel = DevRelConfig{} }},
		{"missing-repository", func(c *Config) { c.DevRel.Repository = "" }},
		{"missing-site", func(c *Config) { c.DevRel.SiteURL = "" }},
	} {
		t.Run(tc.name, func(t *testing.T) {
			cfg := base
			tc.change(&cfg)
			runtime, err := New(context.Background(), cfg)
			if runtime != nil {
				defer runtime.Close()
				t.Fatal("incomplete configuration assembled")
			}
			if err == nil {
				t.Fatal("incomplete configuration accepted")
			}
		})
	}
	selected, err := SelectModules("devrel", nil)
	if err != nil || !reflect.DeepEqual(selected, []string{"devrel"}) {
		t.Fatalf("module selection lost: %v %v", selected, err)
	}
	runtime, err := New(context.Background(), base)
	if err != nil {
		t.Fatal(err)
	}
	defer runtime.Close()
	if runtime.DevRel == nil || runtime.Client != nil || runtime.Store != nil || runtime.Community != nil || runtime.Support != nil {
		t.Fatal("public index depends on unrelated Core authority or application storage")
	}
	if len(runtime.Modules) != 1 || runtime.Modules[0].Name() != "devrel" {
		t.Fatalf("module was not bound: %v", runtime.Modules)
	}
	found := false
	for _, d := range runtime.ModuleDescriptors() {
		if d.Name == "devrel" {
			found = true
			if d.Version != "0.1.0" || len(d.Requires) != 0 || !reflect.DeepEqual(d.NavigationPaths, []string{"/devrel"}) {
				t.Fatalf("unexpected descriptor: %#v", d)
			}
		}
	}
	if !found {
		t.Fatal("DevRel descriptor not registered")
	}
	off, err := New(context.Background(), Config{})
	if err != nil {
		t.Fatal(err)
	}
	defer off.Close()
	if off.DevRel != nil {
		t.Fatal("unconfigured DevRel was implicitly assembled")
	}
}
