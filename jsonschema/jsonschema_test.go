// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package jsonschema

import (
	"fmt"
	"strings"
	"testing"
)

func compile(t testing.TB, schema string) *Schema {
	t.Helper()
	c := NewCompiler()
	if err := c.AddResource("https://x.test/s.json", []byte(schema)); err != nil {
		t.Fatal(err)
	}
	s, err := c.Compile("https://x.test/s.json")
	if err != nil {
		t.Fatal(err)
	}
	return s
}

func TestKeywords(t *testing.T) {
	// Each schema with documents that match, and documents that don't with the keyword that says so.
	for _, c := range []struct {
		schema string
		good   []string
		bad    map[string]string
	}{
		{`{"type":"integer"}`, []string{`1`, `1.0`, `1e3`}, map[string]string{`1.5`: "type", `"1"`: "type"}},
		{`{"type":["string","null"]}`, []string{`"a"`, `null`}, map[string]string{`1`: "type"}},
		{`{"type":"number"}`, []string{`1.5`, `-2`}, map[string]string{`true`: "type"}},
		{`{"enum":[1,"a",{"b":[2]}]}`, []string{`1.0`, `{"b":[2]}`}, map[string]string{`2`: "enum"}},
		{`{"const":{"a":1,"b":2}}`, []string{`{"b":2,"a":1}`}, map[string]string{`{"a":1}`: "const"}},
		{`{"required":["a"]}`, []string{`{"a":null}`, `3`}, map[string]string{`{}`: "required"}},
		{`{"properties":{"a":{"type":"string"}},"additionalProperties":false}`, []string{`{"a":"x"}`, `{}`}, map[string]string{`{"b":1}`: "additionalProperties", `{"a":1}`: "type"}},
		{`{"additionalProperties":{"type":"integer"}}`, []string{`{"b":1}`}, map[string]string{`{"b":"x"}`: "type"}},
		{`{"patternProperties":{"^x-":{"type":"integer"}},"additionalProperties":false}`, []string{`{"x-a":1}`}, map[string]string{`{"x-a":"s"}`: "type", `{"y":1}`: "additionalProperties"}},
		{`{"propertyNames":{"pattern":"^[a-z]+$"}}`, []string{`{"a":1}`}, map[string]string{`{"A":1}`: "pattern"}},
		{`{"minProperties":1,"maxProperties":2}`, []string{`{"a":1}`}, map[string]string{`{}`: "minProperties", `{"a":1,"b":1,"c":1}`: "maxProperties"}},
		{`{"dependentRequired":{"a":["b"]}}`, []string{`{"a":1,"b":1}`, `{"b":1}`}, map[string]string{`{"a":1}`: "dependentRequired"}},
		{`{"dependentSchemas":{"a":{"required":["c"]}}}`, []string{`{"b":1}`, `{"a":1,"c":1}`}, map[string]string{`{"a":1}`: "required"}},
		{`{"items":{"type":"integer"}}`, []string{`[1,2]`, `[]`}, map[string]string{`[1,"a"]`: "type"}},
		{`{"prefixItems":[{"type":"string"}],"items":false}`, []string{`["a"]`, `[]`}, map[string]string{`[1]`: "type", `["a",2]`: "false"}},
		{`{"contains":{"type":"integer"},"maxContains":1}`, []string{`["a",1]`}, map[string]string{`["a"]`: "contains", `[1,2]`: "maxContains"}},
		{`{"contains":{"const":1},"minContains":0}`, []string{`[]`}, nil},
		{`{"minItems":1,"maxItems":2,"uniqueItems":true}`, []string{`[1,2]`, `[1,"1"]`}, map[string]string{`[]`: "minItems", `[1,2,3]`: "maxItems", `[1,1.0]`: "uniqueItems", `[{"a":1,"b":2},{"b":2,"a":1}]`: "uniqueItems"}},
		{`{"minLength":2,"maxLength":3}`, []string{`"é😀"`, `"abc"`}, map[string]string{`"😀"`: "minLength", `"abcd"`: "maxLength", `""`: "minLength"}},
		{`{"pattern":"b+"}`, []string{`"abc"`}, map[string]string{`"ac"`: "pattern"}},
		{`{"minimum":1,"maximum":3}`, []string{`1`, `3`}, map[string]string{`0.99`: "minimum", `3.01`: "maximum"}},
		{`{"exclusiveMinimum":1,"exclusiveMaximum":3}`, []string{`2`}, map[string]string{`1`: "exclusiveMinimum", `3`: "exclusiveMaximum"}},
		{`{"multipleOf":0.01}`, []string{`0.07`, `19.99`}, map[string]string{`0.075`: "multipleOf"}},
		{`{"const":9007199254740993}`, []string{`9007199254740993`}, map[string]string{`9007199254740992`: "const"}},
		{`{"allOf":[{"minimum":1},{"maximum":3}]}`, []string{`2`}, map[string]string{`0`: "minimum", `4`: "maximum"}},
		{`{"anyOf":[{"type":"string"},{"type":"integer","minimum":5}]}`, []string{`"a"`, `5`}, map[string]string{`1`: "minimum", `null`: "anyOf"}},
		{`{"oneOf":[{"multipleOf":2},{"multipleOf":3}]}`, []string{`2`, `3`}, map[string]string{`6`: "oneOf", `5`: "oneOf"}},
		{`{"not":{"type":"string"}}`, []string{`1`}, map[string]string{`"a"`: "not"}},
		{`{"if":{"properties":{"k":{"const":"n"}},"required":["k"]},"then":{"required":["h"]},"else":{"not":{"required":["h"]}}}`, []string{`{"k":"n","h":1}`, `{"k":"m"}`}, map[string]string{`{"k":"n"}`: "required", `{"k":"m","h":1}`: "not"}},
		{`{"allOf":[{"properties":{"a":true}}],"properties":{"b":true},"unevaluatedProperties":false}`, []string{`{"a":1,"b":2}`}, map[string]string{`{"c":1}`: "unevaluatedProperties"}},
		{`{"$defs":{"n":{"properties":{"v":{"type":"integer"},"next":{"$ref":"#/$defs/n"}}}},"$ref":"#/$defs/n"}`, []string{`{"v":1,"next":{"v":2}}`}, map[string]string{`{"next":{"next":{"v":"x"}}}`: "type"}},
		{`{"$defs":{"a":{"$anchor":"here","type":"null"}},"$ref":"#here"}`, []string{`null`}, map[string]string{`1`: "type"}},
		{`{"format":"uri"}`, []string{`"https://a.test/b"`, `4`}, map[string]string{`"/b"`: "format"}},
		{`{"format":"date-time"}`, []string{`"2026-12-15T10:00:00Z"`}, map[string]string{`"2026-12-15"`: "format"}},
		{`{"format":"email"}`, []string{`"a@b.test"`}, map[string]string{`"A <a@b.test>"`: "format"}},
		{`{"format":"uuid"}`, []string{`"123e4567-e89b-12d3-a456-426614174000"`}, map[string]string{`"123"`: "format"}},
		{`{"format":"hostname"}`, []string{`"a-b.test"`}, map[string]string{`"-a.test"`: "format"}},
		{`{"format":"made-up","x-own":1}`, []string{`"anything"`}, nil},
		{`false`, nil, map[string]string{`1`: "false"}},
	} {
		s := compile(t, c.schema)
		for _, doc := range c.good {
			if errs, err := s.ValidateBytes([]byte(doc)); err != nil || len(errs) != 0 {
				t.Errorf("%s should take %s: %v %v", c.schema, doc, errs, err)
			}
		}
		for doc, kw := range c.bad {
			errs, err := s.ValidateBytes([]byte(doc))
			if err != nil || len(errs) == 0 {
				t.Errorf("%s should refuse %s (%v)", c.schema, doc, err)
				continue
			}
			if errs[0].Keyword != kw {
				t.Errorf("%s on %s: keyword %s, want %s (%v)", c.schema, doc, errs[0].Keyword, kw, errs)
			}
		}
	}
}

