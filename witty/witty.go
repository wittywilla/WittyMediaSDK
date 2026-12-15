// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Package witty is the Go SDK for module processes. A module says what it answers and calls Run:
//
//	func main() {
//		witty.Run(witty.Module{
//			Routes: func(mux *http.ServeMux) { mux.HandleFunc("GET /hello", hello) },
//			Jobs:   map[string]witty.JobFunc{"tidy": tidy},
//		})
//	}
//
// Run listens on the socket the host gives it, answers the Module API, keeps the process's token
// fresh, and stops when the host says so. Inside a handler, Host(ctx) calls the host for the
// person who asked, and Who(ctx) says who that is.
package witty

import (
	"bufio"
	"context"
	"crypto/subtle"
	"encoding/base64"
	"encoding/json/jsontext"
	"encoding/json/v2"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"os"
	"os/signal"
	"runtime/debug"
	"strings"
	"sync"
	"syscall"
	"time"

	"github.com/wittywilla/wittymodule/api/apirt"
	"github.com/wittywilla/wittymodule/api/hostapi"
	"github.com/wittywilla/wittymodule/api/moduleapi"
)

// The environment a host starts a process with, and the headers of its calls.
const (
	EnvHostSocket   = "WITTY_HOST_SOCKET"   // where the Host API is
	EnvModuleSocket = "WITTY_MODULE_SOCKET" // where this process listens
	EnvProcess      = "WITTY_PROCESS"       // which of the manifest's processes it is
	EnvData         = "WITTY_DATA"          // the module's data folder, with the data capability

	HeaderContext = "Witty-Context" // who asked, as base64url JSON (moduleapi.RequestContext)
	HeaderToken   = "Witty-Token"   // the token for host calls made while answering
)

// Boot is the line of JSON a host writes to a process's standard input when it starts it. The
// input then stays open: when it closes, the host is gone and the process stops.
type Boot struct {
	Token   string    `json:"token"`   // the process token for the Host API
	Expires time.Time `json:"expires"` // when to have renewed it by
	Secret  string    `json:"secret"`  // what the host's own calls carry, so nobody else's are answered
}

type (
	// JobFunc runs a job. Progress is reported with Progress.
	JobFunc func(ctx context.Context, run moduleapi.JobRun) error
	// SourceFunc gives an SDUI source its data.
	SourceFunc func(ctx context.Context, q moduleapi.SourceRequest) (moduleapi.SourceAnswer, error)
	// EventFunc handles an event. An error has the host send it again later.
	EventFunc func(ctx context.Context, e moduleapi.Event) error
	// FeatureFunc answers one call of a shared feature.
	FeatureFunc func(ctx context.Context, body jsontext.Value) (any, error)
)

// Module is what a process answers. Every part is optional.
type Module struct {
	// Routes adds the module's own HTTP routes, those of its routes document.
	Routes func(mux *http.ServeMux)
	// Start runs once, before the process is ready. The context ends when the process stops.
	Start func(ctx context.Context) error
	// Stop runs last, with a few seconds to finish in.
	Stop func(ctx context.Context) error
	// Busy says work is going on that nobody is waiting for, so it isn't stopped for being idle.
	Busy func() bool

	Jobs     map[string]JobFunc
	Sources  map[string]SourceFunc
	Events   map[string]EventFunc
	Features map[string]FeatureFunc // by "<feature>/<call>"

	Identify func(context.Context, moduleapi.Identify) (moduleapi.Identified, error)
	Describe func(context.Context, moduleapi.Describe) (moduleapi.Described, error)

	Install   func(context.Context, moduleapi.Install) error
	Upgrade   func(context.Context, moduleapi.Upgrade) error
	Migrate   func(context.Context, moduleapi.Migrate) error
	Enable    func(context.Context) error
	Disable   func(context.Context) error
	Quiesce   func(context.Context) error
	Backup    func(context.Context) (moduleapi.BackupPrepared, error)
	Restore   func(context.Context) error
	Uninstall func(context.Context, moduleapi.Uninstall) error
	Export    func(ctx context.Context, w io.Writer) error // writes a zip
}

// Run answers the host until it says stop, then exits the process.
func Run(m Module) {
	slog.SetDefault(slog.New(slog.NewJSONHandler(os.Stderr, nil)))
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()
	if err := Serve(ctx, m, os.Stdin); err != nil {
		slog.Error("the module stopped", "error", err)
		os.Exit(1)
	}
}

