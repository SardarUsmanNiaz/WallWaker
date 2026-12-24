// Draws a finished picture over the target, cropped to fit. Used to fade out the previous
// wallpaper, and for video on PCs without video hardware.
Texture2D<float3> previous : register(t0);
SamplerState smp : register(s0);

float4 ps_main(Pixel px) : SV_Target
{
    return float4(previous.SampleLevel(smp, (px.uv - 0.5) * uv_scale + 0.5, 0), fade);
}
