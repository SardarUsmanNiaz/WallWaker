// Brings a still picture to life using its depth map (1 = near, 0 = far).
Texture2D<float3> picture : register(t0);
Texture2D<float> depth_map : register(t1);
Texture2D<float4> behind_map : register(t2); // what near things hide; alpha is its depth
SamplerState smp : register(s0);

float depth_at(float2 uv) { return depth_map.SampleLevel(smp, uv, 0); }

static const float FOCUS = 0.3; // the distance that stays still

// Walks from the nearest plane backwards until it meets the picture's surface.
float2 find_surface(float2 uv, float2 cam, out float depth, out float hit)
{
    const int STEPS = 16;
    float layer = 1, step_size = 1.0 / STEPS;
    float2 p = uv + cam * (1 - FOCUS);
    float d = depth_at(p), before = 0;
    [loop] for (int i = 0; i < STEPS && d < layer; i++)
    {
        before = layer - d;
        layer -= step_size;
        p = uv + cam * (layer - FOCUS);
        d = depth_at(p);
    }
    float after = max(d - layer, 0);
    hit = layer + step_size * after / max(after + before, 1e-4);
    p = uv + cam * (hit - FOCUS);
    depth = depth_at(p);
    return p;
}

// Where the view has moved something near aside, the picture has nothing to show and would be
// pulled like rubber. Returns how much of that is going on at `p`.
float torn(float2 p, float2 cam, float depth, float hit)
{
    float reach = max(abs(cam.x) / depth_texel.x, abs(cam.y) / depth_texel.y); // in depth pixels
    if (reach < 0.5)
        return 0;
    float2 u = cam / reach;
    float pull = (depth_at(p - u) - depth_at(p + u)) * 0.5 * reach;
    return max(smoothstep(0.7, 1.7, pull), smoothstep(0.06, 0.14, depth - hit));
}

// Finds the same spot in the second layer, which is smooth enough for a few plain steps.
float2 find_behind(float2 uv, float2 cam, out float depth)
{
    float2 p = uv;
    [unroll] for (int i = 0; i < 4; i++)
    {
        depth = behind_map.SampleLevel(smp, p, 2).a;
        p = uv + cam * (depth - FOCUS);
    }
    return p;
}

// 1 in open sky, which has depth 0, fading to 0 before anything that stands in front of it.
float open_sky(float2 p)
{
    return smoothstep(0.02, 0.0, depth_at(p)) * smoothstep(0.03, 0.002, depth_map.SampleLevel(smp, p, 4));
}

// Clouds drift by pushing the sky along twice, half a turn apart, and always showing mostly
// the copy that has been pushed least.
float3 moving_sky(float2 p, float level, float3 still)
{
    float sky = open_sky(p);
    if (sky <= 0.01)
        return still;
    float2 from_sun = (p - sun) / uv_scale * float2(res.x / res.y, 1);
    float2 push = float2(0.022 + 0.05 * wind, 0.003) * uv_scale * sky * smoothstep(0.05, 0.22, length(from_sun));
    float a = frac(time * (0.018 + 0.05 * wind)), b = frac(a + 0.5);
    float2 pa = p - push * (a - 0.5), pb = p - push * (b - 0.5);
    float wa = (1 - abs(2 * a - 1)) * open_sky(pa), wb = abs(2 * a - 1) * open_sky(pb);
    float3 moved = (picture.SampleLevel(smp, pa, level) * wa + picture.SampleLevel(smp, pb, level) * wb) / max(wa + wb, 1e-3);
    return lerp(still, moved, sky * saturate((wa + wb) * 3));
}

float vividness(float3 c)
{
    float top = max(c.r, max(c.g, c.b));
    return 0.12 + 0.88 * smoothstep(0.25, 0.7, (top - min(c.r, min(c.g, c.b))) / max(top, 1e-3));
}

