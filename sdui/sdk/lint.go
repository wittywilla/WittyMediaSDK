// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package sdk

import (
	"encoding/json"
	"fmt"
	"io/fs"
	"slices"
	"strings"
	"unicode/utf8"

	"github.com/wittywilla/wittymodule/diag"
	conformance "github.com/wittywilla/wittymodule/sdui/conform"
	core "github.com/wittywilla/wittymodule/sdui/core"
)

// LintOptions choose what Lint looks at. The zero value is everything.
type LintOptions struct {
	// Frames limits the devices drawn, by ID.
	Frames []string
}

// Lint says whether a file that a server would take is also good: it draws every page on every
// device with sample data and checks what comes out for accessibility, focus, televisions, blank
// states and size. It includes what Validate finds.
func Lint(fsys fs.FS, path string, o LintOptions) []diag.Diagnostic {
	f, l := Open(fsys, path)
	if f == nil || l.Failed(false) {
		return l // what it would draw isn't what was written
	}
	mock, err := ReadMock(fsys, path)
	if err != nil {
		l.Errorf(CodeJSON, MockFile, "", "Write it as a conformance case's data: {\"sources\": [{\"match\": {\"type\": ...}, \"items\": [...]}]}.", "%s", sentence(err.Error()))
		return l
	}
	l = append(l, f.Lint(mock, o)...)
	l.Sort()
	return l
}

// linter collects each problem once, however many devices show it.
type linter struct {
	f     *File
	where map[string]string // section ID on this page → pointer
	list  diag.List
	index map[string]int
	seen  map[string][]string // problem → devices it was found on
}

func (n *linter) add(sev diag.Severity, code, pointer, frame, fix, format string, args ...any) {
	msg := fmt.Sprintf(format, args...)
	key := code + pointer + msg
	if _, ok := n.index[key]; !ok {
		n.index[key] = len(n.list)
		n.list.Add(diag.Diagnostic{Code: code, Severity: sev, File: n.f.Path, Pointer: pointer, Message: msg, Fix: fix})
	}
	if frame != "" && !slices.Contains(n.seen[key], frame) {
		n.seen[key] = append(n.seen[key], frame)
	}
}

// Lint checks an opened file that has no errors.
func (f *File) Lint(mock *conformance.Data, o LintOptions) diag.List {
	n := &linter{f: f, index: map[string]int{}, seen: map[string][]string{}}
	var frames []Frame
	for _, fr := range Frames() {
		if len(o.Frames) == 0 || slices.Contains(o.Frames, fr.ID) {
			frames = append(frames, fr)
		}
	}
	if f.Document != nil {
		n.where = map[string]string{}
		pointers(f.Document.Root, "/root", n.where)
		n.document(f.Document, f.Document.Layout != nil && f.Document.Layout.FocusEngine, "")
	}
	if f.Module != nil {
		n.theme(f.Module.Theme)
	}
	for _, p := range f.Pages() {
		base, own := f.pagePointer(p.ID)
		n.where = map[string]string{}
		sections := p.Sections
		if own {
			n.sections(p.Sections, base+"/sections", n.where)
			for i, v := range p.Variants {
				n.sections(v.Sections, fmt.Sprintf("%s/variants/%d/sections", base, i), n.where)
				sections = append(slices.Clone(sections), v.Sections...)
			}
		} else {
			sections = nil
			for i, in := range f.Module.Inserts {
				if in.Page == p.ID {
					at := fmt.Sprintf("/inserts/%d/section", i)
					n.section(in.Section, at, n.where)
					sections = append(sections, in.Section)
				}
			}
		}
		shown := map[string]bool{}
		for _, fr := range frames {
			for _, who := range []Options{{Profile: "adult"}, {Profile: "kids"}, {Profile: "adult", Admin: true}} {
				who.Frame, who.Mock = fr.ID, mock
				doc, err := f.Draw(p.ID, who)
				if err != nil {
					n.add(diag.Error, CodeRender, base, fr.ID, "", "The page %q can't be drawn: %v.", p.ID, err)
					continue
				}
				drawn(doc.Root, shown)
				if who.Profile == "adult" && !who.Admin {
					n.document(&doc, fr.Form == core.FormTV, fr.ID)
					if own {
						n.size(&doc, base, fr.ID)
					}
				}
			}
			if !own {
				continue // Home is never blank, and not this file's
			}
			if doc, err := f.Draw(p.ID, Options{Frame: fr.ID, State: StateEmpty}); err == nil && !says(doc.Root) {
				n.add(diag.Warning, CodeBlank, base, fr.ID, "Give a section emptyText, or add a Notice or Text that explains how to start.", "The page %q shows nothing while its data sources are empty.", p.ID)
			}
		}
		if len(frames) == len(Frames()) {
			for _, s := range sections {
				if !shown[s.ID] && s.When == nil {
					n.add(diag.Warning, CodeNeverShown, n.at(s.ID), "", "Check its source, and where its component is available.", "The section %q was on no device when the page was drawn with sample data.", s.ID)
				}
			}
		}
	}
	for key, i := range n.index {
		if on := n.seen[key]; len(on) > 0 && len(on) < len(frames) {
			n.list[i].Message = strings.TrimSuffix(n.list[i].Message, ".") + " (" + strings.Join(on, ", ") + ")."
		}
	}
	locate(f.Data, n.list)
	n.list.Sort()
	return n.list
}

