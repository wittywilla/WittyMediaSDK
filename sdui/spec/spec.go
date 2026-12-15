// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Package spec is SDUI's published contract: the catalogue as data and the JSON Schemas of
// everything SDUI sends and accepts, all written from the one library (sdui/core).
//
// Three files are kept beside this package, and TestSpecFilesAreCurrent fails when one differs
// from what this package writes (go test ./sdui/spec -update writes them):
//
//   - catalogue.json: the catalogue (components with their authored and rendered properties,
//     shapes, actions, sources, card styles, tokens, commands, native screens, limits). The SDK's
//     generators (sdui/gen) read only this file, so a renderer for a new platform needs nothing
//     else.
//   - document.json: what an app is sent. Strict: every object is closed, a node's type is
//     one of the catalogue's components and its props are exactly that component's authored and
//     rendered properties, with their types; an action has exactly its type's fields.
//   - module-ui.json: a module's sdui.json. Strict likewise: a section's props are its
//     component's authored properties and a source's parameters its type's.
//
// Version is the one number of the contract. SDUI 9 replaces the three numbers before it (the
// wire version, the catalogue revision and the host feature "sdui"): every change to the
// contract is a new version, and every renderer moves to it in the same release.
package spec

import (
	"bytes"
	_ "embed" // the published files
	"encoding/json"
	"reflect"
	"sort"
	"strings"
	"sync"
	"time"

	"github.com/wittywilla/wittymodule/jsonschema"
	core "github.com/wittywilla/wittymodule/sdui/core"
)

// Version is the SDUI contract's version.
const Version = 9

// Base is where the schemas are published; $id of each is Base + its file name.
const Base = "https://schemas.wittymediaserver.com/sdui/9/"

// The schemas' addresses.
const (
	DocumentURI = Base + "document.json"
	ModuleURI   = Base + "module-ui.json"
)

// The published files, as bytes to hand out without making them again.
var (
	//go:embed document.json
	DocumentFile []byte
	//go:embed module-ui.json
	ModuleFile []byte
	//go:embed catalogue.json
	CatalogueFile []byte
)

var compiler = sync.OnceValues(func() (*jsonschema.Compiler, error) {
	c := jsonschema.NewCompiler()
	if err := c.AddResource(DocumentURI, DocumentFile); err != nil {
		return nil, err
	}
	return c, c.AddResource(ModuleURI, ModuleFile)
})

// Compile compiles one of the published schemas, or a part of one:
// DocumentURI + "#/$defs/SectionItems".
func Compile(uri string) (*jsonschema.Schema, error) {
	c, err := compiler()
	if err != nil {
		return nil, err
	}
	return c.Compile(uri)
}

// Catalogue is the catalogue of this version.
func Catalogue() *core.Catalogue { return core.Catalog() }

// CatalogueJSON is catalogue.json.
func CatalogueJSON() []byte {
	c := *Catalogue()
	return encode(struct {
		Schema  string `json:"$schema"`
		Version int    `json:"sdui"`
		*core.Catalogue
	}{Base + "catalogue.json", Version, &c})
}

func encode(v any) []byte {
	var buf bytes.Buffer
	enc := json.NewEncoder(&buf)
	enc.SetEscapeHTML(false)
	enc.SetIndent("", "  ")
	if err := enc.Encode(v); err != nil {
		panic(err)
	}
	return buf.Bytes()
}

// schemaWriter writes the schema of Go types, closing every object, with named overrides for the
// types whose JSON is decided by the catalogue (a node's props, a section's props, an action).
type schemaWriter struct {
	defs      map[string]any
	overrides map[string]func() map[string]any
	// required names the fields a type must have, in place of those its Go tags say. Set for what
	// people write (module-ui.json): there a field Go always writes may be left out.
	required map[string][]string
}

var (
	timeType = reflect.TypeOf(time.Time{})
	rawType  = reflect.TypeOf(json.RawMessage{})
)

func ref(name string) map[string]any { return map[string]any{"$ref": "#/$defs/" + name} }

