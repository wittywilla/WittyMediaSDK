// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package manifest

import (
	"encoding/json/jsontext"
	"encoding/json/v2"
	"errors"
	"fmt"
	"io/fs"
	"path"
	"regexp"
	"slices"
	"strings"
	"sync"

	"github.com/wittywilla/wittymodule/api/hostapi"
	"github.com/wittywilla/wittymodule/diag"
	"github.com/wittywilla/wittymodule/jsonschema"
	"github.com/wittywilla/wittymodule/openapi"
	"github.com/wittywilla/wittymodule/schemas"
)

func init() {
	diag.Register(
		diag.Code{Code: "WM1001", Title: "No manifest", Explain: "Every module has a witty.json at its root. It tells a host everything it needs to know before any of the module's code runs.", Fix: "Run the command in the module's folder, or make a module with witty new."},
		diag.Code{Code: "WM1002", Title: "Unreadable JSON", Explain: "The file isn't valid JSON, so nothing in it could be checked.", Fix: "Fix the syntax at the line shown. JSON has no comments and no trailing commas."},
		diag.Code{Code: "WM1003", Title: "Doesn't match the schema", Explain: "The manifest has a field that isn't in its schema, or a value the schema doesn't allow. A host refuses such a module.", Fix: "Compare the field with the schema: witty schema manifest. An editor that reads $schema shows the allowed values as you type."},
		diag.Code{Code: "WM1004", Title: "Missing file", Explain: "The manifest names a file or folder that isn't in the module.", Fix: "Add the file, or correct the path. Paths are relative to witty.json and use forward slashes."},
		diag.Code{Code: "WM1005", Title: "Unknown process", Explain: "A job, scan hook, feature or migration names a process that isn't in processes.", Fix: "Name one of the module's processes, or add it."},
		diag.Code{Code: "WM1006", Title: "Unknown view", Explain: "An entry opens a view that isn't in views.", Fix: "Name one of the module's views, or add it."},
		diag.Code{Code: "WM1007", Title: "Unknown operation", Explain: "An entry calls an operation that isn't in the module's routes document, so picking it would always fail.", Fix: "Use an operationId from the routes document, or add the operation."},
		diag.Code{Code: "WM1008", Title: "Duplicate id", Explain: "Two entries of the same extension point have the same id. Hosts and apps tell entries apart by it.", Fix: "Give each entry an id of its own."},
		diag.Code{Code: "WM1009", Title: "Nothing runs it", Explain: "The manifest declares something only a process can answer, and the module has no process for it.", Fix: "Add a process named main, or remove what needs one."},
		diag.Code{Code: "WM1010", Title: "A job that never runs", Explain: "The job has no schedule, doesn't run at start and can't be started by hand.", Fix: "Give it every, at, atStart or byHand."},
		diag.Code{Code: "WM2002", Title: "Capability not asked for", Explain: "The manifest uses something that needs a capability the module doesn't ask for. The host would refuse it.", Fix: "Add the capability to permissions, with the reason an administrator will read."},
		diag.Code{Code: "WM2004", Title: "Process asks for more than the module", Explain: "A process lists a capability that isn't in the module's permissions, so no administrator was asked for it.", Fix: "Add it to the module's permissions, or take it off the process."},
		diag.Code{Code: "WM2005", Title: "Capability asked for twice", Explain: "The same capability is in permissions more than once, so it isn't clear which reason and limits count.", Fix: "Keep one entry for each capability."},
		diag.Code{Code: "WM3010", Title: "Bad API document", Explain: "A routes document or a feature's contract isn't an OpenAPI 3.1 document the tools can read, so no client can be made from it.", Fix: "Correct what the message names. The routes of the template module show the form."},
		diag.Code{Code: "WM3011", Title: "Route without access rules", Explain: "Every route says who may call it, in x-witty-auth. Without it the host wouldn't know whom to let in.", Fix: `Add "x-witty-auth": "user", "admin" or "ticket" to the operation.`},
		diag.Code{Code: "WM3012", Title: "Unknown event", Explain: "The module subscribes to an event the host doesn't send.", Fix: "Use an event from the Host API's webhooks (witty schema host-api), or <module>.<event> for another module's."},
		diag.Code{Code: "WM7001", Title: "View reaches outside its package", Explain: "The view's page loads a script, style or frame from another address. Views run with a policy that blocks it, so that part would be missing.", Fix: "Put the file in the view's folder and refer to it with a relative path."},
	)
}

var compiled = sync.OnceValues(func() (*jsonschema.Schema, error) {
	c := jsonschema.NewCompiler()
	for _, n := range []string{schemas.Manifest, schemas.Capabilities} {
		if err := c.AddResource(schemas.Base+n, schemas.Must(n)); err != nil {
			return nil, err
		}
	}
	return c.Compile(schemas.Base + schemas.Manifest)
})

