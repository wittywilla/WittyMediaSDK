// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package gen

import (
	"bytes"
	"flag"
	"os"
	"path/filepath"
	"testing"
)

var update = flag.Bool("update", false, "write the generated files")

// Where the repository keeps each language's files.
var dirs = map[string]string{
	"go":     filepath.Join("..", "ui"),
	"ts":     filepath.Join("..", "..", "kit", "sdui", "gen"),
	"swift":  filepath.Join("..", "..", "kit", "sdui", "gen"),
	"kotlin": filepath.Join("..", "..", "kit", "sdui", "gen"),
}

func TestGeneratedFilesAreCurrent(t *testing.T) {
	for _, lang := range Langs {
		out, err := Generate(lang)
		if err != nil {
			t.Fatalf("%s: %v", lang, err)
		}
		for _, f := range out {
			path := filepath.Join(dirs[lang], f.Name)
			if *update {
				if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
					t.Fatal(err)
				}
				if err := os.WriteFile(path, f.Data, 0o644); err != nil {
					t.Fatal(err)
				}
				continue
			}
			got, err := os.ReadFile(path)
			if err != nil || !bytes.Equal(bytes.ReplaceAll(got, []byte("\r\n"), []byte("\n")), f.Data) {
				t.Errorf("%s is out of date: run go test ./sdui/gen -update", path)
			}
		}
	}
}

func TestUnknownLanguage(t *testing.T) {
	if _, err := Generate("cobol"); err == nil {
		t.Error("no error")
	}
}
