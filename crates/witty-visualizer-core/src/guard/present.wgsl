struct Guard {
    iGuardP: vec4<f32>,
    iView: vec4<f32>,
}

const TILES: vec2<f32> = vec2<f32>(8f, 5f);

const MOST_RED: f32 = 0.79f;

const ROSE: vec3<f32> = vec3<f32>(0f, 1.1633317f, 2.3266635f);

@group(0) @binding(0)
var<uniform> global: Guard;

@group(0) @binding(1)
var iPicture: texture_2d<f32>;

@group(0) @binding(2)
var iGuard: texture_2d<f32>;

@group(0) @binding(3)
var iSamp: sampler;

@group(0) @binding(4)
var iSampN: sampler;

fn toLight(srgb: vec3<f32>) -> vec3<f32> {
    var srgb_1: vec3<f32>;

    srgb_1 = srgb;
    let _e10 = srgb_1;
    return pow(max(_e10, vec3(0f)), vec3(2.2f));
}

fn flashMetric(c: vec3<f32>) -> f32 {
    var c_1: vec3<f32>;
    var lum: f32;
    var sum: f32;
    var local: f32;
    var red: f32;

    c_1 = c;
    let _e10 = c_1;
    lum = dot(_e10, vec3<f32>(0.2126f, 0.7152f, 0.0722f));
    let _e17 = c_1;
    let _e19 = c_1;
    let _e22 = c_1;
    sum = ((_e17.x + _e19.y) + _e22.z);
    let _e26 = sum;
    let _e29 = c_1;
    let _e31 = sum;
    if ((_e26 > 0f) && ((_e29.x / _e31) >= 0.8f)) {
        let _e36 = c_1;
        let _e38 = c_1;
        let _e41 = c_1;
        local = (((_e36.x - _e38.y) - _e41.z) * 1.6f);
    } else {
        local = 0f;
    }
    let _e48 = local;
    red = _e48;
    let _e50 = lum;
    let _e51 = red;
    return max(_e50, _e51);
}

fn shade_reduce(uv: vec2<f32>) -> vec4<f32> {
    var uv_1: vec2<f32>;
    var grid: vec2<f32> = vec2<f32>(32f, 15f);
    var part: vec2<f32>;
    var from_: vec2<f32>;
    var to: vec2<f32>;
    var sum_1: vec3<f32> = vec3(0f);
    var n: f32 = 0f;
    var peak: f32 = 0f;
    var y: i32 = 0i;
    var py: f32;
    var x: i32;
    var px: f32;
    var light: vec3<f32>;

    uv_1 = uv;
    let _e14 = uv_1;
    let _e15 = grid;
    part = floor((_e14 * _e15));
    let _e19 = part;
    let _e20 = global.iView;
    let _e23 = grid;
    from_ = floor(((_e19 * _e20.xy) / _e23));
    let _e27 = part;
    let _e31 = global.iView;
    let _e34 = grid;
    let _e37 = from_;
    to = max(ceil((((_e27 + vec2(1f)) * _e31.xy) / _e34)), (_e37 + vec2(1f)));
    loop {
        let _e52 = y;
        if !((_e52 < 128i)) {
            break;
        }
        {
            let _e59 = from_;
            let _e61 = y;
            py = ((_e59.y + f32(_e61)) + 0.5f);
            let _e67 = py;
            let _e68 = to;
            if (_e67 > _e68.y) {
                break;
            }
            x = 0i;
            loop {
                let _e73 = x;
                if !((_e73 < 64i)) {
                    break;
                }
                {
                    let _e80 = from_;
                    let _e82 = x;
                    px = ((_e80.x + f32(_e82)) + 0.5f);
                    let _e88 = px;
                    let _e89 = to;
                    if (_e88 > _e89.x) {
                        break;
                    }
                    let _e92 = px;
                    let _e93 = py;
                    let _e95 = global.iView;
                    let _e100 = px;
                    let _e101 = py;
                    let _e103 = global.iView;
                    let _e110 = textureSampleLevel(iPicture, iSamp, vec2<f32>((vec2<f32>(_e92, _e93) / _e95.xy).x, (1f - (vec2<f32>(_e100, _e101) / _e103.xy).y)), 0f);
                    let _e112 = toLight(_e110.xyz);
                    light = _e112;
                    let _e114 = sum_1;
                    let _e115 = light;
                    sum_1 = (_e114 + _e115);
                    let _e117 = peak;
                    let _e118 = light;
                    let _e119 = flashMetric(_e118);
                    peak = max(_e117, _e119);
                    let _e121 = n;
                    n = (_e121 + 1f);
                }
                continuing {
                    let _e77 = x;
                    x = (_e77 + 1i);
                }
            }
        }
        continuing {
            let _e56 = y;
            y = (_e56 + 1i);
        }
    }
    let _e124 = sum_1;
    let _e125 = n;
    let _e134 = pow((_e124 / vec3(max(_e125, 1f))), vec3(0.45454544f));
    let _e135 = peak;
    return vec4<f32>(_e134.x, _e134.y, _e134.z, (ceil((((_e135 / 1.6f) * 255f) - 0.01f)) / 255f));
}

