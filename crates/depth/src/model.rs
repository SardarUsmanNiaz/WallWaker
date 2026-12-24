//! Depth Anything V2 Small: a DINOv2 vision transformer and a DPT decoder.
//! Layer names follow the official Hugging Face weights.
use candle_core::{D, Result, Tensor};
use candle_nn::{
    Conv2d, Conv2dConfig, ConvTranspose2d, ConvTranspose2dConfig, LayerNorm, Linear, Module, VarBuilder,
    conv_transpose2d, conv2d, conv2d_no_bias, layer_norm, linear, ops::softmax_last_dim,
};

const WIDTH: usize = 384;
const HEADS: usize = 6;
const LAYERS: usize = 12;
/// The decoder reads the transformer after each of these layers.
const TAPS: [usize; 4] = [2, 5, 8, 11];
const NECK: [usize; 4] = [48, 96, 192, 384];
const FUSED: usize = 64;
/// The position table was trained for this many patches a side.
const TRAINED_GRID: usize = 37;

fn conv(kernel: usize, stride: usize) -> Conv2dConfig {
    Conv2dConfig { padding: kernel / 2, stride, ..Default::default() }
}

struct Block {
    norm1: LayerNorm,
    query: Linear,
    key: Linear,
    value: Linear,
    out: Linear,
    scale1: Tensor,
    norm2: LayerNorm,
    fc1: Linear,
    fc2: Linear,
    scale2: Tensor,
}

impl Block {
    fn new(vb: VarBuilder) -> Result<Self> {
        let attention = vb.pp("attention.attention");
        Ok(Self {
            norm1: layer_norm(WIDTH, 1e-6, vb.pp("norm1"))?,
            query: linear(WIDTH, WIDTH, attention.pp("query"))?,
            key: linear(WIDTH, WIDTH, attention.pp("key"))?,
            value: linear(WIDTH, WIDTH, attention.pp("value"))?,
            out: linear(WIDTH, WIDTH, vb.pp("attention.output.dense"))?,
            scale1: vb.get(WIDTH, "layer_scale1.lambda1")?,
            norm2: layer_norm(WIDTH, 1e-6, vb.pp("norm2"))?,
            fc1: linear(WIDTH, WIDTH * 4, vb.pp("mlp.fc1"))?,
            fc2: linear(WIDTH * 4, WIDTH, vb.pp("mlp.fc2"))?,
            scale2: vb.get(WIDTH, "layer_scale2.lambda1")?,
        })
    }

    fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let (b, n, _) = x.dims3()?;
        let y = self.norm1.forward(x)?;
        let split = |t: Tensor| t.reshape((b, n, HEADS, WIDTH / HEADS))?.transpose(1, 2)?.contiguous();
        let (q, k, v) = (split(self.query.forward(&y)?)?, split(self.key.forward(&y)?)?, split(self.value.forward(&y)?)?);
        let scores = (q.matmul(&k.transpose(2, 3)?.contiguous()?)? / ((WIDTH / HEADS) as f64).sqrt())?;
        let y = softmax_last_dim(&scores)?.matmul(&v)?.transpose(1, 2)?.reshape((b, n, WIDTH))?;
        let x = (x + self.out.forward(&y)?.broadcast_mul(&self.scale1)?)?;
        let y = self.fc2.forward(&self.fc1.forward(&self.norm2.forward(&x)?)?.gelu_erf()?)?;
        x + y.broadcast_mul(&self.scale2)?
    }
}

enum Resize {
    Up(ConvTranspose2d),
    Same,
    Down(Conv2d),
}

struct Residual(Conv2d, Conv2d);

impl Residual {
    fn new(vb: VarBuilder) -> Result<Self> {
        Ok(Self(conv2d(FUSED, FUSED, 3, conv(3, 1), vb.pp("convolution1"))?, conv2d(FUSED, FUSED, 3, conv(3, 1), vb.pp("convolution2"))?))
    }
    fn forward(&self, x: &Tensor) -> Result<Tensor> {
        x + self.1.forward(&self.0.forward(&x.relu()?)?.relu()?)?
    }
}

struct Fusion {
    side: Residual,
    main: Residual,
    projection: Conv2d,
}

pub struct Model {
    patches: Conv2d,
    class_token: Tensor,
    positions: Vec<f32>,
    blocks: Vec<Block>,
    norm: LayerNorm,
    reassemble: Vec<(Conv2d, Resize)>,
    convs: Vec<Conv2d>,
    fusion: Vec<Fusion>,
    head: (Conv2d, Conv2d, Conv2d),
}