// How bright it is around here. x: on the brightest side. y: the same, but white counts for
// little, so a window can stand out from snow. z: on average.
float3 surroundings(float2 p)
{
    float3 a = float3(0, 0, luma(picture.SampleLevel(smp, p, lod + 7.5)));
    [unroll] for (int i = 0; i < 4; i++)
    {
        float3 c = picture.SampleLevel(smp, p + float2(i < 2 ? 0.17 : -0.17, i % 2 ? 0.15 : -0.15) * uv_scale, lod + 6.5);
        a.xy = max(a.xy, luma(c) * float2(1, vividness(c)));
    }
    return a;
}

// Light spilling from whatever is much brighter than its surroundings, with a flicker.
float3 bloom(float2 p, float3 around)
{
    float3 sum = 0;
    // Sky next to a dark hill is brighter than average there, but not brighter than the other sky.
    float dark = max(around.y, around.z) * 1.2 + 0.05;
    // Lamps, neon and sunsets are colourful; snow and clouds are not, and shouldn't shimmer.
    // The heart of a lamp or a low sun is white too, so what lies around it counts as well.
    float vivid = vividness(picture.SampleLevel(smp, p, lod + 6.2));
    [unroll] for (int i = 0; i < 4; i++)
    {
        float level = 2.2 + i * 1.15;
        float2 o = exp2(level) * 0.6 / res * uv_scale;
        float3 c = (picture.SampleLevel(smp, p + o * float2(0.9, 0.4), lod + level) + picture.SampleLevel(smp, p + o * float2(-0.4, 0.9), lod + level)
                  + picture.SampleLevel(smp, p + o * float2(-0.9, -0.4), lod + level) + picture.SampleLevel(smp, p + o * float2(0.4, -0.9), lod + level)) / 4;
        float l = luma(c);
        sum += c * max(vivid, vividness(c)) * max(0, l - dark) / max(l, 1e-3) * (1.0 - i * 0.05);
    }
    float flicker = noise(p * float2(52, 34) + float2(time * 1.1, -time * 0.8));
    return sum * (0.9 + 0.2 * flicker) * (1 + 1.2 * audio.y);
}

// Particles belong to a distance; anything in the picture nearer than that hides them.
float in_front(float layer_near, float depth)
{
    return smoothstep(-0.10, 0.06, layer_near - depth);
}

float rain_layers(float2 p, float depth)
{
    float sum = 0;
    [unroll] for (int i = 0; i < 5; i++)
    {
        float n = i / 4.0;
        float scale = lerp(74, 15, n);
        float2 q = p;
        q.x += q.y * lerp(0.05, 0.09, n) + i * 3.7;
        float column = floor(q.x * scale);
        float speed = lerp(1.3, 2.3, n) * (0.85 + 0.3 * hash1(column + i * 91));
        float y = q.y * lerp(3.4, 1.15, n) - time * speed + hash1(column * 1.7 + i * 13) * 40;
        float2 cell = float2(column, floor(y));
        float r = hash(cell + i * 57.3);
        float x = frac(q.x * scale) - 0.5 - (hash(cell + 9.1) - 0.5) * 0.7;
        float fy = frac(y);
        float len = lerp(0.18, 0.42, hash(cell + 4.4));
        float body = smoothstep(1 - len, 0.97, fy) * smoothstep(1.0, 0.98, fy);
        float wide = lerp(0.10, 0.045, n) + 0.02;
        float streak = smoothstep(wide, 0, abs(x)) * body * step(r, rain * 0.85 + 0.05);
        sum += streak * lerp(0.16, 0.5, n) * in_front(lerp(0.08, 1.2, n), depth);
    }
    return sum;
}

