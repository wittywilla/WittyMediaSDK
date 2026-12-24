#version 300 es
precision highp float;
precision highp int;
precision highp sampler2D;
layout(std140) uniform Guard {
  vec4 iGuardP;
  vec4 iView;
};
uniform sampler2D iPicture;
uniform sampler2D iGuard;
#define WV_TEX_LOD(t, uv) textureLod(t, uv, 0.0)
#define WV_TEX_NEAR(t, uv) textureLod(t, uv, 0.0)
#define WV_RT(uv) (uv)
// The flash guard, as three passes the app runs on every picture before it reaches the screen.
// Flashing can harm people with photosensitive epilepsy, so no effect can get around it, and an
// app that can't run it draws nothing (witty-visualizer-core, guard).
//
// "reduce" averages the light of the whole picture, every pixel of it, into 32 x 15 parts, so
// there is no place or pattern an effect could flash in that isn't measured.
//
// "guard" looks at those in a few tiles of the screen (a target of 8 x 5 pixels, rgba8, four by
// three parts to a tile), and for each tile remembers how bright that tile has lately been shown
// at its darkest. It lets a tile rise above that only by a small step, and lets the memory itself
// climb only slowly. So a repeated swing of the picture's brightness, however the music or the
// effect try to make it, can't be both large and quick:
//
//   swing within any 1/3 second <= dead band + rise / 3 < 0.1 of relative luminance
//
// and 0.1 is the size below which WCAG 2.3.1 doesn't count a change as a flash at all.
// The same sums are FlashGuard in witty-visualizer-core.
//
// "present" may not show where one tile ends and the next begins. So the gain goes smoothly from
// tile to tile, and always downwards: at a corner it is that of the strictest tile there, and
// between corners it is blended, so no point is ever given more than its own tile allows. That has
// two costs, which "guard" pays:
//  - a tile beside a held one is shown darker than it was drawn. The memory therefore holds what
//    was shown, not what was drawn: a darkened dark moment would make the next bright one a flash.
//  - a tile beside a strobe would blink with that strobe's gain. So a gain falls at once but comes
//    back slowly: the brightest point near it gains no more light in a third of a second than a
//    tile may swing in one, which is under the size of a flash.
//
// "present" also lets no saturated red out, which counts as a flash far sooner than any other colour (R at least 0.8 of
// the light, R - G - B changing by a sixteenth): held to the sums above, one slow pulse a second would still count, and
// so would red shapes moving inside a tile whose average is no pure red. See withoutPureRed.
//
// Output of "guard": r, g = the tile's remembered brightness to 16 bits, b, a = how much of the
// light is held back, to 16 bits, so that a memory of zeros holds nothing back.
// iGuardP = (dt, dead band, rise per second, 0); the app picks the standard or the calm limits.
// iView = (width, height, aspect, 0) of the picture.

// Light is averaged as light, not as the numbers a screen is sent: half the pixels white is half
// the light, which the average of the numbers would call a fifth.
vec3 toLight(vec3 srgb) { return pow(max(srgb, vec3(0.0)), vec3(2.2)); }

float flashMetric(vec3 c) {
  float lum = dot(c, vec3(0.2126, 0.7152, 0.0722));
  // WCAG treats saturated red as worse: a change of 20/320 in R - G - B is a flash.
  float sum = c.r + c.g + c.b;
  float red = sum > 0.0 && c.r / sum >= 0.8 ? (c.r - c.g - c.b) * 1.6 : 0.0;
  return max(lum, red);
}

// What is drawn at 32 x 15: this part's average light, and in alpha its brightest point (over 1.6,
// the most flashMetric gives). At most 64 x 128 pixels to a part, so the
// picture may be 2048 x 1920.
vec4 shade_reduce(vec2 uv) {
  vec2 grid = vec2(32.0, 15.0);
  vec2 part = floor(uv * grid);
  vec2 from = floor(part * iView.xy / grid);
  vec2 to = max(ceil((part + 1.0) * iView.xy / grid), from + 1.0);
  vec3 sum = vec3(0.0);
  float n = 0.0;
  float peak = 0.0;
  for (int y = 0; y < 128; y++) {
    float py = from.y + float(y) + 0.5;
    if (py > to.y) break;
    for (int x = 0; x < 64; x++) {
      float px = from.x + float(x) + 0.5;
      if (px > to.x) break;
      vec3 light = toLight(WV_TEX_LOD(iPicture, WV_RT(vec2(px, py) / iView.xy)).rgb);
      sum += light;
      peak = max(peak, flashMetric(light));
      n += 1.0;
    }
  }
  return vec4(pow(sum / max(n, 1.0), vec3(1.0 / 2.2)), ceil(peak / 1.6 * 255.0 - 0.01) / 255.0);
}