// Serve is Run for a program that has more to do: it returns when the context ends or input (the
// host's end of standard input) closes.
func Serve(ctx context.Context, m Module, input io.Reader) error {
	socket, host := os.Getenv(EnvModuleSocket), os.Getenv(EnvHostSocket)
	if socket == "" || host == "" {
		return errors.New("this is a WittyMediaServer module, and a host starts it. To run it here: witty dev")
	}
	in := bufio.NewReader(input)
	line, err := in.ReadBytes('\n')
	if err != nil {
		return fmt.Errorf("the host didn't say how to start: %w", err)
	}
	var boot Boot
	if err := json.Unmarshal(line, &boot); err != nil || boot.Secret == "" {
		return fmt.Errorf("the host's first line isn't one this SDK knows: %w", err)
	}
	ctx, cancel := context.WithCancel(ctx)
	defer cancel()
	go func() {
		io.Copy(io.Discard, in)
		cancel()
	}()

	s := newServer(m, NewHost(host, boot.Token, boot.Expires), boot.Secret)
	ctx = context.WithValue(ctx, hostKey{}, s.host)
	if m.Start != nil {
		if err := m.Start(ctx); err != nil {
			return fmt.Errorf("starting: %w", err)
		}
	}
	os.Remove(socket)
	l, err := net.Listen("unix", socket)
	if err != nil {
		return err
	}
	srv := &http.Server{Handler: s, ReadHeaderTimeout: 10 * time.Second, BaseContext: func(net.Listener) context.Context { return ctx }}
	failed := make(chan error, 1)
	go func() { failed <- srv.Serve(l) }()
	select {
	case err := <-failed:
		return err
	case <-ctx.Done():
	}
	last, done := context.WithTimeout(context.WithoutCancel(ctx), 8*time.Second)
	defer done()
	srv.Shutdown(last)
	if m.Stop != nil {
		return m.Stop(last)
	}
	return nil
}

// NewHost makes a client of the Host API on a socket, which keeps its token fresh. A process
// uses Host(ctx) instead; this is for hosts, tests and other tools.
func NewHost(socket, token string, expires time.Time) *hostapi.Client {
	t := &tokens{token: token, expires: expires}
	c := &hostapi.Client{Caller: apirt.Caller{Base: "http://witty-host", HTTP: SocketClient(socket)}}
	t.client = c
	c.Prepare = func(r *http.Request) error {
		if d, ok := r.Context().Value(delegatedKey{}).(string); ok && d != "" {
			r.Header.Set("Authorization", "Bearer "+d)
			return nil
		}
		tok, err := t.current(r.Context(), r.URL.Path == hostapi.Operations["renewToken"].Path)
		if err != nil {
			return err
		}
		r.Header.Set("Authorization", "Bearer "+tok)
		return nil
	}
	return c
}

// SocketClient is an HTTP client whose every request goes to a Unix socket.
func SocketClient(socket string) *http.Client {
	return &http.Client{Transport: &http.Transport{
		DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
			var d net.Dialer
			return d.DialContext(ctx, "unix", socket)
		},
		MaxIdleConnsPerHost: 16, IdleConnTimeout: time.Minute,
	}, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
}

// tokens renews the process token when less than a minute of it is left.
type tokens struct {
	mu      sync.Mutex
	token   string
	expires time.Time
	client  *hostapi.Client
}

func (t *tokens) current(ctx context.Context, renewing bool) (string, error) {
	if renewing { // called from inside the renewal below, which holds the lock
		return t.token, nil
	}
	t.mu.Lock()
	defer t.mu.Unlock()
	if !t.expires.IsZero() && time.Until(t.expires) < time.Minute {
		// Not the caller's deadline: everyone else waits for this token too.
		ctx, done := context.WithTimeout(context.WithoutCancel(ctx), 10*time.Second)
		defer done()
		n, err := t.client.RenewToken(context.WithValue(ctx, delegatedKey{}, ""))
		if err != nil {
			return "", fmt.Errorf("renewing the process token: %w", err)
		}
		t.token, t.expires = n.Token, n.Expires
	}
	return t.token, nil
}

type (
	hostKey      struct{}
	delegatedKey struct{}
	whoKey       struct{}
)

// Host is the host, as the person whose request the context belongs to, or as the module itself
// in a job, an event or Start.
func Host(ctx context.Context) *hostapi.Client {
	h, _ := ctx.Value(hostKey{}).(*hostapi.Client)
	if h == nil {
		panic("witty.Host: the context is not from a module's handler")
	}
	return h
}

// AsModule is the context without its person: host calls made with it are the module's own,
// with everything it was granted. Don't answer a person with what it finds unless they may see it.
func AsModule(ctx context.Context) context.Context {
	return context.WithValue(ctx, delegatedKey{}, "")
}

// Who is the person a request is for. False for a job, an event or a route anyone may call.
func Who(ctx context.Context) (moduleapi.Person, bool) {
	c, _ := ctx.Value(whoKey{}).(moduleapi.RequestContext)
	return c.Person, c.Person.ID != 0
}

