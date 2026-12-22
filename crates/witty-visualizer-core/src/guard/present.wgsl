struct Guard {
    iGuardP: vec4<f32>,
    iView: vec4<f32>,
}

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

fn shade_reduce(uv: vec2<f32>) -> vec4<f32> {
    var uv_1: vec2<f32>;
    var grid: vec2<f32> = vec2<f32>(32f, 15f);
    var part: vec2<f32>;
    var from_: vec2<f32>;
    var to: vec2<f32>;
    var sum: vec3<f32> = vec3(0f);
    var n: f32 = 0f;
    var y: i32 = 0i;
    var py: f32;
    var x: i32;
    var px: f32;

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
        let _e50 = y;
        if !((_e50 < 128i)) {
            break;
        }
        {
            let _e57 = from_;
            let _e59 = y;
            py = ((_e57.y + f32(_e59)) + 0.5f);
            let _e65 = py;
            let _e66 = to;
            if (_e65 > _e66.y) {
                break;
            }
            x = 0i;
            loop {
                let _e71 = x;
                if !((_e71 < 64i)) {
                    break;
                }
                {
                    let _e78 = from_;
                    let _e80 = x;
                    px = ((_e78.x + f32(_e80)) + 0.5f);
                    let _e86 = px;
                    let _e87 = to;
                    if (_e86 > _e87.x) {
                        break;
                    }
                    let _e90 = sum;
                    let _e91 = px;
                    let _e92 = py;
                    let _e94 = global.iView;
                    let _e99 = px;
                    let _e100 = py;
                    let _e102 = global.iView;
                    let _e109 = textureSampleLevel(iPicture, iSamp, vec2<f32>((vec2<f32>(_e91, _e92) / _e94.xy).x, (1f - (vec2<f32>(_e99, _e100) / _e102.xy).y)), 0f);
                    let _e111 = toLight(_e109.xyz);
                    sum = (_e90 + _e111);
                    let _e113 = n;
                    n = (_e113 + 1f);
                }
                continuing {
                    let _e75 = x;
                    x = (_e75 + 1i);
                }
            }
        }
        continuing {
            let _e54 = y;
            y = (_e54 + 1i);
        }
    }
    let _e116 = sum;
    let _e117 = n;
    let _e126 = pow((_e116 / vec3(max(_e117, 1f))), vec3(0.45454544f));
    return vec4<f32>(_e126.x, _e126.y, _e126.z, 1f);
}

fn flashMetric(c: vec3<f32>) -> f32 {
    var c_1: vec3<f32>;
    var lum: f32;
    var sum_1: f32;
    var local: f32;
    var red: f32;

    c_1 = c;
    let _e10 = c_1;
    lum = dot(_e10, vec3<f32>(0.2126f, 0.7152f, 0.0722f));
    let _e17 = c_1;
    let _e19 = c_1;
    let _e22 = c_1;
    sum_1 = ((_e17.x + _e19.y) + _e22.z);
    let _e26 = sum_1;
    let _e29 = c_1;
    let _e31 = sum_1;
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

fn shade_guard(uv_2: vec2<f32>) -> vec4<f32> {
    var uv_3: vec2<f32>;
    var tile: vec2<f32> = vec2<f32>(8f, 5f);
    var sum_2: vec3<f32> = vec3(0f);
    var y_1: i32 = 0i;
    var x_1: i32;
    var f: vec2<f32>;
    var cur: f32;
    var was: vec4<f32>;
    var memory: f32;
    var allowed: f32;
    var local_1: f32;
    var gain: f32;
    var m: f32;

    uv_3 = uv_2;
    loop {
        let _e19 = y_1;
        if !((_e19 < 3i)) {
            break;
        }
        {
            x_1 = 0i;
            loop {
                let _e28 = x_1;
                if !((_e28 < 4i)) {
                    break;
                }
                {
                    let _e35 = x_1;
                    let _e39 = y_1;
                    f = (vec2<f32>((f32(_e35) + 0.5f), (f32(_e39) + 0.5f)) / vec2<f32>(4f, 3f));
                    let _e49 = sum_2;
                    let _e50 = uv_3;
                    let _e51 = tile;
                    let _e54 = f;
                    let _e56 = tile;
                    let _e60 = uv_3;
                    let _e61 = tile;
                    let _e64 = f;
                    let _e66 = tile;
                    let _e72 = textureSampleLevel(iPicture, iSamp, vec2<f32>(((floor((_e50 * _e51)) + _e54) / _e56).x, (1f - ((floor((_e60 * _e61)) + _e64) / _e66).y)), 0f);
                    let _e74 = toLight(_e72.xyz);
                    sum_2 = (_e49 + _e74);
                }
                continuing {
                    let _e32 = x_1;
                    x_1 = (_e32 + 1i);
                }
            }
        }
        continuing {
            let _e23 = y_1;
            y_1 = (_e23 + 1i);
        }
    }
    let _e76 = sum_2;
    let _e80 = flashMetric((_e76 / vec3(12f)));
    cur = _e80;
    let _e82 = uv_3;
    let _e85 = uv_3;
    let _e90 = textureSampleLevel(iGuard, iSampN, vec2<f32>(_e82.x, (1f - _e85.y)), 0f);
    was = _e90;
    let _e92 = was;
    let _e98 = was;
    memory = ((((_e92.x * 255f) * 256f) + (_e98.y * 255f)) / 65535f);
    let _e106 = cur;
    let _e107 = memory;
    let _e108 = global.iGuardP;
    let _e110 = global.iGuardP;
    memory = min(_e106, (_e107 + (_e108.z * _e110.x)));
    let _e115 = memory;
    let _e116 = global.iGuardP;
    allowed = (_e115 + _e116.y);
    let _e120 = cur;
    let _e121 = allowed;
    if (_e120 > _e121) {
        let _e123 = allowed;
        let _e124 = cur;
        local_1 = (_e123 / _e124);
    } else {
        local_1 = 1f;
    }
    let _e128 = local_1;
    gain = _e128;
    let _e130 = memory;
    m = floor(((_e130 * 65535f) + 0.5f));
    let _e137 = m;
    let _e143 = m;
    let _e151 = gain;
    return vec4<f32>((floor((_e137 / 256f)) / 255f), ((_e143 - (floor((_e143 / 256f)) * 256f)) / 255f), _e151, 1f);
}

fn shade_present(uv_4: vec2<f32>) -> vec4<f32> {
    var uv_5: vec2<f32>;
    var c_2: vec3<f32>;
    var gain_1: f32;

    uv_5 = uv_4;
    let _e10 = uv_5;
    let _e13 = uv_5;
    let _e18 = textureSampleLevel(iPicture, iSamp, vec2<f32>(_e10.x, (1f - _e13.y)), 0f);
    c_2 = _e18.xyz;
    let _e21 = uv_5;
    let _e24 = uv_5;
    let _e29 = textureSampleLevel(iGuard, iSampN, vec2<f32>(_e21.x, (1f - _e24.y)), 0f);
    gain_1 = _e29.z;
    let _e32 = c_2;
    let _e33 = gain_1;
    let _e38 = (_e32 * pow(_e33, 0.45454544f));
    return vec4<f32>(_e38.x, _e38.y, _e38.z, 1f);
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
