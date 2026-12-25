// Turns a film's frame into colour on the graphics card, where it costs almost nothing. Takes the
// player's `video.wgsl` (WittyMediaPlayer, crates/wmp-core/shaders): `pq_to_light`, the roll-off and the
// BT.2020 to BT.709 matrix are its own, and so is the way the colour matrix reaches the shader (`yuv2rgb`,
// column by column). Added here: the pictures arrive as one or two textures read with `textureLoad`
// (so 10-bit planes work where 16-bit textures don't), HLG, and the frame is drawn into the film's own
// texture, which the scene then draws like any picture.
struct Uniforms {
    yuv2rgb: mat4x4<f32>,
    // x: 0 RGBA, 1 NV12, 2 P010, 3 P010 as the decoder's own textures. y: 0 SDR, 1 PQ, 2 HLG.
    // z: peak nits of HLG (0 = 1000).
    // w: 0 as it is; red and cyan from a pair stored 1 side by side, 2 over-under.
    params: vec4<f32>,
    // A game's screen effects, as WittyPlay's effects file has them. size: the picture's width and height on the
    // screen, and the part cut off each side. a: on, how it is sampled, curve, glow. b: scanlines, pixel grid, mask,
    // dark corners. c: contrast, brightness, saturation, gamma.
    size: vec4<f32>,
    a: vec4<f32>,
    b: vec4<f32>,
    c: vec4<f32>,
    // HDR on a screen that can show more than white, in nits. x: white (0: not such a screen). y: the brightest the
    // screen gets now. z: the brightest the film gets.
    light: vec4<f32>,
}
@group(0) @binding(0) var<uniform> u: Uniforms;
// RGBA: the picture. NV12: Y in R8. P010: Y as pairs of bytes, low then high, in R8 twice as wide; as the decoder's own
// texture, in Rg8.
@group(0) @binding(1) var tex_a: texture_2d<f32>;
// NV12: UV in Rg8, half size. P010: U and V as pairs of bytes in Rgba8, half size. RGBA: unused.
@group(0) @binding(2) var tex_b: texture_2d<f32>;

struct VsOut {
    @builtin(position) position: vec4<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    // One triangle that covers the whole texture.
    var o: VsOut;
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    o.position = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    return o;
}

// HDR10 to an ordinary screen: PQ to light, a gentle roll-off, BT.2020 to sRGB.
fn pq_to_light(v: vec3<f32>) -> vec3<f32> {
    let m1 = 0.1593017578125;
    let m2 = 78.84375;
    let c1 = 0.8359375;
    let c2 = 18.8515625;
    let c3 = 18.6875;
    let p = pow(max(v, vec3<f32>(0.0)), vec3<f32>(1.0 / m2));
    return pow(max(p - c1, vec3<f32>(0.0)) / (c2 - c3 * p), vec3<f32>(1.0 / m1));
}

// HLG (BT.2100): the inverse of its curve, then the system gamma for a screen of `peak` nits.
// 1.0 = SDR white at 100 nits, as for PQ.
fn hlg_to_light(v: vec3<f32>, peak: f32) -> vec3<f32> {
    let a = 0.17883277;
    let b = 0.28466892;
    let c = 0.55991073;
    let low = v * v / 3.0;
    let high = (exp((v - c) / a) + b) / 12.0;
    let scene = select(high, low, v <= vec3<f32>(0.5));
    let luma = max(dot(scene, vec3<f32>(0.2627, 0.6780, 0.0593)), 0.000001);
    let gamma = 1.2 + 0.42 * log(peak / 1000.0) / log(10.0);
    return scene * pow(luma, gamma - 1.0) * peak / 100.0;
}

fn map_light(light: vec3<f32>) -> vec3<f32> {
    // GLSL's mat3(a, b, c, ...) fills columns in order, as WGSL's mat3x3 does.
    let bt2020_to_709 = mat3x3<f32>(
        vec3<f32>(1.6605, -0.1246, -0.0182),
        vec3<f32>(-0.5876, 1.1329, -0.1006),
        vec3<f32>(-0.0728, -0.0083, 1.1187));
    var c = max(bt2020_to_709 * light, vec3<f32>(0.0));
    c = c / (1.0 + c / 4.0); // Reinhard, with room for highlights
    return pow(c, vec3<f32>(1.0 / 2.2));
}

fn map_down(pq: vec3<f32>) -> vec3<f32> {
    return map_light(pq_to_light(pq) * 100.0); // 1.0 = SDR white at 100 nits
}

// One brightness as PQ writes it, from 1.0 for 10 000 nits.
fn light_to_pq(v: f32) -> f32 {
    let m1 = 0.1593017578125;
    let m2 = 78.84375;
    let c1 = 0.8359375;
    let c2 = 18.8515625;
    let c3 = 18.6875;
    let p = pow(clamp(v, 0.0, 1.0), m1);
    return pow((c1 + c2 * p) / (1.0 + c3 * p), m2);
}

