// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package manifest

import (
	"encoding/json/v2"
	"reflect"
	"slices"
	"strings"
	"testing"
	"testing/fstest"

	"github.com/wittywilla/wittymodule/diag"
	"github.com/wittywilla/wittymodule/schemas"
)

const head = `{"id":"hello","name":"Hello","version":"1.0.0-alpha","publisher":"someone","license":"MIT","status":"stable","api":"7","server":">=0.10.0-alpha"`

const routes = `{"openapi":"3.1.0","info":{"title":"Hello","version":"1.0.0"},"paths":{"/hello":{"get":{"operationId":"hello.say","x-witty-auth":"user","responses":{"204":{"description":"ok"}}}}}}`

func module(more string, files map[string]string) fstest.MapFS {
	f := fstest.MapFS{File: {Data: []byte(head + more + "}")}}
	for n, b := range files {
		f[n] = &fstest.MapFile{Data: []byte(b)}
	}
	return f
}

func TestGoodModules(t *testing.T) {
	for _, c := range []struct {
		more  string
		files map[string]string
	}{
		{``, nil},
		{`,"processes":{"main":{}},"routes":"api.json","extends":{"menus":[{"id":"hi","label":"Hi","menu":"account","run":{"call":"hello.say"}}]}`, map[string]string{"api.json": routes}},
		{`,"views":{"game":{"root":"views/game"}},"extends":{"players":[{"mediaKinds":["game"],"view":"game"}]}`, map[string]string{"views/game/index.html": `<script type="module" src="./app.js"></script>`}},
		{`,"permissions":[{"capability":"data","why":"Keeps your greetings."}],"processes":{"main":{}},"data":{"format":1,"personal":true},"events":{"subscribe":["user.deleted"]}`, nil},
	} {
		if m, l := Check(module(c.more, c.files)); m == nil || len(l) != 0 {
			t.Errorf("%s: %v", c.more, l)
		}
	}
}

func TestProblems(t *testing.T) {
	for _, c := range []struct {
		more, code, at string
		files          map[string]string
	}{
		{`,"nope":1`, "WM1003", "/nope", nil},
		{`,"routes":"api.json"`, "WM1004", "/routes", nil},
		{`,"routes":"api.json"`, "WM1009", "/routes", map[string]string{"api.json": routes}},
		{`,"processes":{"main":{}},"routes":"api.json"`, "WM3010", "", map[string]string{"api.json": `{}`}},
		{`,"processes":{"main":{}},"routes":"api.json"`, "WM3011", "/paths/~1hello/get", map[string]string{"api.json": strings.Replace(routes, `"x-witty-auth":"user",`, "", 1)}},
		{`,"extends":{"menus":[{"id":"hi","label":"Hi","menu":"account","run":{"call":"nope"}}]}`, "WM1007", "/extends/menus/0/run/call", nil},
		{`,"extends":{"menus":[{"id":"hi","label":"Hi","menu":"account","run":{"view":"nope"}}]}`, "WM1006", "/extends/menus/0/run/view", nil},
		{`,"extends":{"menus":[{"id":"hi","label":"Hi","menu":"account","run":{"page":"a"}},{"id":"hi","label":"Hi","menu":"admin","run":{"page":"a"}}]}`, "WM1008", "/extends/menus/1/id", nil},
		{`,"extends":{"jobs":[{"id":"j","label":"J","process":"main","atStart":true}]}`, "WM1005", "/extends/jobs/0/process", nil},
		{`,"processes":{"main":{}},"extends":{"jobs":[{"id":"j","label":"J","process":"main"}]}`, "WM1010", "/extends/jobs/0", nil},
		{`,"processes":{"main":{"permissions":["network"]}}`, "WM2004", "/processes/main/permissions/0", nil},
		{`,"permissions":[{"capability":"store","why":"Keeps a counter."},{"capability":"store","why":"Keeps another."}]`, "WM2005", "/permissions/1/capability", nil},
		{`,"uses":[{"name":"a.b","range":"^1.0.0"}]`, "WM2002", "/uses/0", nil},
		{`,"processes":{"main":{}},"events":{"subscribe":["library.nope"]}`, "WM3012", "/events/subscribe/0", nil},
		{`,"views":{"v":{"root":"v"}}`, "WM7001", "", map[string]string{"v/index.html": `<script src="https://cdn.example.com/x.js"></script>`}},
		{`,"ui":{"documents":["ui/*.json"]}`, "WM1004", "/ui/documents/0", nil},
	} {
		_, l := Check(module(c.more, c.files))
		if !slices.ContainsFunc(l, func(d diag.Diagnostic) bool { return d.Code == c.code && d.Pointer == c.at }) {
			t.Errorf("%s: want %s at %q, got %v", c.more, c.code, c.at, l)
		}
		for _, d := range l {
			if _, ok := diag.Lookup(d.Code); !ok {
				t.Errorf("%s has no page", d.Code)
			}
		}
	}
	if _, l := Check(fstest.MapFS{}); len(l) != 1 || l[0].Code != "WM1001" {
		t.Errorf("no manifest: %v", l)
	}
	if _, l := Check(fstest.MapFS{File: {Data: []byte("{\n,")}}); len(l) != 1 || l[0].Code != "WM1002" || !strings.Contains(l[0].Message, "line 2") {
		t.Errorf("bad JSON: %v", l)
	}
}

// Every property of the schema has a field here, and the other way round, so neither can gain
// one alone.
func TestTypesFollowTheSchema(t *testing.T) {
	var s struct {
		Properties map[string]any            `json:"properties"`
		Defs       map[string]map[string]any `json:"$defs"`
	}
	if err := json.Unmarshal(schemas.Must(schemas.Manifest), &s); err != nil {
		t.Fatal(err)
	}
	same := func(what string, props map[string]any, v any) {
		var fields, names []string
		for f := range reflect.TypeOf(v).Fields() {
			n, _, _ := strings.Cut(f.Tag.Get("json"), ",")
			fields = append(fields, n)
		}
		for n := range props {
			names = append(names, n)
		}
		slices.Sort(fields)
		slices.Sort(names)
		if !slices.Equal(fields, names) {
			t.Errorf("%s: the type has %v, the schema has %v", what, fields, names)
		}
	}
	props := func(def string) map[string]any { return s.Defs[def]["properties"].(map[string]any) }
	same("manifest", s.Properties, Manifest{})
	same("permission", props("permission"), Permission{})
	same("process", props("process"), Process{})
	same("limits", props("process")["limits"].(map[string]any)["properties"].(map[string]any), Limits{})
	same("view", props("view"), View{})
	same("run", props("run"), Run{})
	same("extends", props("extends"), Extends{})
	same("declares", props("declares"), Declares{})
	same("provide", props("provide"), Provide{})
	same("use", props("use"), Use{})
	same("data", props("data"), Data{})
	same("job", props("extends")["jobs"].(map[string]any)["items"].(map[string]any)["properties"].(map[string]any), Job{})
}

func TestUnits(t *testing.T) {
	if Size("128MB", 0) != 128<<20 || Size("", 7) != 7 || Size("99999999999999GB", 7) != 7 || Duration("5m", 0).Minutes() != 5 {
		t.Fatal("units")
	}
}