func (w *schemaWriter) of(t reflect.Type) map[string]any {
	switch {
	case t == timeType:
		return map[string]any{"type": "string", "format": "date-time"}
	case t == rawType:
		return map[string]any{}
	}
	if f, ok := w.overrides[t.Name()]; ok && t.Name() != "" {
		if _, done := w.defs[t.Name()]; !done {
			w.defs[t.Name()] = map[string]any{}
			w.defs[t.Name()] = f()
		}
		return ref(t.Name())
	}
	switch t.Kind() {
	case reflect.Pointer:
		return w.of(t.Elem())
	case reflect.String:
		return map[string]any{"type": "string"}
	case reflect.Bool:
		return map[string]any{"type": "boolean"}
	case reflect.Int64:
		return map[string]any{"type": "integer", "format": "int64"}
	case reflect.Int, reflect.Int32:
		return map[string]any{"type": "integer"}
	case reflect.Float64, reflect.Float32:
		return map[string]any{"type": "number"}
	case reflect.Slice:
		return map[string]any{"type": "array", "items": w.of(t.Elem())}
	case reflect.Map:
		return map[string]any{"type": "object", "additionalProperties": w.of(t.Elem())}
	case reflect.Interface:
		return map[string]any{}
	case reflect.Struct:
		name := t.Name()
		if _, done := w.defs[name]; !done {
			w.defs[name] = map[string]any{}
			props := map[string]any{}
			var required []string
			w.fields(t, props, &required)
			if w.required != nil {
				required = w.required[name]
			}
			d := map[string]any{"type": "object", "properties": props, "additionalProperties": false}
			if len(required) > 0 {
				sort.Strings(required)
				d["required"] = required
			}
			w.defs[name] = d
		}
		return ref(name)
	}
	return map[string]any{}
}

func (w *schemaWriter) fields(t reflect.Type, props map[string]any, required *[]string) {
	for i := range t.NumField() {
		f := t.Field(i)
		if f.Anonymous {
			ft := f.Type
			if ft.Kind() == reflect.Pointer {
				ft = ft.Elem()
			}
			if ft.Kind() == reflect.Struct {
				w.fields(ft, props, required)
			}
			continue
		}
		key, opts, _ := strings.Cut(f.Tag.Get("json"), ",")
		if key == "-" || !f.IsExported() {
			continue
		}
		if key == "" {
			key = f.Name
		}
		props[key] = w.of(f.Type)
		if !strings.Contains(opts, "omit") {
			*required = append(*required, key)
		}
	}
}

// used are the definitions the given schemas reach.
func (w *schemaWriter) used(roots ...any) map[string]any {
	out := map[string]any{}
	var visit func(v any)
	visit = func(v any) {
		switch x := v.(type) {
		case map[string]any:
			if r, ok := x["$ref"].(string); ok {
				if n := strings.TrimPrefix(r, "#/$defs/"); out[n] == nil {
					out[n] = w.defs[n]
					visit(w.defs[n])
				}
			}
			for _, sub := range x {
				visit(sub)
			}
		case []any:
			for _, sub := range x {
				visit(sub)
			}
		}
	}
	for _, r := range roots {
		visit(r)
	}
	return out
}

// propSchema is the JSON Schema of one property's value.
func propSchema(p core.PropSpec, icons []string) map[string]any {
	var s map[string]any
	switch p.Type {
	case core.PropInt:
		s = map[string]any{"type": "integer"}
		if p.Min != nil {
			s["minimum"] = *p.Min
		}
		if p.Max != nil {
			s["maximum"] = *p.Max
		}
	case core.PropTime:
		s = map[string]any{"type": "integer", "format": "int64"}
	case core.PropNumber:
		s = map[string]any{"type": "number"}
	case core.PropBool:
		s = map[string]any{"type": "boolean"}
	case core.PropEnum:
		s = map[string]any{"type": "string", "enum": optionValues(p)}
		if p.Name == "view" || p.Name == "op" || p.Name == "dismissOp" {
			// the catalogue's, or a module's own: <module>.<name>
			s = map[string]any{"type": "string", "anyOf": []any{map[string]any{"enum": optionValues(p)}, map[string]any{"pattern": `^[a-z][a-z0-9-]*\.[A-Za-z0-9][A-Za-z0-9._-]*$`}}}
		}
	case core.PropEnumList:
		s = map[string]any{"type": "array", "items": map[string]any{"type": "string", "enum": optionValues(p)}, "uniqueItems": true}
	case core.PropIcon:
		s = map[string]any{"type": "string", "enum": icons}
	case core.PropLibrary, core.PropRef:
		// an ID, or a $variable
		s = map[string]any{"anyOf": []any{map[string]any{"type": "integer"}, map[string]any{"type": "string"}}}
	case core.PropObject:
		if p.Shape != "" {
			s = ref("shape." + p.Shape)
		} else {
			s = map[string]any{"type": "object"}
		}
	case core.PropList:
		if p.Shape != "" {
			s = map[string]any{"type": "array", "items": ref("shape." + p.Shape)}
		} else {
			s = map[string]any{"type": "array"}
		}
	case core.PropStringList:
		s = map[string]any{"type": "array", "items": map[string]any{"type": "string"}}
	case core.PropAction:
		s = ref("Action")
	case core.PropAny:
		s = map[string]any{}
	default: // string, text, markdown, route, image, url, section, scope
		s = map[string]any{"type": "string"}
		if p.MaxLength > 0 {
			s["maxLength"] = p.MaxLength
		}
	}
	if p.Label != "" {
		s["description"] = p.Label
		if p.Help != "" {
			s["description"] = p.Label + ". " + p.Help
		}
	}
	return s
}

