//! estimate <weights | -> <picture> <depth.png> <behind.png>
//! With "-" the depth map already exists and is sharpened in place.
use lw_depth::{Estimator, layers::split};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let picture = image::open(&args[2])?.into_rgb8();
    let start = std::time::Instant::now();
    let depth = if args[1] == "-" { image::open(&args[3])?.into_luma16() } else { Estimator::load(args[1].as_ref())?.estimate(&picture)? };
    let estimated = start.elapsed();
    let layers = split(&picture, &depth);
    println!("depth {estimated:?}, layers {:?}", start.elapsed() - estimated);
    layers.depth.save(&args[3])?;
    layers.behind.save(&args[4])?;
    Ok(())
}
