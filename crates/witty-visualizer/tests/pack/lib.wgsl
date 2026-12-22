struct Frame {
    iTimes: vec4<f32>,
    iBands: vec4<f32>,
    iStyle: vec4<f32>,
    iView: vec4<f32>,
    iPalA: vec4<f32>,
    iPalB: vec4<f32>,
    iPalC: vec4<f32>,
    iPalD: vec4<f32>,
    iBeats: vec4<f32>,
    iParams: array<vec4<f32>, 4>,
}

@group(0) @binding(0)
var<uniform> global: Frame;

@group(0) @binding(1)
var iAudio: texture_2d<f32>;

@group(0) @binding(2)
var iPrev: texture_2d<f32>;

@group(0) @binding(3)
var iSamp: sampler;

fn wv_row(x: f32, row: f32) -> f32 {
    var x_1: f32;
    var row_1: f32;

    x_1 = x;
    row_1 = row;
    let _e27 = x_1;
    let _e28 = row_1;
    let _e35 = textureSampleLevel(iAudio, iSamp, vec2<f32>(_e27, ((_e28 + 0.5f) / 68f)), 0f);
    return _e35.x;
}

fn spectrum(x_2: f32) -> f32 {
    var x_3: f32;

    x_3 = x_2;
    let _e25 = x_3;
    let _e27 = wv_row(_e25, 0f);
    return _e27;
}

fn waveL(x_4: f32) -> f32 {
    var x_5: f32;

    x_5 = x_4;
    let _e25 = x_5;
    let _e27 = wv_row(_e25, 1f);
    return ((_e27 * 2f) - 1f);
}

fn waveR(x_6: f32) -> f32 {
    var x_7: f32;

    x_7 = x_6;
    let _e25 = x_7;
    let _e27 = wv_row(_e25, 2f);
    return ((_e27 * 2f) - 1f);
}

fn wave(x_8: f32) -> f32 {
    var x_9: f32;

    x_9 = x_8;
    let _e26 = x_9;
    let _e27 = waveL(_e26);
    let _e28 = x_9;
    let _e29 = waveR(_e28);
    return (0.5f * (_e27 + _e29));
}

fn peak(x_10: f32) -> f32 {
    var x_11: f32;

    x_11 = x_10;
    let _e25 = x_11;
    let _e27 = wv_row(_e25, 3f);
    return _e27;
}

fn history(x_12: f32, age: f32) -> f32 {
    var x_13: f32;
    var age_1: f32;

    x_13 = x_12;
    age_1 = age;
    let _e27 = x_13;
    let _e29 = age_1;
    let _e36 = wv_row(_e27, (4f + (clamp(_e29, 0f, 1f) * 63f)));
    return _e36;
}

fn prev(uv: vec2<f32>) -> vec4<f32> {
    var uv_1: vec2<f32>;

    uv_1 = uv;
    let _e25 = uv_1;
    let _e28 = uv_1;
    let _e33 = textureSampleLevel(iPrev, iSamp, vec2<f32>(_e25.x, (1f - _e28.y)), 0f);
    return _e33;
}

fn palette(t: f32) -> vec3<f32> {
    var t_1: f32;

    t_1 = t;
    let _e25 = global.iPalA;
    let _e27 = global.iPalB;
    let _e30 = global.iPalC;
    let _e32 = t_1;
    let _e34 = global.iPalD;
    return (_e25.xyz + (_e27.xyz * cos((6.2831855f * ((_e30.xyz * _e32) + _e34.xyz)))));
}

fn rot(a: f32) -> mat2x2<f32> {
    var a_1: f32;
    var c: f32;
    var s: f32;

    a_1 = a;
    let _e25 = a_1;
    c = cos(_e25);
    let _e28 = a_1;
    s = sin(_e28);
    let _e31 = c;
    let _e32 = s;
    let _e34 = s;
    let _e35 = c;
    return mat2x2<f32>(vec2<f32>(_e31, -(_e32)), vec2<f32>(_e34, _e35));
}

