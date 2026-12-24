// Shared by every shader. Must match `Constants` in src/constants.rs.
cbuffer Frame : register(b0)
{
    float2 res;          // output size in pixels
    float2 mouse;        // smoothed, -1..1, y down
    float2 uv_scale;     // crops the picture to fill the screen
    float2 sun;          // brightest spot in the picture, picture uv
    float3 audio;        // bass, mid, treble, already scaled by the music amount
    float time;          // seconds, already scaled by speed
    float3 tint;         // linear
    float lod;           // mip level that matches the output size
    float parallax, drift, rain, glass;
    float snow, fog, rays, cursor_light;
    float motes, lightning, vignette, brightness;
    float saturation, warmth, has_depth, fade;
    float petals, embers, glow, wind;
    float has_behind;    // 1 when there is a picture of what near things hide
    float behind_step;   // how many mips smaller that picture is
    float2 depth_texel;  // size of one depth map pixel
};

struct Pixel
{
    float4 pos : SV_Position;
    float2 uv : TEXCOORD0; // 0..1, y down
};

Pixel vs_main(uint id : SV_VertexID)
{
    Pixel p;
    p.uv = float2((id << 1) & 2, id & 2);
    p.pos = float4(p.uv * float2(2, -2) + float2(-1, 1), 0, 1);
    return p;
}

static const float PI = 3.14159265;

float hash1(float n)
{
    n = frac(n * 0.1031);
    n *= n + 33.33;
    n *= n + n;
    return frac(n);
}

float hash(float2 p)
{
    float3 q = frac(p.xyx * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return frac((q.x + q.y) * q.z);
}

float2 hash2(float2 p)
{
    float3 q = frac(p.xyx * float3(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yzx + 33.33);
    return frac((q.xx + q.yz) * q.zy);
}

float noise(float2 p)
{
    float2 i = floor(p), f = frac(p);
    f = f * f * f * (f * (f * 6 - 15) + 10);
    return lerp(lerp(hash(i), hash(i + float2(1, 0)), f.x),
                lerp(hash(i + float2(0, 1)), hash(i + 1), f.x), f.y);
}

float fbm(float2 p, int octaves)
{
    float sum = 0, amp = 0.5;
    [loop] for (int i = 0; i < octaves; i++)
    {
        sum += amp * noise(p);
        p = mul(float2x2(1.6, 1.2, -1.2, 1.6), p) + 17.3;
        amp *= 0.5;
    }
    return sum;
}

float luma(float3 c) { return dot(c, float3(0.2126, 0.7152, 0.0722)); }

// Brightness, saturation, warmth, vignette, then a soft shoulder and a dither.
float4 finish(float3 c, float2 uv, float2 pixel)
{
    // A sun or a lamp is far brighter than white. Let it stay lit when the scene is darkened.
    float hot = smoothstep(0.8, 1.0, max(c.r, max(c.g, c.b)));
    c *= 1 + hot * saturate(0.5 - brightness) * 7;
    c *= exp2((brightness - 0.5) * 3.2);
    c = max(0, lerp(luma(c).xxx, c, saturation * 2));
    float w = (warmth - 0.5) * 2;
    c *= float3(1 + 0.32 * w, 1 + 0.03 * w, 1 - 0.32 * w);
    float2 v = (uv - 0.5) * float2(1.05, 1.15);
    c *= 1 - vignette * smoothstep(0.12, 0.62, dot(v, v) * 1.55);
    c = c < 0.88 ? c : 0.88 + 0.12 * (1 - exp((0.88 - c) / 0.12));
    float grain = hash(pixel + frac(time) * 61) - 0.5;
    c += grain * (0.0035 * sqrt(max(c, 0)) + 0.0003);
    return float4(max(c, 0), 1);
}