// pagePointer is where a page is in the file; own is false for a built-in page the file adds to.
func (f *File) pagePointer(id string) (string, bool) {
	if f.Page != nil {
		return "", true
	}
	for i, p := range f.Module.Pages {
		if p.ID == id {
			return fmt.Sprintf("/pages/%d", i), true
		}
	}
	return "", false
}

func (n *linter) sections(list []core.Section, at string, into map[string]string) {
	for i, s := range list {
		n.section(s, fmt.Sprintf("%s/%d", at, i), into)
	}
}

func (n *linter) section(s core.Section, at string, into map[string]string) {
	into[s.ID] = at
	n.authored(s, at)
	n.sections(s.Children, at+"/children", into)
}

func pointers(nd core.Node, at string, into map[string]string) {
	into[nd.ID] = at
	for i, c := range nd.Children {
		pointers(c, fmt.Sprintf("%s/children/%d", at, i), into)
	}
}

// at is the pointer of the section a rendered node came from: a node's ID is its section's, or
// begins with it (a card is "section:item", a repeated copy "section-key").
func (n *linter) at(id string) string { p, _ := n.find(id); return p }

func (n *linter) find(id string) (string, bool) {
	if p, ok := n.where[id]; ok {
		return p, true
	}
	best := ""
	for s := range n.where {
		if len(s) > len(best) && (strings.HasPrefix(id, s+":") || strings.HasPrefix(id, s+"-")) {
			best = s
		}
	}
	p, ok := n.where[best]
	return p, ok
}

// authored checks what can be seen in the file itself.
func (n *linter) authored(s core.Section, at string) {
	if s.Component == "Image" {
		if _, has := s.Props["alt"]; !has {
			n.add(diag.Warning, CodeNoAlt, at+"/props", "", "Set alt to what it shows, or to \"\" if it is only decoration.", "The picture %q doesn't say what it shows.", s.ID)
		}
	}
	if s.Component == "NativeView" && len(s.Children) == 0 {
		n.add(diag.Warning, CodeTVFallback, at, "", "Put sections inside it for the apps that don't have the view.", "The view in %q has nothing in its place for apps that can't draw it.", s.ID)
	}
}

// own reports whether a node is the file's: on Home, only what the file put there.
func (n *linter) own(id string) (string, bool) { return n.find(id) }

func (n *linter) document(doc *core.Document, tv bool, frame string) {
	norm := conformance.Normalise(*doc)
	labels := map[string]map[string]string{} // section → label → action
	for _, e := range norm.Visible {
		at, ok := n.own(e.ID)
		if !ok {
			continue
		}
		switch e.Role {
		case "button", "tab", "searchbox", "link":
			if strings.TrimSpace(e.Label) == "" {
				n.add(diag.Error, CodeNoLabel, at, frame, "Give it a title or label.", "%s %q can be selected but has nothing to read out.", e.Type, e.ID)
			}
			if e.Type == "Button" && e.Action != "" {
				if labels[at] == nil {
					labels[at] = map[string]string{}
				}
				if was, dup := labels[at][e.Label]; dup && was != e.Action {
					n.add(diag.Warning, CodeSameLabel, at, frame, "Name each for what it does.", "Two buttons are both called %q and do different things.", e.Label)
				}
				labels[at][e.Label] = e.Action
			}
		case "list", "grid":
			if strings.TrimSpace(e.Label) == "" && e.State != "empty" {
				n.add(diag.Warning, CodeListLabel, at, frame, "Give the section a title.", "The %s %q has no title to announce.", strings.ToLower(e.Type), e.ID)
			}
		}
	}
	n.walk(doc.Root, doc.Layout, tv, frame)
	if tv {
		n.focus(doc, frame)
	}
}

func (n *linter) walk(nd core.Node, l *core.Layout, tv bool, frame string) {
	if at, ok := n.own(nd.ID); ok {
		if tv && nd.Action != nil && nd.Action.Type == core.ActExternal {
			n.add(diag.Warning, CodeTVLink, at, frame, "Show a QR section on televisions instead.", "%q opens a web address, which a television can't.", nd.ID)
		}
		title, _ := nd.Props["title"].(string)
		// The file's own titles only: an item's is the data's, and is cut by design.
		if _, section := n.where[nd.ID]; section && strings.HasSuffix(title, "…") {
			n.add(diag.Warning, CodeCut, at, frame, "Shorten it.", "The title of %q is cut to %q (%d characters).", nd.ID, title, utf8.RuneCountInString(title))
		}
	}
	for _, c := range nd.Children {
		n.walk(c, l, tv, frame)
	}
}