const vec2 TILES = vec2(8.0, 5.0);

vec2 inside(vec2 tile) { return clamp(tile, vec2(0.0), TILES - 1.0); }

// One of the four by three parts "reduce" made of a tile, sampled at its middle.
vec4 partOf(vec2 tile, int x, int y) {
  vec2 f = vec2(float(x) + 0.5, float(y) + 0.5) / vec2(4.0, 3.0);
  return WV_TEX_LOD(iPicture, WV_RT((tile + f) / TILES));
}

vec4 stateOf(vec2 tile) { return WV_TEX_NEAR(iGuard, WV_RT((tile + 0.5) / TILES)); }

float bytes16(float high, float low) {
  return (floor(high * 255.0 + 0.5) * 256.0 + floor(low * 255.0 + 0.5)) / 65535.0;
}

float lightOf(vec2 tile) {
  vec3 sum = vec3(0.0);
  for (int y = 0; y < 3; y++) {
    for (int x = 0; x < 4; x++) sum += toLight(partOf(tile, x, y).rgb);
  }
  return flashMetric(sum / 12.0);
}

// The brightest point a tile's gain reaches: in the tile itself and in those around it.
float brightestNear(vec2 tile) {
  float peak = 0.0;
  for (int ty = -1; ty < 2; ty++) {
    for (int tx = -1; tx < 2; tx++) {
      vec2 at = inside(tile + vec2(float(tx), float(ty)));
      for (int y = 0; y < 3; y++) {
        for (int x = 0; x < 4; x++) peak = max(peak, partOf(at, x, y).a * 1.6);
      }
    }
  }
  return peak;
}

// The tile's memory if it is shown as drawn, and the most of its light it may show.
vec2 limitOf(vec2 tile) {
  float cur = lightOf(tile);
  vec4 was = stateOf(tile);
  float memory = min(cur, bytes16(was.r, was.g) + iGuardP.z * iGuardP.x);
  float allowed = memory + iGuardP.y;
  float gain = cur > allowed ? allowed / cur : 1.0;
  float before = 1.0 - bytes16(was.b, was.a);
  // In a third of a second, what a tile may swing in that time.
  float back = 3.0 * iGuardP.y + iGuardP.z;
  return vec2(memory, min(gain, before + back * iGuardP.x / max(brightestNear(tile), 0.001)));
}

// The gain at a place in a tile, f from 0 to 1, from the gains of its corners: (0,0), (1,0), (0,1), (1,1).
float soft(vec4 corners, vec2 f) {
  vec2 w = f * f * (3.0 - 2.0 * f);
  return mix(mix(corners.x, corners.y, w.x), mix(corners.z, corners.w, w.x), w.y);
}

vec4 shade_guard(vec2 uv) {
  vec2 tile = floor(uv * TILES);
  vec2 own = limitOf(tile);
  // The strictest of the tiles that meet at each corner.
  vec4 corners = vec4(own.y);
  for (int y = -1; y < 2; y++) {
    for (int x = -1; x < 2; x++) {
      if (x == 0 && y == 0) continue;
      float gain = limitOf(inside(tile + vec2(float(x), float(y)))).y;
      if (x < 1 && y < 1) corners.x = min(corners.x, gain);
      if (x > -1 && y < 1) corners.y = min(corners.y, gain);
      if (x < 1 && y > -1) corners.z = min(corners.z, gain);
      if (x > -1 && y > -1) corners.w = min(corners.w, gain);
    }
  }
  // What is shown of each part is at least this: the blend is lowest at one of the part's corners.
  vec3 sum = vec3(0.0);
  for (int y = 0; y < 3; y++) {
    for (int x = 0; x < 4; x++) {
      vec2 from = vec2(float(x), float(y)) / vec2(4.0, 3.0);
      vec2 to = vec2(float(x) + 1.0, float(y) + 1.0) / vec2(4.0, 3.0);
      float least = min(min(soft(corners, from), soft(corners, to)),
                        min(soft(corners, vec2(from.x, to.y)), soft(corners, vec2(to.x, from.y))));
      sum += toLight(partOf(tile, x, y).rgb) * least;
    }
  }
  float m = floor(min(own.x, flashMetric(sum / 12.0)) * 65535.0 + 0.5);
  float held = ceil((1.0 - own.y) * 65535.0 - 0.01);
  return vec4(floor(m / 256.0), mod(m, 256.0), floor(held / 256.0), mod(held, 256.0)) / 255.0;
}