impl Model {
    pub fn new(vb: VarBuilder) -> Result<Self> {
        let (body, neck, head) = (vb.pp("backbone"), vb.pp("neck"), vb.pp("head"));
        let patch = Conv2dConfig { stride: super::PATCH, ..Default::default() };
        let mut reassemble = Vec::new();
        let mut convs = Vec::new();
        let mut fusion = Vec::new();
        for (i, &c) in NECK.iter().enumerate() {
            let vb = neck.pp(format!("reassemble_stage.layers.{i}"));
            let up = |n: usize| conv_transpose2d(c, c, n, ConvTranspose2dConfig { stride: n, ..Default::default() }, vb.pp("resize"));
            let resize = match i {
                0 => Resize::Up(up(4)?),
                1 => Resize::Up(up(2)?),
                2 => Resize::Same,
                _ => Resize::Down(conv2d(c, c, 3, conv(3, 2), vb.pp("resize"))?),
            };
            reassemble.push((conv2d(WIDTH, c, 1, conv(1, 1), vb.pp("projection"))?, resize));
            convs.push(conv2d_no_bias(c, FUSED, 3, conv(3, 1), neck.pp(format!("convs.{i}")))?);
            let vb = neck.pp(format!("fusion_stage.layers.{i}"));
            fusion.push(Fusion {
                side: Residual::new(vb.pp("residual_layer1"))?,
                main: Residual::new(vb.pp("residual_layer2"))?,
                projection: conv2d(FUSED, FUSED, 1, conv(1, 1), vb.pp("projection"))?,
            });
        }
        let table = body.get((1, TRAINED_GRID * TRAINED_GRID + 1, WIDTH), "embeddings.position_embeddings")?;
        Ok(Self {
            patches: conv2d(3, WIDTH, super::PATCH, patch, body.pp("embeddings.patch_embeddings.projection"))?,
            class_token: body.get((1, 1, WIDTH), "embeddings.cls_token")?,
            positions: table.flatten_all()?.to_vec1()?,
            blocks: (0..LAYERS).map(|i| Block::new(body.pp(format!("encoder.layer.{i}")))).collect::<Result<_>>()?,
            norm: layer_norm(WIDTH, 1e-6, body.pp("layernorm"))?,
            reassemble,
            convs,
            fusion,
            head: (
                conv2d(FUSED, FUSED / 2, 3, conv(3, 1), head.pp("conv1"))?,
                conv2d(FUSED / 2, 32, 3, conv(3, 1), head.pp("conv2"))?,
                conv2d(32, 1, 1, conv(1, 1), head.pp("conv3"))?,
            ),
        })
    }

    pub fn forward(&self, picture: &Tensor, rows: usize, cols: usize) -> Result<Tensor> {
        let x = self.patches.forward(picture)?.flatten_from(2)?.transpose(1, 2)?;
        let positions = resize_positions(&self.positions, rows, cols);
        let positions = Tensor::from_vec(positions, (1, rows * cols + 1, WIDTH), picture.device())?;
        let mut x = (Tensor::cat(&[&self.class_token, &x], 1)? + positions)?;

        let mut features = Vec::new();
        for (i, block) in self.blocks.iter().enumerate() {
            x = block.forward(&x)?;
            if let Some(stage) = TAPS.iter().position(|t| *t == i) {
                let map = self.norm.forward(&x)?.narrow(1, 1, rows * cols)?;
                let map = map.transpose(1, 2)?.reshape((1, WIDTH, rows, cols))?.contiguous()?;
                let (projection, resize) = &self.reassemble[stage];
                let map = projection.forward(&map)?;
                let map = match resize {
                    Resize::Up(up) => up.forward(&map)?,
                    Resize::Same => map,
                    Resize::Down(down) => down.forward(&map)?,
                };
                features.push(self.convs[stage].forward(&map)?);
            }
        }

        // From the coarsest map to the finest, adding detail each time.
        let mut fused: Option<Tensor> = None;
        for (i, layer) in self.fusion.iter().enumerate() {
            let feature = &features[3 - i];
            let x = match fused {
                Some(x) => (x + layer.side.forward(feature)?)?,
                None => feature.clone(),
            };
            let x = layer.main.forward(&x)?;
            let (h, w) = if i < 3 { features[2 - i].dims4().map(|d| (d.2, d.3))? } else { (x.dim(D::Minus2)? * 2, x.dim(D::Minus1)? * 2) };
            fused = Some(layer.projection.forward(&x.upsample_bilinear2d(h, w, true)?)?);
        }
        let x = self.head.0.forward(&fused.expect("there are four fusion layers"))?;
        let x = x.upsample_bilinear2d(rows * super::PATCH, cols * super::PATCH, true)?;
        self.head.2.forward(&self.head.1.forward(&x)?.relu()?)?.relu()
    }
}

/// Bicubic resampling of the trained position table, matching PyTorch (a = -0.75, half-pixel centres).
fn resize_positions(table: &[f32], rows: usize, cols: usize) -> Vec<f32> {
    if (rows, cols) == (TRAINED_GRID, TRAINED_GRID) {
        return table.to_vec();
    }
    let weights = |t: f32| {
        const A: f32 = -0.75;
        let near = |x: f32| ((A + 2.0) * x - (A + 3.0)) * x * x + 1.0;
        let far = |x: f32| ((A * x - 5.0 * A) * x + 8.0 * A) * x - 4.0 * A;
        [far(1.0 + t), near(t), near(1.0 - t), far(2.0 - t)]
    };
    let taps = |i: usize, n: usize| {
        let at = (i as f32 + 0.5) * TRAINED_GRID as f32 / n as f32 - 0.5;
        let base = at.floor();
        let index = [-1.0, 0.0, 1.0, 2.0].map(|o| (base + o).clamp(0.0, (TRAINED_GRID - 1) as f32) as usize);
        (index, weights(at - base))
    };
    let mut out = table[..WIDTH].to_vec();
    out.resize((rows * cols + 1) * WIDTH, 0.0);
    for r in 0..rows {
        let (ys, wy) = taps(r, rows);
        for c in 0..cols {
            let (xs, wx) = taps(c, cols);
            let to = (r * cols + c + 1) * WIDTH;
            for (y, wy) in ys.iter().zip(wy) {
                for (x, wx) in xs.iter().zip(wx) {
                    let from = (y * TRAINED_GRID + x + 1) * WIDTH;
                    for k in 0..WIDTH {
                        out[to + k] += table[from + k] * wy * wx;
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resizing_positions_keeps_a_flat_table_flat() {
        let table = vec![0.5; (TRAINED_GRID * TRAINED_GRID + 1) * WIDTH];
        let out = resize_positions(&table, 28, 50);
        assert_eq!(out.len(), (28 * 50 + 1) * WIDTH);
        assert!(out.iter().all(|v| (v - 0.5).abs() < 1e-4));
    }
}