fn inside(tile: vec2<f32>) -> vec2<f32> {
    var tile_1: vec2<f32>;

    tile_1 = tile;
    let _e11 = tile_1;
    return clamp(_e11, vec2(0f), vec2<f32>(7f, 4f));
}

fn partOf(tile_2: vec2<f32>, x_1: i32, y_1: i32) -> vec4<f32> {
    var tile_3: vec2<f32>;
    var x_2: i32;
    var y_2: i32;
    var f: vec2<f32>;

    tile_3 = tile_2;
    x_2 = x_1;
    y_2 = y_1;
    let _e15 = x_2;
    let _e19 = y_2;
    f = (vec2<f32>((f32(_e15) + 0.5f), (f32(_e19) + 0.5f)) / vec2<f32>(4f, 3f));
    let _e29 = tile_3;
    let _e30 = f;
    let _e35 = tile_3;
    let _e36 = f;
    let _e43 = textureSampleLevel(iPicture, iSamp, vec2<f32>(((_e29 + _e30) / TILES).x, (1f - ((_e35 + _e36) / TILES).y)), 0f);
    return _e43;
}

fn stateOf(tile_4: vec2<f32>) -> vec4<f32> {
    var tile_5: vec2<f32>;

    tile_5 = tile_4;
    let _e11 = tile_5;
    let _e18 = tile_5;
    let _e27 = textureSampleLevel(iGuard, iSampN, vec2<f32>(((_e11 + vec2(0.5f)) / TILES).x, (1f - ((_e18 + vec2(0.5f)) / TILES).y)), 0f);
    return _e27;
}

fn bytes16_(high: f32, low: f32) -> f32 {
    var high_1: f32;
    var low_1: f32;

    high_1 = high;
    low_1 = low;
    let _e13 = high_1;
    let _e21 = low_1;
    return (((floor(((_e13 * 255f) + 0.5f)) * 256f) + floor(((_e21 * 255f) + 0.5f))) / 65535f);
}

fn lightOf(tile_6: vec2<f32>) -> f32 {
    var tile_7: vec2<f32>;
    var sum_2: vec3<f32> = vec3(0f);
    var y_3: i32 = 0i;
    var x_3: i32;

    tile_7 = tile_6;
    loop {
        let _e16 = y_3;
        if !((_e16 < 3i)) {
            break;
        }
        {
            x_3 = 0i;
            loop {
                let _e25 = x_3;
                if !((_e25 < 4i)) {
                    break;
                }
                let _e32 = sum_2;
                let _e33 = tile_7;
                let _e34 = x_3;
                let _e35 = y_3;
                let _e36 = partOf(_e33, _e34, _e35);
                let _e38 = toLight(_e36.xyz);
                sum_2 = (_e32 + _e38);
                continuing {
                    let _e29 = x_3;
                    x_3 = (_e29 + 1i);
                }
            }
        }
        continuing {
            let _e20 = y_3;
            y_3 = (_e20 + 1i);
        }
    }
    let _e40 = sum_2;
    let _e44 = flashMetric((_e40 / vec3(12f)));
    return _e44;
}

