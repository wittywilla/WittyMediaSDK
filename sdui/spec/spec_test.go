// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package spec

import (
	"bytes"
	"encoding/json"
	"flag"
	"os"
	"path/filepath"
	"testing"

	"github.com/wittywilla/wittymodule/jsonschema"
)

var update = flag.Bool("update", false, "write the published files")

// Files are the published files, by name.
func files() map[string][]byte {
	return map[string][]byte{"catalogue.json": CatalogueJSON(), "document.json": DocumentSchema(), "module-ui.json": ModuleSchema()}
}

func TestSpecFilesAreCurrent(t *testing.T) {
	for name, want := range files() {
		if *update {
			if err := os.WriteFile(name, want, 0o644); err != nil {
				t.Fatal(err)
			}
			continue
		}
		got, err := os.ReadFile(name)
		if err != nil || !bytes.Equal(bytes.ReplaceAll(got, []byte("\r\n"), []byte("\n")), want) {
			t.Errorf("%s is out of date: run go test ./sdui/spec -update", name)
		}
	}
}

func compile(t *testing.T, uri string) *jsonschema.Schema {
	t.Helper()
	s, err := Compile(uri)
	if err != nil {
		t.Fatal(err)
	}
	return s
}

func decode(t *testing.T, b []byte) any {
	t.Helper()
	var v any
	if err := json.Unmarshal(b, &v); err != nil {
		t.Fatal(err)
	}
	return v
}

// Every document the conformance kit holds is exactly what the strict schema says: no property the
// catalogue doesn't declare, no value of another type.
func TestEveryConformanceDocumentFitsTheSchema(t *testing.T) {
	page, items := compile(t, DocumentURI+"#/$defs/Document"), compile(t, DocumentURI+"#/$defs/SectionItems")
	names, _ := filepath.Glob(filepath.Join("..", "conform", "fixtures", "*.json"))
	if len(names) < 130 {
		t.Fatalf("%d fixtures", len(names))
	}
	for _, n := range names {
		if filepath.Base(n) == "index.json" {
			continue
		}
		b, err := os.ReadFile(n)
		if err != nil {
			t.Fatal(err)
		}
		var f struct {
			Expected struct {
				Document json.RawMessage `json:"document"`
				More     []struct {
					Answer json.RawMessage `json:"answer"`
				} `json:"more"`
				NotFound bool `json:"notFound"`
			} `json:"expected"`
		}
		if err := json.Unmarshal(b, &f); err != nil {
			t.Fatal(err)
		}
		if f.Expected.NotFound || len(f.Expected.Document) == 0 {
			continue
		}
		for _, e := range page.Validate(decode(t, f.Expected.Document)) {
			t.Errorf("%s%s: %s", filepath.Base(n), e.InstancePointer, e.Message)
		}
		for i, m := range f.Expected.More {
			for _, e := range items.Validate(decode(t, m.Answer)) {
				t.Errorf("%s more %d%s: %s", filepath.Base(n), i, e.InstancePointer, e.Message)
			}
		}
	}
}

func TestModuleFilesFitTheSchema(t *testing.T) {
	s := compile(t, ModuleURI)
	names, _ := filepath.Glob(filepath.Join("..", "conform", "testdata", "module-*.json"))
	if len(names) == 0 {
		t.Fatal("no module files")
	}
	for _, n := range names {
		b, err := os.ReadFile(n)
		if err != nil {
			t.Fatal(err)
		}
		for _, e := range s.Validate(decode(t, b)) {
			t.Errorf("%s%s: %s", filepath.Base(n), e.InstancePointer, e.Message)
		}
	}
}

func TestStrict(t *testing.T) {
	node := compile(t, DocumentURI+"#/$defs/Node")
	for _, c := range []struct {
		name, json, pointer, keyword string
	}{
		{"unknown component", `{"type":"Marquee","id":"a"}`, "/type", "enum"},
		{"unknown prop", `{"type":"Shelf","id":"a","props":{"titel":"x"}}`, "/props/titel", "additionalProperties"},
		{"wrong type", `{"type":"Shelf","id":"a","props":{"total":"4"}}`, "/props/total", "type"},
		{"bad enum", `{"type":"Text","id":"a","props":{"align":"middle"}}`, "/props/align", "enum"},
		{"action without its field", `{"type":"Button","id":"a","action":{"type":"navigate"}}`, "/action", "required"},
		{"action with another's field", `{"type":"Button","id":"a","action":{"type":"back","op":"x"}}`, "/action/op", "additionalProperties"},
		{"unknown action", `{"type":"Button","id":"a","action":{"type":"share"}}`, "/action/type", "enum"},
	} {
		t.Run(c.name, func(t *testing.T) {
			errs := node.Validate(decode(t, []byte(c.json)))
			if len(errs) != 1 || errs[0].InstancePointer != c.pointer || errs[0].Keyword != c.keyword {
				t.Errorf("%+v", errs)
			}
		})
	}
}
