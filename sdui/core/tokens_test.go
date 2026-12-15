// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package sdui

import (
	"reflect"
	"testing"

)

func TestEveryComponentHasTokens(t *testing.T) {
	c := Catalog()
	if c.Theme == nil || len(c.Theme.ColorRoles) == 0 || len(c.Theme.TypeRoles) == 0 || len(c.Theme.ShapeTokens) == 0 {
		t.Fatal("the catalogue has no theme vocabulary")
	}
	roles, colours, shapes := map[string]bool{}, map[string]bool{}, map[string]bool{}
	for _, r := range colorRoles {
		roles[r.Value] = true
	}
	for _, n := range ColorTokenNames {
		colours[n] = true
	}
	for _, s := range shapeTokens {
		shapes[s.Value] = true
	}
	check := func(what string, tr *TokenRoles) {
		if tr == nil || tr.Colors == nil {
			t.Errorf("%s has no tokens", what)
			return
		}
		for role, tok := range tr.Colors {
			if !roles[role] || !colours[tok] {
				t.Errorf("%s colour %s → %s: unknown role or token", what, role, tok)
			}
		}
		for part, role := range tr.Type {
			if _, ok := typeRoles[role]; !ok {
				t.Errorf("%s text %s → %s: not a text role", what, part, role)
			}
		}
		for part, tok := range tr.Shape {
			if !shapes[tok] {
				t.Errorf("%s shape %s → %s: not a shape token", what, part, tok)
			}
		}
	}
	for _, comp := range c.Components {
		check(comp.Type, comp.Tokens)
	}
	for _, s := range c.CardStyles {
		check("card style "+s.Style, s.Tokens)
	}
	if len(componentTokens) != len(c.Components) {
		t.Errorf("the table has %d components, the catalogue %d", len(componentTokens), len(c.Components))
	}
	// Anything with text has its text colour, and anything that takes focus a ring.
	for _, comp := range c.Components {
		if len(comp.Tokens.Type) > 0 && comp.Tokens.Colors["text"] == "" {
			t.Errorf("%s has text but no text colour", comp.Type)
		}
		if comp.Focus != "none" && comp.Tokens.Colors["focus"] == "" {
			t.Errorf("%s takes focus but has no focus colour", comp.Type)
		}
	}
	if s, _ := CardStyle("circle"); s.Tokens.Shape["corner"] != "pill" {
		t.Errorf("a circle card: %+v", s.Tokens.Shape)
	}
}

// A module's component is drawn as the one it expands into.
func TestModuleComponentTakesItsBasesTokens(t *testing.T) {
	spec := moduleComponentSpec(&ModuleComponent{Type: "wittyplay.ConsoleShelf", Label: "Consoles", Section: Section{ID: "x", Component: "Shelf"}})
	base, _ := Component("Shelf")
	if spec.Tokens == nil || !reflect.DeepEqual(spec.Tokens, base.Tokens) {
		t.Errorf("module component tokens: %+v", spec.Tokens)
	}
}