func optionValues(p core.PropSpec) []string {
	var out []string
	for _, o := range p.Options {
		out = append(out, o.Value)
	}
	return out
}

func objectOf(specs []core.PropSpec, icons []string) map[string]any {
	props := map[string]any{}
	var required []string
	for _, p := range specs {
		props[p.Name] = propSchema(p, icons)
		if p.Required {
			required = append(required, p.Name)
		}
	}
	o := map[string]any{"type": "object", "properties": props, "additionalProperties": false}
	if len(required) > 0 {
		sort.Strings(required)
		o["required"] = required
	}
	return o
}

// byType is a schema that picks a definition by the value of a discriminating field: every
// definition is an if/then on the field's constant, as editors explain them best.
func byType(field string, names []string, def func(string) string, base map[string]any) map[string]any {
	props, _ := base["properties"].(map[string]any)
	props[field] = map[string]any{"type": "string", "enum": names}
	var all []any
	for _, n := range names {
		all = append(all, map[string]any{
			"if":   map[string]any{"properties": map[string]any{field: map[string]any{"const": n}}, "required": []string{field}},
			"then": ref(def(n)),
		})
	}
	base["allOf"] = all
	return base
}

func (w *schemaWriter) shapes(c *core.Catalogue) {
	for _, s := range c.Shapes {
		o := objectOf(s.Fields, c.Icons)
		o["description"] = s.Description
		w.defs["shape."+s.Name] = o
	}
}

func (w *schemaWriter) actions(c *core.Catalogue) {
	var names []string
	for _, a := range c.Actions {
		names = append(names, a.Type)
		o := objectOf(a.Fields, c.Icons)
		o["properties"].(map[string]any)["type"] = map[string]any{"const": a.Type}
		o["description"] = a.Label + ": " + a.Description
		w.defs["action."+a.Type] = o
	}
	w.overrides["Action"] = func() map[string]any {
		// The fields are checked per type; the base only says which fields exist at all.
		return byType("type", names, func(n string) string { return "action." + n },
			map[string]any{"type": "object", "required": []string{"type"}, "properties": map[string]any{}})
	}
}

// NodeProps are the properties a rendered node of a component carries: its authored ones, resolved
// (none is required: the server leaves out what is empty), and its rendered ones, which take the
// place of an authored one of the same name when Render sends it in another form (a Banner's image
// is authored as an address and sent as a sized picture).
func NodeProps(c *core.ComponentSpec) []core.PropSpec {
	rendered := map[string]bool{}
	for _, p := range c.Rendered {
		rendered[p.Name] = true
	}
	var out []core.PropSpec
	for _, p := range c.Props {
		if !rendered[p.Name] {
			p.Required = false
			out = append(out, p)
		}
	}
	return append(out, c.Rendered...)
}

// DocumentSchema is document.json.
func DocumentSchema() []byte {
	c := Catalogue()
	w := &schemaWriter{defs: map[string]any{}, overrides: map[string]func() map[string]any{}}
	w.shapes(c)
	w.actions(c)
	var types []string
	for _, comp := range c.Components {
		if comp.Module != "" {
			continue // a module's component is expanded by the server: no app is sent it
		}
		types = append(types, comp.Type)
		w.defs["props."+comp.Type] = objectOf(NodeProps(&comp), c.Icons)
		w.defs["node."+comp.Type] = map[string]any{
			"description": comp.Label + ": " + comp.Description,
			"properties":  map[string]any{"props": ref("props." + comp.Type)},
		}
	}
	w.overrides["Node"] = func() map[string]any {
		base := map[string]any{"type": "object", "required": []string{"type", "id"}, "additionalProperties": false, "properties": map[string]any{
			"id":       map[string]any{"type": "string", "minLength": 1, "maxLength": 128},
			"props":    map[string]any{"type": "object"},
			"children": map[string]any{"type": "array", "items": ref("Node")},
			"action":   w.of(reflect.TypeOf(core.Action{})),
			"focus":    w.of(reflect.TypeOf(core.Focus{})),
			"state":    map[string]any{"type": "string", "enum": []string{"", "deferred", "empty", "error"}},
			"scope":    map[string]any{"type": "string"},
			"tokens":   map[string]any{"type": "object", "additionalProperties": map[string]any{"type": "string"}},
		}}
		return byType("type", types, func(n string) string { return "node." + n }, base)
	}
	roots := []any{}
	for _, v := range []any{core.Document{}, core.SectionItems{}, core.NavDocument{}, core.TopShelf{}} {
		roots = append(roots, w.of(reflect.TypeOf(v)))
	}
	return encode(map[string]any{
		"$schema":     "https://json-schema.org/draft/2020-12/schema",
		"$id":         DocumentURI,
		"title":       "WittyMediaServer SDUI 9: what an app is sent",
		"description": "A rendered page (Document), a section's next page of items (SectionItems), the menu (NavDocument) and tvOS Top Shelf (TopShelf). Strict: an app built for SDUI 9 is sent nothing this schema refuses. Written from sdui/core by sdui/spec.",
		"x-sdui":      Version,
		"anyOf":       roots,
		"$defs":       w.used(roots...),
	})
}

