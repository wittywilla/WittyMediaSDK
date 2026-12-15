// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Package jsonschema checks JSON values against the JSON Schemas SDUI publishes (sdui/spec). It
// implements the part of draft 2020-12 those schemas use and no more: type, enum, const,
// properties, required, additionalProperties, items, uniqueItems, minimum, maximum, minLength,
// maxLength, pattern, anyOf, allOf, if/then, and $ref into the schema's own $defs. A keyword it does not
// know makes Compile fail, so the published schemas can't quietly outgrow the checker.
//
// The server, the SDK and the tests all check with the same published file, so what a third party's
// own JSON Schema validator says about a document is what WittyMediaServer says.
package jsonschema

import (
	"encoding/json"
	"fmt"
	"math"
	"reflect"
	"regexp"
	"sort"
	"strings"
	"unicode/utf8"
)

// Error is one place where a value breaks the schema.
type Error struct {
	// Pointer is the RFC 6901 pointer to the value.
	Pointer string
	// Keyword is the schema keyword it broke: type, enum, required, additionalProperties ...
	Keyword string
	// Message says what is wrong, in words.
	Message string
	// Name is the property concerned, for required and additionalProperties; Allowed the values or
	// names that would have been accepted.
	Name    string
	Allowed []string
}

// Schema is a compiled schema.
type Schema struct {
	root     map[string]any
	defs     map[string]any
	patterns map[string]*regexp.Regexp
}

var known = map[string]bool{
	"$schema": true, "$id": true, "$defs": true, "$ref": true, "title": true, "description": true, "format": true,
	"type": true, "enum": true, "const": true, "properties": true, "required": true, "additionalProperties": true,
	"items": true, "uniqueItems": true, "minimum": true, "maximum": true, "minLength": true, "maxLength": true, "pattern": true,
	"anyOf": true, "allOf": true, "if": true, "then": true,
}

// Compile reads a schema, refusing one that uses a keyword this package doesn't check.
func Compile(b []byte) (*Schema, error) {
	var root map[string]any
	if err := json.Unmarshal(b, &root); err != nil {
		return nil, err
	}
	defs, _ := root["$defs"].(map[string]any)
	s := &Schema{root: root, defs: defs, patterns: map[string]*regexp.Regexp{}}
	if err := s.walk(root, "#"); err != nil {
		return nil, err
	}
	return s, nil
}

func (s *Schema) walk(n map[string]any, at string) error {
	for k, v := range n {
		if strings.HasPrefix(k, "x-") {
			continue
		}
		if !known[k] {
			return fmt.Errorf("%s: keyword %q is not one this checker knows", at, k)
		}
		switch k {
		case "properties", "$defs":
			for name, sub := range v.(map[string]any) {
				if m, ok := sub.(map[string]any); ok {
					if err := s.walk(m, at+"/"+k+"/"+name); err != nil {
						return err
					}
				}
			}
		case "items", "if", "then":
			if m, ok := v.(map[string]any); ok {
				if err := s.walk(m, at+"/"+k); err != nil {
					return err
				}
			}
		case "additionalProperties":
			if m, ok := v.(map[string]any); ok {
				if err := s.walk(m, at+"/"+k); err != nil {
					return err
				}
			}
		case "anyOf", "allOf":
			for i, sub := range v.([]any) {
				if err := s.walk(sub.(map[string]any), fmt.Sprintf("%s/%s/%d", at, k, i)); err != nil {
					return err
				}
			}
		case "pattern":
			re, err := regexp.Compile(v.(string))
			if err != nil {
				return fmt.Errorf("%s: %w", at, err)
			}
			s.patterns[v.(string)] = re
		case "$ref":
			name := strings.TrimPrefix(v.(string), "#/$defs/")
			if _, ok := s.defs[name]; !ok {
				return fmt.Errorf("%s: $ref to %q, which isn't defined", at, v)
			}
		}
	}
	return nil
}

// Def is a schema that checks against one of this schema's definitions.
func (s *Schema) Def(name string) (*Schema, bool) {
	d, ok := s.defs[name].(map[string]any)
	if !ok {
		return nil, false
	}
	return &Schema{root: d, defs: s.defs, patterns: s.patterns}, true
}

// Validate checks a value decoded from JSON with json.Decoder.UseNumber or the defaults.
func (s *Schema) Validate(v any) []Error {
	var errs []Error
	s.check(s.root, v, "", &errs)
	return errs
}

func esc(k string) string { return strings.NewReplacer("~", "~0", "/", "~1").Replace(k) }