fn brightestNear(tile_8: vec2<f32>) -> f32 {
    var tile_9: vec2<f32>;
    var peak_1: f32 = 0f;
    var ty: i32 = -1i;
    var tx: i32;
    var at: vec2<f32>;
    var y_4: i32;
    var x_4: i32;

    tile_9 = tile_8;
    loop {
        let _e16 = ty;
        if !((_e16 < 2i)) {
            break;
        }
        {
            tx = -1i;
            loop {
                let _e26 = tx;
                if !((_e26 < 2i)) {
                    break;
                }
                {
                    let _e33 = tile_9;
                    let _e34 = tx;
                    let _e36 = ty;
                    let _e40 = inside((_e33 + vec2<f32>(f32(_e34), f32(_e36))));
                    at = _e40;
                    y_4 = 0i;
                    loop {
                        let _e44 = y_4;
                        if !((_e44 < 3i)) {
                            break;
                        }
                        {
                            x_4 = 0i;
                            loop {
                                let _e53 = x_4;
                                if !((_e53 < 4i)) {
                                    break;
                                }
                                let _e60 = peak_1;
                                let _e61 = at;
                                let _e62 = x_4;
                                let _e63 = y_4;
                                let _e64 = partOf(_e61, _e62, _e63);
                                peak_1 = max(_e60, (_e64.w * 1.6f));
                                continuing {
                                    let _e57 = x_4;
                                    x_4 = (_e57 + 1i);
                                }
                            }
                        }
                        continuing {
                            let _e48 = y_4;
                            y_4 = (_e48 + 1i);
                        }
                    }
                }
                continuing {
                    let _e30 = tx;
                    tx = (_e30 + 1i);
                }
            }
        }
        continuing {
            let _e20 = ty;
            ty = (_e20 + 1i);
        }
    }
    let _e69 = peak_1;
    return _e69;
}

fn limitOf(tile_10: vec2<f32>) -> vec2<f32> {
    var tile_11: vec2<f32>;
    var cur: f32;
    var was: vec4<f32>;
    var memory: f32;
    var allowed: f32;
    var local_1: f32;
    var gain: f32;
    var before: f32;
    var back: f32;

    tile_11 = tile_10;
    let _e11 = tile_11;
    let _e12 = lightOf(_e11);
    cur = _e12;
    let _e14 = tile_11;
    let _e15 = stateOf(_e14);
    was = _e15;
    let _e17 = cur;
    let _e18 = was;
    let _e20 = was;
    let _e22 = bytes16_(_e18.x, _e20.y);
    let _e23 = global.iGuardP;
    let _e25 = global.iGuardP;
    memory = min(_e17, (_e22 + (_e23.z * _e25.x)));
    let _e31 = memory;
    let _e32 = global.iGuardP;
    allowed = (_e31 + _e32.y);
    let _e36 = cur;
    let _e37 = allowed;
    if (_e36 > _e37) {
        let _e39 = allowed;
        let _e40 = cur;
        local_1 = (_e39 / _e40);
    } else {
        local_1 = 1f;
    }
    let _e44 = local_1;
    gain = _e44;
    let _e47 = was;
    let _e49 = was;
    let _e51 = bytes16_(_e47.z, _e49.w);
    before = (1f - _e51);
    let _e55 = global.iGuardP;
    let _e58 = global.iGuardP;
    back = ((3f * _e55.y) + _e58.z);
    let _e62 = memory;
    let _e63 = gain;
    let _e64 = before;
    let _e65 = back;
    let _e66 = global.iGuardP;
    let _e69 = tile_11;
    let _e70 = brightestNear(_e69);
    return vec2<f32>(_e62, min(_e63, (_e64 + ((_e65 * _e66.x) / max(_e70, 0.001f)))));
}

