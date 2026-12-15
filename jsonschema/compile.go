// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package jsonschema

import (
	"encoding/json"
	"fmt"
	"math/big"
	"net/url"
	"regexp"
	"slices"
)

// maxDepth bounds how deep a schema or a document may nest.
const maxDepth = 200

// node is one compiled schema.
type node struct {
	always *bool // a boolean schema

	types    []string
	enum     []any
	constant *any

	props       map[string]*node
	required    []string
	patterns    []patternNode
	additional  *node
	names       *node
	minProps    *int
	maxProps    *int
	depRequired map[string][]string
	depSchemas  map[string]*node
	unevaluated *node

	prefix      []*node
	items       *node
	contains    *node
	minContains *int
	maxContains *int
	minItems    *int
	maxItems    *int
	unique      bool

	minLen, maxLen         *int
	pattern                *regexp.Regexp
	format                 string
	min, max, exMin, exMax *big.Rat
	multipleOf             *big.Rat

	allOf, anyOf, oneOf []*node
	not                 *node
	ifNode, then, els   *node
	ref                 *node
}

type patternNode struct {
	re *regexp.Regexp
	n  *node
}

var unsupported = []string{"$dynamicRef", "$recursiveRef", "unevaluatedItems", "$vocabulary", "dependencies", "additionalItems"}

func (c *Compiler) compile(n *node, base *url.URL, v any, at string, depth int) error {
	fail := func(kw, format string, args ...any) error {
		return fmt.Errorf("schema %s#%s/%s: %s", base, at, kw, fmt.Sprintf(format, args...))
	}
	if depth > maxDepth {
		return fail("", "nested too deeply")
	}
	if b, ok := v.(bool); ok {
		n.always = &b
		return nil
	}
	m, ok := v.(map[string]any)
	if !ok {
		return fail("", "a schema is an object or a boolean")
	}
	if id, ok := m["$id"].(string); ok && at != "" {
		u, err := base.Parse(id)
		if err != nil {
			return fail("$id", "%v", err)
		}
		base = u
	}
	for _, kw := range unsupported {
		if _, ok := m[kw]; ok {
			return fail(kw, "this validator doesn't support it")
		}
	}

	sub := func(kw string) (*node, error) {
		x, ok := m[kw]
		if !ok {
			return nil, nil
		}
		s := &node{}
		return s, c.compile(s, base, x, at+"/"+kw, depth+1)
	}
	subs := func(kw string) ([]*node, error) {
		x, ok := m[kw]
		if !ok {
			return nil, nil
		}
		l, ok := x.([]any)
		if !ok || len(l) == 0 {
			return nil, fail(kw, "must be a list of schemas")
		}
		out := make([]*node, len(l))
		for i, y := range l {
			out[i] = &node{}
			if err := c.compile(out[i], base, y, fmt.Sprintf("%s/%s/%d", at, kw, i), depth+1); err != nil {
				return nil, err
			}
		}
		return out, nil
	}
	subMap := func(kw string) (map[string]*node, error) {
		x, ok := m[kw]
		if !ok {
			return nil, nil
		}
		o, ok := x.(map[string]any)
		if !ok {
			return nil, fail(kw, "must be an object of schemas")
		}
		out := make(map[string]*node, len(o))
		for k, y := range o {
			out[k] = &node{}
			if err := c.compile(out[k], base, y, at+"/"+kw+"/"+escape(k), depth+1); err != nil {
				return nil, err
			}
		}
		return out, nil
	}
	count := func(kw string, into **int) error {
		x, ok := m[kw]
		if !ok {
			return nil
		}
		r, ok := number(x)
		if !ok || !r.IsInt() || r.Sign() < 0 || !r.Num().IsInt64() {
			return fail(kw, "must be a whole number, zero or more")
		}
		i := int(r.Num().Int64())
		*into = &i
		return nil
	}
	num := func(kw string, into **big.Rat) error {
		x, ok := m[kw]
		if !ok {
			return nil
		}
		r, ok := number(x)
		if !ok {
			return fail(kw, "must be a number")
		}
		*into = r
		return nil
	}

	var err error
	if x, ok := m["$ref"]; ok {
		s, ok := x.(string)
		if !ok {
			return fail("$ref", "must be a string")
		}
		u, perr := base.Parse(s)
		if perr != nil {
			return fail("$ref", "%v", perr)
		}
		if n.ref, err = c.ref(u); err != nil {
			return fail("$ref", "%v", err)
		}
	}
	if x, ok := m["type"]; ok {
		switch t := x.(type) {
		case string:
			n.types = []string{t}
		case []any:
			for _, y := range t {
				s, _ := y.(string)
				n.types = append(n.types, s)
			}
		}
		for _, t := range n.types {
			if !slices.Contains([]string{"null", "boolean", "object", "array", "number", "string", "integer"}, t) {
				return fail("type", "%q is not a type", t)
			}
		}
		if len(n.types) == 0 {
			return fail("type", "must be a type or a list of them")
		}
	}
	if x, ok := m["enum"]; ok {
		if n.enum, ok = x.([]any); !ok {
			return fail("enum", "must be a list")
		}
	}
	if x, ok := m["const"]; ok {
		n.constant = &x
	}
	if n.props, err = subMap("properties"); err != nil {
		return err
	}
	if n.required, err = stringsOf(m["required"]); err != nil {
		return fail("required", "%v", err)
	}
	if x, ok := m["patternProperties"]; ok {
		o, ok := x.(map[string]any)
		if !ok {
			return fail("patternProperties", "must be an object of schemas")
		}
		for p, y := range o {
			re, err := c.pattern(p)
			if err != nil {
				return fail("patternProperties", "%v", err)
			}
			s := &node{}
			if err := c.compile(s, base, y, at+"/patternProperties/"+escape(p), depth+1); err != nil {
				return err
			}
			n.patterns = append(n.patterns, patternNode{re, s})
		}
	}
	if x, ok := m["dependentRequired"]; ok {
		o, ok := x.(map[string]any)
		if !ok {
			return fail("dependentRequired", "must be an object")
		}
		n.depRequired = map[string][]string{}
		for k, y := range o {
			if n.depRequired[k], err = stringsOf(y); err != nil {
				return fail("dependentRequired", "%v", err)
			}
		}
	}
	if n.depSchemas, err = subMap("dependentSchemas"); err != nil {
		return err
	}
	for _, one := range []struct {
		kw   string
		into **node
	}{
		{"additionalProperties", &n.additional}, {"propertyNames", &n.names}, {"unevaluatedProperties", &n.unevaluated},
		{"items", &n.items}, {"contains", &n.contains}, {"not", &n.not}, {"if", &n.ifNode}, {"then", &n.then}, {"else", &n.els},
	} {
		if *one.into, err = sub(one.kw); err != nil {
			return err
		}
	}
	for _, many := range []struct {
		kw   string
		into *[]*node
	}{{"prefixItems", &n.prefix}, {"allOf", &n.allOf}, {"anyOf", &n.anyOf}, {"oneOf", &n.oneOf}} {
		if *many.into, err = subs(many.kw); err != nil {
			return err
		}
	}
	for _, i := range []struct {
		kw   string
		into **int
	}{
		{"minProperties", &n.minProps}, {"maxProperties", &n.maxProps}, {"minItems", &n.minItems}, {"maxItems", &n.maxItems},
		{"minContains", &n.minContains}, {"maxContains", &n.maxContains}, {"minLength", &n.minLen}, {"maxLength", &n.maxLen},
	} {
		if err := count(i.kw, i.into); err != nil {
			return err
		}
	}
	for _, f := range []struct {
		kw   string
		into **big.Rat
	}{
		{"minimum", &n.min}, {"maximum", &n.max}, {"exclusiveMinimum", &n.exMin}, {"exclusiveMaximum", &n.exMax}, {"multipleOf", &n.multipleOf},
	} {
		if err := num(f.kw, f.into); err != nil {
			return err
		}
	}
	if n.multipleOf != nil && n.multipleOf.Sign() <= 0 {
		return fail("multipleOf", "must be more than zero")
	}
	n.unique, _ = m["uniqueItems"].(bool)
	n.format, _ = m["format"].(string)
	if x, ok := m["pattern"]; ok {
		s, ok := x.(string)
		if !ok {
			return fail("pattern", "must be a string")
		}
		if n.pattern, err = c.pattern(s); err != nil {
			return fail("pattern", "%v", err)
		}
	}
	return nil
}

