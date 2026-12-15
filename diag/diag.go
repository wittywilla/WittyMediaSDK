// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Package diag is the one shape every tool of the module SDK reports a problem in: the witty CLI,
// Studio, the SDUI tools, the dev host and conformance. A diagnostic has a stable code with a page
// of its own (docs/errors/<CODE>.md), says where the problem is (a file and an RFC 6901 JSON
// Pointer, with a line and column when known) and, when there is one, how to fix it.
//
// Codes carry the tool that owns them: WM for the module SDK, SD for the SDUI SDK. The numbers are
// stable: a code is never reused for a different problem, and a retired code stays reserved.
//
//	WM1xxx  manifest and package shape        SD1xxx  SDUI schema
//	WM2xxx  permissions and consent           SD2xxx  SDUI lint and accessibility
//	WM3xxx  Host and Module API contract      SD3xxx  focus and TV
//	WM4xxx  build, pack, sign, publish        SD4xxx  SDUI data and actions
//	WM5xxx  dev host and runtime              SD5xxx  SDUI conformance
//	WM6xxx  conformance
//	WM9xxx  the CLI itself (usage, environment)
package diag

import (
	"encoding/json"
	"fmt"
	"io"
	"regexp"
	"slices"
	"strings"
)

// Severity says how much a diagnostic matters. Only errors fail a check; warnings fail one only
// with --strict.
type Severity string

const (
	Error   Severity = "error"
	Warning Severity = "warning"
	Info    Severity = "info"
)

// Diagnostic is one problem found by a tool.
type Diagnostic struct {
	Code     string   `json:"code"`              // WM1001, SD2004
	Severity Severity `json:"severity"`          // error, warning, info
	File     string   `json:"file,omitempty"`    // relative to the module's root, with forward slashes
	Pointer  string   `json:"pointer,omitempty"` // RFC 6901 JSON Pointer into File, "" for the whole file
	Line     int      `json:"line,omitempty"`    // 1-based, 0 when unknown
	Col      int      `json:"col,omitempty"`     // 1-based, 0 when unknown
	Message  string   `json:"message"`           // one sentence: what is wrong
	Fix      string   `json:"fix,omitempty"`     // one sentence: what to do about it
	Docs     string   `json:"docs,omitempty"`    // the code's page; filled in by Report when empty
}

var codeRe = regexp.MustCompile(`^(WM|SD)[0-9]{4}$`)

// ValidCode reports whether code has the shape every diagnostic code has.
func ValidCode(code string) bool { return codeRe.MatchString(code) }

// DocsBase is where every code's page is published.
const DocsBase = "https://wittymediaserver.com/sdk/errors/"

// String is the diagnostic as a compiler prints it: file:line:col: severity CODE: message (fix).
func (d Diagnostic) String() string {
	var b strings.Builder
	if d.File != "" {
		b.WriteString(d.File)
		if d.Line > 0 {
			fmt.Fprintf(&b, ":%d", d.Line)
			if d.Col > 0 {
				fmt.Fprintf(&b, ":%d", d.Col)
			}
		}
		if d.Pointer != "" {
			fmt.Fprintf(&b, " (%s)", d.Pointer)
		}
		b.WriteString(": ")
	}
	fmt.Fprintf(&b, "%s %s: %s", d.Severity, d.Code, d.Message)
	if d.Fix != "" {
		fmt.Fprintf(&b, "\n    fix: %s", d.Fix)
	}
	return b.String()
}

// List is a set of diagnostics from one run.
type List []Diagnostic

// Add appends a diagnostic, checking its code: a tool that reports a malformed code is a bug in
// the tool, so it panics rather than ship a code nobody can look up.
func (l *List) Add(d Diagnostic) {
	if !ValidCode(d.Code) {
		panic("diag: malformed code " + d.Code)
	}
	if d.Severity == "" {
		d.Severity = Error
	}
	*l = append(*l, d)
}

// Errorf adds an error.
func (l *List) Errorf(code, file, pointer, fix, format string, args ...any) {
	l.Add(Diagnostic{Code: code, Severity: Error, File: file, Pointer: pointer, Fix: fix, Message: fmt.Sprintf(format, args...)})
}

// Warnf adds a warning.
func (l *List) Warnf(code, file, pointer, fix, format string, args ...any) {
	l.Add(Diagnostic{Code: code, Severity: Warning, File: file, Pointer: pointer, Fix: fix, Message: fmt.Sprintf(format, args...)})
}

// Count says how many diagnostics have each severity.
func (l List) Count(s Severity) int {
	n := 0
	for _, d := range l {
		if d.Severity == s {
			n++
		}
	}
	return n
}

// Failed reports whether the run failed: any error, or with strict any warning.
func (l List) Failed(strict bool) bool {
	return l.Count(Error) > 0 || (strict && l.Count(Warning) > 0)
}

// Sort puts the list in a stable order: file, line, column, pointer, code.
func (l List) Sort() {
	slices.SortStableFunc(l, func(a, b Diagnostic) int {
		if c := strings.Compare(a.File, b.File); c != 0 {
			return c
		}
		if a.Line != b.Line {
			return a.Line - b.Line
		}
		if a.Col != b.Col {
			return a.Col - b.Col
		}
		if c := strings.Compare(a.Pointer, b.Pointer); c != 0 {
			return c
		}
		return strings.Compare(a.Code, b.Code)
	})
}

// Report is what --json prints for a run that checks something: stable, versioned, for CI.
type Report struct {
	Schema      string `json:"$schema"`
	Tool        string `json:"tool"`
	OK          bool   `json:"ok"`
	Errors      int    `json:"errors"`
	Warnings    int    `json:"warnings"`
	Diagnostics List   `json:"diagnostics"`
}

// ReportSchema is the $id of Report's JSON Schema.
const ReportSchema = "https://schemas.wittymediaserver.com/sdk/1/diagnostics.json"

// NewReport makes the report of one run, sorted, with every code's docs filled in.
func NewReport(tool string, l List, strict bool) Report {
	out := slices.Clone(l)
	if out == nil {
		out = List{}
	}
	for i := range out {
		if out[i].Docs == "" {
			out[i].Docs = DocsBase + out[i].Code
		}
	}
	out.Sort()
	return Report{Schema: ReportSchema, Tool: tool, OK: !out.Failed(strict), Errors: out.Count(Error), Warnings: out.Count(Warning), Diagnostics: out}
}

// WriteJSON writes the report as indented JSON.
func (r Report) WriteJSON(w io.Writer) error {
	enc := json.NewEncoder(w)
	enc.SetIndent("", "  ")
	return enc.Encode(r)
}

// WriteText writes the report for a person.
func (r Report) WriteText(w io.Writer) {
	for _, d := range r.Diagnostics {
		fmt.Fprintln(w, d.String())
	}
	switch {
	case r.Errors == 0 && r.Warnings == 0:
		fmt.Fprintf(w, "%s: no problems\n", r.Tool)
	default:
		fmt.Fprintf(w, "%s: %d error(s), %d warning(s)\n", r.Tool, r.Errors, r.Warnings)
	}
}

// Pointer builds an RFC 6901 JSON Pointer from path segments, escaping ~ and /.
func Pointer(segments ...any) string {
	var b strings.Builder
	for _, s := range segments {
		b.WriteByte('/')
		str := fmt.Sprint(s)
		str = strings.ReplaceAll(str, "~", "~0")
		str = strings.ReplaceAll(str, "/", "~1")
		b.WriteString(str)
	}
	return b.String()
}
