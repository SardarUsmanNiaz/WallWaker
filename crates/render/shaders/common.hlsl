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
    float aurora, stars, fireworks, bubbles;
    float ripples, caustics, soften, grain;
    float tape, pixels, contrast, hue;
    float wash;
    float3 unused;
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

// Turns a colour round the wheel without changing how bright it looks.
float3 turn_hue(float3 c, float turns)
{
    float y = dot(c, float3(0.299, 0.587, 0.114));
    float2 iq = float2(dot(c, float3(0.596, -0.274, -0.322)), dot(c, float3(0.211, -0.523, 0.312)));
    float s, k;
    sincos(turns * 2 * PI, s, k);
    iq = float2(iq.x * k - iq.y * s, iq.x * s + iq.y * k);
    return max(0, y + iq.x * float3(0.956, -0.272, -1.106) + iq.y * float3(0.621, -0.647, 1.703));
}

// The same brightness, but in shades of the tint: shadows lean on, towards purple for a warm
// tint, and the brightest parts stay close to white.
float3 washed(float3 c)
{
    float y = luma(c), s = sqrt(saturate(y));
    float3 colour = lerp(turn_hue(tint * tint, 0.15) + 0.01, tint, smoothstep(0.05, 0.7, s));
    colour *= y / max(luma(colour), 1e-3);
    return lerp(colour, y, 0.6 * smoothstep(0.55, 1.1, s));
}

// The whole grade, film grain, then a soft shoulder and a dither.
float4 finish(float3 c, float2 uv, float2 pixel)
{
    c *= exp2((brightness - 0.5) * 3.2);
    [branch] if (abs(contrast - 0.5) > 0.002)
        c = 0.16 * pow(max(c, 1e-5) / 0.16, exp2((contrast - 0.5) * 2));
    c = max(0, lerp(luma(c).xxx, c, saturation * 2));
    [branch] if (wash > 0)
        c = lerp(c, washed(c), wash);
    [branch] if (abs(hue - 0.5) > 0.002)
        c = turn_hue(c, hue - 0.5);
    float w = (warmth - 0.5) * 2;
    c *= float3(1 + 0.32 * w, 1 + 0.03 * w, 1 - 0.32 * w);
    float2 v = (uv - 0.5) * float2(1.05, 1.15);
    c *= 1 - vignette * smoothstep(0.12, 0.62, dot(v, v) * 1.55);
    [branch] if (grain > 0)
    {
        // Specks a little larger than a pixel, different twelve times a second.
        float frame = floor(time * 12) * 7.31;
        float speck = noise(pixel * 0.62 + hash2(frame) * 400) + 0.6 * hash(pixel + frac(frame * 0.137) * 300) - 0.8;
        c = max(0, c * (1 + speck * grain * 0.85) + speck * grain * 0.018);
    }
    c = c < 0.88 ? c : 0.88 + 0.12 * (1 - exp((0.88 - c) / 0.12));
    float dither = hash(pixel + frac(time) * 61) - 0.5;
    c += dither * (0.0035 * sqrt(max(c, 0)) + 0.0003);
    return float4(max(c, 0), 1);
}
