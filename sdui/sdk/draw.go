// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package sdk

import (
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"path"
	"strconv"
	"strings"
	"time"

	conformance "github.com/wittywilla/wittymodule/sdui/conform"
	core "github.com/wittywilla/wittymodule/sdui/core"
)

// Frame is a device a page is previewed and checked on.
type Frame struct {
	ID       string `json:"id"`
	Label    string `json:"label"`
	Form     string `json:"form"`
	Platform string `json:"platform"`
	Width    int    `json:"width"`
	Height   int    `json:"height"`
}

// Frames are the devices, smallest first.
func Frames() []Frame {
	return []Frame{
		{"phone", "Phone", core.FormPhone, "ios", 390, 844},
		{"tablet", "Tablet", core.FormTablet, "ios", 820, 1180},
		{"tv", "Television", core.FormTV, "tvos", 1920, 1080},
		{"desktop", "Desktop", core.FormWeb, "web", 1440, 900},
	}
}

// FrameByID is one of Frames.
func FrameByID(id string) (Frame, error) {
	for _, f := range Frames() {
		if f.ID == id {
			return f, nil
		}
	}
	return Frame{}, fmt.Errorf("there is no device %q: use phone, tablet, tv or desktop", id)
}

// The states of the sample data a page can be drawn with.
const (
	StateFull  = "full"  // every source has items
	StateEmpty = "empty" // every source is empty, as on the first day
	StateError = "error" // every source fails
	StateLong  = "long"  // long titles, as a translation can make them
)

// States are the states, in the order a preview offers them.
var States = []string{StateFull, StateEmpty, StateError, StateLong}

// Options say how a page is drawn.
type Options struct {
	Frame      string // a Frame's ID; "" is desktop
	State      string // one of States; "" is full
	Profile    string // adult (""), kids or guest
	Admin      bool
	Experience string // a look's ID; "" for none
	// Mock is sample data for the file's own sources (MockFile), before the generated kind.
	Mock *conformance.Data
	// Now is the clock conditions see; zero is a fixed evening, so a page is drawn the same each time.
	Now time.Time
}

// sampleNow is a Friday evening: the time most time conditions are written for.
var sampleNow = time.Date(2026, 6, 5, 20, 0, 0, 0, time.UTC)

// MockFile is the name of a module's sample data, beside its SDUI file: the items each of its
// sources answers with in previews, in the form of a conformance case's data.
const MockFile = "sdui.mock.json"

// ReadMock reads the sample data beside an SDUI file; nil when there is none.
func ReadMock(fsys fs.FS, sduiPath string) (*conformance.Data, error) {
	b, err := fs.ReadFile(fsys, path.Join(path.Dir(sduiPath), MockFile))
	if errors.Is(err, fs.ErrNotExist) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	d := &conformance.Data{}
	if err := json.Unmarshal(b, d); err != nil {
		return nil, fmt.Errorf("%s: %w", MockFile, err)
	}
	return d, nil
}

// Draw renders one of the file's pages as a server would, with sample data.
func (f *File) Draw(pageID string, o Options) (core.Document, error) {
	if f.Document != nil {
		return *f.Document, nil
	}
	p, err := f.PageOf(pageID)
	if err != nil {
		return core.Document{}, err
	}
	ctx, err := f.context(p, o)
	if err != nil {
		return core.Document{}, err
	}
	return core.Render(core.ClonePage(p), ctx)
}

func (f *File) context(p core.Page, o Options) (*core.RenderContext, error) {
	if o.Frame == "" {
		o.Frame = "desktop"
	}
	fr, err := FrameByID(o.Frame)
	if err != nil {
		return nil, err
	}
	if o.Profile == "" {
		o.Profile = "adult"
	}
	if o.Now.IsZero() {
		o.Now = sampleNow
	}
	ctx := &core.RenderContext{
		Platform: fr.Platform, ProfileKind: o.Profile, Admin: o.Admin, UserName: "Sam", ServerName: "Home",
		LibraryKinds: Catalogue().LibraryKinds, Flags: map[string]bool{}, Locale: "en", Now: o.Now,
		Profile: core.ProfileFor(fr.Form, ""), Viewport: core.Viewport{Width: fr.Width, Height: fr.Height},
		Vars:     map[string]string{"library": "1", "libraryKind": "movies", "libraryName": "Films", "item": "1", "show": "1", "query": "river"},
		BasePath: "/api/v1/sdui", Source: "draft",
	}
	var set *core.ModuleSet
	if f.Module != nil {
		set = core.NewModuleSet([]core.ModuleUI{*f.Module})
		ctx.UI, ctx.Modules, ctx.Scopes = set, []string{f.Module.Module}, set.Scopes()
	}
	if o.Experience != "" {
		if ctx.Experience = core.ExperienceByID(o.Experience); ctx.Experience == nil {
			return nil, fmt.Errorf("there is no look %q", o.Experience)
		}
	}
	ctx.Resolver = &sample{state: o.State, mock: o.Mock, set: set, page: p}
	return ctx, nil
}