fn soft(corners: vec4<f32>, f_1: vec2<f32>) -> f32 {
    var corners_1: vec4<f32>;
    var f_2: vec2<f32>;
    var w: vec2<f32>;

    corners_1 = corners;
    f_2 = f_1;
    let _e13 = f_2;
    let _e14 = f_2;
    let _e18 = f_2;
    w = ((_e13 * _e14) * (vec2(3f) - (2f * _e18)));
    let _e24 = corners_1;
    let _e26 = corners_1;
    let _e28 = w;
    let _e31 = corners_1;
    let _e33 = corners_1;
    let _e35 = w;
    let _e38 = w;
    return mix(mix(_e24.x, _e26.y, _e28.x), mix(_e31.z, _e33.w, _e35.x), _e38.y);
}

fn shade_guard(uv_2: vec2<f32>) -> vec4<f32> {
    var uv_3: vec2<f32>;
    var tile_12: vec2<f32>;
    var own: vec2<f32>;
    var corners_2: vec4<f32>;
    var y_5: i32 = -1i;
    var x_5: i32;
    var gain_1: f32;
    var sum_3: vec3<f32> = vec3(0f);
    var y_6: i32 = 0i;
    var x_6: i32;
    var from_1: vec2<f32>;
    var to_1: vec2<f32>;
    var least: f32;
    var m: f32;
    var held: f32;

    uv_3 = uv_2;
    let _e11 = uv_3;
    tile_12 = floor((_e11 * TILES));
    let _e15 = tile_12;
    let _e16 = limitOf(_e15);
    own = _e16;
    let _e18 = own;
    corners_2 = vec4(_e18.y);
    loop {
        let _e25 = y_5;
        if !((_e25 < 2i)) {
            break;
        }
        {
            x_5 = -1i;
            loop {
                let _e35 = x_5;
                if !((_e35 < 2i)) {
                    break;
                }
                {
                    let _e42 = x_5;
                    let _e45 = y_5;
                    if ((_e42 == 0i) && (_e45 == 0i)) {
                        continue;
                    }
                    let _e49 = tile_12;
                    let _e50 = x_5;
                    let _e52 = y_5;
                    let _e56 = inside((_e49 + vec2<f32>(f32(_e50), f32(_e52))));
                    let _e57 = limitOf(_e56);
                    gain_1 = _e57.y;
                    let _e60 = x_5;
                    let _e63 = y_5;
                    if ((_e60 < 1i) && (_e63 < 1i)) {
                        let _e68 = corners_2;
                        let _e70 = gain_1;
                        corners_2.x = min(_e68.x, _e70);
                    }
                    let _e72 = x_5;
                    let _e76 = y_5;
                    if ((_e72 > -1i) && (_e76 < 1i)) {
                        let _e81 = corners_2;
                        let _e83 = gain_1;
                        corners_2.y = min(_e81.y, _e83);
                    }
                    let _e85 = x_5;
                    let _e88 = y_5;
                    if ((_e85 < 1i) && (_e88 > -1i)) {
                        let _e94 = corners_2;
                        let _e96 = gain_1;
                        corners_2.z = min(_e94.z, _e96);
                    }
                    let _e98 = x_5;
                    let _e102 = y_5;
                    if ((_e98 > -1i) && (_e102 > -1i)) {
                        let _e108 = corners_2;
                        let _e110 = gain_1;
                        corners_2.w = min(_e108.w, _e110);
                    }
                }
                continuing {
                    let _e39 = x_5;
                    x_5 = (_e39 + 1i);
                }
            }
        }
        continuing {
            let _e29 = y_5;
            y_5 = (_e29 + 1i);
        }
    }
    loop {
        let _e117 = y_6;
        if !((_e117 < 3i)) {
            break;
        }
        {
            x_6 = 0i;
            loop {
                let _e126 = x_6;
                if !((_e126 < 4i)) {
                    break;
                }
                {
                    let _e133 = x_6;
                    let _e135 = y_6;
                    from_1 = (vec2<f32>(f32(_e133), f32(_e135)) / vec2<f32>(4f, 3f));
                    let _e143 = x_6;
                    let _e147 = y_6;
                    to_1 = (vec2<f32>((f32(_e143) + 1f), (f32(_e147) + 1f)) / vec2<f32>(4f, 3f));
                    let _e157 = corners_2;
                    let _e158 = from_1;
                    let _e159 = soft(_e157, _e158);
                    let _e160 = corners_2;
                    let _e161 = to_1;
                    let _e162 = soft(_e160, _e161);
                    let _e164 = corners_2;
                    let _e165 = from_1;
                    let _e167 = to_1;
                    let _e170 = soft(_e164, vec2<f32>(_e165.x, _e167.y));
                    let _e171 = corners_2;
                    let _e172 = to_1;
                    let _e174 = from_1;
                    let _e177 = soft(_e171, vec2<f32>(_e172.x, _e174.y));
                    least = min(min(_e159, _e162), min(_e170, _e177));
                    let _e181 = sum_3;
                    let _e182 = tile_12;
                    let _e183 = x_6;
                    let _e184 = y_6;
                    let _e185 = partOf(_e182, _e183, _e184);
                    let _e187 = toLight(_e185.xyz);
                    let _e188 = least;
                    sum_3 = (_e181 + (_e187 * _e188));
                }
                continuing {
                    let _e130 = x_6;
                    x_6 = (_e130 + 1i);
                }
            }
        }
        continuing {
            let _e121 = y_6;
            y_6 = (_e121 + 1i);
        }
    }
    let _e191 = own;
    let _e193 = sum_3;
    let _e197 = flashMetric((_e193 / vec3(12f)));
    m = floor(((min(_e191.x, _e197) * 65535f) + 0.5f));
    let _e206 = own;
    held = ceil((((1f - _e206.y) * 65535f) - 0.01f));
    let _e215 = m;
    let _e219 = m;
    let _e225 = held;
    let _e229 = held;
    return (vec4<f32>(floor((_e215 / 256f)), (_e219 - (floor((_e219 / 256f)) * 256f)), floor((_e225 / 256f)), (_e229 - (floor((_e229 / 256f)) * 256f))) / vec4(255f));
}

