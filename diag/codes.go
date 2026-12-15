// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package diag

import (
	"fmt"
	"slices"
	"strings"
	"sync"
)

// Code is the published description of one diagnostic code: what its page says. Each tool
// registers its codes at init, so `witty explain CODE` and the generated reference docs know every
// code from every tool, and a test can check that each code a tool reports is registered.
type Code struct {
	Code    string `json:"code"`
	Title   string `json:"title"`             // a short name, such as "Unknown capability"
	Explain string `json:"explain"`           // a paragraph: why this is a problem
	Fix     string `json:"fix,omitempty"`     // the usual fix
	Retired bool   `json:"retired,omitempty"` // no tool reports it any more; the number stays reserved
}

var (
	codesMu sync.RWMutex
	codes   = map[string]Code{}
)

// Register adds codes to the registry. Registering a code twice is a bug and panics.
func Register(cs ...Code) {
	codesMu.Lock()
	defer codesMu.Unlock()
	for _, c := range cs {
		if !ValidCode(c.Code) {
			panic("diag: malformed code " + c.Code)
		}
		if _, dup := codes[c.Code]; dup {
			panic("diag: code registered twice: " + c.Code)
		}
		if strings.TrimSpace(c.Title) == "" || strings.TrimSpace(c.Explain) == "" {
			panic(fmt.Sprintf("diag: code %s needs a title and an explanation", c.Code))
		}
		codes[c.Code] = c
	}
}

// Lookup finds a registered code.
func Lookup(code string) (Code, bool) {
	codesMu.RLock()
	defer codesMu.RUnlock()
	c, ok := codes[strings.ToUpper(code)]
	return c, ok
}

// All lists every registered code in order.
func All() []Code {
	codesMu.RLock()
	defer codesMu.RUnlock()
	out := make([]Code, 0, len(codes))
	for _, c := range codes {
		out = append(out, c)
	}
	slices.SortFunc(out, func(a, b Code) int { return strings.Compare(a.Code, b.Code) })
	return out
}
