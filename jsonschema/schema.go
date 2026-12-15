// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Package jsonschema checks JSON against JSON Schema 2020-12, with no dependencies, and says where
// each problem is: an RFC 6901 pointer, and the line and column in the source.
//
// It covers the keywords the module system's schemas use, which is nearly all of the validation
// vocabulary. Not covered: $dynamicRef, $vocabulary, unevaluatedItems and contentSchema; a schema
// that uses one of them is refused by Compile rather than half-checked. Patterns are Go (RE2)
// expressions, so a schema using lookaround is refused too.
package jsonschema

import (
	"bytes"
	"encoding/json"
	"fmt"
	"io"
	"maps"
	"net/url"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"sync"
)

// Loader finds a document that isn't registered, by its absolute URI.
type Loader func(uri string) ([]byte, error)

// Compiler holds schema documents and compiles them. It is safe for concurrent use.
type Compiler struct {
	Loader Loader

	mu       sync.Mutex
	docs     map[string]any   // absolute URI without fragment -> document or embedded resource
	anchors  map[string]any   // URI#anchor -> schema
	compiled map[string]*node // absolute URI with pointer fragment -> node
	patterns map[string]*regexp.Regexp
}

// NewCompiler makes an empty compiler.
func NewCompiler() *Compiler {
	return &Compiler{docs: map[string]any{}, anchors: map[string]any{}, compiled: map[string]*node{}, patterns: map[string]*regexp.Regexp{}}
}

// Schema is a compiled schema.
type Schema struct{ root *node }

func decode(doc []byte) (any, error) {
	dec := json.NewDecoder(bytes.NewReader(doc))
	dec.UseNumber()
	var v any
	if err := dec.Decode(&v); err != nil {
		return nil, syntaxError(doc, err)
	}
	if _, err := dec.Token(); err != io.EOF {
		line, col := lineCol(doc, int(dec.InputOffset()))
		return nil, fmt.Errorf("line %d, column %d: more after the end of the JSON value", line, col)
	}
	return v, nil
}

func syntaxError(doc []byte, err error) error {
	off := len(doc)
	if se, ok := err.(*json.SyntaxError); ok {
		off = max(int(se.Offset)-1, 0)
	}
	line, col := lineCol(doc, off)
	return fmt.Errorf("line %d, column %d: not valid JSON: %s", line, col, strings.TrimPrefix(err.Error(), "json: "))
}

// AddResource registers a document under uri, and under its own $id.
func (c *Compiler) AddResource(uri string, doc []byte) error {
	v, err := decode(doc)
	if err != nil {
		return fmt.Errorf("%s: %w", uri, err)
	}
	c.mu.Lock()
	defer c.mu.Unlock()
	return c.register(uri, v)
}

func (c *Compiler) register(uri string, v any) error {
	base, err := url.Parse(uri)
	if err != nil {
		return fmt.Errorf("%q is not a URI: %w", uri, err)
	}
	base.Fragment = ""
	c.docs[base.String()] = v
	return c.index(base, v, 0)
}

// index finds $id and $anchor inside a document, so references to them resolve.
func (c *Compiler) index(base *url.URL, v any, depth int) error {
	if depth > maxDepth {
		return fmt.Errorf("%s is nested too deeply", base)
	}
	switch t := v.(type) {
	case map[string]any:
		if id, ok := t["$id"].(string); ok {
			u, err := base.Parse(id)
			if err != nil {
				return fmt.Errorf("$id %q is not a URI: %w", id, err)
			}
			u.Fragment = ""
			base = u
			c.docs[u.String()] = t
		}
		if a, ok := t["$anchor"].(string); ok {
			c.anchors[base.String()+"#"+a] = t
		}
		for k, x := range t {
			if k == "const" || k == "enum" || k == "examples" || k == "default" {
				continue // data, not schemas
			}
			if err := c.index(base, x, depth+1); err != nil {
				return err
			}
		}
	case []any:
		for _, x := range t {
			if err := c.index(base, x, depth+1); err != nil {
				return err
			}
		}
	}
	return nil
}

// Compile compiles the schema at uri, which may end in a JSON Pointer fragment or an anchor.
func (c *Compiler) Compile(uri string) (*Schema, error) {
	c.mu.Lock()
	defer c.mu.Unlock()
	u, err := url.Parse(uri)
	if err != nil {
		return nil, fmt.Errorf("%q is not a URI: %w", uri, err)
	}
	n, err := c.ref(u)
	if err != nil {
		return nil, err
	}
	if err := loops(n); err != nil {
		return nil, fmt.Errorf("%s: %w", uri, err)
	}
	return &Schema{root: n}, nil
}

