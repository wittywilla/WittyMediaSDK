// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Package hostkit is the host's side of the module system: the tokens modules carry, the
// supervisor that runs their processes, and the module itself as a host sees it (its routes,
// jobs and events). The dev host is built on it, and WittyMediaServer is meant to be, so both
// start, limit and check a module in the same way.
package hostkit

import (
	"context"
	"crypto/hmac"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json/v2"
	"net/http"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/wittywilla/wittymodule/api/apirt"
	"github.com/wittywilla/wittymodule/api/moduleapi"
	"github.com/wittywilla/wittymodule/diag"
)

func init() {
	diag.Register(
		diag.Code{Code: "WM2001", Title: "Not signed in to the host", Explain: "A call came without a token this host made, or with one that has run out or was taken back. Nothing is answered without one.", Fix: "Use the SDK's host client, which carries and renews the token. Without the SDK, send the token from the process's first line of input, and renew it before it runs out."},
		diag.Code{Code: "WM2003", Title: "Capability not granted", Explain: "The call needs a capability this process doesn't have: the manifest doesn't ask for it, the process leaves it out, or an administrator refused it.", Fix: "Ask for it in witty.json, or check GET /v1/grants and do without."},
		diag.Code{Code: "WM5001", Title: "The process didn't start", Explain: "The program ended, or didn't answer that it was ready, before its time was up.", Fix: "Read the module's log, where what it printed is kept. Raise startTimeout if it needs longer."},
		diag.Code{Code: "WM5002", Title: "The process stopped by itself", Explain: "The program ended while the host wanted it running. The host starts it again after a pause that grows each time.", Fix: "Read the module's log for what it printed last."},
		diag.Code{Code: "WM5003", Title: "Turned off after crashing", Explain: "The process crashed five times in ten minutes, so the host stopped starting it.", Fix: "Fix the crash, then turn the module on again."},
	)
}

// How long tokens last.
const (
	ProcessTokenTTL   = 15 * time.Minute
	DelegatedTokenTTL = 5 * time.Minute
)

// Claims are what a token says. Modules treat a token as opaque; only the host reads it.
type Claims struct {
	Module       string           `json:"m"`
	Process      string           `json:"p"`
	Person       moduleapi.Person `json:"u,omitzero"` // whose rights it has, for a delegated token
	Capabilities []string         `json:"c"`
	Expires      time.Time        `json:"e"`
	Generation   int              `json:"g,omitzero"`
}

// Delegated reports whether the token acts for a person, not for the module itself.
func (c Claims) Delegated() bool { return c.Person.ID != 0 }

// Signer makes and reads tokens. Its key lives as long as the host's process, so a restart ends
// every token.
type Signer struct {
	key []byte
	now func() time.Time

	mu         sync.Mutex
	generation map[string]int
}

// NewSigner makes a signer with a new key.
func NewSigner() *Signer {
	key := make([]byte, 32)
	rand.Read(key)
	return &Signer{key: key, now: time.Now, generation: map[string]int{}}
}

func (s *Signer) sum(payload string) string {
	h := hmac.New(sha256.New, s.key)
	h.Write([]byte(payload))
	return base64.RawURLEncoding.EncodeToString(h.Sum(nil))
}

// Mint makes a token that lasts ttl.
func (s *Signer) Mint(c Claims, ttl time.Duration) (token string, expires time.Time) {
	s.mu.Lock()
	c.Generation = s.generation[c.Module]
	s.mu.Unlock()
	c.Expires = s.now().Add(ttl).UTC()
	b, err := json.Marshal(c)
	if err != nil {
		panic(err) // Claims always marshals
	}
	payload := base64.RawURLEncoding.EncodeToString(b)
	return "wtk_" + payload + "." + s.sum(payload), c.Expires
}

// Verify reads a token.
func (s *Signer) Verify(token string) (Claims, error) {
	refuse := func(why string) (Claims, error) {
		return Claims{}, apirt.Problemf(http.StatusUnauthorized, "WM2001", "The token isn't valid", "%s", why)
	}
	payload, sum, ok := strings.Cut(strings.TrimPrefix(token, "wtk_"), ".")
	if !ok || !strings.HasPrefix(token, "wtk_") || !hmac.Equal([]byte(sum), []byte(s.sum(payload))) {
		return refuse("this host didn't make it")
	}
	var c Claims
	b, err := base64.RawURLEncoding.DecodeString(payload)
	if err != nil || json.Unmarshal(b, &c) != nil {
		return refuse("it can't be read")
	}
	if !s.now().Before(c.Expires) {
		return refuse("it has run out")
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	if c.Generation != s.generation[c.Module] {
		return refuse("it was taken back")
	}
	return c, nil
}

// Revoke ends every token of a module: when it is turned off, removed, or its grants change.
func (s *Signer) Revoke(module string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.generation[module]++
}

type claimsKey struct{}

// ClaimsOf is the token a host call came with. Handlers behind Guard always have one.
func ClaimsOf(ctx context.Context) Claims {
	c, _ := ctx.Value(claimsKey{}).(Claims)
	return c
}

// Guard checks every Host API call: the token first, then the operation's capability.
func (s *Signer) Guard(op apirt.Operation, r *http.Request) (*http.Request, error) {
	token, ok := strings.CutPrefix(r.Header.Get("Authorization"), "Bearer ")
	if !ok {
		return r, apirt.Problemf(http.StatusUnauthorized, "WM2001", "A host call needs a token", "there is no Authorization header")
	}
	c, err := s.Verify(token)
	if err != nil {
		return r, err
	}
	r = r.WithContext(context.WithValue(r.Context(), claimsKey{}, c))
	if op.Capability != "" && !slices.Contains(c.Capabilities, op.Capability) {
		return r, apirt.Problemf(http.StatusForbidden, "WM2003", "The module may not do this", "%s needs the capability %s", op.ID, op.Capability).
			WithFix("Ask for " + op.Capability + " in witty.json's permissions.")
	}
	if op.ID == "renewToken" && c.Delegated() {
		return r, apirt.Problemf(http.StatusForbidden, "WM2003", "A person's token can't be renewed", "it lasts as long as the request it came with")
	}
	return r, nil
}