float gainOf(vec2 tile) {
  vec4 state = stateOf(inside(tile));
  return 1.0 - bytes16(state.b, state.a);
}

// The most of a pixel's light that may be red. The guideline's limit is 0.8: the rest is room for a screen whose curve
// isn't exactly 2.2, and for the arithmetic of a graphics card.
const float MOST_RED = 0.79;

// A saturated red moves, at the same brightness, just until it is no saturated red any more: a pure one towards a cool
// rose, which stays livelier and more of a red than going towards grey would, and one that is nearly an orange or a pink
// already on towards that. So nothing gets brighter or darker, and the sums above hold as they are; and no edge shows
// where this starts, as a colour just over the limit changes next to nothing and in its own hue. There is no exception for
// dark reds: beside a bright colour just under the limit they would make a saturated red again.
// No pixel being one, no average of their light is one either (r < 0.8 (r + g + b) holds for a sum if it holds for each),
// and that is what an eye makes of a picture. What scales a picture may average the numbers of the screen instead of the
// light: inside one hue that holds too, and only the seam between two hues that are both at the limit can come out redder.
// It works on the eight bits that will be shown, and rounds away from red, so that rounding brings nothing back.
vec3 withoutPureRed(vec3 shown) {
  vec3 bits = floor(clamp(shown, 0.0, 1.0) * 255.0 + 0.5);
  vec3 light = toLight(bits / 255.0);
  float rest = light.g + light.b;
  float over = light.r - MOST_RED * (light.r + rest);
  if (over <= 0.0) return bits / 255.0;
  // How much of the way is green, the other part being blue: a third in a pure red, a colour's own share at the limit.
  float green = rest > 0.0 ? mix(1.0 / 3.0, light.g / rest, rest * MOST_RED / (light.r * (1.0 - MOST_RED))) : 1.0 / 3.0;
  vec3 to = vec3(0.0, green, 1.0 - green);
  vec3 weights = vec3(0.2126, 0.7152, 0.0722);
  to *= dot(light, weights) / dot(to, weights);
  light = mix(light, to, over / (over + MOST_RED * (to.g + to.b)));
  vec3 out8 = pow(light, vec3(1.0 / 2.2)) * 255.0;
  float red = floor(out8.r + 0.01);
  return vec3(red, min(ceil(out8.gb - 0.01), vec2(red))) / 255.0;
}

vec4 shade_present(vec2 uv) {
  vec3 c = WV_TEX_LOD(iPicture, WV_RT(uv)).rgb;
  vec2 tile = inside(floor(uv * TILES));
  float a = gainOf(tile + vec2(-1.0, -1.0)), b = gainOf(tile + vec2(0.0, -1.0)), d = gainOf(tile + vec2(1.0, -1.0));
  float e = gainOf(tile + vec2(-1.0, 0.0)), own = gainOf(tile), f = gainOf(tile + vec2(1.0, 0.0));
  float g = gainOf(tile + vec2(-1.0, 1.0)), h = gainOf(tile + vec2(0.0, 1.0)), i = gainOf(tile + vec2(1.0, 1.0));
  vec4 corners = min(vec4(own), vec4(min(min(a, b), e), min(min(b, d), f), min(min(e, g), h), min(min(f, h), i)));
  float gain = soft(corners, uv * TILES - tile);
  // The gain is for light, and these colours are as the screen shows them.
  return vec4(withoutPureRed(c * pow(gain, 1.0 / 2.2)), 1.0);
}

in vec2 vUv;
out vec4 fragColor;
void main() { fragColor = shade_present(vUv); }