float snow_layers(float2 p, float depth)
{
    float sum = 0;
    [unroll] for (int i = 0; i < 7; i++)
    {
        float n = i / 6.0;
        float scale = lerp(34, 4.5, n * n * 0.4 + n * 0.6);
        float2 q = p * scale;
        q.y -= time * lerp(1.5, 1.05, n);
        q.x += sin(time * 0.35 + i * 2.1 + q.y * 0.25) * 0.7 + time * 0.18 + i * 5.3;
        float2 cell = floor(q), f = frac(q) - 0.5;
        float2 r = hash2(cell + i * 31.7);
        float2 c = (r - 0.5) * 0.62 + 0.09 * float2(sin(time * 1.3 + r.x * 40), cos(time + r.y * 40));
        float size = lerp(0.07, 0.17, r.x) * lerp(1, 0.8, n);
        float flake = smoothstep(size, size * lerp(0.35, 0.0, n), length(f - c));
        flake *= step(hash(cell + 3.3), 0.15 + snow * 0.75);
        sum += flake * lerp(0.55, 0.62, 1 - n) * in_front(lerp(0.1, 1.2, n), depth);
    }
    return sum;
}

float3 mote_layers(float2 p, float depth)
{
    float3 sum = 0;
    [unroll] for (int i = 0; i < 4; i++)
    {
        float n = i / 3.0;
        float scale = lerp(9, 3.2, n);
        float2 q = p * scale + float2(i * 7.7, i * 3.1 + time * 0.05 * (1 + n));
        float2 cell = floor(q);
        float2 r = hash2(cell + i * 11.9);
        float2 wander = float2(sin(time * (0.25 + 0.3 * r.x) + r.y * 30), cos(time * (0.2 + 0.35 * r.y) + r.x * 30));
        float d = length(frac(q) - 0.5 - (r - 0.5) * 0.3 - wander * 0.2);
        float size = lerp(0.018, 0.034, r.y);
        float glow = size * size / (d * d + size * size * 0.35) * smoothstep(0.3, 0.05, d);
        float blink = 0.35 + 0.65 * pow(0.5 + 0.5 * sin(time * (0.6 + r.x) + r.y * 50), 2);
        float alive = step(hash(cell + 8.8), 0.12 + motes * 0.6);
        sum += lerp(tint, 1, saturate(glow - 1.2) * 0.6) * glow * blink * alive * in_front(lerp(0.25, 1.2, n), depth);
    }
    return sum * (0.7 + 1.6 * audio.y);
}

// Petals and leaves tumble down on the wind. rgb is already multiplied by the coverage in a.
float4 petal_layers(float2 p, float depth, float light)
{
    float4 sum = 0;
    [unroll] for (int i = 0; i < 6; i++)
    {
        float n = i / 5.0;
        float2 q = p * lerp(21, 3.8, sqrt(n));
        q.y -= time * lerp(1.0, 0.6, n);
        q.x -= time * lerp(0.6, 0.42, n) * (0.5 + wind) + 0.5 * sin(time * 0.4 + i * 2.0 + q.y * 0.35) - i * 4.7;
        float2 cell = floor(q);
        float2 r = hash2(cell + i * 23.1);
        if (hash(cell + 6.1 + i) > 0.05 + petals * 0.42)
            continue;
        float2 d = frac(q) - 0.5 - (r - 0.5) * 0.45 - 0.09 * float2(sin(time * 1.1 + r.x * 40), cos(time * 0.8 + r.y * 40));
        float s, k;
        sincos(r.x * 6.28 + time * (r.y - 0.5) * 2.4, s, k);
        d = float2(d.x * k - d.y * s, d.x * s + d.y * k) / lerp(0.12, 0.19, r.y);
        float turn = cos(time * (1.1 + r.y * 1.6) + r.x * 20);
        d.y /= max(abs(turn), 0.22);
        float inside = 0.5 * (1 - d.x * d.x) - abs(d.y);
        float a = smoothstep(0, lerp(0.14, 0.5, n * n * n), inside) * in_front(lerp(0.1, 1.2, n), depth) * lerp(0.95, 0.8, n);
        float shade = lerp(0.6, 1.1, turn * 0.5 + 0.5) * (1 - 0.22 * smoothstep(0.09, 0, abs(d.y)));
        float3 c = (tint * lerp(0.7, 1.15, r.x) + 0.10 * r.y) * shade * light;
        sum = float4(lerp(sum.rgb, c, a), a + sum.a * (1 - a));
    }
    return sum;
}

