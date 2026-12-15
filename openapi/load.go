// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Package openapi reads the module system's OpenAPI 3.1 documents and generates the Go and
// TypeScript SDKs from them. It reads the part of OpenAPI those documents use, and refuses
// anything else by name, so nothing in a document is silently left out of the SDKs.
package openapi

import (
	"bytes"
	"encoding/json"
	"fmt"
	"regexp"
	"slices"
	"strings"
)

// Doc is one API.
type Doc struct {
	Title   string
	Version string
	Schemas []NamedSchema // in the document's order
	Ops     []Op
	Events  []Event // webhooks
}

// NamedSchema is one of components.schemas.
type NamedSchema struct {
	Name   string
	Schema Schema
}

// Kind is what a schema is, for a generator.
type Kind string

const (
	KindAny    Kind = "any"
	KindRef    Kind = "ref"
	KindObject Kind = "object"
	KindMap    Kind = "map"
	KindArray  Kind = "array"
	KindString Kind = "string"
	KindEnum   Kind = "enum"
	KindTime   Kind = "time"
	KindInt    Kind = "integer"
	KindNumber Kind = "number"
	KindBool   Kind = "boolean"
)

// Schema is a type.
type Schema struct {
	Kind        Kind
	Description string
	Ref         string   // KindRef: the schema's name
	Elem        *Schema  // KindArray, KindMap
	Props       []Prop   // KindObject
	Enum        []string // KindEnum
	Patch       bool     // x-witty-patch: an absent field differs from an empty one
}

// Prop is an object's property.
type Prop struct {
	Name     string
	Required bool
	Schema   Schema
}

// Param is an operation's parameter.
type Param struct {
	Name, In, Description string
	Required              bool
	Schema                Schema
}

// Op is one operation.
type Op struct {
	ID, Method, Path, Summary string
	Capability, Since         string
	Params                    []Param
	Body                      string // the request's schema, or ""
	Answer                    string // the answer's schema, or ""
	Stream                    bool   // the answer is bytes
	Status                    int
	// Ext are the operation's x- fields, such as a module route's x-witty-auth.
	Ext map[string]any
}

// Event is one webhook.
type Event struct{ Type, Data, Summary string }

// object is a JSON object that keeps its order, which the generated code follows.
type object struct {
	keys []string
	m    map[string]any
}

func (o *object) get(k string) any {
	if o == nil {
		return nil
	}
	return o.m[k]
}
func (o *object) obj(k string) *object { x, _ := o.get(k).(*object); return x }
func (o *object) str(k string) string  { x, _ := o.get(k).(string); return x }

func ordered(b []byte) (any, error) {
	dec := json.NewDecoder(bytes.NewReader(b))
	dec.UseNumber()
	var value func(depth int) (any, error)
	value = func(depth int) (any, error) {
		if depth > 200 {
			return nil, fmt.Errorf("nested too deeply")
		}
		tok, err := dec.Token()
		if err != nil {
			return nil, err
		}
		switch tok {
		case json.Delim('{'):
			o := &object{m: map[string]any{}}
			for dec.More() {
				k, err := dec.Token()
				if err != nil {
					return nil, err
				}
				name := k.(string)
				v, err := value(depth + 1)
				if err != nil {
					return nil, err
				}
				if _, dup := o.m[name]; dup {
					return nil, fmt.Errorf("%q is there twice", name)
				}
				o.keys = append(o.keys, name)
				o.m[name] = v
			}
			_, err = dec.Token()
			return o, err
		case json.Delim('['):
			l := []any{}
			for dec.More() {
				v, err := value(depth + 1)
				if err != nil {
					return nil, err
				}
				l = append(l, v)
			}
			_, err = dec.Token()
			return l, err
		}
		return tok, nil
	}
	return value(0)
}

var (
	nameRe   = regexp.MustCompile(`^[A-Z][A-Za-z0-9]*$`)
	opRe     = regexp.MustCompile(`^[a-zA-Z][a-zA-Z0-9_.]{0,63}$`)
	pathVars = regexp.MustCompile(`\{([^}]*)\}`)
	methods  = []string{"get", "put", "post", "patch", "delete", "head"}
)

