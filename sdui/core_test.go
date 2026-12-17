// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package sdui

import (
	"strings"
	"testing"
)

// The kit refuses what the server refuses: here a settings row's label longer than the
// server allows, which a lighter check once let through.
func TestCheckIsTheServersValidator(t *testing.T) {
	m := boardGames()
	m.Settings[0].Groups[0].Rows = append(m.Settings[0].Groups[0].Rows, SettingRow{Kind: "info", Label: strings.Repeat("x", 104)})
	found := false
	for _, is := range Check(m, "wittyboardgames") {
		found = found || (is.Severity == "error" && strings.HasPrefix(is.Path, "/settings/0/groups/0/rows/3/label"))
	}
	if !found {
		t.Fatalf("a 104-character label passed: %v", Check(m, "wittyboardgames"))
	}
}