// sample answers every source: from the module's own sample data when it has an answer, and else
// with generated titles of the kind the source gives.
type sample struct {
	state string
	mock  *conformance.Data
	set   *core.ModuleSet
	page  core.Page
}

var sampleWords = []string{"The Quiet Harbour", "Paper Lanterns", "North of Winter", "A Map of Small Rivers", "Second Sunrise",
	"The Clockmaker's Garden", "Salt and Cedar", "Ten Doors Down", "The Long Way Back", "Glasshouse", "Low Tide", "Every Other Tuesday"}

func (s *sample) Items(req core.SourceRequest) (core.SourceResult, error) {
	switch s.state {
	case StateEmpty:
		return core.SourceResult{}, nil
	case StateError:
		return core.SourceResult{}, errors.New("the sample source fails in this state")
	}
	if s.mock != nil && s.mock.Answers(req) {
		return s.mock.Resolver().Items(req)
	}
	spec, ok := core.SourceType(req.Source.Type())
	if !ok {
		if spec = s.set.Source(req.Source.Type()); spec == nil {
			return core.SourceResult{}, nil
		}
	}
	kind := "movie"
	if len(spec.Yields) > 0 {
		kind = spec.Yields[0]
	}
	total := 24
	if n := req.Source["limit"]; n != nil {
		if v, err := strconv.Atoi(strings.TrimSuffix(fmt.Sprint(n), ".0")); err == nil {
			total = min(total, v)
		}
	}
	var items []core.Item
	for i := req.Offset; i < total && len(items) < req.Limit; i++ {
		items = append(items, s.item(kind, i, spec.Type))
	}
	return core.SourceResult{Items: items, More: req.Offset+len(items) < total, Total: total, Reason: "Because you liked " + sampleWords[0]}, nil
}

func (s *sample) item(kind string, i int, source string) core.Item {
	title := sampleWords[i%len(sampleWords)]
	if s.state == StateLong {
		title += ", and the Extraordinarily Long Name That a Translation of It Turned Out to Have"
	}
	it := core.Item{ID: kind + "-" + strconv.Itoa(i+1), Kind: kind, Title: title, Subtitle: strconv.Itoa(1990 + i), Year: 1990 + i,
		Overview: "A quiet story about people who find what they were looking for close to home.", Genres: []string{"Drama", "Family"},
		RuntimeSec: float64(4800 + 300*i), Route: "/item/" + strconv.Itoa(i+1)}
	switch kind {
	case "channel":
		it.Number, it.Subtitle = strconv.Itoa(i+2), ""
		it.Now = &core.Programme{Title: sampleWords[(i+3)%len(sampleWords)], Start: sampleNow.Unix(), End: sampleNow.Add(time.Hour).Unix()}
	case "person":
		it.Title, it.Subtitle = []string{"Ada Field", "Ben Okoro", "Chloe Marsh", "Dev Patil", "Elin Strand", "Farah Nasser"}[i%6], "Friend"
	case "episode":
		it.Season, it.Episode = 1, i+1
	case "library":
		it.Title = []string{"Films", "Shows", "Music", "Photos"}[i%4]
	}
	if source == "continueWatching" || source == "nextUp" {
		it.Progress = 0.2 + 0.07*float64(i%10)
	}
	return it
}

func (s *sample) Each(over string, kinds []string, limit int) ([]core.Each, error) {
	if s.mock != nil && len(s.mock.Each[over]) > 0 {
		return s.mock.Resolver().Each(over, kinds, limit)
	}
	return core.DemoResolver{}.Each(over, kinds, limit)
}

func (s *sample) Subject() (*core.Item, error) {
	if s.mock != nil && s.mock.Subject != nil {
		return s.mock.Resolver().Subject()
	}
	kind := "movie"
	if s.page.Match != nil && s.page.Match.MediaKind != "" {
		kind = s.page.Match.MediaKind
	}
	it := s.item(kind, 0, "")
	it.PlayID, it.Tagline, it.ContentRating, it.Rating = "1", "Home was the adventure.", "PG", 7.4
	return &it, nil
}

func (s *sample) Seasons(show string) ([]core.Item, error) {
	if s.mock != nil && len(s.mock.Seasons) > 0 {
		return s.mock.Resolver().Seasons(show)
	}
	return []core.Item{{ID: "s1", Kind: "season", Title: "Season 1", Season: 1, Count: 8}, {ID: "s2", Kind: "season", Title: "Season 2", Season: 2, Count: 6}}, nil
}

func (s *sample) Facets(library string, fields []string) ([]core.Facet, error) {
	if s.mock != nil && len(s.mock.Facets) > 0 {
		return s.mock.Resolver().Facets(library, fields)
	}
	var out []core.Facet
	for _, f := range fields {
		out = append(out, core.Facet{ID: f, Label: strings.ToUpper(f[:1]) + f[1:], Options: []core.EnumOption{{Value: "a", Label: "Drama"}, {Value: "b", Label: "Family"}}})
	}
	return out, nil
}
