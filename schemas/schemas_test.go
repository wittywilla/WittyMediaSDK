// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package schemas

import (
	"encoding/json"
	"slices"
	"strings"
	"testing"

	"github.com/wittywilla/wittymodule/jsonschema"
)

func compiler(t *testing.T) *jsonschema.Compiler {
	t.Helper()
	c := jsonschema.NewCompiler()
	for _, name := range []string{Manifest, Capabilities, HostAPI, ModuleAPI, ViewBridge} {
		if err := c.AddResource(Base+name, Must(name)); err != nil {
			t.Fatal(err)
		}
	}
	return c
}

func check(t *testing.T, s *jsonschema.Schema, doc string) []jsonschema.Error {
	t.Helper()
	errs, err := s.ValidateBytes([]byte(doc))
	if err != nil {
		t.Fatal(err)
	}
	return errs
}

const base = `"id":"hello","name":"Hello","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable","api":"7","server":">=0.10.0-alpha"`

func TestManifest(t *testing.T) {
	s, err := compiler(t).Compile(Base + Manifest)
	if err != nil {
		t.Fatal(err)
	}
	for _, more := range []string{
		``,
		`,"permissions":[{"capability":"network","why":"Reads the weather.","hosts":["api.example.com","*.example.org"]}]`,
		`,"permissions":[{"capability":"programs","why":"Converts files.","programs":["tool:ffmpeg"]}]`,
		`,"extends":{"menus":[{"id":"hi","label":"Hi","menu":"account","run":{"call":"say"}}],"jobs":[{"id":"tidy","label":"Tidy","process":"main","every":"24h"}]}`,
		`,"events":{"subscribe":["library.scan.finished",{"type":"user.deleted","wake":true}]}`,
		`,"data":{"format":2,"migrations":"main"}`,
		`,"uses":[{"name":"disc.analysis","range":"^1.0.0"}]`,
		`,"build":{"main":{"kind":"go","main":"./cmd/hello"}}`,
	} {
		if errs := check(t, s, "{"+base+more+"}"); len(errs) != 0 {
			t.Errorf("should be fine: %s\n%v", more, errs)
		}
	}
	for more, at := range map[string]string{
		`,"delivery":"helper"`: "/delivery",
		`,"permissions":[{"capability":"mind.read","why":"Because we can."}]`:                                  "/permissions/0/capability",
		`,"permissions":[{"capability":"network","why":"Reads the weather."}]`:                                 "/permissions/0",
		`,"permissions":[{"capability":"notify","why":"Sends greetings.","hosts":["a.example.com"]}]`:          "/permissions/0",
		`,"permissions":[{"capability":"notify","why":"x"}]`:                                                   "/permissions/0/why",
		`,"routes":"../secrets.json"`:                                                                          "/routes",
		`,"routes":"/etc/passwd"`:                                                                              "/routes",
		`,"extends":{"menus":[{"id":"hi","label":"Hi","menu":"account","run":{"call":"say"},"colour":"red"}]}`: "/extends/menus/0/colour",
		`,"extends":{"menus":[{"id":"hi","label":"Hi","menu":"main","run":{"call":"say"}}]}`:                   "/extends/menus/0/menu",
		`,"extends":{"menus":[{"id":"hi","label":"Hi","menu":"admin","run":{"call":"say","page":"x"}}]}`:       "/extends/menus/0/run",
		`,"data":{"format":2}`: "/data",
	} {
		errs := check(t, s, "{"+base+more+"}")
		if !slices.ContainsFunc(errs, func(e jsonschema.Error) bool { return e.InstancePointer == at }) {
			t.Errorf("%s: want a problem at %s, got %v", more, at, errs)
		}
	}
	for from, to := range map[string]string{
		`"stable"`: `"incomplete"`, `"hello"`: `"Hello"`, `"1.0.0-alpha"`: `"1.0"`, `"7"`: `"6"`, `">=0.10.0-alpha"`: `">=0.9.0"`,
	} {
		if errs := check(t, s, "{"+strings.Replace(base, from, to, 1)+"}"); len(errs) == 0 {
			t.Errorf("%s in place of %s should be refused", to, from)
		}
	}
}

func TestViewBridge(t *testing.T) {
	s, err := compiler(t).Compile(Base + ViewBridge)
	if err != nil {
		t.Fatal(err)
	}
	for _, m := range []string{
		`{"jsonrpc":"2.0","id":1,"method":"hello"}`,
		`{"jsonrpc":"2.0","id":2,"method":"call","params":{"operation":"say","path":{"id":4},"body":[1]}}`,
		`{"jsonrpc":"2.0","id":2,"result":null}`,
		`{"jsonrpc":"2.0","id":2,"error":{"code":-32000,"message":"no"}}`,
		`{"jsonrpc":"2.0","method":"theme.changed","params":{}}`,
	} {
		if errs := check(t, s, m); len(errs) != 0 {
			t.Errorf("%s: %v", m, errs)
		}
	}
	for _, m := range []string{
		`{"jsonrpc":"2.0","id":1,"method":"token"}`,
		`{"jsonrpc":"2.0","id":2,"method":"call"}`,
		`{"jsonrpc":"2.0","id":2,"method":"call","params":{"operation":"../x"}}`,
		`{"jsonrpc":"2.0","id":2,"method":"navigate","params":{"url":"https://example.com"}}`,
		`{"jsonrpc":"2.0","id":2,"result":1,"error":{"code":1,"message":"both"}}`,
	} {
		if errs := check(t, s, m); len(errs) == 0 {
			t.Errorf("%s should be refused", m)
		}
	}
}

// Every Host API call that needs a capability names one in the catalogue, and every capability
// has a risk and says what it opens.
func TestCapabilitiesAreKnown(t *testing.T) {
	var caps struct {
		Defs struct {
			Name struct{ Enum []string }
		} `json:"$defs"`
		List []struct{ Name, Risk, Summary, Since string } `json:"x-witty-capabilities"`
	}
	if err := json.Unmarshal(Must(Capabilities), &caps); err != nil {
		t.Fatal(err)
	}
	if len(caps.List) == 0 || len(caps.List) != len(caps.Defs.Name.Enum) {
		t.Fatal("the enum and the catalogue must list the same capabilities")
	}
	for i, c := range caps.List {
		if c.Name != caps.Defs.Name.Enum[i] || c.Summary == "" || c.Since == "" || !slices.Contains([]string{"low", "medium", "high"}, c.Risk) {
			t.Errorf("capability %+v", c)
		}
	}
	var api struct {
		Paths map[string]map[string]struct {
			OperationID string `json:"operationId"`
			Capability  string `json:"x-witty-capability"`
			Since       string `json:"x-witty-since"`
		}
	}
	if err := json.Unmarshal(Must(HostAPI), &api); err != nil {
		t.Fatal(err)
	}
	for path, ops := range api.Paths {
		for method, op := range ops {
			if op.OperationID == "" || op.Since == "" {
				t.Errorf("%s %s needs an operationId and x-witty-since", method, path)
			}
			if op.Capability != "" && !slices.Contains(caps.Defs.Name.Enum, op.Capability) {
				t.Errorf("%s %s: unknown capability %q", method, path, op.Capability)
			}
		}
	}
}
