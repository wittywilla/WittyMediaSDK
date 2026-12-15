// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package sdk

import (
	"math"
	"regexp"
	"slices"
	"strconv"
	"strings"

	core "github.com/wittywilla/wittymodule/sdui/core"
)

var colourRe = regexp.MustCompile(`^(#[0-9A-Fa-f]{3}|#[0-9A-Fa-f]{6}|#[0-9A-Fa-f]{8}|rgba?\(\s*\d{1,3}\s*,\s*\d{1,3}\s*,\s*\d{1,3}\s*(,\s*(0|1|0?\.\d+)\s*)?\))$`)

func validColour(s string) bool { return colourRe.MatchString(s) }

func colourToken(s string) bool { return slices.Contains(core.ColorTokenNames, s) }

// rgb reads an opaque colour; ok is false for one with transparency, whose contrast depends on
// what is under it.
func rgb(s string) (c [3]float64, ok bool) {
	if !validColour(s) {
		return c, false
	}
	if h, hex := strings.CutPrefix(s, "#"); hex {
		if len(h) == 3 {
			h = string([]byte{h[0], h[0], h[1], h[1], h[2], h[2]})
		}
		if len(h) == 8 && !strings.EqualFold(h[6:], "ff") {
			return c, false
		}
		for i := range 3 {
			n, _ := strconv.ParseUint(h[i*2:i*2+2], 16, 8)
			c[i] = float64(n) / 255
		}
		return c, true
	}
	parts := strings.Split(strings.Trim(s[strings.IndexByte(s, '(')+1:], ") "), ",")
	if len(parts) == 4 && strings.TrimSpace(parts[3]) != "1" {
		return c, false
	}
	for i := range 3 {
		n, _ := strconv.Atoi(strings.TrimSpace(parts[i]))
		c[i] = math.Min(float64(n), 255) / 255
	}
	return c, true
}

func luminance(c [3]float64) float64 {
	for i, v := range c {
		if v <= 0.04045 {
			c[i] = v / 12.92
		} else {
			c[i] = math.Pow((v+0.055)/1.055, 2.4)
		}
	}
	return 0.2126*c[0] + 0.7152*c[1] + 0.0722*c[2]
}

// Contrast is the WCAG contrast ratio of two opaque colours, 1 to 21.
func Contrast(a, b string) (float64, bool) {
	ca, ok1 := rgb(a)
	cb, ok2 := rgb(b)
	if !ok1 || !ok2 {
		return 0, false
	}
	la, lb := luminance(ca), luminance(cb)
	return (math.Max(la, lb) + 0.05) / (math.Min(la, lb) + 0.05), true
}