fn centred(uv_2: vec2<f32>) -> vec2<f32> {
    var uv_3: vec2<f32>;

    uv_3 = uv_2;
    let _e25 = uv_3;
    let _e30 = global.iView;
    return ((_e25 - vec2(0.5f)) * vec2<f32>((2f * _e30.z), 2f));
}

fn hash(n: f32) -> f32 {
    var n_1: f32;

    n_1 = n;
    let _e25 = n_1;
    return fract((sin((_e25 * 127.1f)) * 43758.547f));
}

fn hash_1(p: vec2<f32>) -> f32 {
    var p_1: vec2<f32>;

    p_1 = p;
    let _e25 = p_1;
    return fract((sin(dot(_e25, vec2<f32>(127.1f, 311.7f))) * 43758.547f));
}

fn hash2_(p_2: vec2<f32>) -> vec2<f32> {
    var p_3: vec2<f32>;

    p_3 = p_2;
    let _e25 = p_3;
    let _e30 = p_3;
    return fract((sin(vec2<f32>(dot(_e25, vec2<f32>(127.1f, 311.7f)), dot(_e30, vec2<f32>(269.5f, 183.3f)))) * 43758.547f));
}

fn noise(p_4: vec2<f32>) -> f32 {
    var p_5: vec2<f32>;
    var i: vec2<f32>;
    var f: vec2<f32>;

    p_5 = p_4;
    let _e25 = p_5;
    i = floor(_e25);
    let _e28 = p_5;
    f = fract(_e28);
    let _e31 = f;
    let _e32 = f;
    let _e36 = f;
    f = ((_e31 * _e32) * (vec2(3f) - (2f * _e36)));
    let _e41 = i;
    let _e42 = hash_1(_e41);
    let _e43 = i;
    let _e48 = hash_1((_e43 + vec2<f32>(1f, 0f)));
    let _e49 = f;
    let _e52 = i;
    let _e57 = hash_1((_e52 + vec2<f32>(0f, 1f)));
    let _e58 = i;
    let _e63 = hash_1((_e58 + vec2<f32>(1f, 1f)));
    let _e64 = f;
    let _e67 = f;
    return mix(mix(_e42, _e48, _e49.x), mix(_e57, _e63, _e64.x), _e67.y);
}

fn fbm(p_6: vec2<f32>) -> f32 {
    var p_7: vec2<f32>;
    var v: f32 = 0f;
    var a_2: f32 = 0.5f;
    var i_1: i32 = 0i;

    p_7 = p_6;
    loop {
        let _e31 = i_1;
        if !((_e31 < 4i)) {
            break;
        }
        {
            let _e38 = v;
            let _e39 = a_2;
            let _e40 = p_7;
            let _e41 = noise(_e40);
            v = (_e38 + (_e39 * _e41));
            let _e44 = p_7;
            p_7 = ((_e44 * 2.03f) + vec2<f32>(17f, 9f));
            let _e51 = a_2;
            a_2 = (_e51 * 0.5f);
        }
        continuing {
            let _e35 = i_1;
            i_1 = (_e35 + 1i);
        }
    }
    let _e54 = v;
    return _e54;
}

fn segment(p_8: vec2<f32>, a_3: vec2<f32>, b: vec2<f32>) -> f32 {
    var p_9: vec2<f32>;
    var a_4: vec2<f32>;
    var b_1: vec2<f32>;
    var pa: vec2<f32>;
    var ba: vec2<f32>;

    p_9 = p_8;
    a_4 = a_3;
    b_1 = b;
    let _e29 = p_9;
    let _e30 = a_4;
    pa = (_e29 - _e30);
    let _e33 = b_1;
    let _e34 = a_4;
    ba = (_e33 - _e34);
    let _e37 = pa;
    let _e38 = ba;
    let _e39 = pa;
    let _e40 = ba;
    let _e42 = ba;
    let _e43 = ba;
    return length((_e37 - (_e38 * clamp((dot(_e39, _e40) / max(dot(_e42, _e43), 0.00000001f)), 0f, 1f))));
}
