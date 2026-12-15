// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package sdk

import "github.com/wittywilla/wittymodule/diag"

// The codes SDUI tools report. SD1: the file and its schema. SD2: accessibility and reading.
// SD3: focus and televisions. SD4: data. SD5: conformance.
const (
	CodeRead       = "SD1001"
	CodeJSON       = "SD1002"
	CodeKind       = "SD1003"
	CodeUnknown    = "SD1010"
	CodeType       = "SD1011"
	CodeValue      = "SD1012"
	CodeMissing    = "SD1013"
	CodeShape      = "SD1019"
	CodeCatalogue  = "SD1100"
	CodeAdvice     = "SD1101"
	CodeRender     = "SD1200"
	CodeNoLabel    = "SD2001"
	CodeNoAlt      = "SD2002"
	CodeListLabel  = "SD2003"
	CodeContrast   = "SD2004"
	CodeSameLabel  = "SD2005"
	CodeCut        = "SD2006"
	CodeNoFocus    = "SD3001"
	CodeFocusOrder = "SD3002"
	CodeFocusStart = "SD3003"
	CodeTVLink     = "SD3004"
	CodeTVFallback = "SD3005"
	CodeNeverShown = "SD4001"
	CodeBlank      = "SD4002"
	CodeTooBig     = "SD4003"
	CodeTruncated  = "SD4004"
	CodeConform    = "SD5001"
	CodeNoAnswer   = "SD5002"
)

