fn effect(uv: vec2<f32>) -> vec4<f32> {
    let before = prev(uv).rgb * 0.92;
    let dot_at = vec2<f32>(0.5 + 0.3 * sin(global.iTimes.y), 0.5 + 0.3 * cos(global.iTimes.y * 1.3));
    let spot = smoothstep(0.08, 0.0, distance(uv, dot_at));
    return vec4<f32>(before + palette(global.iTimes.x * 0.05) * spot, 1.0);
}
