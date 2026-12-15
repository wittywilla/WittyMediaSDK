// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package hostkit

import (
	"context"
	"encoding/base64"
	"encoding/json/v2"
	"net/http"

	"github.com/wittywilla/wittymodule/api/moduleapi"
	"github.com/wittywilla/wittymodule/witty"
)

// asked is what a call to a module says about who asked.
type asked struct {
	rc    moduleapi.RequestContext
	token string
}

type askedKey struct{}

// With adds who asked, and the token to act for them, to the calls made with the context.
func With(ctx context.Context, rc moduleapi.RequestContext, token string) context.Context {
	return context.WithValue(ctx, askedKey{}, asked{rc, token})
}

// prepare puts it in a request's headers.
func prepare(r *http.Request) error {
	a, ok := r.Context().Value(askedKey{}).(asked)
	r.Header.Del(witty.HeaderToken)
	r.Header.Del(witty.HeaderContext)
	if !ok {
		return nil
	}
	b, err := json.Marshal(a.rc)
	if err != nil {
		return err
	}
	r.Header.Set(witty.HeaderContext, base64.RawURLEncoding.EncodeToString(b))
	if a.token != "" {
		r.Header.Set(witty.HeaderToken, a.token)
	}
	return nil
}
