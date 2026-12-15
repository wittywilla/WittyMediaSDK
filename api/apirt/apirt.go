// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Package apirt is what the generated API packages (hostapi, moduleapi) share: calling an
// operation, answering one, and problems (RFC 9457), which every error is sent as.
package apirt

import (
	"bytes"
	"context"
	"encoding/json/v2"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"strconv"
	"strings"
)

// MaxBody is the most one JSON body may be, in either direction. Anything larger is a stream.
const MaxBody = 8 << 20

// Problem is an error on the wire.
type Problem struct {
	Type   string `json:"type,omitzero"`
	Title  string `json:"title"`
	Status int    `json:"status"`
	Detail string `json:"detail,omitzero"`
	Code   string `json:"code"`         // WM####, or a module's own code
	Fix    string `json:"fix,omitzero"` // what to do about it
}

func (p *Problem) Error() string {
	s := p.Title
	if p.Detail != "" {
		s += ": " + p.Detail
	}
	return fmt.Sprintf("%s (%s, %d)", s, p.Code, p.Status)
}

// Problemf makes a problem.
func Problemf(status int, code, title, format string, args ...any) *Problem {
	return &Problem{Title: title, Status: status, Code: code, Detail: fmt.Sprintf(format, args...)}
}

// WithFix adds what to do about it.
func (p *Problem) WithFix(fix string) *Problem { p.Fix = fix; return p }

// Is reports whether err is a problem with this code.
func Is(err error, code string) bool {
	var p *Problem
	return errors.As(err, &p) && p.Code == code
}

// Status is a problem's HTTP status, or 0 for another kind of error.
func Status(err error) int {
	var p *Problem
	if errors.As(err, &p) {
		return p.Status
	}
	return 0
}

// Operation describes one operation of an API.
type Operation struct {
	ID, Method, Path string
	Capability       string // what the caller's token must carry, or ""
	Since            string // the API minor it came in
	Stream           bool
}

// Pattern is the operation as an http.ServeMux pattern.
func (o Operation) Pattern() string { return o.Method + " " + o.Path }

// Guard decides whether a request may reach an operation, and may add to its context. Its error
// is the answer.
type Guard func(op Operation, r *http.Request) (*http.Request, error)

// Caller makes calls.
type Caller struct {
	HTTP *http.Client
	Base string // http://witty-host
	// Prepare adds to each request: its token, its context.
	Prepare func(*http.Request) error
}

// Do sends a request and returns an answer that worked; its body is the caller's to close. An
// answer that didn't is returned as a *Problem.
func (c *Caller) Do(ctx context.Context, method, path string, query url.Values, header http.Header, body any) (*http.Response, error) {
	var payload io.Reader
	if body != nil {
		b, err := json.Marshal(body)
		if err != nil {
			return nil, fmt.Errorf("%s %s: %w", method, path, err)
		}
		payload = bytes.NewReader(b)
	}
	to := c.Base + path
	if len(query) > 0 {
		to += "?" + query.Encode()
	}
	req, err := http.NewRequestWithContext(ctx, method, to, payload)
	if err != nil {
		return nil, err
	}
	for k, v := range header {
		req.Header[http.CanonicalHeaderKey(k)] = v
	}
	if body != nil {
		req.Header.Set("Content-Type", "application/json")
	}
	if c.Prepare != nil {
		if err := c.Prepare(req); err != nil {
			return nil, err
		}
	}
	res, err := c.HTTP.Do(req)
	if err != nil {
		return nil, err
	}
	if res.StatusCode >= 200 && res.StatusCode < 300 {
		return res, nil
	}
	defer res.Body.Close()
	p := &Problem{}
	b, _ := io.ReadAll(io.LimitReader(res.Body, 64<<10))
	if !strings.HasPrefix(res.Header.Get("Content-Type"), "application/problem+json") || json.Unmarshal(b, p) != nil || p.Code == "" {
		p = Problemf(res.StatusCode, "WM3000", "The other side failed without saying why", "%s %s: %s %s", method, path, res.Status, bytes.TrimSpace(b[:min(len(b), 200)]))
	}
	p.Status = res.StatusCode
	return nil, p
}

