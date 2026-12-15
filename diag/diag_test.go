// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package diag

import (
	"bytes"
	"encoding/json"
	"strings"
	"testing"
)

func TestPointerEscapes(t *testing.T) {
	if got := Pointer("permissions", 0, "a/b~c"); got != "/permissions/0/a~1b~0c" {
		t.Fatalf("got %q", got)
	}
	if Pointer() != "" {
		t.Fatal("no segments is the whole document")
	}
}

func TestAddRefusesMalformedCode(t *testing.T) {
	defer func() {
		if recover() == nil {
			t.Fatal("a malformed code must panic")
		}
	}()
	var l List
	l.Add(Diagnostic{Code: "E1", Message: "x"})
}

func TestReportOrderAndJSON(t *testing.T) {
	var l List
	l.Warnf("WM1002", "witty.json", "/b", "", "second")
	l.Errorf("WM1001", "witty.json", "/a", "do this", "first")
	l.Add(Diagnostic{Code: "SD1001", File: "a.json", Line: 3, Message: "sdui"})
	r := NewReport("check", l, false)
	if r.OK || r.Errors != 2 || r.Warnings != 1 {
		t.Fatalf("counts: %+v", r)
	}
	if r.Diagnostics[0].File != "a.json" || r.Diagnostics[1].Code != "WM1001" {
		t.Fatalf("order: %+v", r.Diagnostics)
	}
	if r.Diagnostics[1].Docs != DocsBase+"WM1001" {
		t.Fatal("docs filled in")
	}
	var buf bytes.Buffer
	if err := r.WriteJSON(&buf); err != nil {
		t.Fatal(err)
	}
	var back Report
	if err := json.Unmarshal(buf.Bytes(), &back); err != nil || back.Schema != ReportSchema {
		t.Fatalf("round trip: %v %+v", err, back)
	}
	// The caller's list is untouched.
	if l[0].Docs != "" {
		t.Fatal("NewReport changed its input")
	}
}

func TestStrictFailsOnWarnings(t *testing.T) {
	var l List
	l.Warnf("WM1002", "", "", "", "w")
	if l.Failed(false) || !l.Failed(true) {
		t.Fatal("strict")
	}
	if !NewReport("x", nil, false).OK || NewReport("x", nil, false).Diagnostics == nil {
		t.Fatal("empty report is ok with an empty, non-null list")
	}
}

func TestText(t *testing.T) {
	d := Diagnostic{Code: "WM1001", Severity: Error, File: "witty.json", Line: 2, Col: 5, Pointer: "/id", Message: "bad id", Fix: "use lower case"}
	s := d.String()
	for _, want := range []string{"witty.json:2:5 (/id): error WM1001: bad id", "fix: use lower case"} {
		if !strings.Contains(s, want) {
			t.Fatalf("%q lacks %q", s, want)
		}
	}
}

func TestRegistry(t *testing.T) {
	Register(Code{Code: "WM9998", Title: "test", Explain: "a test code"})
	if c, ok := Lookup("wm9998"); !ok || c.Title != "test" {
		t.Fatal("lookup is case-insensitive")
	}
	defer func() {
		if recover() == nil {
			t.Fatal("duplicate must panic")
		}
	}()
	Register(Code{Code: "WM9998", Title: "again", Explain: "x"})
}
