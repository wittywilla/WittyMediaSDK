// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package jsonschema

import (
	"bytes"
	"encoding/json"
	"strconv"
	"unicode/utf8"
)

// Position finds the line and column of the value at a pointer. Both start at 1, and the column
// counts characters.
func Position(doc []byte, pointer string) (line, col int, ok bool) {
	off, ok := positions(doc)[pointer]
	if !ok {
		return 0, 0, false
	}
	line, col = lineCol(doc, off)
	return line, col, true
}

func lineCol(doc []byte, off int) (line, col int) {
	off = min(max(off, 0), len(doc))
	before := doc[:off]
	line = 1 + bytes.Count(before, []byte{'\n'})
	return line, 1 + utf8.RuneCount(before[bytes.LastIndexByte(before, '\n')+1:])
}

// positions maps every pointer in a document to the offset its value starts at. A document that
// isn't JSON gives what was read before the problem.
func positions(doc []byte) map[string]int {
	out := map[string]int{}
	dec := json.NewDecoder(bytes.NewReader(doc))
	dec.UseNumber()
	// next is where the next token starts: past the space, comma or colon before it.
	next := func() int {
		i := int(dec.InputOffset())
		for i < len(doc) && bytes.IndexByte([]byte(" \t\r\n,:"), doc[i]) >= 0 {
			i++
		}
		return i
	}
	var value func(at string, depth int) bool
	value = func(at string, depth int) bool {
		if depth > maxDepth*4 {
			return false
		}
		out[at] = next()
		tok, err := dec.Token()
		if err != nil {
			return false
		}
		d, ok := tok.(json.Delim)
		if !ok {
			return true
		}
		for i := 0; dec.More(); i++ {
			child := at + "/" + strconv.Itoa(i)
			if d == '{' {
				k, err := dec.Token()
				if err != nil {
					return false
				}
				name, _ := k.(string)
				child = at + "/" + escape(name)
			}
			if !value(child, depth+1) {
				return false
			}
		}
		_, err = dec.Token()
		return err == nil
	}
	value("", 0)
	return out
}
