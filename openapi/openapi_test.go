// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package openapi

import (
	"bytes"
	"flag"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

var update = flag.Bool("update", false, "write the generated files")

// The committed SDKs are what the generator makes from the committed schemas.
func TestGeneratedCodeIsUpToDate(t *testing.T) {
	files, err := SDK()
	if err != nil {
		t.Fatal(err)
	}
	for name, want := range files {
		path := filepath.Join("..", filepath.FromSlash(name))
		if *update {
			if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
				t.Fatal(err)
			}
			if err := os.WriteFile(path, want, 0o644); err != nil {
				t.Fatal(err)
			}
			continue
		}
		got, err := os.ReadFile(path)
		if err != nil || !bytes.Equal(bytes.ReplaceAll(got, []byte("\r\n"), []byte("\n")), want) {
			t.Errorf("%s is not what the schemas generate. Run: go test ./openapi -update", name)
		}
	}
}

func doc(op string) string {
	return `{"openapi":"3.1.0","info":{"title":"T","version":"1.0.0"},"paths":{"/a/{id}":{"get":` + op + `}},"components":{"schemas":{"A":{"type":"object","properties":{"x":{"type":"string"}}}}}}`
}

func TestLoadRefusesWhatItWouldLose(t *testing.T) {
	const id = `"parameters":[{"name":"id","in":"path","required":true,"schema":{"type":"string"}}]`
	const ok = `"responses":{"200":{"content":{"application/json":{"schema":{"$ref":"#/components/schemas/A"}}}}}`
	if _, err := Load([]byte(doc(`{"operationId":"a",` + id + `,` + ok + `}`))); err != nil {
		t.Fatal(err)
	}
	for in, want := range map[string]string{
		`[]`:                                  "not an OpenAPI 3.1 document",
		`{"openapi":"3.0.0"}`:                 "not an OpenAPI 3.1 document",
		doc(`{` + id + `,` + ok + `}`):        "operationId",
		doc(`{"operationId":"a",` + ok + `}`): "no parameter for it",
		doc(`{"operationId":"a",` + id + `}`): "responses",
		doc(`{"operationId":"a",` + id + `,"responses":{}}`):                                                        "success answer",
		doc(`{"operationId":"a",` + id + `,"responses":{"200":{"content":{"text/csv":{},"application/json":{}}}}}`): "text/csv",
		strings.Replace(doc(`{"operationId":"a",`+id+`,`+ok+`}`), `{"type":"string"}}}`, `{"oneOf":[]}}}`, 1):       "oneOf",
		strings.Replace(doc(`{"operationId":"a",`+id+`,`+ok+`}`), `schemas/A"`, `schemas/B"`, 1):                    "$ref",
	} {
		if _, err := Load([]byte(in)); err == nil || !strings.Contains(err.Error(), want) {
			t.Errorf("%s: got %v, want %q", in, err, want)
		}
	}
}

func TestNames(t *testing.T) {
	for in, want := range map[string]string{"id": "ID", "disc.analyse": "DiscAnalyse", "If-Match": "IfMatch", "listItems": "ListItems", "video-hls": "VideoHls", "apiUrl": "APIURL"} {
		if got := goName(in); got != want {
			t.Errorf("goName(%q) = %q, want %q", in, got, want)
		}
	}
}
