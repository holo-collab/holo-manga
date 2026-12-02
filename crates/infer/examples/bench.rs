//! Times a model on the strongest card.
//!
//!     bench <model.onnx> <size> [runs]          a picture model, pictures as RGBA
//!     bench <model.onnx> <AxBxCxD> [runs]       any model; a second input gets [640, 640]
//!     bench <model.onnx> <AxB..,AxB..> [runs]   sizes taken in turn, as lines of text come
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&a[1]).expect("model file");
    let runs: usize = a.get(3).map_or(5, |r| r.parse().unwrap());
    let gpu = holo_infer::Gpu::new().unwrap();
    let t = std::time::Instant::now();
    let mut m = holo_infer::Model::load(&gpu, &bytes).unwrap();
    println!("loading: {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
    let mut run: Box<dyn FnMut() -> f64> = if a[2].contains('x') {
        let shapes: Vec<Vec<usize>> = a[2].split(',').map(|s| s.split('x').map(|s| s.parse().unwrap()).collect()).collect();
        let two = m.input_names().len() == 2;
        let mut turn = 0;
        Box::new(move || {
            let shape = shapes[turn % shapes.len()].clone();
            turn += 1;
            let x: Vec<f32> = (0..shape.iter().product::<usize>()).map(|i| (i % 251) as f32 / 251.0).collect();
            let sizes = [640.0f32, 640.0];
            let mut inputs: Vec<(&[f32], &[usize])> = vec![(&x, &shape)];
            if two {
                inputs.push((&sizes, &[1, 2]));
            }
            let out = m.run_many(&inputs).unwrap();
            out.iter().flat_map(|(d, _)| d).map(|&v| v as f64).sum()
        })
    } else {
        let size: usize = a[2].parse().unwrap();
        let input: Vec<u8> = (0..4 * size * size).map(|i| (i % 251) as u8).collect();
        Box::new(move || m.run_rgba(&input, size, size).unwrap().0.iter().map(|&b| b as f64).sum())
    };
    let t = std::time::Instant::now();
    let sum = run();
    println!("{} ({}): answers add up to {sum:.3}", gpu.name, gpu.backend);
    println!("first run (with planning) {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
    let t = std::time::Instant::now();
    for _ in 0..runs {
        run();
    }
    println!("{}: {:.1} ms a run", a[2], t.elapsed().as_secs_f64() * 1e3 / runs as f64);
}