fn gainOf(tile_13: vec2<f32>) -> f32 {
    var tile_14: vec2<f32>;
    var state: vec4<f32>;

    tile_14 = tile_13;
    let _e11 = tile_14;
    let _e12 = inside(_e11);
    let _e13 = stateOf(_e12);
    state = _e13;
    let _e16 = state;
    let _e18 = state;
    let _e20 = bytes16_(_e16.z, _e18.w);
    return (1f - _e20);
}

fn withoutPureRed(shown: vec3<f32>) -> vec3<f32> {
    var shown_1: vec3<f32>;
    var bits: vec3<f32>;
    var light_1: vec3<f32>;
    var over: f32;
    var lum_1: f32;
    var rose: vec3<f32>;
    var to_2: vec3<f32>;
    var red_1: f32;

    shown_1 = shown;
    let _e13 = shown_1;
    bits = floor(((clamp(_e13, vec3(0f), vec3(1f)) * 255f) + vec3(0.5f)));
    let _e26 = bits;
    let _e30 = toLight((_e26 / vec3(255f)));
    light_1 = _e30;
    let _e32 = light_1;
    let _e34 = light_1;
    let _e36 = light_1;
    let _e39 = light_1;
    over = (_e32.x - (MOST_RED * ((_e34.x + _e36.y) + _e39.z)));
    let _e45 = over;
    if (_e45 <= 0f) {
        let _e48 = bits;
        return (_e48 / vec3(255f));
    }
    let _e52 = light_1;
    lum_1 = dot(_e52, vec3<f32>(0.2126f, 0.7152f, 0.0722f));
    let _e59 = lum_1;
    rose = (_e59 * ROSE);
    let _e62 = light_1;
    let _e63 = rose;
    let _e64 = over;
    let _e65 = over;
    let _e66 = rose;
    let _e68 = rose;
    light_1 = mix(_e62, _e63, vec3((_e64 / (_e65 + (MOST_RED * (_e66.y + _e68.z))))));
    let _e76 = light_1;
    to_2 = (pow(_e76, vec3(0.45454544f)) * 255f);
    let _e85 = to_2;
    red_1 = floor((_e85.x + 0.01f));
    let _e91 = red_1;
    let _e92 = to_2;
    let _e98 = red_1;
    let _e100 = min(ceil((_e92.yz - vec2(0.01f))), vec2(_e98));
    return (vec3<f32>(_e91, _e100.x, _e100.y) / vec3(255f));
}

