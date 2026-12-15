// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package gen

import (
	"fmt"
	"go/format"
	"strings"
)

var goInitials = map[string]string{"id": "ID", "url": "URL", "op": "Op", "to": "To"}

func goName(s string) string {
	if v, ok := goInitials[s]; ok {
		return v
	}
	return upper(s)
}

func goType(t Type, required bool) string {
	ptr := "*"
	if required {
		ptr = ""
	}
	switch t.Kind {
	case String, Enum:
		return "string"
	case Int:
		return ptr + "int"
	case Int64:
		return ptr + "int64"
	case Number:
		return ptr + "float64"
	case Bool:
		return ptr + "bool"
	case Ref:
		if t.Ref == "Action" {
			return "*sdui.Action"
		}
		return "map[string]any"
	case List:
		return "[]" + goType(*t.Elem, true)
	case Map:
		return "map[string]" + goType(*t.Elem, true)
	}
	return "any"
}

func goFields(b *strings.Builder, fs []Field) {
	for _, f := range fs {
		doc := oneLine(f.Doc)
		if f.Type.Kind == Enum {
			doc = strings.TrimSpace(doc + ": " + strings.Join(f.Type.Values, ", "))
		}
		if f.Required {
			doc += " (required)"
		}
		if doc != "" {
			fmt.Fprintf(b, "\t// %s\n", doc)
		}
		opt := ",omitempty"
		if f.Required {
			opt = ""
		}
		fmt.Fprintf(b, "\t%s %s `json:\"%s%s\"`\n", goName(f.Name), goType(f.Type, f.Required), f.Name, opt)
	}
}

// Go is the source of package ui: a struct for each component a module can place and each source
// that can fill one. A misspelt property doesn't compile.
func Go(m *Model, version int) ([]byte, error) {
	var b strings.Builder
	fmt.Fprintf(&b, `// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// %s

package ui

import sdui "github.com/wittywilla/wittymodule/sdui/core"

// Version is the version of SDUI these builders write.
const Version = %d

`, fmt.Sprintf(notice, version), version)
	for _, u := range m.Unions {
		for _, c := range u.Cases {
			switch u.Name {
			case "Section":
				fs := []Field{}
				for _, d := range m.Defs {
					if d.Name == c.Tag+"Options" {
						fs = d.Fields
					}
				}
				fmt.Fprintf(&b, "// %s is the %s component. %s.\ntype %s struct {\n", c.Tag, c.Tag, oneLine(c.Doc), c.Tag)
				goFields(&b, fs)
				fmt.Fprintf(&b, "}\n\n// Section places it on a page.\nfunc (x %s) Section(id string, with ...With) sdui.Section { return section(id, %q, x, with) }\n\n", c.Tag, c.Tag)
			case "Source":
				n := upper(c.Tag) + "Source"
				fmt.Fprintf(&b, "// %s is the %s data source. %s.\ntype %s struct {\n", n, c.Tag, oneLine(c.Doc), n)
				goFields(&b, c.Fields)
				fmt.Fprintf(&b, "}\n\n// Source is the source as a section holds it.\nfunc (x %s) Source() sdui.Source { return source(%q, x) }\n\n", n, c.Tag)
			}
		}
	}
	return format.Source([]byte(b.String()))
}