// How bright a film's light is made on a screen that gets as bright as `top`: the same up to a knee, then bent so
// that the film's brightest is the screen's (ITU-R BT.2390, "EETF"). All in nits.
fn bend(nits: f32, top: f32, peak: f32) -> f32 {
    if (peak <= top) {
        return min(nits, top);
    }
    let whole = light_to_pq(peak / 10000.0);
    let most = light_to_pq(top / 10000.0) / whole;
    let e = min(light_to_pq(nits / 10000.0) / whole, 1.0);
    let knee = 1.5 * most - 0.5;
    if (e < knee) {
        return nits;
    }
    let t = (e - knee) / (1.0 - knee);
    let t2 = t * t;
    let t3 = t2 * t;
    let bent = (2.0 * t3 - 3.0 * t2 + 1.0) * knee + (t3 - 2.0 * t2 + t) * (1.0 - knee) + (3.0 * t2 - 2.0 * t3) * most;
    return pq_to_light(vec3<f32>(bent * whole)).x * 10000.0;
}

// BT.2020 light in nits to extended sRGB: 1.0 is the screen's white, and what is brighter goes on past it. The
// brightest of the three colours is bent and the others follow it, so nothing changes its hue.
fn shine(nits: vec3<f32>) -> vec3<f32> {
    let most = max(max(nits.r, nits.g), max(nits.b, 0.0001));
    let bt2020_to_709 = mat3x3<f32>(
        vec3<f32>(1.6605, -0.1246, -0.0182),
        vec3<f32>(-0.5876, 1.1329, -0.1006),
        vec3<f32>(-0.0728, -0.0083, 1.1187));
    let c = bt2020_to_709 * (nits * bend(most, u.light.y, u.light.z) / most) / u.light.x;
    let size = abs(c);
    let curve = 1.055 * pow(size, vec3<f32>(1.0 / 2.4)) - 0.055;
    return sign(c) * select(curve, size * 12.92, size <= vec3<f32>(0.0031308));
}

// A 10-bit code as 0 to 1, from the two bytes of a P010 sample (the code sits in the top ten bits).
fn code10(low: f32, high: f32) -> f32 {
    return (low * 255.0 + high * 255.0 * 256.0) / 65472.0;
}

fn luma(p: vec2<i32>) -> f32 {
    if (u.params.x > 2.5) {
        let t = textureLoad(tex_a, p, 0);
        return code10(t.r, t.g);
    }
    if (u.params.x > 1.5) {
        let low = textureLoad(tex_a, vec2<i32>(p.x * 2, p.y), 0).r;
        let high = textureLoad(tex_a, vec2<i32>(p.x * 2 + 1, p.y), 0).r;
        return code10(low, high);
    }
    return textureLoad(tex_a, p, 0).r;
}

fn chroma_at(c: vec2<i32>) -> vec2<f32> {
    let size = vec2<i32>(textureDimensions(tex_b));
    let t = textureLoad(tex_b, clamp(c, vec2<i32>(0), size - vec2<i32>(1)), 0);
    if (u.params.x > 1.5) {
        return vec2<f32>(code10(t.r, t.g), code10(t.b, t.a));
    }
    return t.rg;
}

// Chroma has half the pixels in each direction, and is smoothed between them.
fn chroma(p: vec2<i32>) -> vec2<f32> {
    let at = (vec2<f32>(p) + 0.5) * 0.5 - 0.5;
    let base = floor(at);
    let t = at - base;
    let i = vec2<i32>(base);
    let top = mix(chroma_at(i), chroma_at(i + vec2<i32>(1, 0)), t.x);
    let bottom = mix(chroma_at(i + vec2<i32>(0, 1)), chroma_at(i + vec2<i32>(1, 1)), t.x);
    return mix(top, bottom, t.y);
}

