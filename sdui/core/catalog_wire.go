// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package sdui

import "slices"

// What a rendered node carries besides the properties a page author sets.
//
// A component's Props are what an author writes; Render resolves them and adds more that only the
// server can know (a shelf's total, its card box, the URL of its next page, a header's pictures).
// Before SDUI 9 those additions were written only in render.go, and every renderer learnt them by
// reading the server. Rendered lists them, with types, so the SDK's schema, its generated models
// and its validator cover the whole wire: a node may carry only Props and Rendered, and the
// conformance fixtures prove nothing else is sent (TestEveryRenderedPropIsDeclared).

// ShapeSpec is a named object shape a property can hold (PropSpec.Shape): a card box, a picture,
// the URL of a next page.
type ShapeSpec struct {
	Name        string     `json:"name"`
	Description string     `json:"description"`
	Fields      []PropSpec `json:"fields"`
}

// Shape names.
const (
	ShapeCardBox    = "CardBox"
	ShapePicture    = "Picture"
	ShapeMore       = "More"
	ShapeSize       = "Size"
	ShapeSort       = "SortChoice"
	ShapeOption     = "Option"
	ShapeCreditRole = "CreditGroup"
	ShapeSeason     = "SeasonTab"
	ShapeKey        = "LegendKey"
	ShapeControl    = "Control"
	ShapeImages     = "HeaderImages"
	ShapeDismiss    = "Dismiss"
	ShapeButton     = "ActionButton"
	ShapeFact       = "Fact"
	ShapeFilter     = "FilterField"
	ShapeSeeAll     = "SeeAll"
	ShapeLabelled   = "LabelledAction"
	ShapeProgramme  = "Programme"
	ShapeTitles     = "GameTitles"
)

func wp(name, typ, label string) PropSpec {
	return PropSpec{Name: name, Type: typ, Label: label, Since: 9}
}

func wshape(name, typ, shape, label string) PropSpec {
	return PropSpec{Name: name, Type: typ, Shape: shape, Label: label, Since: 9}
}

func wreq(p PropSpec) PropSpec { p.Required = true; return p }

func wenum(name, label string, values ...string) PropSpec {
	p := PropSpec{Name: name, Type: PropEnum, Label: label, Since: 9}
	for _, v := range values {
		p.Options = append(p.Options, EnumOption{Value: v, Label: v})
	}
	return p
}

var cardShapes = []string{"poster", "landscape", "square", "circle", "chip"}