fn shade_present(uv_4: vec2<f32>) -> vec4<f32> {
    var uv_5: vec2<f32>;
    var c_2: vec3<f32>;
    var tile_15: vec2<f32>;
    var a: f32;
    var b: f32;
    var d: f32;
    var e: f32;
    var own_1: f32;
    var f_3: f32;
    var g: f32;
    var h: f32;
    var i: f32;
    var corners_3: vec4<f32>;
    var gain_2: f32;

    uv_5 = uv_4;
    let _e13 = uv_5;
    let _e16 = uv_5;
    let _e21 = textureSampleLevel(iPicture, iSamp, vec2<f32>(_e13.x, (1f - _e16.y)), 0f);
    c_2 = _e21.xyz;
    let _e24 = uv_5;
    let _e27 = inside(floor((_e24 * TILES)));
    tile_15 = _e27;
    let _e29 = tile_15;
    let _e36 = gainOf((_e29 + vec2<f32>(-1f, -1f)));
    a = _e36;
    let _e38 = tile_15;
    let _e44 = gainOf((_e38 + vec2<f32>(0f, -1f)));
    b = _e44;
    let _e46 = tile_15;
    let _e52 = gainOf((_e46 + vec2<f32>(1f, -1f)));
    d = _e52;
    let _e54 = tile_15;
    let _e60 = gainOf((_e54 + vec2<f32>(-1f, 0f)));
    e = _e60;
    let _e62 = tile_15;
    let _e63 = gainOf(_e62);
    own_1 = _e63;
    let _e65 = tile_15;
    let _e70 = gainOf((_e65 + vec2<f32>(1f, 0f)));
    f_3 = _e70;
    let _e72 = tile_15;
    let _e78 = gainOf((_e72 + vec2<f32>(-1f, 1f)));
    g = _e78;
    let _e80 = tile_15;
    let _e85 = gainOf((_e80 + vec2<f32>(0f, 1f)));
    h = _e85;
    let _e87 = tile_15;
    let _e92 = gainOf((_e87 + vec2<f32>(1f, 1f)));
    i = _e92;
    let _e94 = own_1;
    let _e96 = a;
    let _e97 = b;
    let _e99 = e;
    let _e101 = b;
    let _e102 = d;
    let _e104 = f_3;
    let _e106 = e;
    let _e107 = g;
    let _e109 = h;
    let _e111 = f_3;
    let _e112 = h;
    let _e114 = i;
    corners_3 = min(vec4(_e94), vec4<f32>(min(min(_e96, _e97), _e99), min(min(_e101, _e102), _e104), min(min(_e106, _e107), _e109), min(min(_e111, _e112), _e114)));
    let _e119 = corners_3;
    let _e120 = uv_5;
    let _e122 = tile_15;
    let _e124 = soft(_e119, ((_e120 * TILES) - _e122));
    gain_2 = _e124;
    let _e126 = c_2;
    let _e127 = gain_2;
    let _e133 = withoutPureRed((_e126 * pow(_e127, 0.45454544f)));
    return vec4<f32>(_e133.x, _e133.y, _e133.z, 1f);
}

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    let p = vec2<f32>(select(-1.0, 3.0, i == 1u), select(-1.0, 3.0, i == 2u));
    var o: VsOut;
    o.pos = vec4<f32>(p, 0.0, 1.0);
    o.uv = p * 0.5 + vec2<f32>(0.5);
    return o;
}

@fragment
fn fs_main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {
    return shade_present(uv);
}
