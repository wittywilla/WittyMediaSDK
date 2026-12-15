// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package jsonschema

import (
	"encoding/json"
	"fmt"
	"math/big"
	"net/mail"
	"net/url"
	"regexp"
	"slices"
	"strings"
	"time"
	"unicode/utf8"
)

// Error is one way a document doesn't match.
type Error struct {
	InstancePointer string // where in the document, "" for all of it
	SchemaPointer   string // which keyword, from the schema's root through any $ref
	Keyword         string
	Message         string // one plain sentence
	Line, Col       int    // 1-based, when checked with ValidateBytes
}

func (e Error) Error() string {
	if e.InstancePointer == "" {
		return e.Message
	}
	return e.InstancePointer + ": " + e.Message
}

// Validate checks a decoded document. Decode with json.Decoder.UseNumber to check numbers exactly.
func (s *Schema) Validate(instance any) []Error {
	r := s.root.check(instance, "", "", 0)
	slices.SortStableFunc(r.errs, func(a, b Error) int {
		if c := strings.Compare(a.InstancePointer, b.InstancePointer); c != 0 {
			return c
		}
		if c := strings.Compare(a.Keyword, b.Keyword); c != 0 {
			return c
		}
		return strings.Compare(a.Message, b.Message)
	})
	return slices.CompactFunc(r.errs, func(a, b Error) bool {
		return a.InstancePointer == b.InstancePointer && a.Keyword == b.Keyword && a.Message == b.Message
	})
}

// ValidateBytes parses and checks a document, and fills in where each problem is. The error is
// for a document that isn't JSON.
func (s *Schema) ValidateBytes(doc []byte) ([]Error, error) {
	v, err := decode(doc)
	if err != nil {
		return nil, err
	}
	errs := s.Validate(v)
	if len(errs) > 0 {
		at := positions(doc)
		for i := range errs {
			if off, ok := at[errs[i].InstancePointer]; ok {
				errs[i].Line, errs[i].Col = lineCol(doc, off)
			}
		}
	}
	return errs, nil
}

// result is what checking one schema against one value found: the errors, and which of an
// object's properties some schema looked at (for unevaluatedProperties).
type result struct {
	errs []Error
	seen map[string]bool
}

func (r *result) see(k string) {
	if r.seen == nil {
		r.seen = map[string]bool{}
	}
	r.seen[k] = true
}

// merge takes a subschema's findings that apply to the same value.
func (r *result) merge(o result) {
	r.errs = append(r.errs, o.errs...)
	r.adopt(o)
}

func (r *result) adopt(o result) {
	for k := range o.seen {
		r.see(k)
	}
}