// Shapes are the object shapes rendered properties hold.
func Shapes() []ShapeSpec {
	return []ShapeSpec{
		{ShapeCardBox, "The box every card of a row, grid or carousel is drawn in, in points for the device the page was fitted to.", []PropSpec{
			wreq(wenum("shape", "Card shape", cardShapes...)), wp("aspect", PropString, "Aspect ratio, w/h"),
			wreq(wp("width", PropInt, "Width")), wp("height", PropInt, "Height")}},
		{ShapePicture, "A picture on this server, sized for the device.", []PropSpec{
			wreq(wp("url", PropImage, "Address")), wp("kind", PropString, "Which picture: poster, backdrop, square, image"),
			wp("aspect", PropString, "Aspect ratio, w/h"), wp("width", PropInt, "Width"), wp("height", PropInt, "Height")}},
		{ShapeMore, "Where the next page of a section's items is asked for.", []PropSpec{
			wreq(wp("url", PropRoute, "Address of the next page")), wp("label", PropString, "Words of a button that asks for it")}},
		{ShapeSize, "A size in points.", []PropSpec{wreq(wp("width", PropInt, "Width")), wreq(wp("height", PropInt, "Height"))}},
		{ShapeOption, "One choice of a list.", []PropSpec{wreq(wp("value", PropString, "Value")), wreq(wp("label", PropString, "Label"))}},
		{ShapeSort, "A filter bar's sort menu.", []PropSpec{
			wreq(wshape("options", PropList, ShapeOption, "Choices")), wp("value", PropString, "The choice in use")}},
		{ShapeCreditRole, "One group of a Credits section: cast, directing, writing.", []PropSpec{
			wreq(wp("id", PropString, "ID")), wreq(wp("label", PropString, "Heading")), wp("role", PropString, "Role"),
			wp("shown", PropInt, "People shown"), wp("total", PropInt, "People in all")}},
		{ShapeSeason, "One season of a SeasonList's tabs.", []PropSpec{
			wreq(wp("number", PropInt, "Season number")), wreq(wp("title", PropString, "Title")), wp("count", PropInt, "Episodes"),
			wp("unwatched", PropInt, "Episodes not watched"), wreq(wp("url", PropRoute, "Address of its episodes")),
			wp("selected", PropBool, "Shown now")}},
		{ShapeKey, "One key of the key legend.", []PropSpec{
			wreq(wenum("action", "Key", "select", "back", "options", "play", "search", "menu", "left", "right", "up", "down")),
			wreq(wp("label", PropString, "What it does here"))}},
		{ShapeControl, "The control a list row carries: a switch, a select, a field or a slider.", []PropSpec{
			wreq(wenum("type", "Kind", "switch", "select", "field", "slider")), wp("name", PropString, "Name inside its Form"),
			wp("value", PropAny, "Value: bool, string or number by kind"), wshape("options", PropList, ShapeOption, "A select's choices"),
			wp("min", PropNumber, "Slider minimum"), wp("max", PropNumber, "Slider maximum"), wp("step", PropNumber, "Slider step"),
			wp("unit", PropString, "Slider unit"), wp("placeholder", PropString, "Field placeholder"), wp("maxLength", PropInt, "Field length"),
			wp("multiline", PropBool, "Field takes lines"), wenum("input", "Field input", "text", "number", "url", "search"),
			wp("disabled", PropBool, "Dimmed and out of focus"), wp("why", PropString, "Why it is disabled")}},
		{ShapeImages, "A title header's pictures.", []PropSpec{
			wshape("poster", PropObject, ShapePicture, "Poster"), wshape("backdrop", PropObject, ShapePicture, "Backdrop"),
			wshape("logo", PropObject, ShapePicture, "Logo")}},
		{ShapeButton, "A button inside a card, a row or a title header.", []PropSpec{
			wreq(wp("id", PropString, "ID")), wreq(wp("label", PropString, "Words")), wp("icon", PropIcon, "Icon"),
			wenum("glyph", "The controller key it is drawn with", Glyphs...), wp("primary", PropBool, "The main button"),
			wp("pressed", PropBool, "Its state, for a button that is on or off"), wreq(wp("action", PropAction, "What it does"))}},
		{ShapeFact, "One fact in a title's line of facts: year, runtime, certificate.", []PropSpec{
			wreq(wp("id", PropString, "Which fact")), wreq(wp("value", PropString, "In words"))}},
		{ShapeFilter, "One filter of a filter bar.", []PropSpec{
			wreq(wp("id", PropString, "The query parameter it sets")), wreq(wp("label", PropString, "Label")),
			wreq(wshape("options", PropList, ShapeOption, "Choices")), wp("value", PropString, "The choice in use")}},
		{ShapeSeeAll, "Where See all goes.", []PropSpec{
			wreq(wp("route", PropRoute, "Route")), wreq(wp("label", PropString, "Words"))}},
		{ShapeLabelled, "A button an empty section offers.", []PropSpec{
			wreq(wp("label", PropString, "Words")), wreq(wp("action", PropAction, "What it does"))}},
		{ShapeProgramme, "Something on a channel.", []PropSpec{
			wreq(wp("title", PropString, "Title")), wp("start", PropTime, "Start, Unix seconds"), wp("end", PropTime, "End, Unix seconds")}},
		{ShapeTitles, "A game's titles.", []PropSpec{
			wp("native", PropString, "In its own language"), wp("english", PropString, "In English"), wp("romanized", PropString, "Romanized")}},
		{ShapeDismiss, "A notice's dismiss button and the command it runs.", []PropSpec{
			wreq(wp("label", PropString, "Button words")), wreq(wp("op", PropString, "Command")), wp("params", PropObject, "Command parameters")}},
	}
}