// CheckUI checks one of the module's SDUI documents. The SDUI SDK sets it.
var CheckUI func(fsys fs.FS, file string) []diag.Diagnostic

// UnmarshalJSON reads a subscription in either of its forms.
func (s *Subscription) UnmarshalJSON(b []byte) error {
	if b[0] == '"' {
		return json.Unmarshal(b, &s.Type)
	}
	var o struct {
		Type    string `json:"type"`
		Wake    bool   `json:"wake"`
		Process string `json:"process"`
	}
	err := json.Unmarshal(b, &o)
	*s = Subscription(o)
	return err
}

// MarshalJSON writes the shorter form when that says it all.
func (s Subscription) MarshalJSON() ([]byte, error) {
	if !s.Wake && s.Process == "" {
		return json.Marshal(s.Type)
	}
	return json.Marshal(struct {
		Type    string `json:"type"`
		Wake    bool   `json:"wake,omitzero"`
		Process string `json:"process,omitzero"`
	}(s))
}

// Parse reads a manifest and checks it against its schema. The manifest is nil when the list has
// errors.
func Parse(doc []byte) (*Manifest, diag.List) {
	var l diag.List
	s, err := compiled()
	if err != nil {
		panic(err) // the SDK's own schemas, which its tests compile
	}
	errs, err := s.ValidateBytes(doc)
	if err != nil {
		l.Errorf("WM1002", File, "", "", "%v", err)
		return nil, l
	}
	for _, e := range errs {
		l.Add(diag.Diagnostic{Code: "WM1003", File: File, Pointer: e.InstancePointer, Line: e.Line, Col: e.Col, Message: e.Message, Fix: hint(e)})
	}
	if len(l) > 0 {
		return nil, l
	}
	var m Manifest
	if err := json.Unmarshal(doc, &m); err != nil {
		l.Errorf("WM1002", File, "", "", "%v", err)
		return nil, l
	}
	return &m, l
}

func hint(e jsonschema.Error) string {
	switch {
	case e.InstancePointer == "/delivery" || e.InstancePointer == "/minServer":
		return "That is the manifest of module API 6. Module API 7 has one kind of module: see witty schema manifest."
	case strings.HasSuffix(e.InstancePointer, "/capability"):
		return "List the capabilities with: witty schema capabilities."
	case e.Keyword == "additionalProperties" || e.Keyword == "unevaluatedProperties":
		return "Remove it, or check its spelling and where it belongs."
	case e.Keyword == "required":
		return "Add it."
	}
	return ""
}

// checker checks one module.
type checker struct {
	fsys fs.FS
	doc  []byte
	m    *Manifest
	l    diag.List
}

func (c *checker) at(sev diag.Severity, code, pointer, format string, args ...any) {
	d := diag.Diagnostic{Code: code, Severity: sev, File: File, Pointer: pointer, Message: fmt.Sprintf(format, args...)}
	d.Line, d.Col, _ = jsonschema.Position(c.doc, pointer)
	if info, ok := diag.Lookup(code); ok {
		d.Fix = info.Fix
	}
	c.l.Add(d)
}

func (c *checker) err(code, pointer, format string, args ...any) {
	c.at(diag.Error, code, pointer, format, args...)
}

// Check reads and checks the module at the root of fsys. The manifest is nil when it couldn't be
// read or doesn't match its schema; otherwise it is there even when other checks failed.
func Check(fsys fs.FS) (*Manifest, diag.List) {
	doc, err := fs.ReadFile(fsys, File)
	if err != nil {
		info, _ := diag.Lookup("WM1001")
		l := diag.List{}
		if errors.Is(err, fs.ErrNotExist) {
			l.Errorf("WM1001", File, "", info.Fix, "there is no %s here", File)
		} else {
			l.Errorf("WM1001", File, "", info.Fix, "%v", err)
		}
		return nil, l
	}
	m, l := Parse(doc)
	if m == nil {
		return nil, l
	}
	c := &checker{fsys: fsys, doc: doc, m: m, l: l}
	c.permissions()
	ops := c.routes()
	c.views()
	c.extends(ops)
	c.features()
	c.events()
	c.rest()
	c.l.Sort()
	return m, c.l
}