// loops refuses a schema that applies itself to the same value again without ever going deeper,
// such as {"$ref": "#"}: checking with it would never end.
func loops(root *node) error {
	const (
		active = 1
		done   = 2
	)
	state := map[*node]int{}
	var visit func(n *node) error
	visit = func(n *node) error {
		if n == nil || state[n] == done {
			return nil
		}
		if state[n] == active {
			return fmt.Errorf("the schema refers to itself without end")
		}
		state[n] = active
		for _, s := range n.sameValue() {
			if err := visit(s); err != nil {
				return err
			}
		}
		state[n] = done
		for _, s := range n.deeper() {
			if state[s] == 0 {
				if err := visit(s); err != nil {
					return err
				}
			}
		}
		return nil
	}
	return visit(root)
}

// sameValue are the schemas a node applies to the same value.
func (n *node) sameValue() []*node {
	out := slices.Concat([]*node{n.ref, n.not, n.ifNode, n.then, n.els}, n.allOf, n.anyOf, n.oneOf)
	return slices.AppendSeq(out, maps.Values(n.depSchemas))
}

// deeper are the schemas a node applies to the parts of a value.
func (n *node) deeper() []*node {
	out := slices.Concat([]*node{n.additional, n.names, n.unevaluated, n.items, n.contains}, n.prefix)
	for _, p := range n.patterns {
		out = append(out, p.n)
	}
	return slices.DeleteFunc(slices.AppendSeq(out, maps.Values(n.props)), func(x *node) bool { return x == nil })
}

// ref compiles what an absolute URI points at, once: a cycle finds the node being made.
func (c *Compiler) ref(u *url.URL) (*node, error) {
	key := u.String()
	if n, ok := c.compiled[key]; ok {
		return n, nil
	}
	docURL := *u
	docURL.Fragment, docURL.RawFragment = "", ""
	doc, ok := c.docs[docURL.String()]
	if !ok && c.Loader != nil {
		b, err := c.Loader(docURL.String())
		if err != nil {
			return nil, fmt.Errorf("%s: %w", docURL.String(), err)
		}
		v, err := decode(b)
		if err != nil {
			return nil, fmt.Errorf("%s: %w", docURL.String(), err)
		}
		if err := c.register(docURL.String(), v); err != nil {
			return nil, err
		}
		doc, ok = v, true
	}
	if !ok {
		return nil, fmt.Errorf("no schema at %s", docURL.String())
	}
	base := &docURL
	target := doc
	switch frag := u.Fragment; {
	case frag == "":
	case strings.HasPrefix(frag, "/"):
		for _, seg := range strings.Split(frag[1:], "/") {
			seg = unescape(seg)
			switch t := target.(type) {
			case map[string]any:
				x, ok := t[seg]
				if !ok {
					return nil, fmt.Errorf("nothing at %s", key)
				}
				target = x
				if m, isMap := x.(map[string]any); isMap {
					if id, isID := m["$id"].(string); isID {
						if b, err := base.Parse(id); err == nil {
							b.Fragment = ""
							base = b
						}
					}
				}
			case []any:
				i, err := strconv.Atoi(seg)
				if err != nil || i < 0 || i >= len(t) {
					return nil, fmt.Errorf("nothing at %s", key)
				}
				target = t[i]
			default:
				return nil, fmt.Errorf("nothing at %s", key)
			}
		}
	default:
		target, ok = c.anchors[docURL.String()+"#"+frag]
		if !ok {
			return nil, fmt.Errorf("no $anchor %q in %s", frag, docURL.String())
		}
	}
	n := &node{}
	c.compiled[key] = n
	if err := c.compile(n, base, target, "", 0); err != nil {
		delete(c.compiled, key)
		return nil, err
	}
	return n, nil
}

func (c *Compiler) pattern(p string) (*regexp.Regexp, error) {
	if re, ok := c.patterns[p]; ok {
		return re, nil
	}
	re, err := regexp.Compile(p)
	if err != nil {
		return nil, err
	}
	c.patterns[p] = re
	return re, nil
}

// Escape makes one RFC 6901 pointer segment.
func escape(s string) string {
	return strings.ReplaceAll(strings.ReplaceAll(s, "~", "~0"), "/", "~1")
}

func unescape(s string) string {
	return strings.ReplaceAll(strings.ReplaceAll(s, "~1", "/"), "~0", "~")
}
