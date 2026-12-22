fn effect(uv: vec2<f32>) -> vec4<f32> {
    let level = spectrum(uv.x);
    let lit = select(0.0, 1.0, uv.y < level);
    let tint = palette(uv.x + global.iTimes.x * 0.1);
    let glow = global.iBands.w * 0.2;
    return vec4<f32>(tint * (lit * 0.9 + glow), 1.0);
}
