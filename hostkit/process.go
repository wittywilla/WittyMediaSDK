// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package hostkit

import (
	"bufio"
	"context"
	"crypto/rand"
	"encoding/json/v2"
	"errors"
	"fmt"
	"io"
	mrand "math/rand/v2"
	"net/http"
	"os"
	"os/exec"
	"path/filepath"
	"sync"
	"time"

	"github.com/wittywilla/wittymodule/api/apirt"
	"github.com/wittywilla/wittymodule/api/moduleapi"
	"github.com/wittywilla/wittymodule/witty"
)

// State is what a process is doing.
type State string

const (
	Stopped  State = "stopped"
	Starting State = "starting"
	Running  State = "running"
	Waiting  State = "waiting"  // crashed, and starts again after a pause
	Disabled State = "disabled" // crashed too often
)

// Policy is how the supervisor treats a process. The zero value is the default.
type Policy struct {
	StartTimeout time.Duration // 10s
	IdleStop     time.Duration // 5m; negative never
	StopTimeout  time.Duration // 10s, from being asked to stop to being killed
	HealthEvery  time.Duration // 30s
	BackoffFirst time.Duration // 1s, doubling
	BackoffMax   time.Duration // 5m
	CrashLimit   int           // 5 crashes
	CrashWindow  time.Duration // within 10m
}

func (p Policy) filled() Policy {
	def := func(d *time.Duration, v time.Duration) {
		if *d == 0 {
			*d = v
		}
	}
	def(&p.StartTimeout, 10*time.Second)
	def(&p.IdleStop, 5*time.Minute)
	def(&p.StopTimeout, 10*time.Second)
	def(&p.HealthEvery, 30*time.Second)
	def(&p.BackoffFirst, time.Second)
	def(&p.BackoffMax, 5*time.Minute)
	def(&p.CrashWindow, 10*time.Minute)
	if p.CrashLimit == 0 {
		p.CrashLimit = 5
	}
	return p
}

// ProcessConfig is one process to run.
type ProcessConfig struct {
	Module, Name string
	Command      []string
	Dir          string   // where it runs: the package
	Env          []string // added to the little a process is given
	Socket       string   // where it listens
	HostSocket   string
	Always       bool // kept running, not started by the first call
	Policy       Policy
	// Token makes the process's first token.
	Token func() (string, time.Time)
	// Log gets each line the process prints.
	Log func(line string)
	// Changed is told of each change of state, and why.
	Changed func(s State, why string)
}

// Process runs one program, and starts it again when it fails. It is safe for concurrent use.
type Process struct {
	c ProcessConfig

	mu       sync.Mutex
	state    State
	run      *run
	starting chan struct{} // closed when the start under way ends
	crashes  []time.Time
	retryAt  time.Time
	fails    int
	closed   bool
	inflight int
	used     time.Time
}

// run is one life of the program.
type run struct {
	cmd      *exec.Cmd
	stdin    io.WriteCloser
	secret   string
	http     *http.Client
	done     chan struct{} // closed when it has ended
	stopping bool          // the host asked it to end
	started  time.Time
}

// NewProcess makes a process. Start keeps an always-on one running; any other starts on the
// first call.
func NewProcess(c ProcessConfig) *Process {
	c.Policy = c.Policy.filled()
	if c.Log == nil {
		c.Log = func(string) {}
	}
	if c.Changed == nil {
		c.Changed = func(State, string) {}
	}
	return &Process{c: c, state: Stopped}
}

// State is what the process is doing now.
func (p *Process) State() State {
	p.mu.Lock()
	defer p.mu.Unlock()
	return p.state
}

func (p *Process) set(s State, why string) { // with the lock held
	p.state = s
	go p.c.Changed(s, why)
}

// Lease is the use of a running process for one call. Release it when the call is over.
type Lease struct {
	Module  *moduleapi.Client
	HTTP    *http.Client
	Secret  string
	Release func()
}

