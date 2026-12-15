// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package ui

import (
	"testing"

	sdui "github.com/wittywilla/wittymodule/sdui/core"
)

func TestBuiltPageIsValid(t *testing.T) {
	page := sdui.Page{ID: "night", Kind: "custom", Title: "Night", Sections: []sdui.Section{
		Text{Text: "{greeting}, {user}", Role: "pageTitle"}.Section("hello"),
		Shelf{Title: "New"}.Section("new", From(RecentlyAddedSource{Library: 3}), When(sdui.Condition{FormFactor: []string{"tv"}})),
		Stack{}.Section("box", Containing(Divider{}.Section("line"))),
	}}
	for _, is := range sdui.ValidatePage(&page) {
		t.Errorf("%s %s", is.Severity, is)
	}
	if got := page.Sections[1].Source.Type(); got != "recentlyAdded" {
		t.Errorf("source %q", got)
	}
}
