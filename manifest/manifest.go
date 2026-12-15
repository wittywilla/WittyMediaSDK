// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Package manifest reads witty.json, the one manifest of a module, and checks a whole module
// against it: the schema first, then everything the manifest names (files, operations,
// processes, views, capabilities).
package manifest

import (
	"fmt"
	"strconv"
	"strings"
	"time"
)

// File is the manifest's name, at the root of a module and of its package.
const File = "witty.json"

// Manifest is witty.json. schemas/7/manifest.json is its definition, with what each field means.
type Manifest struct {
	Schema      string             `json:"$schema,omitzero"`
	ID          string             `json:"id"`
	Name        string             `json:"name"`
	Version     string             `json:"version"`
	Publisher   string             `json:"publisher"`
	License     string             `json:"license"`
	Repo        string             `json:"repo,omitzero"`
	Homepage    string             `json:"homepage,omitzero"`
	Status      string             `json:"status"`
	StatusNote  string             `json:"statusNote,omitzero"`
	API         string             `json:"api"`
	Server      string             `json:"server"`
	Summary     string             `json:"summary,omitzero"`
	Description string             `json:"description,omitzero"`
	Icon        string             `json:"icon,omitzero"`
	Categories  []string           `json:"categories,omitempty"`
	Requires    map[string]string  `json:"requires,omitempty"`
	Permissions []Permission       `json:"permissions,omitempty"`
	Processes   map[string]Process `json:"processes,omitempty"`
	Routes      string             `json:"routes,omitzero"`
	UI          UI                 `json:"ui,omitzero"`
	Views       map[string]View    `json:"views,omitempty"`
	Extends     Extends            `json:"extends,omitzero"`
	Declares    Declares           `json:"declares,omitzero"`
	Provides    []Provide          `json:"provides,omitempty"`
	Uses        []Use              `json:"uses,omitempty"`
	Events      Events             `json:"events,omitzero"`
	Data        *Data              `json:"data,omitzero"`
	Settings    string             `json:"settings,omitzero"`
	Locales     string             `json:"locales,omitzero"`
	Build       map[string]Build   `json:"build,omitempty"`
}

// Permission is a capability asked for, and why.
type Permission struct {
	Capability string   `json:"capability"`
	Why        string   `json:"why"`
	Optional   bool     `json:"optional,omitzero"`
	Hosts      []string `json:"hosts,omitempty"`
	Any        bool     `json:"any,omitzero"`
	Programs   []string `json:"programs,omitempty"`
	Devices    []string `json:"devices,omitempty"`
	Features   []string `json:"features,omitempty"`
}

// Process is one program the module runs.
type Process struct {
	Run          string    `json:"run,omitzero"`
	Entry        string    `json:"entry,omitzero"`
	IdleStop     string    `json:"idleStop,omitzero"`
	StartTimeout string    `json:"startTimeout,omitzero"`
	Permissions  *[]string `json:"permissions,omitzero"` // nil: all of the module's; empty: none
	Limits       Limits    `json:"limits,omitzero"`
}

// Limits are what a process may use.
type Limits struct {
	Memory    string  `json:"memory,omitzero"`
	CPU       float64 `json:"cpu,omitzero"`
	Processes int     `json:"processes,omitzero"`
	Files     int     `json:"files,omitzero"`
	Disk      string  `json:"disk,omitzero"`
}

// UI names the module's SDUI documents.
type UI struct {
	Documents []string `json:"documents,omitempty"`
}

// View is a custom view.
type View struct {
	Root     string   `json:"root"`
	Title    string   `json:"title,omitzero"`
	Features []string `json:"features,omitempty"`
}

// Run is what an entry does when picked: one of the three.
type Run struct {
	Call string `json:"call,omitzero"`
	Page string `json:"page,omitzero"`
	View string `json:"view,omitzero"`
}

// Contribution is an entry in one of the host's menus, on an item or library, or in the player.
type Contribution struct {
	ID           string   `json:"id"`
	Label        string   `json:"label"`
	Icon         string   `json:"icon,omitzero"`
	Admin        bool     `json:"admin,omitzero"`
	Run          Run      `json:"run"`
	Menu         string   `json:"menu,omitzero"`
	On           string   `json:"on,omitzero"`
	Place        string   `json:"place,omitzero"`
	MediaKinds   []string `json:"mediaKinds,omitempty"`
	LibraryKinds []string `json:"libraryKinds,omitempty"`
	Confirm      string   `json:"confirm,omitzero"`
}

// Job is work the host schedules.
type Job struct {
	ID      string `json:"id"`
	Label   string `json:"label"`
	Process string `json:"process"`
	Every   string `json:"every,omitzero"`
	At      string `json:"at,omitzero"`
	AtStart bool   `json:"atStart,omitzero"`
	Timeout string `json:"timeout,omitzero"`
	ByHand  bool   `json:"byHand,omitzero"`
}

