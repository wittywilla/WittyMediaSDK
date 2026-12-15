// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Package schemas holds the published contract of the module system: the manifest's JSON Schema,
// the Host API and Module API as OpenAPI 3.1, the view bridge and the capability catalogue. They
// are the source of truth. The Go and TypeScript SDKs are generated from them (package openapi),
// and every tool checks against them. A published version is never changed in a way that breaks
// what used it: within API 7 a schema only gains optional parts (a golden test checks this).
package schemas

import "embed"

// FS holds every schema, at <api major>/<name>.json.
//
//go:embed 7/*.json
var FS embed.FS

// API is the module API this SDK is for: its major version and newest minor.
const (
	API      = "7.0"
	APIMajor = 7
)

// Names of the documents of API 7.
const (
	Manifest     = "7/manifest.json"
	Capabilities = "7/capabilities.json"
	HostAPI      = "7/host-api.json"
	ModuleAPI    = "7/module-api.json"
	ViewBridge   = "7/view-bridge.json"
)

// Base is where they are published; a document's $id is Base plus its name.
const Base = "https://schemas.wittymediaserver.com/module/"

// Read returns one document by its short name ("manifest", "host-api"…) or its path in FS.
func Read(name string) ([]byte, error) {
	if b, err := FS.ReadFile(name); err == nil {
		return b, nil
	}
	return FS.ReadFile("7/" + name + ".json")
}

// Must is Read for a name known to exist.
func Must(name string) []byte {
	b, err := Read(name)
	if err != nil {
		panic(err)
	}
	return b
}