// Acquire makes sure the process runs and keeps it from being stopped for idleness until the
// lease is released. Callers that arrive while it starts wait together.
func (p *Process) Acquire(ctx context.Context) (*Lease, error) {
	for {
		p.mu.Lock()
		switch {
		case p.closed:
			p.mu.Unlock()
			return nil, apirt.Problemf(http.StatusServiceUnavailable, "WM5001", "The module is off", "%s/%s", p.c.Module, p.c.Name)
		case p.state == Disabled:
			p.mu.Unlock()
			return nil, apirt.Problemf(http.StatusServiceUnavailable, "WM5003", "The module is turned off after crashing", "%s/%s", p.c.Module, p.c.Name)
		case p.state == Running:
			p.inflight++
			r := p.run
			p.mu.Unlock()
			var once sync.Once
			return &Lease{
				HTTP: r.http, Secret: r.secret,
				Module: &moduleapi.Client{Caller: apirt.Caller{HTTP: r.http, Base: "http://witty-module", Prepare: func(q *http.Request) error {
					q.Header.Set("Authorization", "Bearer "+r.secret)
					return prepare(q)
				}}},
				Release: func() {
					once.Do(func() {
						p.mu.Lock()
						p.inflight--
						p.used = time.Now()
						p.mu.Unlock()
					})
				},
			}, nil
		case p.state == Starting:
			wait := p.starting
			p.mu.Unlock()
			select {
			case <-wait:
			case <-ctx.Done():
				return nil, ctx.Err()
			}
			p.mu.Lock()
			s := p.state
			p.mu.Unlock()
			if s != Running && s != Starting {
				return nil, apirt.Problemf(http.StatusServiceUnavailable, "WM5001", "The module didn't start", "%s/%s: its log says why", p.c.Module, p.c.Name)
			}
		default: // Stopped, or Waiting for its pause to end
			pause := time.Until(p.retryAt)
			if p.state == Waiting && pause > 0 {
				p.mu.Unlock()
				select {
				case <-time.After(pause):
					continue
				case <-ctx.Done():
					return nil, ctx.Err()
				}
			}
			p.starting = make(chan struct{})
			p.set(Starting, "")
			p.mu.Unlock()
			if err := p.start(); err != nil {
				return nil, err
			}
		}
	}
}

// Start starts an always-on process and keeps it running.
func (p *Process) Start() {
	if p.c.Always {
		go p.keep()
	}
}

func (p *Process) keep() {
	if l, err := p.Acquire(context.Background()); err == nil {
		l.Release()
	}
}

func (p *Process) start() error {
	r, err := p.launch()
	if err == nil {
		err = p.ready(r)
	}
	p.mu.Lock()
	defer p.mu.Unlock()
	defer close(p.starting)
	if err == nil && p.closed {
		err = errors.New("the module was turned off while it started")
	}
	if err != nil {
		if r != nil {
			r.stopping = true
			go p.end(r)
		}
		p.crashed(err.Error())
		return apirt.Problemf(http.StatusServiceUnavailable, "WM5001", "The module didn't start", "%s/%s: %v", p.c.Module, p.c.Name, err)
	}
	p.run, p.used = r, time.Now()
	p.set(Running, "")
	go p.watch(r)
	return nil
}

func (p *Process) launch() (*run, error) {
	if len(p.c.Command) == 0 {
		return nil, errors.New("there is no program to run")
	}
	if err := os.MkdirAll(filepath.Dir(p.c.Socket), 0o700); err != nil {
		return nil, err
	}
	os.Remove(p.c.Socket)
	cmd := exec.Command(p.c.Command[0], p.c.Command[1:]...)
	cmd.Dir = p.c.Dir
	cmd.Env = append(baseEnv(), witty.EnvHostSocket+"="+p.c.HostSocket, witty.EnvModuleSocket+"="+p.c.Socket, witty.EnvProcess+"="+p.c.Name)
	cmd.Env = append(cmd.Env, p.c.Env...)
	ownGroup(cmd)
	stdin, err := cmd.StdinPipe()
	if err != nil {
		return nil, err
	}
	out, in, err := os.Pipe()
	if err != nil {
		return nil, err
	}
	cmd.Stdout, cmd.Stderr = in, in
	err = cmd.Start()
	in.Close()
	if err != nil {
		out.Close()
		return nil, err
	}
	go func() {
		defer out.Close()
		lines := bufio.NewReaderSize(out, 64<<10)
		for {
			line, err := lines.ReadSlice('\n') // a longer line comes in pieces
			if len(line) > 0 {
				p.c.Log(string(trimNewline(line)))
			}
			if err != nil && !errors.Is(err, bufio.ErrBufferFull) {
				return
			}
		}
	}()
	r := &run{cmd: cmd, stdin: stdin, secret: rand.Text(), http: witty.SocketClient(p.c.Socket), done: make(chan struct{}), started: time.Now()}
	go func() {
		cmd.Wait()
		close(r.done)
	}()
	boot := witty.Boot{Secret: r.secret}
	if p.c.Token != nil {
		boot.Token, boot.Expires = p.c.Token()
	}
	b, err := json.Marshal(boot)
	if err == nil {
		_, err = stdin.Write(append(b, '\n'))
	}
	return r, err
}

func trimNewline(b []byte) []byte {
	for len(b) > 0 && (b[len(b)-1] == '\n' || b[len(b)-1] == '\r') {
		b = b[:len(b)-1]
	}
	return b
}

// baseEnv is all of the host's environment a process is given: enough to run, and none of the
// host's own settings or secrets.
func baseEnv() []string {
	var out []string
	for _, k := range []string{"PATH", "HOME", "TMPDIR", "TEMP", "TMP", "TZ", "LANG", "SystemRoot", "USERPROFILE", "LOCALAPPDATA", "COMSPEC", "PATHEXT"} {
		if v, ok := os.LookupEnv(k); ok {
			out = append(out, k+"="+v)
		}
	}
	return out
}

