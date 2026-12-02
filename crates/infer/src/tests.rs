use super::*;

/// The card for tests. On Linux the software Vulkan driver stands in unless
/// HOLO_INFER_REAL_GPU is set, so tests never compete with real work on the cards.
pub(crate) fn gpu() -> Option<Gpu> {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let lvp = "/usr/share/vulkan/icd.d/lvp_icd.json";
        if cfg!(target_os = "linux") && std::env::var_os("HOLO_INFER_REAL_GPU").is_none() && std::path::Path::new(lvp).exists() {
            unsafe { std::env::set_var("VK_ICD_FILENAMES", lvp) };
        }
    });
    match Gpu::new() {
        Ok(g) => Some(g),
        Err(e) => {
            eprintln!("no graphics card: skipped ({e})");
            None
        }
    }
}

pub(crate) fn noise(n: usize, seed: u64) -> Vec<f32> {
    let mut s = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    (0..n)
        .map(|_| {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (s >> 40) as f32 / (1u64 << 24) as f32
        })
        .collect()
}

#[cfg(not(any(windows, target_os = "android")))]
fn reference(model: &[u8], input: &[f32], [c, h, w]: [usize; 3]) -> (Vec<f32>, Vec<usize>) {
    use ort::session::Session;
    let mut s = Session::builder().unwrap().commit_from_memory(model).unwrap();
    let t = ort::value::Tensor::from_array(([1usize, c, h, w], input.to_vec())).unwrap();
    let out = s.run(ort::inputs![t]).unwrap();
    let (shape, data) = out[0].try_extract_tensor::<f32>().unwrap();
    (data.to_vec(), shape.iter().map(|&d| d as usize).collect())
}

fn biggest_gap(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0, f32::max)
}

const XLSR: &[u8] = include_bytes!("../../desktop/assets/xlsr.onnx");
const ESRGAN: &[u8] = include_bytes!("../../desktop/assets/real_esrgan_general_x4v3.onnx");

#[cfg(not(any(windows, target_os = "android")))]
fn matches_onnx_runtime(model: &[u8], shape: [usize; 3]) {
    let Some(gpu) = gpu() else { return };
    let input = noise(shape.iter().product(), 7);
    let mut m = Model::load(&gpu, model).unwrap();
    let (got, got_shape) = m.run(&input, shape).unwrap();
    let (want, want_shape) = reference(model, &input, shape);
    assert_eq!(want_shape[1..], got_shape, "the answer's shape");
    let gap = biggest_gap(&got, &want);
    eprintln!("{} on {shape:?}: biggest difference {gap:e}", gpu.name);
    assert!(gap < 1e-4, "differs from ONNX Runtime by up to {gap}");
    // The same plan runs again with another picture.
    let input2 = noise(input.len(), 8);
    let (got2, _) = m.run(&input2, shape).unwrap();
    let (want2, _) = reference(model, &input2, shape);
    assert!(biggest_gap(&got2, &want2) < 1e-4, "second run");
}

#[cfg(not(any(windows, target_os = "android")))]
#[test]
fn the_small_sharpener_matches_onnx_runtime() {
    matches_onnx_runtime(XLSR, [3, 29, 37]);
}

#[cfg(not(any(windows, target_os = "android")))]
#[test]
fn the_big_sharpener_matches_onnx_runtime() {
    matches_onnx_runtime(ESRGAN, [3, 21, 18]);
}

#[test]
fn memory_is_reused_once_a_value_is_finished_with() {
    let Some(gpu) = gpu() else { return };
    let mut m = Model::load(&gpu, ESRGAN).unwrap();
    m.run(&noise(3 * 16 * 16, 1), [3, 16, 16]).unwrap();
    let plan = &m.plans[&([3, 16, 16], false)];
    // Dozens of values pass through, but only a few are alive at once.
    assert!(m.names.len() > 30, "{} values", m.names.len());
    assert!(plan.buffers.len() <= 5, "{} slots", plan.buffers.len());
}

#[test]
fn an_unsupported_step_is_named() {
    let Some(gpu) = gpu() else { return };
    // The translation pack's reader uses steps the engine doesn't run yet.
    let Ok(bytes) = std::fs::read(std::env::var("HOME").unwrap_or_default() + "/ocr-bench/pack-onnx/reader-ja.onnx") else { return };
    let err = Model::load(&gpu, &bytes).err().expect("should be refused");
    assert!(err.contains("supported"), "{err}");
}

/// Pictures can go in and come out as 8-bit RGBA, converted on the card, and give the
/// same pixels as converting the numbers on the processor.
#[test]
fn rgba_in_and_out_matches_converting_by_hand() {
    let Some(gpu) = gpu() else { return };
    let (w, h) = (23usize, 17usize);
    let rgba: Vec<u8> = (0..w * h * 4).map(|i| if i % 4 == 3 { 255 } else { (i * 37 % 256) as u8 }).collect();
    let mut m = Model::load(&gpu, XLSR).unwrap();
    let mut chw = vec![0f32; 3 * w * h];
    for p in 0..w * h {
        for c in 0..3 {
            chw[c * w * h + p] = rgba[p * 4 + c] as f32 / 255.0;
        }
    }
    let (f, [_, oh, ow]) = m.run(&chw, [3, h, w]).unwrap();
    let mut want = vec![255u8; ow * oh * 4];
    for p in 0..ow * oh {
        for c in 0..3 {
            want[p * 4 + c] = (f[c * ow * oh + p] * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    let (got, gw, gh) = m.run_rgba(&rgba, w, h).unwrap();
    assert_eq!((gw, gh), (ow, oh));
    let off = got.iter().zip(&want).filter(|(a, b)| a.abs_diff(**b) > 0).count();
    assert!(off <= 2, "{off} numbers differ");
}