// JSON sends a request and reads its JSON answer into out, which may be nil.
func (c *Caller) JSON(ctx context.Context, method, path string, query url.Values, header http.Header, body, out any) error {
	res, err := c.Do(ctx, method, path, query, header, body)
	if err != nil {
		return err
	}
	defer res.Body.Close()
	if out == nil {
		_, err = io.Copy(io.Discard, io.LimitReader(res.Body, MaxBody))
		return err
	}
	b, err := io.ReadAll(io.LimitReader(res.Body, MaxBody+1))
	if err != nil {
		return err
	}
	if len(b) > MaxBody {
		return fmt.Errorf("%s %s: the answer is over %d MB", method, path, MaxBody>>20)
	}
	if err := json.Unmarshal(b, out); err != nil {
		return fmt.Errorf("%s %s: the answer doesn't match the contract: %w", method, path, err)
	}
	return nil
}

// ReadJSON reads a request's body.
func ReadJSON(w http.ResponseWriter, r *http.Request, into any) error {
	b, err := io.ReadAll(http.MaxBytesReader(w, r.Body, MaxBody))
	if err != nil {
		var big *http.MaxBytesError
		if errors.As(err, &big) {
			return Problemf(http.StatusRequestEntityTooLarge, "WM3003", "The request is too large", "at most %d MB", MaxBody>>20)
		}
		return Problemf(http.StatusBadRequest, "WM3002", "The request could not be read", "%v", err)
	}
	if err := json.Unmarshal(b, into); err != nil {
		return Problemf(http.StatusBadRequest, "WM3002", "The request doesn't match the contract", "%v", err)
	}
	return nil
}

// WriteJSON answers with JSON, or with nothing when v is nil.
func WriteJSON(w http.ResponseWriter, status int, v any) {
	if v == nil {
		w.WriteHeader(status)
		return
	}
	b, err := json.Marshal(v)
	if err != nil {
		WriteError(w, fmt.Errorf("writing the answer: %w", err))
		return
	}
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	w.Write(b)
}

// WriteError answers with a problem. An error that isn't one is sent as an internal error that
// doesn't say what happened: log it where it happened.
func WriteError(w http.ResponseWriter, err error) {
	var p *Problem
	if !errors.As(err, &p) {
		p = &Problem{Title: "Something went wrong", Status: http.StatusInternalServerError, Code: "WM3004", Fix: "Look in the log of the process that answered."}
	}
	if p.Status < 400 || p.Status > 599 {
		q := *p
		q.Status, p = http.StatusInternalServerError, &q
	}
	b, _ := json.Marshal(p)
	w.Header().Set("Content-Type", "application/problem+json")
	w.Header().Set("Cache-Control", "no-store")
	w.WriteHeader(p.Status)
	w.Write(b)
}

// Int reads a number from a path, a query or a header.
func Int(name, s string) (int64, error) {
	n, err := strconv.ParseInt(s, 10, 64)
	if err != nil {
		return 0, Problemf(http.StatusBadRequest, "WM3002", "The request doesn't match the contract", "%s must be a whole number", name)
	}
	return n, nil
}

// Float reads a number from a query or a header.
func Float(name, s string) (float64, error) {
	n, err := strconv.ParseFloat(s, 64)
	if err != nil {
		return 0, Problemf(http.StatusBadRequest, "WM3002", "The request doesn't match the contract", "%s must be a number", name)
	}
	return n, nil
}

// Missing is the answer to a request without a parameter it needs.
func Missing(name string) error {
	return Problemf(http.StatusBadRequest, "WM3002", "The request doesn't match the contract", "%s is missing", name)
}

// NotAnswered is the answer of an operation a module doesn't have.
func NotAnswered(op string) error {
	return Problemf(http.StatusNotImplemented, "WM3001", "Not answered here", "nothing answers %s", op)
}