func (p *Process) client(r *run) *moduleapi.Client {
	return &moduleapi.Client{Caller: apirt.Caller{HTTP: r.http, Base: "http://witty-module", Prepare: func(q *http.Request) error {
		q.Header.Set("Authorization", "Bearer "+r.secret)
		return nil
	}}}
}

func (p *Process) ready(r *run) error {
	ctx, done := context.WithTimeout(context.Background(), p.c.Policy.StartTimeout)
	defer done()
	var last error
	for {
		h, err := p.client(r).Ready(ctx)
		if err == nil && h.Status != moduleapi.HealthStatusFailing {
			return nil
		}
		if err == nil {
			err = errors.New("it says it is failing: " + h.Note)
		}
		if ctx.Err() == nil {
			last = err
		}
		select {
		case <-r.done:
			return fmt.Errorf("it ended while starting (%s)", r.cmd.ProcessState)
		case <-ctx.Done():
			return fmt.Errorf("it wasn't ready after %s: %w", p.c.Policy.StartTimeout, last)
		case <-time.After(20 * time.Millisecond):
		}
	}
}

// watch looks after a running program until it ends.
func (p *Process) watch(r *run) {
	every := p.c.Policy.HealthEvery
	if idle := p.c.Policy.IdleStop; !p.c.Always && idle > 0 && idle < every {
		every = idle
	}
	tick := time.NewTicker(every)
	defer tick.Stop()
	failed := 0
	for {
		select {
		case <-r.done:
			p.mu.Lock()
			defer p.mu.Unlock()
			if r.stopping || p.run != r {
				return
			}
			p.run = nil
			if time.Since(r.started) > p.c.Policy.CrashWindow {
				p.fails = 0
			}
			p.crashed(fmt.Sprintf("it ended by itself (%s)", r.cmd.ProcessState))
			return
		case <-tick.C:
		}
		ctx, done := context.WithTimeout(context.Background(), 5*time.Second)
		h, err := p.client(r).Health(ctx)
		done()
		if err != nil || h.Status == moduleapi.HealthStatusFailing {
			if failed++; failed >= 3 {
				p.c.Log("the host ended this process: it failed three health checks")
				killGroup(r.cmd)
			}
			continue
		}
		failed = 0
		if p.c.Always || p.c.Policy.IdleStop < 0 || h.Busy {
			continue
		}
		p.mu.Lock()
		if p.run == r && p.inflight == 0 && time.Since(p.used) >= p.c.Policy.IdleStop {
			p.run, r.stopping = nil, true
			p.set(Stopped, "idle")
			p.mu.Unlock()
			p.end(r)
			return
		}
		p.mu.Unlock()
	}
}

// crashed decides what comes after a failure. The lock is held.
func (p *Process) crashed(why string) {
	if p.closed {
		p.set(Stopped, why)
		return
	}
	now := time.Now()
	recent := p.crashes[:0]
	for _, t := range p.crashes {
		if now.Sub(t) < p.c.Policy.CrashWindow {
			recent = append(recent, t)
		}
	}
	p.crashes = append(recent, now)
	if len(p.crashes) >= p.c.Policy.CrashLimit {
		p.set(Disabled, fmt.Sprintf("%s; that was %d times in %s", why, len(p.crashes), p.c.Policy.CrashWindow))
		return
	}
	pause := min(p.c.Policy.BackoffFirst<<min(p.fails, 20), p.c.Policy.BackoffMax)
	pause += time.Duration(mrand.Int64N(int64(pause)/5 + 1)) // so modules don't all start at once
	p.fails++
	p.retryAt = now.Add(pause)
	p.set(Waiting, why)
	if p.c.Always {
		time.AfterFunc(pause, p.keep)
	}
}

// end asks a program to stop, and kills it and everything it started if it doesn't.
func (p *Process) end(r *run) {
	r.stdin.Close()
	terminate(r.cmd)
	select {
	case <-r.done:
	case <-time.After(p.c.Policy.StopTimeout):
		p.c.Log(fmt.Sprintf("the host ended this process: it was still running %s after being asked to stop", p.c.Policy.StopTimeout))
	}
	killGroup(r.cmd)
	<-r.done
	r.http.CloseIdleConnections()
	os.Remove(p.c.Socket)
}

// Stop ends the program and doesn't start it again. It returns when the program has ended.
func (p *Process) Stop() {
	p.mu.Lock()
	p.closed = true
	wait := p.starting
	if p.state != Starting {
		wait = nil
	}
	p.mu.Unlock()
	if wait != nil {
		<-wait
	}
	p.mu.Lock()
	r := p.run
	p.run = nil
	if r != nil {
		r.stopping = true
	}
	p.set(Stopped, "stopped")
	p.mu.Unlock()
	if r != nil {
		p.end(r)
	}
}