// Progress reports how far a job has got, from 0 to 1.
func Progress(ctx context.Context, run moduleapi.JobRun, done float64, note string) error {
	return Host(ctx).JobProgress(AsModule(ctx), hostapi.Progress{Run: run.Run, Done: done, Note: note})
}

// Data is the module's data folder, or "" without the data capability.
func Data() string { return os.Getenv(EnvData) }

// Error answers a request with a problem: a status, a code of the module's own, and what
// happened in plain words.
func Error(status int, code, title string) error {
	return &apirt.Problem{Status: status, Code: code, Title: title}
}

// Handle makes a route's handler from a function that returns what to answer as JSON. A nil
// answer is 204; an error made with Error is sent as it is, and any other is logged and hidden.
func Handle(f func(r *http.Request) (any, error)) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		v, err := f(r)
		if err != nil {
			if apirt.Status(err) == 0 {
				slog.ErrorContext(r.Context(), "a route failed", "route", r.Pattern, "error", err)
			}
			apirt.WriteError(w, err)
			return
		}
		if v == nil {
			w.WriteHeader(http.StatusNoContent)
			return
		}
		apirt.WriteJSON(w, http.StatusOK, v)
	}
}

// Read reads a request's JSON body, with a problem for one that doesn't fit.
func Read[T any](r *http.Request) (T, error) {
	var v T
	return v, apirt.ReadJSON(nil, r, &v)
}

// server answers the Module API from a Module.
type server struct {
	moduleapi.Unimplemented
	m      Module
	host   *hostapi.Client
	secret string
	api    http.Handler
	routes *http.ServeMux
	seen   recent
}

func newServer(m Module, host *hostapi.Client, secret string) *server {
	s := &server{m: m, host: host, secret: secret, routes: http.NewServeMux()}
	s.api = moduleapi.Handler(s, func(_ apirt.Operation, r *http.Request) (*http.Request, error) { return r, nil })
	if m.Routes != nil {
		m.Routes(s.routes)
	}
	return s
}

func (s *server) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	if subtle.ConstantTimeCompare([]byte(r.Header.Get("Authorization")), []byte("Bearer "+s.secret)) != 1 {
		apirt.WriteError(w, apirt.Problemf(http.StatusUnauthorized, "WM2001", "Only the host may call a module", "the call doesn't carry the host's secret"))
		return
	}
	r.Header.Del("Authorization")
	defer func() {
		if e := recover(); e == http.ErrAbortHandler {
			panic(e) // how a handler cuts an answer short
		} else if e != nil {
			slog.Error("a handler panicked", "path", r.URL.Path, "panic", fmt.Sprint(e), "stack", string(debug.Stack()))
			apirt.WriteError(w, errors.New("panic"))
		}
	}()
	ctx := context.WithValue(r.Context(), hostKey{}, s.host)
	if h := r.Header.Get(HeaderContext); h != "" {
		var c moduleapi.RequestContext
		b, err := base64.RawURLEncoding.DecodeString(h)
		if err != nil || json.Unmarshal(b, &c) != nil {
			apirt.WriteError(w, apirt.Problemf(http.StatusBadRequest, "WM3002", "The request doesn't match the contract", "%s isn't readable", HeaderContext))
			return
		}
		ctx = context.WithValue(ctx, whoKey{}, c)
		if !c.Deadline.IsZero() {
			var done context.CancelFunc
			ctx, done = context.WithDeadline(ctx, c.Deadline)
			defer done()
		}
	}
	ctx = context.WithValue(ctx, delegatedKey{}, r.Header.Get(HeaderToken))
	r.Header.Del(HeaderToken)
	r = r.WithContext(ctx)
	if strings.HasPrefix(r.URL.Path, "/http/") {
		http.StripPrefix("/http", s.routes).ServeHTTP(w, r)
		return
	}
	s.api.ServeHTTP(w, r)
}

func (s *server) Ready(context.Context) (moduleapi.Health, error) { return s.Health(nil) }
func (s *server) Health(context.Context) (moduleapi.Health, error) {
	return moduleapi.Health{Status: moduleapi.HealthStatusOk, Busy: s.m.Busy != nil && s.m.Busy()}, nil
}

func (s *server) RunJob(ctx context.Context, id string, run moduleapi.JobRun) (moduleapi.JobResult, error) {
	f, ok := s.m.Jobs[id]
	if !ok {
		return moduleapi.JobResult{}, apirt.NotAnswered("the job " + id)
	}
	return moduleapi.JobResult{}, visible(f(ctx, run))
}

func (s *server) UiSource(ctx context.Context, source string, q moduleapi.SourceRequest) (moduleapi.SourceAnswer, error) {
	f, ok := s.m.Sources[source]
	if !ok {
		return moduleapi.SourceAnswer{}, apirt.NotAnswered("the source " + source)
	}
	a, err := f(ctx, q)
	return a, visible(err)
}