func stringsOf(x any) ([]string, error) {
	if x == nil {
		return nil, nil
	}
	l, ok := x.([]any)
	if !ok {
		return nil, fmt.Errorf("must be a list of names")
	}
	out := make([]string, len(l))
	for i, y := range l {
		if out[i], ok = y.(string); !ok {
			return nil, fmt.Errorf("must be a list of names")
		}
	}
	return out, nil
}

// maxExponent bounds a number's exponent: 1e999999999 would otherwise fill the memory.
const maxExponent = 400

// number reads a JSON number exactly, so 0.1 is a multiple of 0.01 and 2^53+1 is itself.
func number(x any) (*big.Rat, bool) {
	switch t := x.(type) {
	case json.Number:
		if tooBig(string(t)) {
			return nil, false
		}
		return new(big.Rat).SetString(string(t))
	case float64:
		r := new(big.Rat)
		if r.SetFloat64(t) == nil {
			return nil, false
		}
		return r, true
	case int:
		return new(big.Rat).SetInt64(int64(t)), true
	case int64:
		return new(big.Rat).SetInt64(t), true
	}
	return nil, false
}

func tooBig(s string) bool {
	for i := range len(s) {
		if s[i] == 'e' || s[i] == 'E' {
			exp := s[i+1:]
			if len(exp) > 0 && (exp[0] == '+' || exp[0] == '-') {
				exp = exp[1:]
			}
			n := 0
			for _, d := range exp {
				if n = n*10 + int(d-'0'); n > maxExponent {
					return true
				}
			}
		}
	}
	return len(s) > 2000
}