func (c *checker) permissions() {
	seen := map[string]bool{}
	for i, p := range c.m.Permissions {
		if seen[p.Capability] {
			c.err("WM2005", diag.Pointer("permissions", i, "capability"), "%s is asked for twice", p.Capability)
		}
		seen[p.Capability] = true
	}
	for name, p := range c.m.Processes {
		if p.Permissions == nil {
			continue
		}
		for i, capability := range *p.Permissions {
			if !seen[capability] {
				c.err("WM2004", diag.Pointer("processes", name, "permissions", i), "the process %s asks for %s, which the module doesn't", name, capability)
			}
		}
	}
}

func (c *checker) needs(capability, pointer, what string) {
	if _, ok := c.m.Permission(capability); !ok {
		c.err("WM2002", pointer, "%s needs the capability %s", what, capability)
	}
}

func (c *checker) process(name, pointer string) {
	if name == "" {
		if c.m.Main() == "" {
			c.err("WM1009", pointer, "no process of the module answers this")
		}
		return
	}
	if _, ok := c.m.Processes[name]; !ok {
		c.err("WM1005", pointer, "there is no process %q", name)
	}
}

// file checks that a path is there, as a folder or a file.
func (c *checker) file(name, pointer string, folder bool) bool {
	info, err := fs.Stat(c.fsys, path.Clean(name))
	switch {
	case err != nil:
		c.err("WM1004", pointer, "%s isn't in the module", name)
	case info.IsDir() != folder:
		c.err("WM1004", pointer, "%s should be %s", name, map[bool]string{true: "a folder", false: "a file"}[folder])
	default:
		return true
	}
	return false
}

// document reads an API document, or reports why it can't be.
func (c *checker) document(name, pointer string) *openapi.Doc {
	if !c.file(name, pointer, false) {
		return nil
	}
	b, err := fs.ReadFile(c.fsys, path.Clean(name))
	if err == nil {
		var d *openapi.Doc
		if d, err = openapi.Load(b); err == nil {
			return d
		}
	}
	info, _ := diag.Lookup("WM3010")
	c.l.Errorf("WM3010", name, "", info.Fix, "%v", err)
	return nil
}

func (c *checker) routes() map[string]bool {
	if c.m.Routes == "" {
		return nil
	}
	d := c.document(c.m.Routes, "/routes")
	if d == nil {
		return nil
	}
	c.process("", "/routes")
	ops := map[string]bool{}
	info, _ := diag.Lookup("WM3011")
	for _, op := range d.Ops {
		ops[op.ID] = true
		if a, _ := op.Ext["x-witty-auth"].(string); !slices.Contains([]string{"user", "admin", "ticket"}, a) {
			c.l.Errorf("WM3011", c.m.Routes, diag.Pointer("paths", op.Path, strings.ToLower(op.Method)), info.Fix, "%s doesn't say who may call it", op.ID)
		}
	}
	return ops
}

var outside = regexp.MustCompile(`(?i)<(script|link|iframe|img|video|audio|source)\b[^>]*?\b(src|href)\s*=\s*["']?((https?:)?//[^"'\s>]+)`)

func (c *checker) views() {
	for name, v := range c.m.Views {
		at := diag.Pointer("views", name, "root")
		if !c.file(v.Root, at, true) || !c.file(path.Join(v.Root, "index.html"), at, false) {
			continue
		}
		b, err := fs.ReadFile(c.fsys, path.Join(v.Root, "index.html"))
		if err != nil {
			continue
		}
		info, _ := diag.Lookup("WM7001")
		for _, m := range outside.FindAllSubmatch(b, -1) {
			c.l.Errorf("WM7001", path.Join(v.Root, "index.html"), "", info.Fix, "the page loads %s", m[3])
		}
	}
}

func (c *checker) run(r Run, pointer string, ops map[string]bool) {
	switch {
	case r.Call != "":
		if !ops[r.Call] {
			c.err("WM1007", pointer+"/call", "no route has the operationId %q", r.Call)
		}
	case r.View != "":
		c.view(r.View, pointer+"/view")
	}
}

func (c *checker) view(name, pointer string) {
	if _, ok := c.m.Views[name]; !ok {
		c.err("WM1006", pointer, "there is no view %q", name)
	}
}