func (s *server) DeliverEvent(ctx context.Context, e moduleapi.Event) error {
	f, ok := s.m.Events[e.Type]
	if !ok {
		return apirt.NotAnswered("the event " + e.Type)
	}
	if s.seen.has(e.ID) {
		return nil
	}
	if err := f(ctx, e); err != nil {
		return visible(err)
	}
	s.seen.add(e.ID)
	return nil
}

func (s *server) AnswerFeature(ctx context.Context, name, call string, body moduleapi.FeatureCall) (moduleapi.FeatureAnswer, error) {
	f, ok := s.m.Features[name+"/"+call]
	if !ok {
		return nil, apirt.NotAnswered("the feature call " + name + "/" + call)
	}
	v, err := f(ctx, body)
	if err != nil {
		return nil, visible(err)
	}
	return json.Marshal(v)
}

func (s *server) ScanIdentify(ctx context.Context, q moduleapi.Identify) (moduleapi.Identified, error) {
	if s.m.Identify == nil {
		return s.Unimplemented.ScanIdentify(ctx, q)
	}
	a, err := s.m.Identify(ctx, q)
	return a, visible(err)
}

func (s *server) ScanDescribe(ctx context.Context, q moduleapi.Describe) (moduleapi.Described, error) {
	if s.m.Describe == nil {
		return s.Unimplemented.ScanDescribe(ctx, q)
	}
	a, err := s.m.Describe(ctx, q)
	return a, visible(err)
}

// A lifecycle call a module doesn't handle has nothing to do, which is an answer.
func (s *server) LifecycleInstall(ctx context.Context, q moduleapi.Install) error {
	return with(ctx, s.m.Install, q)
}
func (s *server) LifecycleUpgrade(ctx context.Context, q moduleapi.Upgrade) error {
	return with(ctx, s.m.Upgrade, q)
}
func (s *server) LifecycleUninstall(ctx context.Context, q moduleapi.Uninstall) error {
	return with(ctx, s.m.Uninstall, q)
}
func (s *server) LifecycleEnable(ctx context.Context) error  { return plain(ctx, s.m.Enable) }
func (s *server) LifecycleDisable(ctx context.Context) error { return plain(ctx, s.m.Disable) }
func (s *server) LifecycleQuiesce(ctx context.Context) error { return plain(ctx, s.m.Quiesce) }
func (s *server) LifecycleRestore(ctx context.Context) error { return plain(ctx, s.m.Restore) }

// A migration must be handled: silence would leave old data looking new.
func (s *server) LifecycleMigrate(ctx context.Context, q moduleapi.Migrate) error {
	if s.m.Migrate == nil {
		return s.Unimplemented.LifecycleMigrate(ctx, q)
	}
	return visible(s.m.Migrate(ctx, q))
}

func (s *server) LifecycleBackup(ctx context.Context) (moduleapi.BackupPrepared, error) {
	if s.m.Backup == nil {
		return moduleapi.BackupPrepared{}, nil
	}
	a, err := s.m.Backup(ctx)
	return a, visible(err)
}

func (s *server) LifecycleExport(w http.ResponseWriter, r *http.Request) error {
	if s.m.Export == nil {
		return s.Unimplemented.LifecycleExport(w, r)
	}
	w.Header().Set("Content-Type", "application/zip")
	if err := s.m.Export(r.Context(), w); err != nil {
		slog.Error("the export failed", "error", err)
		panic(http.ErrAbortHandler) // the status is sent already: a cut answer is the only way to say so
	}
	return nil
}

func with[T any](ctx context.Context, f func(context.Context, T) error, q T) error {
	if f == nil {
		return nil
	}
	return visible(f(ctx, q))
}

func plain(ctx context.Context, f func(context.Context) error) error {
	if f == nil {
		return nil
	}
	return visible(f(ctx))
}

// visible tells the host why something failed: these answers go to its log and the
// administrator, never to whoever is using a page.
func visible(err error) error {
	if err == nil || apirt.Status(err) != 0 {
		return err
	}
	return apirt.Problemf(http.StatusInternalServerError, "WM3004", "The module failed", "%v", err)
}

// recent remembers the last events handled, as each may come more than once.
type recent struct {
	mu   sync.Mutex
	ids  map[string]bool
	ring [1024]string
	next int
}

func (r *recent) has(id string) bool {
	r.mu.Lock()
	defer r.mu.Unlock()
	return r.ids[id]
}

func (r *recent) add(id string) {
	r.mu.Lock()
	defer r.mu.Unlock()
	if r.ids == nil {
		r.ids = map[string]bool{}
	}
	delete(r.ids, r.ring[r.next])
	r.ring[r.next], r.ids[id] = id, true
	r.next = (r.next + 1) % len(r.ring)
}
