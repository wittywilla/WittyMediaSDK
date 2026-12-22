// The shared library: put in front of every effect by the app. The inputs are declared by
// the header the build step adds (the uniform block `Frame`, the textures iAudio and iPrev
// and the sampler), then this file, then the effect, then the app's entry point.
//
// Frame is thirteen vec4 in std140 (208 bytes), in this order:
//   iTimes   time, flow (time that runs faster with the music), dt, beats so far
//   iBands   bass, mid, treble, level: 0 to 1, each following its own loudness
//   iStyle   intensity, calm (0 or 1), this effect's seed (0 to 1), beat pulse (0 to 1)
//   iView    width, height, width / height, 0
//   iPalA..D the colours: a + b * cos(2 pi (c t + d)), one vec4 each (rgb, 0)
//   iBeats   seconds since the last four beats, newest first (60 when there is none)
//   iParams  four vec4: sixteen floats of per-effect settings (zeros for now)
// iAudio is 512 x 68: row 0 the spectrum, rows 1 and 2 the left and right waves, row 3
// the spectrum's falling peaks, rows 4 to 67 the spectrum's history, newest row first.
// iPrev is this effect's own last picture, for an effect that says "feedback": true.

#define PI 3.14159265
#define TAU 6.28318531
#define time iTimes.x
#define flow iTimes.y
#define dt iTimes.z
#define beatCount iTimes.w
#define bass iBands.x
#define mid iBands.y
#define treble iBands.z
#define level iBands.w
#define beat iStyle.w
#define intensity iStyle.x
#define calm iStyle.y
#define seed iStyle.z
#define aspect iView.z
#define resolution iView.xy

#define WV_AUDIO_ROWS 68.0
float wv_row(float x, float row) { return WV_TEX_LOD(iAudio, vec2(x, (row + 0.5) / WV_AUDIO_ROWS)).r; }
// x runs 0 to 1: low notes to high notes on the spectrum, oldest to newest on the waves.
float spectrum(float x) { return wv_row(x, 0.0); }
float waveL(float x) { return wv_row(x, 1.0) * 2.0 - 1.0; }
float waveR(float x) { return wv_row(x, 2.0) * 2.0 - 1.0; }
float wave(float x) { return 0.5 * (waveL(x) + waveR(x)); }
// The spectrum's slowly falling peaks.
float peak(float x) { return wv_row(x, 3.0); }
// The spectrum as it was: age 0 is now, age 1 about a second ago.
float history(float x, float age) { return wv_row(x, 4.0 + clamp(age, 0.0, 1.0) * 63.0); }
// This effect's own last picture, at the same place on the screen.
vec4 prev(vec2 uv) { return WV_TEX_LOD(iPrev, WV_RT(uv)); }

vec3 palette(float t) { return iPalA.rgb + iPalB.rgb * cos(TAU * (iPalC.rgb * t + iPalD.rgb)); }

mat2 rot(float a) { float c = cos(a), s = sin(a); return mat2(c, -s, s, c); }
// Centred coordinates: y runs -1 to 1, x keeps the screen's shape.
vec2 centred(vec2 uv) { return (uv - 0.5) * vec2(2.0 * aspect, 2.0); }

float hash(float n) { return fract(sin(n * 127.1) * 43758.5453); }
float hash(vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
vec2 hash2(vec2 p) { return fract(sin(vec2(dot(p, vec2(127.1, 311.7)), dot(p, vec2(269.5, 183.3)))) * 43758.5453); }
float noise(vec2 p) {
  vec2 i = floor(p), f = fract(p);
  f = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), f.x), f.y);
}
float fbm(vec2 p) {
  float v = 0.0, a = 0.5;
  for (int i = 0; i < 4; i++) { v += a * noise(p); p = p * 2.03 + vec2(17.0, 9.0); a *= 0.5; }
  return v;
}
// Distance from p to the segment a-b.
float segment(vec2 p, vec2 a, vec2 b) {
  vec2 pa = p - a, ba = b - a;
  return length(pa - ba * clamp(dot(pa, ba) / max(dot(ba, ba), 1e-8), 0.0, 1.0));
}