// focus checks the whole page: a remote travels all of it.
func (n *linter) focus(doc *core.Document, frame string) {
	orders, starts := map[int]string{}, []string{}
	total := 0
	var walk func(nd core.Node)
	walk = func(nd core.Node) {
		if nd.Focus != nil {
			total++
			if was, dup := orders[nd.Focus.Order]; dup {
				n.add(diag.Error, CodeFocusOrder, n.at(nd.ID), frame, "Number the nodes in reading order.", "%q and %q both have focus order %d.", was, nd.ID, nd.Focus.Order)
			}
			orders[nd.Focus.Order] = nd.ID
			if nd.Focus.Default {
				starts = append(starts, nd.ID)
			}
		}
		for _, c := range nd.Children {
			walk(c)
		}
	}
	walk(doc.Root)
	page := n.pageAt()
	if total == 0 {
		n.add(diag.Error, CodeNoFocus, page, frame, "Give it a button, a row with items or a list whose rows take focus.", "The page %q has nothing a remote can select.", doc.Page.ID)
		return
	}
	for i := 1; i <= total; i++ {
		if _, ok := orders[i]; !ok && len(orders) == total {
			n.add(diag.Error, CodeFocusOrder, page, frame, "Number the nodes in reading order, from 1.", "The focus order of %q has no %d.", doc.Page.ID, i)
			break
		}
	}
	if len(starts) != 1 {
		n.add(diag.Error, CodeFocusStart, page, frame, "Mark one node default.", "Focus on the page %q starts in %d places, not one.", doc.Page.ID, len(starts))
	}
}

// pageAt is the pointer of the page being checked: the nearest thing all its sections are in.
func (n *linter) pageAt() string {
	for _, p := range n.where {
		if i := strings.Index(p, "/sections/"); i >= 0 {
			return p[:i]
		}
		if strings.HasPrefix(p, "/root") {
			return "/root"
		}
		return p
	}
	return ""
}

func (n *linter) size(doc *core.Document, at, frame string) {
	b, err := json.Marshal(doc)
	if err != nil {
		return
	}
	most := Catalogue().Limits["maxPageBytes"]
	if len(b) > most*3/4 {
		n.add(diag.Warning, CodeTooBig, at, frame, "Use fewer sections, or lower their sources' limits.", "The page %q is %d KB when drawn; apps take %d KB.", doc.Page.ID, len(b)/1024, most/1024)
	}
	if doc.Layout != nil && doc.Layout.Truncated {
		n.add(diag.Warning, CodeTruncated, at, frame, "Split the page, or use Tabs.", "The page %q has more sections than %d, so the last are left out.", doc.Page.ID, doc.Layout.Budget.MaxSections)
	}
}

// Colours of the theme a module's own are laid over, and the pairs that are read.
var baseTokens = map[string]string{"bg": "#0f1115", "bg2": "#171a21", "fg": "#e8eaf0", "accent": "#7955ff", "accentFg": "#ffffff"}

func (n *linter) theme(t core.ModuleTheme) {
	get := func(k string) string {
		if v, ok := t.Tokens[k]; ok {
			return v
		}
		return baseTokens[k]
	}
	for _, p := range [][2]string{{"accentFg", "accent"}, {"fg", "bg"}, {"fg", "bg2"}, {"accentText", "bg"}} {
		_, a := t.Tokens[p[0]]
		_, b := t.Tokens[p[1]]
		if !a && !b {
			continue
		}
		if c, ok := Contrast(get(p[0]), get(p[1])); ok && c < 4.5 {
			which := p[0]
			if !a {
				which = p[1]
			}
			n.add(diag.Warning, CodeContrast, "/theme/tokens/"+which, "", "Make one lighter or the other darker.", "%s on %s has a contrast of %.1f to 1; text needs 4.5.", p[0], p[1], c)
		}
	}
}

// drawn collects the sections a document shows.
func drawn(nd core.Node, into map[string]bool) {
	into[nd.ID] = true
	for _, c := range nd.Children {
		drawn(c, into)
	}
}

// says reports whether a page shows anything a person can read.
func says(nd core.Node) bool {
	switch nd.Type {
	case "Page", "Dock", "KeyLegend", "Divider", "Spacer", "Stack", "Split", "Tabs", "Tab", "CrossBar", "WidgetGrid":
		for _, c := range nd.Children {
			if nd.Type != "Dock" && says(c) {
				return true
			}
		}
		return false
	}
	return true
}