// Load reads a document.
func Load(b []byte) (*Doc, error) {
	v, err := ordered(b)
	if err != nil {
		return nil, fmt.Errorf("not valid JSON: %w", err)
	}
	root, ok := v.(*object)
	if !ok || !strings.HasPrefix(root.str("openapi"), "3.1.") {
		return nil, fmt.Errorf(`not an OpenAPI 3.1 document: "openapi" must be 3.1.x`)
	}
	d := &Doc{Title: root.obj("info").str("title"), Version: root.obj("info").str("version")}
	if d.Title == "" || d.Version == "" {
		return nil, fmt.Errorf("info needs a title and a version")
	}
	names := map[string]bool{}
	if s := root.obj("components").obj("schemas"); s != nil {
		for _, n := range s.keys {
			if !nameRe.MatchString(n) {
				return nil, fmt.Errorf("components/schemas/%s: a name starts with a capital and has only letters and digits", n)
			}
			names[n] = true
		}
		for _, n := range s.keys {
			sc, err := schema(s.m[n], "components/schemas/"+n, names)
			if err != nil {
				return nil, err
			}
			d.Schemas = append(d.Schemas, NamedSchema{n, sc})
		}
	}
	seen := map[string]string{}
	if p := root.obj("paths"); p != nil {
		for _, path := range p.keys {
			item := p.obj(path)
			if item == nil || !strings.HasPrefix(path, "/") {
				return nil, fmt.Errorf("paths/%s: must be an object, and the path must start with /", path)
			}
			for _, m := range item.keys {
				if !slices.Contains(methods, m) {
					return nil, fmt.Errorf("paths%s: %q isn't supported here", path, m)
				}
				op, err := operation(item.obj(m), m, path, names)
				if err != nil {
					return nil, fmt.Errorf("%s %s: %w", strings.ToUpper(m), path, err)
				}
				if other, dup := seen[op.ID]; dup {
					return nil, fmt.Errorf("%s %s: operationId %q is already %s", strings.ToUpper(m), path, op.ID, other)
				}
				seen[op.ID] = op.Method + " " + path
				d.Ops = append(d.Ops, op)
			}
		}
	}
	if w := root.obj("webhooks"); w != nil {
		for _, t := range w.keys {
			post := w.obj(t).obj("post")
			e := Event{Type: t, Summary: post.str("summary")}
			all, _ := post.obj("requestBody").obj("content").obj("application/json").obj("schema").get("allOf").([]any)
			for _, x := range all {
				if o, ok := x.(*object); ok {
					if r := o.obj("properties").obj("data").str("$ref"); r != "" {
						e.Data = strings.TrimPrefix(r, "#/components/schemas/")
					}
				}
			}
			if !names[e.Data] {
				return nil, fmt.Errorf("webhooks/%s: its body must be allOf Event and a data schema", t)
			}
			d.Events = append(d.Events, e)
		}
	}
	return d, nil
}

func operation(o *object, method, path string, names map[string]bool) (Op, error) {
	op := Op{ID: o.str("operationId"), Method: strings.ToUpper(method), Path: path, Summary: o.str("summary"),
		Capability: o.str("x-witty-capability"), Since: o.str("x-witty-since"), Ext: map[string]any{}}
	if o == nil || !opRe.MatchString(op.ID) {
		return op, fmt.Errorf("needs an operationId of letters, digits, dots and underscores")
	}
	for _, k := range o.keys {
		if strings.HasPrefix(k, "x-") {
			op.Ext[k] = o.m[k]
		}
	}
	list, _ := o.get("parameters").([]any)
	inPath := map[string]bool{}
	for i, x := range list {
		p, _ := x.(*object)
		at := fmt.Sprintf("parameters/%d", i)
		req, _ := p.get("required").(bool)
		param := Param{Name: p.str("name"), In: p.str("in"), Description: p.str("description"), Required: req}
		var err error
		if param.Schema, err = schema(p.get("schema"), at, names); err != nil {
			return op, err
		}
		switch param.Schema.Kind {
		case KindString, KindEnum, KindInt, KindNumber, KindBool:
		default:
			return op, fmt.Errorf("%s: a parameter is a string, a number or a boolean", at)
		}
		switch param.In {
		case "path":
			if !req {
				return op, fmt.Errorf("%s: a path parameter is always required", at)
			}
			inPath[param.Name] = true
		case "query", "header":
		default:
			return op, fmt.Errorf("%s: in must be path, query or header", at)
		}
		op.Params = append(op.Params, param)
	}
	for _, m := range pathVars.FindAllStringSubmatch(path, -1) {
		if !inPath[m[1]] {
			return op, fmt.Errorf("the path has {%s}, with no parameter for it", m[1])
		}
		delete(inPath, m[1])
	}
	for n := range inPath {
		return op, fmt.Errorf("parameter %q isn't in the path", n)
	}
	refOf := func(content *object, at string) (string, error) {
		for _, t := range content.keys {
			if t != "application/json" {
				return "", fmt.Errorf("%s: %s isn't supported, only application/json", at, t)
			}
		}
		n := strings.TrimPrefix(content.obj("application/json").obj("schema").str("$ref"), "#/components/schemas/")
		if !names[n] {
			return "", fmt.Errorf("%s: its schema must be a $ref to one of components/schemas", at)
		}
		return n, nil
	}
	var err error
	if b := o.obj("requestBody"); b != nil {
		if op.Body, err = refOf(b.obj("content"), "requestBody"); err != nil {
			return op, err
		}
	}
	answers := o.obj("responses")
	if answers == nil {
		return op, fmt.Errorf("needs responses")
	}
	for _, code := range answers.keys {
		if len(code) != 3 || code[0] != '2' {
			continue // an error: every one is a problem
		}
		if op.Status != 0 {
			return op, fmt.Errorf("has more than one success answer")
		}
		fmt.Sscanf(code, "%d", &op.Status)
		content := answers.obj(code).obj("content")
		switch {
		case content == nil:
		case content.get("application/json") == nil:
			op.Stream = true
		default:
			if op.Answer, err = refOf(content, "responses/"+code); err != nil {
				return op, err
			}
		}
	}
	if op.Status == 0 {
		return op, fmt.Errorf("needs a success answer (2xx)")
	}
	return op, nil
}