// One pixel of the frame in colour, tone-mapped to the screen.
fn colour(p: vec2<i32>) -> vec3<f32> {
    var rgb: vec3<f32>;
    if (u.params.x < 0.5) {
        rgb = textureLoad(tex_a, p, 0).rgb;
    } else {
        rgb = (u.yuv2rgb * vec4<f32>(luma(p), chroma(p), 1.0)).rgb;
    }
    rgb = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    if (u.params.y > 1.5) {
        let peak = select(u.params.z, 1000.0, u.params.z <= 0.0);
        if (u.light.x > 0.0) {
            return shine(hlg_to_light(rgb, peak) * 100.0);
        }
        rgb = map_light(hlg_to_light(rgb, peak));
    } else if (u.params.y > 0.5) {
        if (u.light.x > 0.0) {
            return shine(pq_to_light(rgb) * 10000.0);
        }
        rgb = map_down(rgb);
    }
    // A texture of eight bits did this by itself.
    return clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn frame_size() -> vec2<f32> {
    var size = vec2<f32>(textureDimensions(tex_a));
    if (u.params.x > 1.5 && u.params.x < 2.5) {
        size.x = size.x / 2.0;
    }
    return size;
}

fn texel(p: vec2<f32>) -> vec3<f32> {
    return colour(vec2<i32>(clamp(p, vec2<f32>(0.0), frame_size() - vec2<f32>(1.0))));
}

// The frame at `g`, 0 to 1 across it.
fn sample_at(g: vec2<f32>) -> vec3<f32> {
    let size = frame_size();
    var t = g * size;
    if (u.a.y < 0.5) {
        return texel(floor(t));
    }
    if (u.a.y < 1.5) {
        let s = max(u.size.xy / size, vec2<f32>(1.0));
        let n = floor(t) + 0.5;
        t = n + clamp((t - n) * s, vec2<f32>(-0.5), vec2<f32>(0.5));
    }
    let q = t - 0.5;
    let base = floor(q);
    let f = q - base;
    let top = mix(texel(base), texel(base + vec2<f32>(1.0, 0.0)), f.x);
    let bottom = mix(texel(base + vec2<f32>(0.0, 1.0)), texel(base + vec2<f32>(1.0, 1.0)), f.x);
    return mix(top, bottom, f.y);
}

fn brightness_of(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.299, 0.587, 0.114));
}

fn screen_effects(position: vec2<f32>) -> vec3<f32> {
    let size = frame_size();
    var at = position / u.size.xy;
    if (u.a.z > 0.0) {
        let k = 2.0 * at - 1.0;
        at = k * (1.0 + k.yx * k.yx * u.a.z * 0.18) / 2.0 + 0.5;
        if (any(at < vec2<f32>(0.0)) || any(at > vec2<f32>(1.0))) {
            return vec3<f32>(0.0);
        }
    }
    let g = u.size.zw + at * (1.0 - 2.0 * u.size.zw);
    var c = sample_at(g);
    if (u.a.w > 0.0) {
        let x = vec2<f32>(1.5 / size.x, 0.0);
        let y = vec2<f32>(0.0, 1.5 / size.y);
        c += u.a.w * 0.6 * (sample_at(g - x) + sample_at(g + x) + sample_at(g - y) + sample_at(g + y)) / 4.0;
    }
    let l = brightness_of(c);
    if (u.b.x > 0.0) {
        let y = fract(g.y * size.y) - 0.5;
        let w = mix(0.28, 0.46, clamp(l, 0.0, 1.0));
        let beam = exp(-y * y / (2.0 * w * w));
        let s = u.b.x * smoothstep(1.0, 2.0, u.size.y / size.y);
        c *= mix(1.0, beam * (1.0 + 0.35 * s), s);
    }
    if (u.b.y > 0.0) {
        let f = fract(g * size);
        let e = min(f, 1.0 - f);
        let w = clamp(1.2 * size.y / u.size.y, 0.02, 0.5);
        c *= mix(1.0 - u.b.y * 0.7, 1.0, smoothstep(0.0, w, e.x) * smoothstep(0.0, w, e.y));
    }
    if (u.b.z > 0.0) {
        let third = u32(position.x) % 3u;
        var t = vec3<f32>(0.7);
        t[third] = 1.0;
        c *= mix(vec3<f32>(1.0), t * 1.15, u.b.z);
    }
    if (u.b.w > 0.0) {
        let k = at * (1.0 - at);
        c *= mix(1.0, clamp(pow(max(k.x * k.y * 16.0, 0.0), 0.35), 0.0, 1.0), u.b.w);
    }
    c = (c - 0.5) * u.c.x + 0.5;
    c *= u.c.y;
    c = mix(vec3<f32>(brightness_of(c)), c, u.c.z);
    c = pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / u.c.w));
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    if (u.a.x > 0.5) {
        return vec4<f32>(screen_effects(in.position.xy), 1.0);
    }
    let p = vec2<i32>(in.position.xy);
    var rgb = colour(p);
    if (u.params.w > 0.5) {
        // The frame's size in pixels: a copied P010's luma texture has two texels a pixel.
        var size = vec2<i32>(textureDimensions(tex_a));
        if (u.params.x > 1.5 && u.params.x < 2.5) {
            size.x = size.x / 2;
        }
        let half = select(vec2<i32>(size.x / 2, 0), vec2<i32>(0, size.y / 2), u.params.w > 1.5);
        // Only the left eye's half is shown; red from it, green and blue from the other eye.
        if (p.x < size.x - half.x && p.y < size.y - half.y) {
            let right = colour(p + half);
            rgb = vec3<f32>(rgb.r, right.g, right.b);
        }
    }
    return vec4<f32>(rgb, 1.0);
}
