// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package conformance

import sdui "github.com/wittywilla/wittymodule/sdui/core"

// Resolver answers data sources from canned data, as a fixture's input does.
func (d *Data) Resolver() sdui.Resolver { return canned{d} }

// Answers reports whether the data has an answer to a source, be it an empty one or a failure.
func (d *Data) Answers(req sdui.SourceRequest) bool {
	for i := range d.Sources {
		one := &Data{Sources: d.Sources[i : i+1]}
		if res, err := (canned{one}).Items(req); err != nil || len(res.Items) > 0 {
			return true
		}
		ok := true
		for k, v := range d.Sources[i].Match {
			ok = ok && sameValue(req.Source[k], v)
		}
		if ok {
			return true
		}
	}
	return false
}