func TestReferencesAcrossDocuments(t *testing.T) {
	c := NewCompiler()
	asked := 0
	c.Loader = func(uri string) ([]byte, error) {
		asked++
		if uri == "https://x.test/lib/loaded.json" {
			return []byte(`{"type":"boolean"}`), nil
		}
		return nil, fmt.Errorf("not found")
	}
	for uri, doc := range map[string]string{
		"https://x.test/main.json":   `{"properties":{"a":{"$ref":"lib/a.json#/$defs/s"},"b":{"$ref":"https://x.test/lib/loaded.json"},"c":{"$ref":"lib/a.json"}}}`,
		"file:///anywhere/else.json": `{"$id":"https://x.test/lib/a.json","$defs":{"s":{"type":"string"}},"properties":{"s":{"$ref":"#/$defs/s"}}}`,
	} {
		if err := c.AddResource(uri, []byte(doc)); err != nil {
			t.Fatal(err)
		}
	}
	s, err := c.Compile("https://x.test/main.json")
	if err != nil {
		t.Fatal(err)
	}
	errs, _ := s.ValidateBytes([]byte(`{"a":1,"b":2,"c":{"s":3}}`))
	if len(errs) != 3 || asked != 1 {
		t.Fatalf("errors %v, loads %d", errs, asked)
	}
	if _, err := c.Compile("https://x.test/missing.json"); err == nil {
		t.Fatal("a missing document must be an error")
	}
}