func (n *node) check(v any, at, schema string, depth int) (r result) {
	add := func(kw, format string, args ...any) {
		r.errs = append(r.errs, Error{InstancePointer: at, SchemaPointer: schema + "/" + kw, Keyword: kw, Message: fmt.Sprintf(format, args...)})
	}
	if depth > maxDepth {
		add("$ref", "nested too deeply to check")
		return r
	}
	if n.always != nil {
		if !*n.always {
			add("false", "is not allowed here")
		}
		return r
	}
	down := func(s *node, kw string) result { return s.check(v, at, schema+"/"+kw, depth+1) }

	if n.ref != nil {
		r.merge(down(n.ref, "$ref"))
	}
	if len(n.types) > 0 && !slices.ContainsFunc(n.types, func(t string) bool { return isType(v, t) }) {
		add("type", "is %s, and must be %s", typeName(v), orList(n.types))
		return r // the rest would only repeat it
	}
	if n.enum != nil && !slices.ContainsFunc(n.enum, func(e any) bool { return equal(e, v) }) {
		add("enum", "%s is not one of %s", show(v), showAll(n.enum))
	}
	if n.constant != nil && !equal(*n.constant, v) {
		add("const", "must be %s", show(*n.constant))
	}

	switch t := v.(type) {
	case map[string]any:
		n.checkObject(t, at, schema, depth, &r, add)
	case []any:
		n.checkArray(t, at, schema, depth, &r, add)
	case string:
		n.checkString(t, add)
	default:
		if x, ok := number(v); ok {
			n.checkNumber(x, v, add)
		}
	}

	for i, s := range n.allOf {
		r.merge(down(s, fmt.Sprintf("allOf/%d", i)))
	}
	if n.anyOf != nil {
		var failed []result
		matched := false
		for i, s := range n.anyOf {
			if o := down(s, fmt.Sprintf("anyOf/%d", i)); len(o.errs) == 0 {
				matched = true
				r.adopt(o)
			} else {
				failed = append(failed, o)
			}
		}
		if !matched {
			r.errs = append(r.errs, closest(failed, Error{at, schema + "/anyOf", "anyOf", "doesn't match any of the shapes allowed here", 0, 0})...)
		}
	}
	if n.oneOf != nil {
		var failed []result
		matched := 0
		for i, s := range n.oneOf {
			if o := down(s, fmt.Sprintf("oneOf/%d", i)); len(o.errs) == 0 {
				matched++
				r.adopt(o)
			} else {
				failed = append(failed, o)
			}
		}
		switch {
		case matched == 0:
			r.errs = append(r.errs, closest(failed, Error{at, schema + "/oneOf", "oneOf", "doesn't match any of the shapes allowed here", 0, 0})...)
		case matched > 1:
			add("oneOf", "matches %d of the shapes allowed here, and must match exactly one", matched)
		}
	}
	if n.not != nil && len(down(n.not, "not").errs) == 0 {
		add("not", "has a shape that isn't allowed here")
	}
	if n.ifNode != nil {
		if o := down(n.ifNode, "if"); len(o.errs) == 0 {
			r.adopt(o)
			if n.then != nil {
				r.merge(down(n.then, "then"))
			}
		} else if n.els != nil {
			r.merge(down(n.els, "else"))
		}
	}

	if o, ok := v.(map[string]any); ok && n.unevaluated != nil {
		for _, k := range keys(o) {
			if r.seen[k] {
				continue
			}
			r.see(k)
			if n.unevaluated.always != nil && !*n.unevaluated.always {
				r.errs = append(r.errs, Error{at + "/" + escape(k), schema + "/unevaluatedProperties", "unevaluatedProperties", fmt.Sprintf("property %q is not allowed", k), 0, 0})
				continue
			}
			r.errs = append(r.errs, n.unevaluated.check(o[k], at+"/"+escape(k), schema+"/unevaluatedProperties", depth+1).errs...)
		}
	}
	return r
}

// closest picks the errors worth showing when no branch matched: the branch that came nearest, if
// one clearly did, and otherwise one error for the whole value.
func closest(failed []result, whole Error) []Error {
	best, tie := -1, false
	for i, f := range failed {
		// A branch for another type altogether says nothing useful.
		if slices.ContainsFunc(f.errs, func(e Error) bool { return e.InstancePointer == whole.InstancePointer && e.Keyword == "type" }) {
			continue
		}
		switch {
		case best < 0 || len(f.errs) < len(failed[best].errs):
			best, tie = i, false
		case len(f.errs) == len(failed[best].errs):
			tie = true
		}
	}
	if best < 0 || tie {
		return []Error{whole}
	}
	return failed[best].errs
}

func (n *node) checkObject(o map[string]any, at, schema string, depth int, r *result, add func(string, string, ...any)) {
	for _, k := range n.required {
		if _, ok := o[k]; !ok {
			add("required", "missing required property %q", k)
		}
	}
	if n.minProps != nil && len(o) < *n.minProps {
		add("minProperties", "has %d properties, and needs at least %d", len(o), *n.minProps)
	}
	if n.maxProps != nil && len(o) > *n.maxProps {
		add("maxProperties", "has %d properties, and may have at most %d", len(o), *n.maxProps)
	}
	for _, k := range keys(o) {
		child := at + "/" + escape(k)
		known := false
		if s, ok := n.props[k]; ok {
			known = true
			r.errs = append(r.errs, s.check(o[k], child, schema+"/properties/"+escape(k), depth+1).errs...)
		}
		for _, p := range n.patterns {
			if p.re.MatchString(k) {
				known = true
				r.errs = append(r.errs, p.n.check(o[k], child, schema+"/patternProperties/"+escape(p.re.String()), depth+1).errs...)
			}
		}
		if !known && n.additional != nil {
			known = true
			if n.additional.always != nil && !*n.additional.always {
				r.errs = append(r.errs, Error{child, schema + "/additionalProperties", "additionalProperties", fmt.Sprintf("property %q is not allowed", k), 0, 0})
			} else {
				r.errs = append(r.errs, n.additional.check(o[k], child, schema+"/additionalProperties", depth+1).errs...)
			}
		}
		if known {
			r.see(k)
		}
		if n.names != nil {
			for _, e := range n.names.check(k, child, schema+"/propertyNames", depth+1).errs {
				e.Message = fmt.Sprintf("the name %q is not allowed: %s", k, e.Message)
				e.InstancePointer = child
				r.errs = append(r.errs, e)
			}
		}
		for _, need := range n.depRequired[k] {
			if _, ok := o[need]; !ok {
				add("dependentRequired", "has %q, so it needs %q too", k, need)
			}
		}
		if s, ok := n.depSchemas[k]; ok {
			r.merge(s.check(o, at, schema+"/dependentSchemas/"+escape(k), depth+1))
		}
	}
}