func init() {
	diag.Register(
		diag.Code{Code: CodeRead, Title: "File can't be read", Explain: "The SDUI file named isn't there, or can't be opened.", Fix: "Check the path, and that the file is in the module's folder."},
		diag.Code{Code: CodeJSON, Title: "Not JSON", Explain: "An SDUI file is JSON. This one stops being JSON at the place shown.", Fix: "Look just before the place shown for a missing comma, quote or bracket."},
		diag.Code{Code: CodeKind, Title: "Not an SDUI file", Explain: "The file is JSON, but not one of the three SDUI kinds: a module's sdui.json (it has a format), one page (it has sections), or a rendered document (it has a root).", Fix: "Start a module's file with \"format\": \"wittymodule-sdui\"."},
		diag.Code{Code: CodeUnknown, Title: "Unknown property", Explain: "The schema is closed: a property it doesn't list does nothing in any app, and is nearly always a spelling mistake.", Fix: "Correct the name, or take it out. `witty sdui docs` lists each component's properties."},
		diag.Code{Code: CodeType, Title: "Wrong type of value", Explain: "The value isn't of the type every app reads there, such as a number written as text.", Fix: "Write the value as the type named."},
		diag.Code{Code: CodeValue, Title: "Value not allowed", Explain: "The property takes one of a fixed list of values, or a number in a range, and this isn't one.", Fix: "Use one of the values listed in the catalogue."},
		diag.Code{Code: CodeMissing, Title: "Something required is missing", Explain: "Apps can't draw this without the property named.", Fix: "Add the property."},
		diag.Code{Code: CodeShape, Title: "Doesn't fit the schema", Explain: "The file breaks a rule of the published JSON Schema.", Fix: "Compare it with the schema at the place shown."},
		diag.Code{Code: CodeCatalogue, Title: "Refused by the catalogue", Explain: "The file fits the schema but not the catalogue's rules: a name that doesn't exist, a source on the wrong kind of page, an ID used twice. A server refuses it at install.", Fix: "Follow the fix given with the problem."},
		diag.Code{Code: CodeAdvice, Title: "Probably not what was meant", Explain: "The server takes the file, but this part of it does nothing, or not what it looks like.", Fix: "Follow the fix given with the problem."},
		diag.Code{Code: CodeRender, Title: "Page can't be drawn", Explain: "The page was drawn with sample data, as a server draws it, and that failed.", Fix: "Fix the problems reported before this one, then check again."},
		diag.Code{Code: CodeNoLabel, Title: "Nothing to read out", Explain: "A person using VoiceOver, TalkBack or a screen reader lands on this and hears nothing, because it has no title or label.", Fix: "Give it a title or label."},
		diag.Code{Code: CodeNoAlt, Title: "Picture without a description", Explain: "A picture that says something needs words for people who can't see it. A picture that is only decoration has an empty alt, written out, so the choice is clear.", Fix: "Set alt to what the picture shows, or to \"\" if it is decoration."},
		diag.Code{Code: CodeListLabel, Title: "Row without a name", Explain: "Rows, grids and tabs are announced by their title. Without one a person hears \"list\" and has to open it to find out what it is.", Fix: "Give the section a title."},
		diag.Code{Code: CodeContrast, Title: "Colours too close to read", Explain: "Text needs a contrast of at least 4.5 to 1 with what is behind it (WCAG 2.2, level AA). These two colours of the module's theme are closer than that.", Fix: "Make one lighter or the other darker."},
		diag.Code{Code: CodeSameLabel, Title: "Two buttons with one name", Explain: "Two buttons of one section have the same words and do different things, so by ear they can't be told apart.", Fix: "Name each for what it does."},
		diag.Code{Code: CodeCut, Title: "Title is cut short", Explain: "The title is longer than a device shows, so it ends in an ellipsis there. Translations are often a third longer still.", Fix: "Shorten the title, and put the rest in a subtitle or a Text section."},
		diag.Code{Code: CodeNoFocus, Title: "Nothing to select on a television", Explain: "A television is driven by a remote, which can only go where something takes focus. This page has nothing that does, so it can't even be scrolled.", Fix: "Give it a button, a row with items or a list whose rows take focus (focusable)."},
		diag.Code{Code: CodeFocusOrder, Title: "Broken focus order", Explain: "Focus order counts from 1 with no gap and no number twice. With either, a remote skips something or gets stuck.", Fix: "Number the nodes that take focus in reading order. A server does this itself: a document with this problem was made by hand."},
		diag.Code{Code: CodeFocusStart, Title: "No single starting place", Explain: "Exactly one node is where focus starts. With none or several, each app starts somewhere else.", Fix: "Mark one node default."},
		diag.Code{Code: CodeTVLink, Title: "Web link on a television", Explain: "Televisions have no browser, so a button that opens a web address does nothing there.", Fix: "Show a QR section on televisions instead, or limit the section to other devices with when."},
		diag.Code{Code: CodeTVFallback, Title: "View with nothing in its place", Explain: "A module's own view is drawn only by apps that have it. Everywhere else the NativeView shows the sections inside it, and this one has none, so people see an empty space.", Fix: "Put sections inside the NativeView for the apps that don't have the view."},
		diag.Code{Code: CodeNeverShown, Title: "Never shown", Explain: "The section was on no device when the page was drawn with sample data for a grown-up, a child and an administrator.", Fix: "Check its condition and where its component is available."},
		diag.Code{Code: CodeBlank, Title: "Blank when there is nothing yet", Explain: "When every data source is empty, as on the day a module is installed, the page shows nothing at all.", Fix: "Give a section emptyText, or add a Notice or Text that explains how to start."},
		diag.Code{Code: CodeTooBig, Title: "Page is too large", Explain: "The drawn page is larger than apps accept, or close to it, so it is slow to open on a phone.", Fix: "Use fewer sections, or lower the limits of their sources."},
		diag.Code{Code: CodeTruncated, Title: "Sections left out", Explain: "The page has more sections than a device is sent, so the last ones are missing there.", Fix: "Split the page, or use Tabs."},
		diag.Code{Code: CodeConform, Title: "Renderer draws it differently", Explain: "The renderer's description of what it drew isn't the expected one, so this app shows the page differently from the others.", Fix: "Compare the two values at the place shown; the case's checks say what it pins down."},
		diag.Code{Code: CodeNoAnswer, Title: "Renderer gave no answer", Explain: "The conformance kit has a case for which the renderer wrote no layout.", Fix: "Run the renderer's conformance test for every case in index.json."},
	)
}