// understood are the schema keywords a generator acts on or may safely ignore: limits are
// checked against the document itself, not by the types.
var understood = []string{"type", "properties", "required", "additionalProperties", "items", "enum", "$ref", "description", "format",
	"minimum", "maximum", "minLength", "maxLength", "minItems", "maxItems", "pattern", "default", "title", "examples", "uniqueItems"}

func schema(v any, at string, names map[string]bool) (Schema, error) {
	o, ok := v.(*object)
	if !ok {
		return Schema{}, fmt.Errorf("%s: needs a schema", at)
	}
	s := Schema{Description: o.str("description")}
	for _, k := range o.keys {
		if !slices.Contains(understood, k) && !strings.HasPrefix(k, "x-") {
			return s, fmt.Errorf("%s: %q isn't supported in an API document", at, k)
		}
	}
	s.Patch, _ = o.get("x-witty-patch").(bool)
	if r := o.str("$ref"); r != "" {
		s.Kind, s.Ref = KindRef, strings.TrimPrefix(r, "#/components/schemas/")
		if !names[s.Ref] {
			return s, fmt.Errorf("%s: nothing at %s", at, r)
		}
		return s, nil
	}
	if l, ok := o.get("enum").([]any); ok {
		s.Kind = KindEnum
		for _, x := range l {
			str, ok := x.(string)
			if !ok {
				return s, fmt.Errorf("%s: an enum here holds strings", at)
			}
			s.Enum = append(s.Enum, str)
		}
		return s, nil
	}
	var err error
	switch t := o.get("type"); t {
	case nil:
		s.Kind = KindAny
	case "string":
		s.Kind = KindString
		if o.str("format") == "date-time" {
			s.Kind = KindTime
		}
	case "integer":
		s.Kind = KindInt
	case "number":
		s.Kind = KindNumber
	case "boolean":
		s.Kind = KindBool
	case "array":
		s.Kind = KindArray
		var e Schema
		if e, err = schema(o.get("items"), at+"/items", names); err != nil {
			return s, err
		}
		s.Elem = &e
	case "object":
		props := o.obj("properties")
		if props == nil {
			s.Kind, s.Elem = KindMap, &Schema{Kind: KindAny}
			if add := o.obj("additionalProperties"); add != nil {
				var e Schema
				if e, err = schema(add, at+"/additionalProperties", names); err != nil {
					return s, err
				}
				s.Elem = &e
			}
			return s, nil
		}
		s.Kind = KindObject
		req, _ := o.get("required").([]any)
		for _, r := range req {
			if n, _ := r.(string); props.m[n] == nil {
				return s, fmt.Errorf("%s: required names %q, which isn't a property", at, n)
			}
		}
		for _, k := range props.keys {
			p := Prop{Name: k, Required: slices.Contains(req, any(k))}
			if p.Schema, err = schema(props.m[k], at+"/properties/"+k, names); err != nil {
				return s, err
			}
			s.Props = append(s.Props, p)
		}
	default:
		return s, fmt.Errorf("%s: type %v isn't supported", at, t)
	}
	return s, nil
}