// renderedProps are the properties Render adds to a node of each component.
var renderedProps = map[string][]PropSpec{
	"Banner": {wp("itemId", PropString, "The title it shows"), wshape("image", PropObject, ShapePicture, "Picture")},
	"Card": {wp("focusable", PropBool, "Takes focus without an action"), wp("group", PropString, "Its group inside the section"), wp("console", PropString, "A game's console"),
		wshape("image", PropObject, ShapePicture, "Picture"), wshape("logo", PropObject, ShapePicture, "Logo"),
		wshape("now", PropObject, ShapeProgramme, "On now"), wshape("next", PropObject, ShapeProgramme, "On next"),
		wshape("titles", PropObject, ShapeTitles, "Game titles"), wshape("facts", PropList, ShapeFact, "Facts"),
		wshape("actions", PropList, ShapeButton, "Buttons"), wp("badges", PropStringList, "Badges"), wshape("control", PropObject, ShapeControl, "Control")},
	"Carousel": {wshape("card", PropObject, ShapeCardBox, "Card box"), wp("total", PropInt, "Items in all")},
	"Credits": {wshape("card", PropObject, ShapeCardBox, "Card box"), wp("cardStyle", PropString, "Card style"),
		wshape("groups", PropList, ShapeCreditRole, "Groups"), wshape("more", PropObject, ShapeMore, "Next page"), wp("total", PropInt, "People in all")},
	"CrossBar": {wp("selected", PropString, "The selected tab's node ID"), wp("style", PropString, "How it is drawn")},
	"DetailHeader": {wshape("actions", PropList, ShapeButton, "Buttons"), wshape("facts", PropList, ShapeFact, "Facts"), wshape("images", PropObject, ShapeImages, "Pictures"), wp("itemId", PropString, "The title"), wp("kind", PropString, "Its kind"),
		wp("overview", PropString, "Overview"), wp("progress", PropNumber, "How far through, 0 to 1"), wp("tagline", PropString, "Tagline"),
		wp("title", PropString, "Title")},
	"Dock": {wenum("placement", "Where it is drawn", "bottom", "sheet")},
	"FilterBar": {wp("count", PropInt, "Titles matching"), wp("countText", PropString, "Titles matching, in words"), wshape("sort", PropObject, ShapeSort, "Sort menu"),
		wshape("fields", PropList, ShapeFilter, "Filters")},
	"Grid": {wshape("card", PropObject, ShapeCardBox, "Card box"), wp("columns", PropInt, "Columns"), wshape("more", PropObject, ShapeMore, "Next page"),
		wp("total", PropInt, "Items in all")},
	"Hero":      {wshape("size", PropObject, ShapeSize, "Size")},
	"Image":     {wshape("image", PropObject, ShapePicture, "The picture")},
	"KeyLegend": {wshape("entries", PropList, ShapeKey, "Keys")},
	"List":      {wp("total", PropInt, "Rows in all")},
	"ListItem": {wshape("actions", PropList, ShapeButton, "Buttons"), wp("badges", PropStringList, "Badges"), wshape("control", PropObject, ShapeControl, "Control"), wshape("image", PropObject, ShapePicture, "Picture"),
		wp("itemId", PropString, "The title"), wp("kind", PropString, "Its kind"), wp("progress", PropNumber, "How far through, 0 to 1")},
	"NativeView": {wp("view", PropString, "The view: one of the catalogue's nativeViews, or a module's")},
	"Notice":     {wshape("dismiss", PropObject, ShapeDismiss, "Dismiss button")},
	"QR":         {wp("isRoute", PropBool, "The code is a place in the app, not a web address")},
	"SearchBox":  {wp("query", PropString, "What is searched for")},
	"SeasonList": {wshape("card", PropObject, ShapeCardBox, "Card box"), wshape("more", PropObject, ShapeMore, "Next page"),
		wp("playlistPictures", PropBool, "Episodes show their own pictures"), wshape("seasons", PropList, ShapeSeason, "Seasons"), wp("title", PropString, "Heading")},
	"Shelf":     {wshape("card", PropObject, ShapeCardBox, "Card box"), wshape("more", PropObject, ShapeMore, "Next page"), wp("total", PropInt, "Items in all")},
	"Tab":       {wp("selected", PropBool, "Shown now")},
	"Tabs":      {wp("selected", PropString, "The selected tab's node ID")},
	"TrackList": {wp("count", PropInt, "Tracks"), wp("durationSec", PropInt, "Length in seconds")},
	"Widget":    {wp("cardStyle", PropString, "Card style")},
}

// withRendered fills in each component's Rendered properties and the catalogue's shapes.
func withRendered(c *Catalogue) *Catalogue {
	for i := range c.Components {
		out := slices.Clone(renderedProps[c.Components[i].Type])
		// An author names these; every component that takes one is sent the same resolved form.
		for _, p := range c.Components[i].Props {
			switch p.Name {
			case "seeAll":
				out = append(out, wshape("seeAll", PropObject, ShapeSeeAll, "See all"))
			case "seeAllCard":
				out = append(out, wp("seeAllCard", PropBool, "See all is also the last card"))
			case "emptyAction":
				out = append(out, wshape("emptyAction", PropObject, ShapeLabelled, "Button when empty"))
			}
		}
		c.Components[i].Rendered = out
	}
	c.Shapes = Shapes()
	c.Actions = ActionSpecs()
	return c
}

// ActionSpec describes one type of Action: the fields it uses. Before SDUI 9 actions were described
// only in words (model.go); the catalogue now lists them so every app decodes them from one table.
type ActionSpec struct {
	Type        string     `json:"type"`
	Label       string     `json:"label"`
	Description string     `json:"description"`
	Fields      []PropSpec `json:"fields"`
}

// ActionSpecs are the action types, with the fields of Action each uses.
func ActionSpecs() []ActionSpec {
	as := wenum("as", "Shown as", PresentLayer)
	confirm := wp("confirm", PropString, "A question asked before it is carried out")
	params := wp("params", PropObject, "Extra values, per type")
	return []ActionSpec{
		{ActNavigate, "Open a place", "Opens a route of the app; as layer, over the current screen.", []PropSpec{wreq(wp("to", PropRoute, "Route")), as, confirm}},
		{ActPlay, "Play", "Plays a title; params.resume, params.shuffle.", []PropSpec{wreq(wp("item", PropString, "The title")), params, confirm}},
		{ActNative, "Open a native screen", "Opens a screen every app draws itself (catalogue nativeScreens).", []PropSpec{wreq(wp("to", PropString, "Native screen")), wp("item", PropString, "What it is about"), params, confirm}},
		{ActExternal, "Open a web address", "Opens an http(s) address outside the app.", []PropSpec{wreq(wp("url", PropURL, "Address")), confirm}},
		{ActBack, "Back", "Goes back, as the platform's own back does.", nil},
		{ActCommand, "Run a command", "Runs a command of the catalogue (commands) with the item and params.", []PropSpec{wreq(wp("op", PropString, "Command")), wp("item", PropString, "The title it acts on"), params, confirm}},
	}
}
