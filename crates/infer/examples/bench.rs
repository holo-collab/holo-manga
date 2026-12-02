//! Times a model on the strongest card: `bench <model.onnx> <size> [runs]`, pictures as RGBA.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&a[1]).expect("model file");
    let size: usize = a[2].parse().unwrap();
    let runs: usize = a.get(3).map_or(5, |r| r.parse().unwrap());
    let gpu = holo_infer::Gpu::new().unwrap();
    let mut m = holo_infer::Model::load(&gpu, &bytes).unwrap();
    let input: Vec<u8> = (0..4 * size * size).map(|i| (i % 251) as u8).collect();
    let t = std::time::Instant::now();
    m.run_rgba(&input, size, size).unwrap();
    println!("{}: first run (with planning) {:.1} ms", gpu.name, t.elapsed().as_secs_f64() * 1e3);
    let t = std::time::Instant::now();
    for _ in 0..runs {
        m.run_rgba(&input, size, size).unwrap();
    }
    println!("{size}x{size}: {:.1} ms a run", t.elapsed().as_secs_f64() * 1e3 / runs as f64);
}
