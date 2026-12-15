// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package gen

import (
	"fmt"
	"strings"
)

var kotlinWords = map[string]bool{"when": true, "as": true, "in": true, "is": true, "object": true, "val": true, "var": true, "fun": true, "null": true, "this": true, "typealias": true, "interface": true, "class": true}

func kotlinName(s string) string {
	if kotlinWords[s] {
		return "`" + s + "`"
	}
	return s
}

func kotlinType(t Type) string {
	switch t.Kind {
	case String, Enum:
		return "String"
	case Int:
		return "Int"
	case Int64:
		return "Long"
	case Number:
		return "Double"
	case Bool:
		return "Boolean"
	case Ref:
		return "Sdui" + t.Ref
	case List:
		return "List<" + kotlinType(*t.Elem) + ">"
	case Map:
		return "Map<String, " + kotlinType(*t.Elem) + ">"
	}
	return "JsonElement"
}

func kotlinFields(b *strings.Builder, fs []Field, override string) {
	for _, f := range fs {
		doc := oneLine(f.Doc)
		if f.Type.Kind == Enum {
			doc = strings.TrimSpace(doc + ": " + strings.Join(f.Type.Values, ", "))
		}
		if doc != "" {
			fmt.Fprintf(b, "    /** %s */\n", doc)
		}
		def := "? = null"
		if f.Required {
			def = ""
		}
		fmt.Fprintf(b, "    %sval %s: %s%s,\n", override, kotlinName(f.Name), kotlinType(f.Type), def)
	}
}

// Kotlin is the models of what an app is sent, for Android, with kotlinx.serialization: data
// classes, and sealed interfaces for actions and nodes, so a renderer's when must handle every one.
func Kotlin(m *Model, version int, pkg string) []byte {
	var b strings.Builder
	fmt.Fprintf(&b, `// %s
@file:OptIn(ExperimentalSerializationApi::class)

package %s

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonClassDiscriminator
import kotlinx.serialization.json.JsonElement

/** The version of the contract these types are. */
const val SDUI_VERSION = %d

`, fmt.Sprintf(notice, version), pkg, version)
	data := func(head, tail string, write func()) {
		b.WriteString(head + "(\n")
		write()
		b.WriteString(")" + tail + "\n\n")
	}
	for _, d := range m.Defs {
		if d.Doc != "" {
			fmt.Fprintf(&b, "/** %s */\n", oneLine(d.Doc))
		}
		if len(d.Fields) == 0 {
			fmt.Fprintf(&b, "@Serializable\nclass Sdui%s\n\n", d.Name)
			continue
		}
		data("@Serializable\ndata class Sdui"+d.Name, "", func() { kotlinFields(&b, d.Fields, "") })
	}
	for _, u := range m.Unions {
		fmt.Fprintf(&b, "@Serializable\n@JsonClassDiscriminator(%q)\nsealed interface Sdui%s", u.TagField, u.Name)
		if len(u.Common) > 0 {
			b.WriteString(" {\n")
			for _, f := range u.Common {
				opt := "?"
				if f.Required {
					opt = ""
				}
				fmt.Fprintf(&b, "    val %s: %s%s\n", kotlinName(f.Name), kotlinType(f.Type), opt)
			}
			b.WriteString("}")
		}
		b.WriteString("\n\n")
		for _, c := range u.Cases {
			if c.Doc != "" {
				fmt.Fprintf(&b, "/** %s */\n", oneLine(c.Doc))
			}
			head := fmt.Sprintf("@Serializable\n@SerialName(%q)\n", c.Tag)
			name := "Sdui" + caseName(u, c)
			if len(c.Fields)+len(u.Common) == 0 {
				fmt.Fprintf(&b, "%sdata object %s : Sdui%s\n\n", head, name, u.Name)
				continue
			}
			data(head+"data class "+name, " : Sdui"+u.Name, func() {
				kotlinFields(&b, u.Common, "override ")
				kotlinFields(&b, c.Fields, "")
			})
		}
	}
	return []byte(strings.TrimRight(b.String(), "\n") + "\n")
}
