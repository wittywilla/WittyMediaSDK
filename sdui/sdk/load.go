// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Package sdk is the SDUI SDK as a library: what `witty sdui` runs, what Studio and the SDUI
// editor show, and what a module's own tests can call.
//
//	problems := sdk.Validate(os.DirFS("."), "sdui.json")                 // would a server take it?
//	problems = sdk.Lint(os.DirFS("."), "sdui.json", sdk.LintOptions{})   // is it good everywhere?
//
// Both draw nothing themselves: pages are rendered by sdui/core, the library the server runs, so
// what they say about a page is what happens to it.
package sdk

import (
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"strings"

	"github.com/wittywilla/wittymodule/diag"
	"github.com/wittywilla/wittymodule/jsonschema"
	core "github.com/wittywilla/wittymodule/sdui/core"
	"github.com/wittywilla/wittymodule/sdui/spec"
)

// Kind is what an SDUI file holds.
type Kind string

// Kinds of file.
const (
	KindModule   Kind = "module"   // a module's sdui.json
	KindPage     Kind = "page"     // one authored page
	KindDocument Kind = "document" // a rendered document
)

// File is an SDUI file that was read.
type File struct {
	Path string
	Data []byte
	Kind Kind
	// One of these is set, by Kind, when the file could be decoded.
	Module   *core.ModuleUI
	Page     *core.Page
	Document *core.Document
}

// KindOf says what a file holds, "" when it is none of SDUI's kinds.
func KindOf(data []byte) Kind {
	var top map[string]json.RawMessage
	if json.Unmarshal(data, &top) != nil {
		return ""
	}
	has := func(k string) bool { _, ok := top[k]; return ok }
	switch {
	case has("format"):
		return KindModule
	case has("root"):
		return KindDocument
	case has("sections"):
		return KindPage
	}
	return ""
}

var schemaOf = map[Kind]string{
	KindModule:   spec.ModuleURI,
	KindPage:     spec.ModuleURI + "#/$defs/Page",
	KindDocument: spec.DocumentURI + "#/$defs/Document",
}

// Open reads a file and checks it: against the published schema, then the catalogue's rules. The
// file is nil when it could not be read or isn't SDUI.
func Open(fsys fs.FS, path string) (*File, diag.List) {
	data, err := fs.ReadFile(fsys, path)
	if err != nil {
		var l diag.List
		why := "it can't be read"
		if errors.Is(err, fs.ErrNotExist) {
			why = "there is no such file"
		}
		l.Errorf(CodeRead, path, "", "Check the path.", "%s: %s", path, why)
		return nil, l
	}
	return Check(path, data)
}

// Check is Open for a file that is already read.
func Check(path string, data []byte) (*File, diag.List) {
	var l diag.List
	f := &File{Path: path, Data: data, Kind: KindOf(data)}
	if f.Kind == "" {
		var any any
		if err := json.Unmarshal(data, &any); err != nil {
			d := diag.Diagnostic{Code: CodeJSON, Severity: diag.Error, File: path, Message: "This isn't JSON: " + err.Error() + ".", Fix: "Look just before this place for a missing comma, quote or bracket."}
			var se *json.SyntaxError
			if errors.As(err, &se) {
				d.Line, d.Col = lineCol(data, int(se.Offset))
			}
			l.Add(d)
			return nil, l
		}
		l.Errorf(CodeKind, path, "", "Start it with \"format\": \"wittymodule-sdui\", or write a page with an id, a kind, a title and sections.", "This isn't a module's SDUI file, a page or a rendered document.")
		return nil, l
	}

	var issues []core.Issue
	switch f.Kind {
	case KindModule:
		ui, err := core.ParseModuleUI(data)
		if err == nil {
			f.Module = ui
			issues = core.ValidateModuleUI(ui, "", core.ModuleChecks{Color: validColour, ColorToken: colourToken})
		}
	case KindPage:
		p := &core.Page{}
		if json.Unmarshal(data, p) == nil {
			f.Page = p
			issues = core.ValidatePage(p)
		}
	case KindDocument:
		d := &core.Document{}
		if json.Unmarshal(data, d) == nil {
			f.Document = d
		}
	}
	covered := map[string]bool{}
	for _, is := range issues {
		code, sev := CodeCatalogue, diag.Error
		if is.Severity != "error" {
			code, sev = CodeAdvice, diag.Warning
		}
		covered[is.Path] = true
		l.Add(diag.Diagnostic{Code: code, Severity: sev, File: path, Pointer: is.Path, Message: sentence(is.Message), Fix: is.Fix})
	}

	s, err := spec.Compile(schemaOf[f.Kind])
	if err != nil {
		panic("sdui: the published schemas don't compile: " + err.Error()) // TestSchemasCompile
	}
	found, err := s.ValidateBytes(data)
	if err != nil {
		l.Errorf(CodeJSON, path, "", "Check the file is one JSON object.", "%s", sentence(err.Error()))
		return f, l
	}
	for _, e := range found {
		// The catalogue's own words, with their fix, are better than the schema's for the same place.
		if covered[e.InstancePointer] || coveredBelow(covered, e) {
			continue
		}
		l.Add(schemaProblem(path, e))
	}
	locate(data, l)
	l.Sort()
	return f, l
}

