// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package gen

import (
	"fmt"
	"strings"
)

var swiftWords = map[string]bool{"default": true, "in": true, "as": true, "where": true, "repeat": true, "case": true, "extension": true, "operator": true, "switch": true, "is": true, "self": true, "init": true, "for": true, "return": true, "class": true, "struct": true, "enum": true, "protocol": true}

func swiftName(s string) string {
	if swiftWords[s] {
		return "`" + s + "`"
	}
	return s
}

func swiftType(t Type) string {
	switch t.Kind {
	case String, Enum:
		return "String"
	case Int, Int64:
		return "Int"
	case Number:
		return "Double"
	case Bool:
		return "Bool"
	case Ref:
		return t.Ref
	case List:
		return "[" + swiftType(*t.Elem) + "]"
	case Map:
		return "[String: " + swiftType(*t.Elem) + "]"
	}
	return "JSONValue"
}

func swiftFields(b *strings.Builder, fs []Field, in string) {
	for _, f := range fs {
		doc := oneLine(f.Doc)
		if f.Type.Kind == Enum {
			doc = strings.TrimSpace(doc + ": " + strings.Join(f.Type.Values, ", "))
		}
		if doc != "" {
			fmt.Fprintf(b, "%s/// %s\n", in, doc)
		}
		opt := "?"
		if f.Required {
			opt = ""
		}
		fmt.Fprintf(b, "%spublic var %s: %s%s\n", in, swiftName(f.Name), swiftType(f.Type), opt)
	}
}

const swiftHead = `import Foundation

/// SDUI is the server-driven UI contract: what an app is sent, as types.
public enum SDUI {
  /// The version of the contract these types are.
  public static let version = %d
}

extension SDUI {
/// A JSON value whose type the contract leaves open (a control's value, a command's parameters).
public enum JSONValue: Codable, Hashable, Sendable {
  case null, bool(Bool), int(Int), double(Double), string(String), array([JSONValue]), object([String: JSONValue])
  public init(from decoder: Decoder) throws {
    let c = try decoder.singleValueContainer()
    if c.decodeNil() { self = .null }
    else if let v = try? c.decode(Bool.self) { self = .bool(v) }
    else if let v = try? c.decode(Int.self) { self = .int(v) }
    else if let v = try? c.decode(Double.self) { self = .double(v) }
    else if let v = try? c.decode(String.self) { self = .string(v) }
    else if let v = try? c.decode([JSONValue].self) { self = .array(v) }
    else { self = .object(try c.decode([String: JSONValue].self)) }
  }
  public func encode(to encoder: Encoder) throws {
    var c = encoder.singleValueContainer()
    switch self {
    case .null: try c.encodeNil()
    case .bool(let v): try c.encode(v)
    case .int(let v): try c.encode(v)
    case .double(let v): try c.encode(v)
    case .string(let v): try c.encode(v)
    case .array(let v): try c.encode(v)
    case .object(let v): try c.encode(v)
    }
  }
}

`

// Swift is the models of what an app is sent, for Apple platforms: Codable structs, and enums with
// a case per action type and per component, so a renderer's switch must handle every one.
func Swift(m *Model, version int) []byte {
	var b strings.Builder
	b.WriteString("// " + fmt.Sprintf(notice, version) + "\n")
	fmt.Fprintf(&b, swiftHead, version)
	for _, d := range m.Defs {
		if d.Doc != "" {
			fmt.Fprintf(&b, "/// %s\n", oneLine(d.Doc))
		}
		fmt.Fprintf(&b, "public struct %s: Codable, Hashable, Sendable {\n", d.Name)
		swiftFields(&b, d.Fields, "  ")
		b.WriteString("}\n\n")
	}
	for _, u := range m.Unions {
		// What differs between the cases is an enum; what they share is the struct around it.
		kind := u.Name
		if len(u.Common) > 0 {
			kind = u.Name + "Content"
		}
		if len(u.Common) > 0 {
			fmt.Fprintf(&b, "public struct %s: Codable, Hashable, Sendable {\n  public var content: %s\n", u.Name, kind)
			swiftFields(&b, u.Common, "  ")
			b.WriteString("  private enum CodingKeys: String, CodingKey { case ")
			var ks []string
			for _, f := range u.Common {
				ks = append(ks, swiftName(f.Name))
			}
			b.WriteString(strings.Join(ks, ", ") + " }\n  public init(from decoder: Decoder) throws {\n    content = try " + kind + "(from: decoder)\n    let c = try decoder.container(keyedBy: CodingKeys.self)\n")
			for _, f := range u.Common {
				how := "decodeIfPresent"
				if f.Required {
					how = "decode"
				}
				fmt.Fprintf(&b, "    %s = try c.%s(%s.self, forKey: .%s)\n", swiftName(f.Name), how, swiftType(f.Type), swiftName(f.Name))
			}
			b.WriteString("  }\n  public func encode(to encoder: Encoder) throws {\n    try content.encode(to: encoder)\n    var c = encoder.container(keyedBy: CodingKeys.self)\n")
			for _, f := range u.Common {
				how := "encodeIfPresent"
				if f.Required {
					how = "encode"
				}
				fmt.Fprintf(&b, "    try c.%s(%s, forKey: .%s)\n", how, swiftName(f.Name), swiftName(f.Name))
			}
			b.WriteString("  }\n}\n\n")
		}
		fmt.Fprintf(&b, "public enum %s: Codable, Hashable, Sendable {\n", kind)
		for _, c := range u.Cases {
			if c.Doc != "" {
				fmt.Fprintf(&b, "  /// %s\n", oneLine(c.Doc))
			}
			fmt.Fprintf(&b, "  case %s(%s)\n", swiftName(lower(c.Tag)), upper(c.Tag))
		}
		for _, c := range u.Cases {
			fmt.Fprintf(&b, "  public struct %s: Codable, Hashable, Sendable {\n", upper(c.Tag))
			swiftFields(&b, c.Fields, "    ")
			b.WriteString("  }\n")
		}
		fmt.Fprintf(&b, "  private enum Tag: String, CodingKey { case tag = %q }\n  public init(from decoder: Decoder) throws {\n    let c = try decoder.container(keyedBy: Tag.self)\n    let tag = try c.decode(String.self, forKey: .tag)\n    switch tag {\n", u.TagField)
		for _, c := range u.Cases {
			fmt.Fprintf(&b, "    case %q: self = .%s(try %s(from: decoder))\n", c.Tag, swiftName(lower(c.Tag)), upper(c.Tag))
		}
		fmt.Fprintf(&b, "    default: throw DecodingError.dataCorruptedError(forKey: .tag, in: c, debugDescription: \"\\(tag) is not in SDUI \\(SDUI.version)\")\n    }\n  }\n  public func encode(to encoder: Encoder) throws {\n    var c = encoder.container(keyedBy: Tag.self)\n    switch self {\n")
		for _, c := range u.Cases {
			fmt.Fprintf(&b, "    case .%s(let v): try c.encode(%q, forKey: .tag); try v.encode(to: encoder)\n", swiftName(lower(c.Tag)), c.Tag)
		}
		b.WriteString("    }\n  }\n}\n\n")
	}
	return []byte(strings.TrimRight(b.String(), "\n") + "\n}\n")
}