func TestBadSchemas(t *testing.T) {
	for _, s := range []string{
		`{"$ref":"#"}`,
		`{"$defs":{"a":{"allOf":[{"$ref":"#/$defs/b"}]},"b":{"not":{"$ref":"#/$defs/a"}}},"$ref":"#/$defs/a"}`,
		`{"properties":{"a":{"$ref":"#/properties/a"}}}`,
		`{"$ref":"#/nowhere"}`, `{"$ref":"#noanchor"}`, `{"type":"text"}`, `{"pattern":"(?!a)"}`, `{"minLength":-1}`,
		`{"unevaluatedItems":false}`, `{"multipleOf":0}`, `{"required":"a"}`, `7`,
	} {
		c := NewCompiler()
		if err := c.AddResource("https://x.test/s.json", []byte(s)); err != nil {
			continue
		}
		if _, err := c.Compile("https://x.test/s.json"); err == nil {
			t.Errorf("%s should not compile", s)
		}
	}
}

func TestPositions(t *testing.T) {
	doc := "{\n  \"a\": [1, {\"b/c~d\": true}],\n  \"é\": \"x\", \"z\": {\n    \"k\" : -2 }\n}\n"
	for p, want := range map[string][2]int{
		"": {1, 1}, "/a": {2, 8}, "/a/0": {2, 9}, "/a/1": {2, 12}, "/a/1/b~1c~0d": {2, 22},
		"/é": {3, 8}, "/z": {3, 18}, "/z/k": {4, 11},
	} {
		line, col, ok := Position([]byte(doc), p)
		if !ok || line != want[0] || col != want[1] {
			t.Errorf("%q at %d:%d (%v), want %v", p, line, col, ok, want)
		}
	}
	if _, _, ok := Position([]byte(doc), "/nope"); ok {
		t.Error("a pointer to nothing has no position")
	}

	errs, err := compile(t, `{"properties":{"z":{"properties":{"k":{"minimum":0}}}}}`).ValidateBytes([]byte(doc))
	if err != nil || len(errs) != 1 || errs[0].Line != 4 || errs[0].Col != 11 || errs[0].InstancePointer != "/z/k" || errs[0].SchemaPointer != "/properties/z/properties/k/minimum" {
		t.Fatalf("%v %+v", err, errs)
	}
}

func TestNotJSON(t *testing.T) {
	s := compile(t, `{}`)
	for doc, want := range map[string]string{"{\n  \"a\": ,\n}": "line 2, column 8", `{} {}`: "more after the end", ``: "line 1, column 1"} {
		if _, err := s.ValidateBytes([]byte(doc)); err == nil || !strings.Contains(err.Error(), want) {
			t.Errorf("%q: %v, want %q", doc, err, want)
		}
	}
}

func TestHugeNumbersAreCheap(t *testing.T) {
	errs, err := compile(t, `{"type":"integer"}`).ValidateBytes([]byte(`1e999999999`))
	if err != nil || len(errs) != 1 {
		t.Fatalf("%v %v", errs, err)
	}
}

func FuzzValidateBytes(f *testing.F) {
	s := compile(f, `{"type":"object","properties":{"a":{"$ref":"#"},"b":{"type":"array","uniqueItems":true,"items":{"multipleOf":0.1}}},"patternProperties":{"^x":{"format":"uri"}},"unevaluatedProperties":{"minLength":2}}`)
	for _, seed := range []string{`{}`, `{"a":{"b":[1,1]}}`, `{"x":":","q":"é"}`, `[`, `{"a~/":1e400}`} {
		f.Add([]byte(seed))
	}
	f.Fuzz(func(t *testing.T, doc []byte) {
		errs, err := s.ValidateBytes(doc)
		if err == nil {
			for _, e := range errs {
				if e.Message == "" || e.Keyword == "" {
					t.Fatalf("an error that says nothing: %+v", e)
				}
			}
		}
		Position(doc, "/a")
	})
}