// Scan is the library kinds the module scans.
type Scan struct {
	LibraryKinds []string `json:"libraryKinds"`
	Process      string   `json:"process"`
	Describe     bool     `json:"describe,omitzero"`
}

// Opens is a player or reader: a view for media kinds or file formats.
type Opens struct {
	MediaKinds []string `json:"mediaKinds,omitempty"`
	Formats    []string `json:"formats,omitempty"`
	View       string   `json:"view"`
}

// Extends is what the module adds to the host's extension points.
type Extends struct {
	Menus          []Contribution `json:"menus,omitempty"`
	Actions        []Contribution `json:"actions,omitempty"`
	PlayerControls []Contribution `json:"playerControls,omitempty"`
	Jobs           []Job          `json:"jobs,omitempty"`
	Scan           *Scan          `json:"scan,omitzero"`
	Players        []Opens        `json:"players,omitempty"`
	Readers        []Opens        `json:"readers,omitempty"`
	Setup          []Contribution `json:"setup,omitempty"`
}

// Named is something with an id and a label.
type Named struct {
	ID    string `json:"id"`
	Label string `json:"label"`
	Icon  string `json:"icon,omitzero"`
}

// Declares are facts a host reads without running anything.
type Declares struct {
	LibraryKinds []Named  `json:"libraryKinds,omitempty"`
	MediaKinds   []Named  `json:"mediaKinds,omitempty"`
	Parental     []Named  `json:"parental,omitempty"`
	LogTopics    []string `json:"logTopics,omitempty"`
	NotifyKinds  []Named  `json:"notifyKinds,omitempty"`
	Flags        []string `json:"flags,omitempty"`
}

// Provide is a shared feature offered to other modules.
type Provide struct {
	Name     string `json:"name"`
	Version  string `json:"version"`
	Contract string `json:"contract"`
	Process  string `json:"process,omitzero"`
	Label    string `json:"label,omitzero"`
}

// Use is a shared feature used.
type Use struct {
	Name     string `json:"name"`
	Range    string `json:"range"`
	Optional bool   `json:"optional,omitzero"`
}

// Events are those the module wants and those it sends.
type Events struct {
	Subscribe []Subscription `json:"subscribe,omitempty"`
	Emit      []Emit         `json:"emit,omitempty"`
}

// Subscription is an event wanted. In witty.json it may be just the type.
type Subscription struct {
	Type    string
	Wake    bool
	Process string
}

// Emit is an event sent, with the schema of its data.
type Emit struct {
	Type   string `json:"type"`
	Schema string `json:"schema"`
}

// Data is what the module keeps.
type Data struct {
	Format     int    `json:"format,omitzero"`
	Migrations string `json:"migrations,omitzero"`
	Backup     string `json:"backup,omitzero"`
	Export     bool   `json:"export,omitzero"`
	Uninstall  string `json:"uninstall,omitzero"`
	Personal   bool   `json:"personal,omitzero"`
}

// Build is how one process is made.
type Build struct {
	Kind    string   `json:"kind"` // go, node or command
	Main    string   `json:"main,omitzero"`
	Command []string `json:"command,omitempty"`
}

// Main is the process that answers what names no process of its own: "main", or the only one.
func (m *Manifest) Main() string {
	if _, ok := m.Processes["main"]; ok {
		return "main"
	}
	if len(m.Processes) == 1 {
		for name := range m.Processes {
			return name
		}
	}
	return ""
}

// Permission finds a permission by its capability.
func (m *Manifest) Permission(capability string) (Permission, bool) {
	for _, p := range m.Permissions {
		if p.Capability == capability {
			return p, true
		}
	}
	return Permission{}, false
}

// Capabilities are those a process may be given: its own list, or the module's.
func (m *Manifest) Capabilities(process string) []string {
	if p := m.Processes[process]; p.Permissions != nil {
		return *p.Permissions
	}
	out := make([]string, len(m.Permissions))
	for i, p := range m.Permissions {
		out[i] = p.Capability
	}
	return out
}

// Duration reads a duration of the manifest, or gives the default for none.
func Duration(s string, or time.Duration) time.Duration {
	if d, err := time.ParseDuration(s); err == nil {
		return d
	}
	return or
}

// Size reads a size of the manifest, such as 128MB, in bytes, or gives the default for none.
func Size(s string, or int64) int64 {
	for _, u := range []struct {
		suffix string
		n      int64
	}{{"GB", 1 << 30}, {"MB", 1 << 20}, {"KB", 1 << 10}, {"B", 1}} {
		if rest, ok := strings.CutSuffix(s, u.suffix); ok {
			if n, err := strconv.ParseInt(rest, 10, 64); err == nil && n <= (1<<62)/u.n {
				return n * u.n
			}
			return or
		}
	}
	return or
}

func (s *Subscription) String() string { return fmt.Sprintf("%s (wake %v)", s.Type, s.Wake) }