func coveredBelow(covered map[string]bool, e jsonschema.Error) bool {
	if e.Keyword != "required" {
		return false
	}
	for p := range covered {
		if strings.HasPrefix(p, e.InstancePointer+"/") && strings.Count(p, "/") == strings.Count(e.InstancePointer, "/")+1 {
			return true
		}
	}
	return false
}

func schemaProblem(path string, e jsonschema.Error) diag.Diagnostic {
	d := diag.Diagnostic{Severity: diag.Error, File: path, Pointer: e.InstancePointer, Line: e.Line, Col: e.Col, Message: sentence(e.Message)}
	switch e.Keyword {
	case "additionalProperties", "unevaluatedProperties":
		d.Code, d.Fix = CodeUnknown, "Correct its spelling, or take it out."
	case "type":
		d.Code, d.Fix = CodeType, "Write it as the type named."
	case "enum", "const", "minimum", "maximum", "maxLength", "minLength", "pattern", "uniqueItems", "anyOf":
		d.Code, d.Fix = CodeValue, "Use a value the catalogue lists for it."
	case "required":
		d.Code, d.Fix = CodeMissing, "Add it."
	default:
		d.Code = CodeShape
	}
	return d
}

// locate fills in the line and column of each problem that has a pointer.
func locate(data []byte, l diag.List) {
	for i := range l {
		if l[i].Line > 0 {
			continue
		}
		// What is missing has no place of its own: its parent's is the nearest.
		for p := l[i].Pointer; ; p = p[:strings.LastIndexByte(p, '/')] {
			if line, col, ok := jsonschema.Position(data, p); ok {
				l[i].Line, l[i].Col = line, col
				break
			}
			if !strings.Contains(p, "/") {
				break
			}
		}
	}
}

func lineCol(data []byte, off int) (int, int) {
	off = min(max(off, 0), len(data))
	before := string(data[:off])
	return 1 + strings.Count(before, "\n"), max(1, len([]rune(before[strings.LastIndexByte(before, '\n')+1:])))
}

// sentence makes a library's message one: a capital, and a full stop.
func sentence(s string) string {
	s = strings.TrimSpace(s)
	if s == "" {
		return s
	}
	if r := []rune(s); r[0] >= 'a' && r[0] <= 'z' {
		s = strings.ToUpper(string(r[0])) + string(r[1:])
	}
	if !strings.HasSuffix(s, ".") && !strings.HasSuffix(s, "?") {
		s += "."
	}
	return s
}

// Validate says whether a server would take the file: its problems, worst first in each place.
func Validate(fsys fs.FS, path string) []diag.Diagnostic {
	_, l := Open(fsys, path)
	return l
}

// Catalogue is everything there is to build with.
func Catalogue() *core.Catalogue { return spec.Catalogue() }

// PageOf is a page of the file by its ID; with "" the first. inserts are previewed on the built-in
// page they go into, so a module that only adds a row to Home has Home.
func (f *File) PageOf(id string) (core.Page, error) {
	pages := f.Pages()
	for _, p := range pages {
		if p.ID == id || id == "" {
			return p, nil
		}
	}
	if len(pages) == 0 {
		return core.Page{}, errors.New("the file has no pages to draw")
	}
	return core.Page{}, fmt.Errorf("there is no page %q", id)
}

// Pages are the pages the file adds or changes, its own first.
func (f *File) Pages() []core.Page {
	switch {
	case f.Page != nil:
		return []core.Page{*f.Page}
	case f.Module != nil:
		out := append([]core.Page{}, f.Module.Pages...)
		set := core.NewModuleSet([]core.ModuleUI{*f.Module})
		seen := map[string]bool{}
		for _, in := range f.Module.Inserts {
			if seen[in.Page] {
				continue
			}
			seen[in.Page] = true
			for _, p := range core.StockPages() {
				if p.ID == in.Page {
					out = append(out, set.WithInserts(p))
				}
			}
		}
		return out
	}
	return nil
}
