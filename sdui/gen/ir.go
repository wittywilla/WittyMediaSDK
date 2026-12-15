// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Package gen writes SDUI's types in other languages from the published JSON Schemas (sdui/spec):
// TypeScript, Swift and Kotlin models of what an app is sent, and typed builders in Go and
// TypeScript for what a module writes.
//
// It reads only the schema files, never the Go types, so anyone can write a generator for another
// language from the same two files and get the same contract.
package gen

import (
	"encoding/json"
	"fmt"
	"sort"
	"strings"
)

// Kind is what a value is.
type Kind int

// Kinds of value.
const (
	Any Kind = iota
	String
	Int
	Int64
	Number
	Bool
	List    // of Elem
	Map     // string keys, values Elem
	Ref     // a type by name
	Enum    // one of Values
	IDOrVar // an ID: a number or a string ("$library")
)

// Type is the type of a field.
type Type struct {
	Kind   Kind
	Elem   *Type
	Ref    string
	Values []string
}

// Field is one property.
type Field struct {
	Name, Doc string
	Type      Type
	Required  bool
}

// Def is an object type.
type Def struct {
	Name, Doc string
	Fields    []Field
}

// Case is one alternative of a Union: the tag's value and the fields it adds.
type Case struct {
	Tag, Doc string
	Fields   []Field
}

// Union is an object whose type field decides its other fields.
type Union struct {
	Name, TagField string
	Common         []Field // in every case
	Cases          []Case
}

// Model is everything in one schema.
type Model struct {
	Defs   []Def
	Unions []Union
}

type schema = map[string]any

// Parse reads a published schema.
func Parse(b []byte) (*Model, error) {
	var root schema
	if err := json.Unmarshal(b, &root); err != nil {
		return nil, err
	}
	defs, _ := root["$defs"].(schema)
	m := &Model{}
	seen := map[string]string{}
	for _, name := range keys(defs) {
		d := defs[name].(schema)
		switch {
		case strings.HasPrefix(name, "node."), strings.HasPrefix(name, "action."), strings.HasPrefix(name, "section."), strings.HasPrefix(name, "source."):
			continue // the cases of a union, read with it
		case d["allOf"] != nil:
			m.Unions = append(m.Unions, union(name, d, defs))
			continue
		}
		n := TypeName(name)
		if was, dup := seen[n]; dup {
			return nil, fmt.Errorf("%s and %s are both called %s", was, name, n)
		}
		seen[n] = name
		m.Defs = append(m.Defs, Def{Name: n, Doc: str(d["description"]), Fields: fields(d)})
	}
	return m, nil
}

func union(name string, d, defs schema) Union {
	u := Union{Name: TypeName(name)}
	for _, x := range d["allOf"].([]any) {
		rule := x.(schema)
		for f, c := range rule["if"].(schema)["properties"].(schema) {
			u.TagField = f
			target := strings.TrimPrefix(rule["then"].(schema)["$ref"].(string), "#/$defs/")
			def := defs[target].(schema)
			cs := Case{Tag: str(c.(schema)["const"]), Doc: str(def["description"])}
			for _, fl := range fields(def) {
				if fl.Name != f {
					cs.Fields = append(cs.Fields, fl)
				}
			}
			u.Cases = append(u.Cases, cs)
		}
	}
	for _, f := range fields(d) {
		overridden := f.Name == u.TagField
		for _, c := range u.Cases {
			for _, cf := range c.Fields {
				overridden = overridden || cf.Name == f.Name
			}
		}
		if !overridden {
			u.Common = append(u.Common, f)
		}
	}
	return u
}

func fields(d schema) []Field {
	props, _ := d["properties"].(schema)
	req := map[string]bool{}
	list, _ := d["required"].([]any)
	for _, r := range list {
		req[str(r)] = true
	}
	var out []Field
	for _, k := range keys(props) {
		p := props[k].(schema)
		out = append(out, Field{Name: k, Doc: str(p["description"]), Type: typeOf(p), Required: req[k]})
	}
	// Required fields first, then by name: the order of builders' arguments.
	sort.SliceStable(out, func(i, j int) bool { return out[i].Required && !out[j].Required })
	return out
}

func typeOf(s schema) Type {
	if r := str(s["$ref"]); r != "" {
		return Type{Kind: Ref, Ref: TypeName(strings.TrimPrefix(r, "#/$defs/"))}
	}
	switch str(s["type"]) {
	case "string":
		if e, ok := s["enum"].([]any); ok {
			t := Type{Kind: Enum}
			for _, v := range e {
				t.Values = append(t.Values, str(v))
			}
			return t
		}
		return Type{Kind: String}
	case "integer":
		if str(s["format"]) == "int64" {
			return Type{Kind: Int64}
		}
		return Type{Kind: Int}
	case "number":
		return Type{Kind: Number}
	case "boolean":
		return Type{Kind: Bool}
	case "array":
		e := Type{Kind: Any}
		if it, ok := s["items"].(schema); ok {
			e = typeOf(it)
		}
		return Type{Kind: List, Elem: &e}
	case "object":
		e := Type{Kind: Any}
		if ap, ok := s["additionalProperties"].(schema); ok {
			e = typeOf(ap)
		}
		return Type{Kind: Map, Elem: &e}
	}
	if _, ok := s["anyOf"]; ok {
		return Type{Kind: IDOrVar}
	}
	return Type{Kind: Any}
}

// TypeName is the name a definition has in every language: props.Shelf is ShelfProps
// (what an app is sent), options.Shelf is ShelfOptions (what an author writes).
func TypeName(def string) string {
	if rest, ok := strings.CutPrefix(def, "props."); ok {
		return rest + "Props"
	}
	if rest, ok := strings.CutPrefix(def, "options."); ok {
		return rest + "Options"
	}
	if rest, ok := strings.CutPrefix(def, "shape."); ok {
		return rest
	}
	return upper(def)
}

func upper(s string) string {
	if s == "" {
		return s
	}
	return strings.ToUpper(s[:1]) + s[1:]
}

func lower(s string) string {
	if s == "" {
		return s
	}
	return strings.ToLower(s[:1]) + s[1:]
}

func str(v any) string { s, _ := v.(string); return s }

func keys(m schema) []string {
	out := make([]string, 0, len(m))
	for k := range m {
		out = append(out, k)
	}
	sort.Strings(out)
	return out
}

// oneLine is a doc comment's text, kept to its first sentence.
func oneLine(s string) string {
	s = strings.Join(strings.Fields(s), " ")
	if i := strings.Index(s, ". "); i > 0 {
		s = s[:i]
	}
	return strings.ReplaceAll(strings.TrimSuffix(s, "."), "*/", "* /")
}