func (s *Schema) check(n map[string]any, v any, at string, errs *[]Error) {
	if r, ok := n["$ref"].(string); ok {
		s.check(s.defs[strings.TrimPrefix(r, "#/$defs/")].(map[string]any), v, at, errs)
	}
	add := func(k, msg, name string, allowed []string) {
		*errs = append(*errs, Error{Pointer: at, Keyword: k, Message: msg, Name: name, Allowed: allowed})
	}
	if t, ok := n["type"].(string); ok && !isType(t, v) {
		add("type", fmt.Sprintf("expected %s, found %s", article(t), describe(v)), "", []string{t})
		return
	}
	if c, ok := n["const"]; ok && !equal(c, v) {
		add("const", fmt.Sprintf("expected %v", c), "", []string{fmt.Sprint(c)})
	}
	if e, ok := n["enum"].([]any); ok {
		found := false
		var allowed []string
		for _, x := range e {
			found = found || equal(x, v)
			allowed = append(allowed, fmt.Sprint(x))
		}
		if !found {
			add("enum", fmt.Sprintf("%s is not one of the values allowed here", describe(v)), "", allowed)
		}
	}
	if str, ok := v.(string); ok {
		if m, ok := num(n["minLength"]); ok && float64(utf8.RuneCountInString(str)) < m {
			add("minLength", "it must not be empty", "", nil)
		}
		if m, ok := num(n["maxLength"]); ok && float64(utf8.RuneCountInString(str)) > m {
			add("maxLength", fmt.Sprintf("it is longer than %v characters", m), "", nil)
		}
	}
	if p, ok := n["pattern"].(string); ok {
		if str, ok := v.(string); ok && !s.patterns[p].MatchString(str) {
			add("pattern", fmt.Sprintf("%s doesn't have the form expected here", describe(v)), "", nil)
		}
	}
	if f, ok := num(v); ok {
		if m, ok := num(n["minimum"]); ok && f < m {
			add("minimum", fmt.Sprintf("%v is less than %v", f, m), "", nil)
		}
		if m, ok := num(n["maximum"]); ok && f > m {
			add("maximum", fmt.Sprintf("%v is more than %v", f, m), "", nil)
		}
	}
	if obj, ok := v.(map[string]any); ok {
		props, _ := n["properties"].(map[string]any)
		for _, r := range strs(n["required"]) {
			if _, has := obj[r]; !has {
				add("required", fmt.Sprintf("it needs %q", r), r, nil)
			}
		}
		keys := make([]string, 0, len(obj))
		for k := range obj {
			keys = append(keys, k)
		}
		sort.Strings(keys)
		for _, k := range keys {
			if ps, ok := props[k].(map[string]any); ok {
				s.check(ps, obj[k], at+"/"+esc(k), errs)
				continue
			}
			switch ap := n["additionalProperties"].(type) {
			case bool:
				if !ap {
					names := make([]string, 0, len(props))
					for p := range props {
						names = append(names, p)
					}
					sort.Strings(names)
					*errs = append(*errs, Error{Pointer: at + "/" + esc(k), Keyword: "additionalProperties", Message: fmt.Sprintf("%q is not a property here", k), Name: k, Allowed: names})
				}
			case map[string]any:
				s.check(ap, obj[k], at+"/"+esc(k), errs)
			}
		}
	}
	if arr, ok := v.([]any); ok {
		if it, ok := n["items"].(map[string]any); ok {
			for i, x := range arr {
				s.check(it, x, fmt.Sprintf("%s/%d", at, i), errs)
			}
		}
		if u, _ := n["uniqueItems"].(bool); u {
			for i := range arr {
				for j := range i {
					if equal(arr[i], arr[j]) {
						*errs = append(*errs, Error{Pointer: fmt.Sprintf("%s/%d", at, i), Keyword: "uniqueItems", Message: describe(arr[i]) + " is there twice"})
					}
				}
			}
		}
	}
	if list, ok := n["allOf"].([]any); ok {
		for _, sub := range list {
			s.check(sub.(map[string]any), v, at, errs)
		}
	}
	if cond, ok := n["if"].(map[string]any); ok {
		var quiet []Error
		s.check(cond, v, at, &quiet)
		if len(quiet) == 0 {
			if then, ok := n["then"].(map[string]any); ok {
				s.check(then, v, at, errs)
			}
		}
	}
	if list, ok := n["anyOf"].([]any); ok {
		var best []Error
		for i, sub := range list {
			var e []Error
			s.check(sub.(map[string]any), v, at, &e)
			if len(e) == 0 {
				best = nil
				break
			}
			if i == 0 || len(e) < len(best) {
				best = e
			}
		}
		*errs = append(*errs, best...)
	}
}

func isType(t string, v any) bool {
	switch t {
	case "object":
		_, ok := v.(map[string]any)
		return ok
	case "array":
		_, ok := v.([]any)
		return ok
	case "string":
		_, ok := v.(string)
		return ok
	case "boolean":
		_, ok := v.(bool)
		return ok
	case "number":
		_, ok := num(v)
		return ok
	case "integer":
		f, ok := num(v)
		return ok && f == math.Trunc(f)
	case "null":
		return v == nil
	}
	return false
}

func num(v any) (float64, bool) {
	switch x := v.(type) {
	case float64:
		return x, true
	case int:
		return float64(x), true
	case json.Number:
		f, err := x.Float64()
		return f, err == nil
	}
	return 0, false
}

func equal(a, b any) bool {
	if fa, ok := num(a); ok {
		fb, ok := num(b)
		return ok && fa == fb
	}
	return reflect.DeepEqual(a, b)
}

func strs(v any) []string {
	list, _ := v.([]any)
	out := make([]string, 0, len(list))
	for _, x := range list {
		if s, ok := x.(string); ok {
			out = append(out, s)
		}
	}
	return out
}

func article(t string) string {
	switch t {
	case "object", "array", "integer":
		return "an " + t
	case "boolean":
		return "true or false"
	}
	return "a " + t
}

func describe(v any) string {
	switch x := v.(type) {
	case nil:
		return "null"
	case string:
		if len(x) > 40 {
			x = x[:40] + "..."
		}
		return fmt.Sprintf("%q", x)
	case map[string]any:
		return "an object"
	case []any:
		return "a list"
	}
	return fmt.Sprint(v)
}
