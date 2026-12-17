// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Package ui builds SDUI pages in Go with a type for every component and data source:
//
//	page := sdui.Page{ID: "mymodule.home", Kind: "custom", Title: "My module", Sections: []sdui.Section{
//		ui.Text{Text: "{greeting}, {user}"}.Section("hello"),
//		ui.Shelf{Title: "New"}.Section("new", ui.From(ui.RecentlyAddedSource{})),
//	}}
//
// The types (ui_gen.go) are generated from the published JSON Schema, so they are always the
// catalogue's. What a compiler can't see (names that must exist, lengths) is checked by
// `witty sdui check`.
package ui

import (
	"encoding/json"

	sdui "github.com/wittywilla/wittymodule/sdui/core"
)

// With sets something besides a section's own properties.
type With func(*sdui.Section)

// Sourcer is one of the data source types.
type Sourcer interface{ Source() sdui.Source }

// From fills a section from a data source.
func From(s Sourcer) With { return func(sec *sdui.Section) { sec.Source = s.Source() } }

// When shows a section only while a condition holds.
func When(c sdui.Condition) With { return func(sec *sdui.Section) { sec.When = &c } }

// Containing puts sections inside a container component.
func Containing(children ...sdui.Section) With {
	return func(sec *sdui.Section) { sec.Children = append(sec.Children, children...) }
}

// Ptr is a pointer to a value, for an optional number or switch whose zero value means something.
func Ptr[T any](v T) *T { return &v }

func values(v any) map[string]any {
	b, err := json.Marshal(v)
	if err != nil {
		panic("sdui/ui: " + err.Error()) // only a value JSON can't hold, put there by the caller
	}
	var m map[string]any
	_ = json.Unmarshal(b, &m)
	return m
}

func section(id, component string, props any, with []With) sdui.Section {
	s := sdui.Section{ID: id, Component: component, Props: values(props)}
	if len(s.Props) == 0 {
		s.Props = nil
	}
	for _, w := range with {
		w(&s)
	}
	return s
}

func source(typ string, v any) sdui.Source {
	m := values(v)
	if m == nil {
		m = map[string]any{}
	}
	m["type"] = typ
	return m
}