// ModuleSchema is module-ui.json: a module's sdui.json.
func ModuleSchema() []byte {
	c := Catalogue()
	w := &schemaWriter{defs: map[string]any{}, overrides: map[string]func() map[string]any{}, required: map[string][]string{
		"ModuleUI": {"format", "formatVersion", "module"}, "Page": {"id", "kind", "title", "sections"}, "Match": nil,
		"Variant": {"id", "when", "sections"}, "ModuleInsert": {"page", "section"}}}
	w.shapes(c)
	w.actions(c)
	var comps, sources []string
	for _, comp := range c.Components {
		if !comp.Authored {
			continue
		}
		comps = append(comps, comp.Type)
		w.defs["options."+comp.Type] = objectOf(comp.Props, c.Icons)
		w.defs["section."+comp.Type] = map[string]any{
			"description": comp.Label + ": " + comp.Description,
			"properties":  map[string]any{"props": ref("options." + comp.Type)},
		}
	}
	for _, src := range c.Sources {
		sources = append(sources, src.Type)
		o := objectOf(src.Params, c.Icons)
		props := o["properties"].(map[string]any)
		props["type"] = map[string]any{"const": src.Type}
		props["map"] = map[string]any{"type": "object", "additionalProperties": map[string]any{"type": "string", "enum": core.MapFields}}
		o["description"] = src.Label + ": " + src.Description
		w.defs["source."+src.Type] = o
	}
	w.overrides["Source"] = func() map[string]any {
		// A module's own source ("<module>.<name>") is the module's to describe: only its type is checked here.
		return map[string]any{"type": "object", "required": []string{"type"}, "properties": map[string]any{"type": map[string]any{"type": "string"}},
			"allOf": sourceRules(sources)}
	}
	w.overrides["Section"] = func() map[string]any {
		t := reflect.TypeOf(core.Section{})
		props := map[string]any{}
		var required []string
		w.fields(t, props, &required)
		props["props"] = map[string]any{"type": "object"}
		required = []string{"component", "id"}
		// A module's own component ("<module>.<Name>") is checked by the server against the module's file.
		base := map[string]any{"type": "object", "required": required, "additionalProperties": false, "properties": props}
		var all []any
		for _, n := range comps {
			all = append(all, map[string]any{
				"if":   map[string]any{"properties": map[string]any{"component": map[string]any{"const": n}}, "required": []string{"component"}},
				"then": ref("section." + n),
			})
		}
		base["allOf"] = all
		return base
	}
	w.of(reflect.TypeOf(core.Action{}))
	root := w.of(reflect.TypeOf(core.ModuleUI{}))
	return encode(map[string]any{
		"$schema":     "https://json-schema.org/draft/2020-12/schema",
		"$id":         ModuleURI,
		"title":       "WittyMediaServer SDUI 9: a module's sdui.json",
		"description": "What a module adds to every app: pages, inserts, presets, components, sources, views, commands, menu entries, settings and its theme scope. Strict: a section's props are its component's authored properties and a source's parameters its type's. Written from sdui/core by sdui/spec.",
		"x-sdui":      Version,
		"$ref":        root["$ref"],
		"$defs":       w.used(root),
	})
}

func sourceRules(sources []string) []any {
	var all []any
	for _, n := range sources {
		all = append(all, map[string]any{
			"if":   map[string]any{"properties": map[string]any{"type": map[string]any{"const": n}}, "required": []string{"type"}},
			"then": ref("source." + n),
		})
	}
	return all
}