func (n *node) checkArray(a []any, at, schema string, depth int, r *result, add func(string, string, ...any)) {
	if n.minItems != nil && len(a) < *n.minItems {
		add("minItems", "has %d entries, and needs at least %d", len(a), *n.minItems)
	}
	if n.maxItems != nil && len(a) > *n.maxItems {
		add("maxItems", "has %d entries, and may have at most %d", len(a), *n.maxItems)
	}
	for i, x := range a {
		child := fmt.Sprintf("%s/%d", at, i)
		switch {
		case i < len(n.prefix):
			r.errs = append(r.errs, n.prefix[i].check(x, child, fmt.Sprintf("%s/prefixItems/%d", schema, i), depth+1).errs...)
		case n.items != nil:
			r.errs = append(r.errs, n.items.check(x, child, schema+"/items", depth+1).errs...)
		}
	}
	if n.unique {
		for i, j, ok := duplicate(a); ok; ok = false {
			add("uniqueItems", "entries %d and %d are the same", i, j)
		}
	}
	if n.contains != nil {
		count, least := 0, 1
		for _, x := range a {
			if len(n.contains.check(x, at, schema+"/contains", depth+1).errs) == 0 {
				count++
			}
		}
		if n.minContains != nil {
			least = *n.minContains
		}
		if count < least {
			add("contains", "has %d matching entries, and needs at least %d", count, least)
		}
		if n.maxContains != nil && count > *n.maxContains {
			add("maxContains", "has %d matching entries, and may have at most %d", count, *n.maxContains)
		}
	}
}

// duplicate finds two equal entries, through a canonical form so a long list stays fast.
func duplicate(a []any) (int, int, bool) {
	seen := make(map[string]int, len(a))
	for i, x := range a {
		k := canonical(x)
		if j, ok := seen[k]; ok {
			return j, i, true
		}
		seen[k] = i
	}
	return 0, 0, false
}

func canonical(v any) string {
	switch t := v.(type) {
	case map[string]any:
		var b strings.Builder
		b.WriteByte('{')
		for _, k := range keys(t) {
			fmt.Fprintf(&b, "%q:%s,", k, canonical(t[k]))
		}
		return b.String() + "}"
	case []any:
		var b strings.Builder
		b.WriteByte('[')
		for _, x := range t {
			b.WriteString(canonical(x) + ",")
		}
		return b.String() + "]"
	case string:
		return fmt.Sprintf("%q", t)
	case nil:
		return "null"
	case bool:
		return fmt.Sprint(t)
	}
	if r, ok := number(v); ok {
		return r.RatString()
	}
	return fmt.Sprintf("?%v", v)
}

func (n *node) checkString(s string, add func(string, string, ...any)) {
	length := utf8.RuneCountInString(s)
	if n.minLen != nil && length < *n.minLen {
		if length == 0 {
			add("minLength", "is empty")
		} else {
			add("minLength", "is %d characters, and needs at least %d", length, *n.minLen)
		}
	}
	if n.maxLen != nil && length > *n.maxLen {
		add("maxLength", "is %d characters, and may have at most %d", length, *n.maxLen)
	}
	if n.pattern != nil && !n.pattern.MatchString(s) {
		add("pattern", "%s does not match %s", show(s), n.pattern)
	}
	if n.format != "" {
		if f, ok := formats[n.format]; ok && !f(s) {
			add("format", "%s is not a valid %s", show(s), n.format)
		}
	}
}