float3 ember_layers(float2 p, float depth)
{
    float3 sum = 0;
    [unroll] for (int i = 0; i < 5; i++)
    {
        float n = i / 4.0;
        float2 q = p * lerp(17, 4.6, n);
        q.y += time * lerp(1.3, 0.95, n);
        q.x += 0.55 * sin(time * 0.6 + i * 1.9 + q.y * 0.6) - time * 0.15 + i * 6.1;
        float2 cell = floor(q);
        float2 r = hash2(cell + i * 17.3);
        float2 d = frac(q) - 0.5 - (r - 0.5) * 0.5 - 0.1 * float2(sin(time * 1.7 + r.x * 40), 0);
        float far = length(d * float2(1, 0.6));
        float size = lerp(0.022, 0.046, r.y * r.y);
        float heat = size * size / (far * far + size * size * 0.3) * smoothstep(0.32, 0.04, far);
        float alive = step(hash(cell + 5.2 + i), 0.08 + embers * 0.6);
        float flicker = 0.35 + 0.9 * noise(float2(r.x * 90 + time * 4, i * 7.7));
        sum += lerp(tint, float3(1, 0.86, 0.55), saturate(heat - 1) * 0.7) * heat * alive * flicker * in_front(lerp(0.15, 1.2, n), depth);
    }
    return sum * lerp(0.2, 1.15, p.y) * (0.8 + 1.4 * audio.x);
}

// xy: how far each droplet bends the picture. z: how clear the misted glass is.
float3 glass_drops(float2 p)
{
    float3 sum = 0;
    [unroll] for (int i = 0; i < 2; i++) // running drops
    {
        float2 grid = i == 0 ? float2(7, 1.7) : float2(12, 2.6);
        float2 q = p * grid + i * float2(5.3, 2.7);
        float column = floor(q.x);
        float cr = hash1(column + i * 43);
        q.y += cr * 19 - time * lerp(0.05, 0.11, cr);
        float2 cell = float2(column, floor(q.y));
        float2 f = frac(q) - float2(0.5, 0);
        float2 r = hash2(cell + i * 77);
        if (r.x > 0.2 + glass * 0.75)
            continue;
        // Drops cling, slip, and cling again.
        float phase = frac(time * lerp(0.045, 0.085, r.y) + r.x * 7);
        float slide = 0.3 * smoothstep(0.05, 0.2, phase) + 0.25 * smoothstep(0.4, 0.5, phase) + 0.45 * smoothstep(0.7, 0.95, phase);
        float2 centre = float2((r.y - 0.5) * 0.5, lerp(0.12, 0.9, slide));
        float life = smoothstep(0, 0.06, phase) * smoothstep(1, 0.96, phase);
        centre.x += 0.045 * sin(f.y * 21 + r.x * 30);
        float2 d = (f - centre) / grid * grid.x; // back to square units
        float size = lerp(0.10, 0.16, r.x) * life;
        float drop = smoothstep(size, size * 0.55, length(d * float2(1, 0.8)));
        float above = step(f.y, centre.y);
        float trail = above * smoothstep(size * 0.75, size * 0.3, abs(d.x)) * smoothstep(centre.y - 0.75, centre.y, f.y) * life;
        float2 bead = float2(d.x, (frac(f.y * 13) - 0.5) / 13 / grid.y * grid.x);
        float beads = trail * smoothstep(size * 0.34, size * 0.1, length(bead));
        sum.xy += d / max(size, 1e-3) * drop + bead / max(size, 1e-3) * beads * 1.5;
        sum.z = max(sum.z, max(drop, trail * 0.85));
    }
    [unroll] for (int j = 0; j < 2; j++) // still droplets
    {
        float2 q = p * (j == 0 ? 26 : 47) + j * 13.7;
        float2 cell = floor(q), f = frac(q) - 0.5;
        float2 r = hash2(cell + j * 5.5);
        float life = frac(time * 0.03 * (0.5 + r.x) + r.y);
        float size = lerp(0.12, 0.34, r.x * r.x) * smoothstep(0, 0.15, life) * smoothstep(1, 0.8, life);
        float2 d = f - (r - 0.5) * 0.35;
        float drop = smoothstep(size, size * 0.5, length(d)) * step(hash(cell + 2.2), glass * 0.65);
        sum.xy += d / max(size, 1e-3) * drop * 0.7;
        sum.z = max(sum.z, drop);
    }
    return sum;
}