func (c *checker) extends(ops map[string]bool) {
	e := c.m.Extends
	for point, list := range map[string][]Contribution{"menus": e.Menus, "actions": e.Actions, "playerControls": e.PlayerControls, "setup": e.Setup} {
		seen := map[string]bool{}
		for i, x := range list {
			if seen[x.ID] {
				c.err("WM1008", diag.Pointer("extends", point, i, "id"), "%q is already an entry", x.ID)
			}
			seen[x.ID] = true
			c.run(x.Run, diag.Pointer("extends", point, i, "run"), ops)
		}
	}
	seen := map[string]bool{}
	for i, j := range e.Jobs {
		if seen[j.ID] {
			c.err("WM1008", diag.Pointer("extends", "jobs", i, "id"), "%q is already a job", j.ID)
		}
		seen[j.ID] = true
		c.process(j.Process, diag.Pointer("extends", "jobs", i, "process"))
		if j.Every == "" && j.At == "" && !j.AtStart && !j.ByHand {
			c.err("WM1010", diag.Pointer("extends", "jobs", i), "the job %q never runs", j.ID)
		}
	}
	if e.Scan != nil {
		c.process(e.Scan.Process, "/extends/scan/process")
	}
	for point, list := range map[string][]Opens{"players": e.Players, "readers": e.Readers} {
		for i, x := range list {
			c.view(x.View, diag.Pointer("extends", point, i, "view"))
		}
	}
}

func (c *checker) features() {
	for i, p := range c.m.Provides {
		c.document(p.Contract, diag.Pointer("provides", i, "contract"))
		c.process(p.Process, diag.Pointer("provides", i))
		c.needs("features.provide", diag.Pointer("provides", i), "offering a shared feature")
	}
	for i := range c.m.Uses {
		c.needs("features.use", diag.Pointer("uses", i), "using a shared feature")
	}
}

var hostEvents = sync.OnceValue(func() map[string]bool {
	out := map[string]bool{}
	d, err := openapi.Load(schemas.Must(schemas.HostAPI))
	if err != nil {
		panic(err)
	}
	for _, e := range d.Events {
		out[e.Type] = true
	}
	return out
})

func (c *checker) events() {
	for i, s := range c.m.Events.Subscribe {
		at := diag.Pointer("events", "subscribe", i)
		c.process(s.Process, at)
		first, _, _ := strings.Cut(s.Type, ".")
		if slices.Contains([]string{"library", "user", "playback", "settings", "server"}, first) && !hostEvents()[s.Type] {
			c.err("WM3012", at, "the host doesn't send %s", s.Type)
		}
	}
	if d := c.m.Data; d != nil && d.Personal && !slices.ContainsFunc(c.m.Events.Subscribe, func(s Subscription) bool { return s.Type == hostapi.EventUserDeleted }) {
		c.err("WM3012", "/data/personal", "data about people needs a subscription to %s, to delete it", hostapi.EventUserDeleted)
	}
	for i, e := range c.m.Events.Emit {
		at := diag.Pointer("events", "emit", i)
		c.needs("events.emit", at, "sending events")
		if c.file(e.Schema, at+"/schema", false) {
			b, _ := fs.ReadFile(c.fsys, path.Clean(e.Schema))
			c.schema(e.Schema, b)
		}
	}
}

// schema checks a JSON Schema of the module's.
func (c *checker) schema(name string, b []byte) {
	jc := jsonschema.NewCompiler()
	err := jc.AddResource("module:///"+name, b)
	if err == nil {
		_, err = jc.Compile("module:///" + name)
	}
	if err != nil {
		c.l.Errorf("WM1002", name, "", "Correct the schema.", "%v", err)
	}
}

func (c *checker) rest() {
	for at, name := range map[string]string{"/description": c.m.Description, "/icon": c.m.Icon, "/settings": c.m.Settings} {
		if name != "" && c.file(name, at, false) && at == "/settings" {
			b, _ := fs.ReadFile(c.fsys, path.Clean(name))
			c.schema(name, b)
		}
	}
	if c.m.Locales != "" && c.file(c.m.Locales, "/locales", true) {
		files, _ := fs.Glob(c.fsys, path.Join(c.m.Locales, "*.json"))
		for _, f := range files {
			b, _ := fs.ReadFile(c.fsys, f)
			if !jsontext.Value(b).IsValid() {
				c.l.Errorf("WM1002", f, "", "Correct the JSON.", "not valid JSON")
			}
		}
	}
	for i, pattern := range c.m.UI.Documents {
		files, err := fs.Glob(c.fsys, pattern)
		if err != nil || len(files) == 0 {
			c.err("WM1004", diag.Pointer("ui", "documents", i), "nothing matches %s", pattern)
		}
		for _, f := range files {
			if CheckUI != nil {
				c.l = append(c.l, CheckUI(c.fsys, f)...)
			} else if b, err := fs.ReadFile(c.fsys, f); err != nil || !jsontext.Value(b).IsValid() {
				c.l.Errorf("WM1002", f, "", "Correct the JSON.", "not valid JSON")
			}
		}
	}
	if d := c.m.Data; d != nil {
		if d.Migrations != "" {
			c.process(d.Migrations, "/data/migrations")
		}
		c.needs("data", "/data", "keeping data")
	}
	for name := range c.m.Build {
		c.process(name, diag.Pointer("build", name))
	}
}
