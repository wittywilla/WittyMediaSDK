// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package gen

import (
	"fmt"
	"sort"

	"github.com/wittywilla/wittymodule/sdui/spec"
)

// KotlinPackage is the package the Kotlin models are written in unless another is asked for.
const KotlinPackage = "com.wittywilla.sdui"

// Langs are what Generate can write.
var Langs = []string{"go", "kotlin", "swift", "ts"}

// Output is one file a generator writes.
type Output struct {
	Name string
	Data []byte
}

// Generate writes one language's files from this version's schemas.
func Generate(lang string) ([]Output, error) {
	doc, err := Parse(spec.DocumentSchema())
	if err != nil {
		return nil, err
	}
	mod, err := Parse(spec.ModuleSchema())
	if err != nil {
		return nil, err
	}
	switch lang {
	case "go":
		src, err := Go(mod, spec.Version)
		return []Output{{"ui_gen.go", src}}, err
	case "ts":
		return []Output{{"document.ts", TypeScriptDocument(doc, spec.Version)}, {"module.ts", TypeScriptModule(mod, spec.Version)}}, nil
	case "swift":
		return []Output{{"SDUIModels.swift", Swift(doc, spec.Version)}}, nil
	case "kotlin":
		return []Output{{"SduiModels.kt", Kotlin(doc, spec.Version, KotlinPackage)}}, nil
	}
	l := append([]string{}, Langs...)
	sort.Strings(l)
	return nil, fmt.Errorf("no generator for %q: there are %v", lang, l)
}