// A distant flash or two, well under three per second, with a soft onset.
float flash(float t)
{
    float slot = floor(t / 6.5), x = t - slot * 6.5 - 0.6 - hash1(slot + 5) * 4;
    if (hash1(slot + 71) > 0.35 + lightning * 0.5 || x < 0)
        return 0;
    float a = smoothstep(0, 0.05, x) * exp(-x * 5);
    float y = x - 0.45;
    return a * 0.7 + step(0, y) * smoothstep(0, 0.05, y) * exp(-max(y, 0) * 3.5);
}

float4 ps_main(Pixel px) : SV_Target
{
    float aspect = res.x / res.y;
    float2 p = float2(px.uv.x * aspect, px.uv.y);

    // Zoom in slightly so camera movement never shows the picture's edge.
    float travel = saturate(max(parallax, drift));
    float zoom = 1 - 0.085 * travel - 0.012 * audio.x;
    float2 view = float2(sin(time * 0.23), 0.6 * cos(time * 0.19)) * 0.016 * drift + mouse * float2(0.034, 0.024) * parallax;
    float2 cam = (view + (px.uv - 0.5) * 0.024 * sin(time * 0.13) * drift) * uv_scale; // and slowly in and out

    float3 drops = 0;
    [branch] if (glass > 0)
        drops = glass_drops(p);

    float2 uv = 0.5 + (px.uv - 0.5) * uv_scale * zoom - drops.xy * 0.035 * uv_scale;
    float depth, hit;
    float2 at = find_surface(uv, cam, depth, hit);

    float blur = glass > 0 ? (1 - drops.z) * (1.2 + 2.6 * glass) : 0;
    float3 c = picture.SampleLevel(smp, at, lod + blur);
    [branch] if (blur > 0.5) // hide mip blockiness with a small rotated kernel
    {
        float2 o = exp2(lod + blur - 0.5) / float2(res * 1.0) * uv_scale;
        c = (c + picture.SampleLevel(smp, at + o * float2(0.9, 0.4), lod + blur) + picture.SampleLevel(smp, at + o * float2(-0.4, 0.9), lod + blur)
               + picture.SampleLevel(smp, at + o * float2(-0.9, -0.4), lod + blur) + picture.SampleLevel(smp, at + o * float2(0.4, -0.9), lod + blur)) / 5;
    }
    float3 ambient = picture.SampleLevel(smp, 0.5, 16);
    [branch] if (wind > 0)
        c = moving_sky(at, lod + blur, c);
    [branch] if (has_behind > 0)
    {
        float gap = torn(at, cam, depth, hit);
        [branch] if (gap > 0)
        {
            float back;
            float2 there = find_behind(uv, cam, back);
            c = lerp(c, behind_map.SampleLevel(smp, there, max(lod + blur - behind_step, 0.8)).rgb, gap);
            depth = lerp(depth, back, gap);
        }
    }
    float3 around = 1;
    [branch] if (glow > 0 || brightness < 0.5)
        around = surroundings(at);
    // A sun or a lamp is far brighter than a picture can say. Let it stay lit when the scene is darkened.
    float light = luma(c);
    float hot = smoothstep(0.35, 0.65, light) * smoothstep(1.4, 2.8, max(light / (around.x + 0.02), vividness(c) * light / (around.z + 0.02)));
    float white = smoothstep(0.66, 1.0, max(c.r, max(c.g, c.b))); // As bright as it gets, so probably a light.
    c *= 1 + max(hot, white * white * white) * saturate(0.5 - brightness) * 5;
    float far = 1 - depth;

    [branch] if (glow > 0)
        c += bloom(at, around) * glow * 1.9;

    [branch] if (cursor_light > 0)
    {
        float2 e = 3.0 / 900.0;
        float2 slope = float2(depth_at(at + float2(e.x, 0)) - depth_at(at - float2(e.x, 0)),
                              depth_at(at + float2(0, e.y)) - depth_at(at - float2(0, e.y)));
        slope /= 1 + 150 * dot(slope, slope); // Where one thing ends and another begins is not a cliff.
        float3 normal = normalize(float3(-slope * 9, 1));
        float3 to_light = float3((mouse * 0.5 + 0.5) * float2(aspect, 1) - p, 0.34 - 0.22 * depth);
        float falloff = 1 / (1 + 11 * dot(to_light, to_light));
        float3 dir = normalize(to_light);
        float lit = saturate(dot(normal, dir));
        float shine = pow(saturate(dot(normal, normalize(dir + float3(0, 0, 1)))), 40);
        c += tint * cursor_light * falloff * (c * lit * 9 + (luma(c) + 0.02) * shine * 0.7) * (0.9 + 0.8 * audio.x);
    }

    [branch] if (fog > 0)
    {
        float2 q = p * float2(1.3, 2.6) + view * 14 * far;
        float bank = fbm(q + float2(time * 0.045, 0), 4) * 0.65 + fbm(q * 1.9 - float2(time * 0.07, time * 0.012), 3) * 0.45;
        float amount = fog * smoothstep(0.02, 0.95, far * 0.85 + px.uv.y * 0.3) * smoothstep(0.12, 0.85, bank + fog * 0.2);
        float3 air = lerp(ambient, luma(ambient).xxx, 0.35) * 1.5 * lerp(1, tint, 0.4) + 0.025 * tint;
        c = lerp(c, air, saturate(amount * 0.95));
    }

    [branch] if (rays > 0)
    {
        float2 from = ((sun - 0.5) / (uv_scale * zoom) + 0.5) * float2(aspect, 1);
        float2 d = p - from;
        float dist = max(length(d), 1e-4);
        float2 way = d / dist; // Going round a circle in the noise, so there is no seam where it closes.
        float beams = noise(way * 9 + float2(3, time * 0.09)) * noise(way * 23 + float2(-5, 7 - time * 0.13));
        beams = smoothstep(0.08, 0.75, beams) * smoothstep(1.7, 0.1, dist) * smoothstep(0.0, 0.22, dist);
        float halo = exp(-dist * 4.2) * 0.35;
        float3 light = tint * (beams * 0.42 + halo) * rays * (0.25 + 0.75 * far) * (1 + 1.4 * audio.x);
        c += light * (0.25 + 1.3 * luma(ambient) + 0.7 * c);
    }

    [branch] if (lightning > 0)
        c += flash(time) * lightning * (0.15 + 0.85 * far * far) * float3(0.62, 0.74, 1) * (c * 5 + 0.09);

    [branch] if (rain > 0)
    {
        float3 lit = picture.SampleLevel(smp, at, 6) * 1.5 + ambient * 0.6 + 0.035;
        c += rain_layers(p + view * 3, depth) * lit * lerp(1, tint, 0.3);
    }
    [branch] if (snow > 0)
        c = lerp(c, (0.45 + 1.1 * luma(ambient)) * lerp(1, tint, 0.5), saturate(snow_layers(p + view * 3, depth)));
    [branch] if (petals > 0)
    {
        float4 petal = petal_layers(p + view * 3, depth, 0.22 + 1.7 * luma(ambient));
        c = c * (1 - petal.a) + petal.rgb;
    }
    [branch] if (embers > 0)
        c += ember_layers(p + view * 3, depth) * 1.3 + tint * embers * 0.09 * smoothstep(0.45, 1.1, px.uv.y);
    [branch] if (motes > 0)
        c += mote_layers(p + view * 4, depth) * 0.55;

    c *= 1 + 0.22 * audio.x;
    return finish(c, px.uv, px.pos.xy);
}
