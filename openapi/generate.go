// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package openapi

import (
	"fmt"

	"github.com/wittywilla/wittymodule/schemas"
)

// SDK generates every file of the SDKs that comes from the schemas, by its path in this
// repository. `witty gen` writes them, and a test checks that what is committed is the same.
func SDK() (map[string][]byte, error) {
	out := map[string][]byte{}
	for _, one := range []struct{ doc, pkg, client, ts string }{
		{schemas.HostAPI, "hostapi", "HostClient", "host-api.ts"},
		{schemas.ModuleAPI, "moduleapi", "ModuleClient", "module-api.ts"},
	} {
		d, err := Load(schemas.Must(one.doc))
		if err != nil {
			return nil, fmt.Errorf("schemas/%s: %w", one.doc, err)
		}
		src, err := Go(d, one.pkg, "schemas/"+one.doc)
		if err != nil {
			return nil, fmt.Errorf("schemas/%s: %w", one.doc, err)
		}
		out["api/"+one.pkg+"/"+one.pkg+".gen.go"] = src
		out["sdk/ts/src/gen/"+one.ts] = TS(d, one.client, "schemas/"+one.doc)
	}
	return out, nil
}