func (n *node) checkNumber(x *big.Rat, v any, add func(string, string, ...any)) {
	if n.min != nil && x.Cmp(n.min) < 0 {
		add("minimum", "%v is less than %s", v, plain(n.min))
	}
	if n.max != nil && x.Cmp(n.max) > 0 {
		add("maximum", "%v is more than %s", v, plain(n.max))
	}
	if n.exMin != nil && x.Cmp(n.exMin) <= 0 {
		add("exclusiveMinimum", "%v must be more than %s", v, plain(n.exMin))
	}
	if n.exMax != nil && x.Cmp(n.exMax) >= 0 {
		add("exclusiveMaximum", "%v must be less than %s", v, plain(n.exMax))
	}
	if n.multipleOf != nil && !new(big.Rat).Quo(x, n.multipleOf).IsInt() {
		add("multipleOf", "%v is not a multiple of %s", v, plain(n.multipleOf))
	}
}

func plain(r *big.Rat) string {
	if r.IsInt() {
		return r.RatString()
	}
	return strings.TrimRight(r.FloatString(10), "0")
}

func isType(v any, t string) bool {
	switch t {
	case "null":
		return v == nil
	case "boolean":
		_, ok := v.(bool)
		return ok
	case "object":
		_, ok := v.(map[string]any)
		return ok
	case "array":
		_, ok := v.([]any)
		return ok
	case "string":
		_, ok := v.(string)
		return ok
	case "number":
		switch v.(type) {
		case json.Number, float64, int, int64:
			return true
		}
		return false
	case "integer":
		r, ok := number(v)
		return ok && r.IsInt()
	}
	return false
}

func typeName(v any) string {
	switch v.(type) {
	case nil:
		return "null"
	case bool:
		return "a boolean"
	case map[string]any:
		return "an object"
	case []any:
		return "a list"
	case string:
		return "a string"
	}
	return "the number " + fmt.Sprint(v)
}

func orList(types []string) string {
	words := make([]string, len(types))
	for i, t := range types {
		words[i] = map[string]string{"null": "null", "boolean": "a boolean", "object": "an object", "array": "a list", "string": "a string", "number": "a number", "integer": "a whole number"}[t]
	}
	if len(words) == 1 {
		return words[0]
	}
	return strings.Join(words[:len(words)-1], ", ") + " or " + words[len(words)-1]
}

func equal(a, b any) bool { return canonical(a) == canonical(b) }

func show(v any) string {
	b, err := json.Marshal(v)
	if err != nil {
		return fmt.Sprint(v)
	}
	if utf8.RuneCount(b) > 80 {
		return string([]rune(string(b))[:77]) + "..."
	}
	return string(b)
}

func showAll(l []any) string {
	words := make([]string, len(l))
	for i, v := range l {
		words[i] = show(v)
	}
	return strings.Join(words, ", ")
}

func keys(o map[string]any) []string {
	out := make([]string, 0, len(o))
	for k := range o {
		out = append(out, k)
	}
	slices.Sort(out)
	return out
}

var (
	hostRe = regexp.MustCompile(`^([A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?)(\.[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?)*$`)
	uuidRe = regexp.MustCompile(`^[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}$`)
)

// formats are the formats checked. Any other is an annotation, as the specification has it.
var formats = map[string]func(string) bool{
	"uri":           func(s string) bool { u, err := url.Parse(s); return err == nil && u.IsAbs() },
	"uri-reference": func(s string) bool { _, err := url.Parse(s); return err == nil },
	"email":         func(s string) bool { a, err := mail.ParseAddress(s); return err == nil && a.Address == s },
	"date-time":     func(s string) bool { _, err := time.Parse(time.RFC3339, s); return err == nil },
	"date":          func(s string) bool { _, err := time.Parse(time.DateOnly, s); return err == nil },
	"hostname":      func(s string) bool { return len(s) <= 253 && hostRe.MatchString(s) },
	"uuid":          uuidRe.MatchString,
	"regex":         func(s string) bool { _, err := regexp.Compile(s); return err == nil },
}
