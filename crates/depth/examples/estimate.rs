//! estimate <weights> <picture> <depth.png>
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    let start = std::time::Instant::now();
    let estimator = lw_depth::Estimator::load(args[1].as_ref())?;
    let loaded = start.elapsed();
    let picture = image::open(&args[2])?.into_rgb8();
    let depth = estimator.estimate(&picture)?;
    depth.save(&args[3])?;
    println!("load {loaded:?}, total {:?}, {}x{}", start.elapsed(), depth.width(), depth.height());
    Ok(())
}
