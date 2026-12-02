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
    let plan = &m.plans[&(vec![vec![1, 3, 16, 16]], false)].0;
    // Dozens of values pass through, but only a few are alive at once.
    assert!(m.names.len() > 30, "{} values", m.names.len());
    assert!(plan.slots <= 5, "{} slots", plan.slots);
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

/// The translation pack: HOLO_TL_ONNX_PACK, else ~/ocr-bench/pack-onnx. Tests skip without it.
#[cfg(not(any(windows, target_os = "android")))]
fn pack(name: &str) -> Option<Vec<u8>> {
    let dir = std::env::var("HOLO_TL_ONNX_PACK").unwrap_or_else(|_| std::env::var("HOME").unwrap_or_default() + "/ocr-bench/pack-onnx");
    std::fs::read(format!("{dir}/{name}")).ok()
}

/// ONNX Runtime's answers; inputs it wants as whole numbers are sent as whole numbers.
#[cfg(not(any(windows, target_os = "android")))]
fn reference_many(model: &[u8], inputs: &[(&[f32], &[usize])]) -> Vec<(Vec<f32>, Vec<usize>)> {
    use ort::session::Session;
    use ort::value::{DynValue, TensorElementType, ValueType};
    let mut s = Session::builder().unwrap().commit_from_memory(model).unwrap();
    let kinds: Vec<_> = s.inputs().iter().map(|i| i.dtype().clone()).collect();
    let values: Vec<DynValue> = inputs
        .iter()
        .zip(kinds)
        .map(|((d, sh), kind)| match kind {
            ValueType::Tensor { ty: TensorElementType::Int64, .. } => ort::value::Tensor::from_array((sh.to_vec(), d.iter().map(|&v| v as i64).collect::<Vec<_>>())).unwrap().into_dyn(),
            _ => ort::value::Tensor::from_array((sh.to_vec(), d.to_vec())).unwrap().into_dyn(),
        })
        .collect();
    let out = s.run(values.iter().map(|v| ort::session::SessionInputValue::from(v.view())).collect::<Vec<_>>().as_slice()).unwrap();
    out.values()
        .map(|v| {
            if let Ok((shape, data)) = v.try_extract_tensor::<f32>() {
                (data.to_vec(), shape.iter().map(|&d| d as usize).collect())
            } else {
                let (shape, data) = v.try_extract_tensor::<i64>().unwrap();
                (data.iter().map(|&x| x as f32).collect(), shape.iter().map(|&d| d as usize).collect())
            }
        })
        .collect()
}

#[cfg(not(any(windows, target_os = "android")))]
fn translation_model_matches(name: &str, inputs: &[(&[f32], &[usize])], tolerance: f32) -> Option<Vec<(Vec<f32>, Vec<usize>)>> {
    let gpu = gpu()?;
    let Some(model) = pack(name) else {
        eprintln!("no {name}: skipped");
        return None;
    };
    let mut m = Model::load(&gpu, &model).unwrap();
    let t = std::time::Instant::now();
    let got = m.run_many(inputs).unwrap();
    eprintln!("{name} on {}: {:.0} ms", gpu.name, t.elapsed().as_secs_f64() * 1e3);
    let want = reference_many(&model, inputs);
    assert_eq!(got.len(), want.len());
    for (k, ((g, gs), (w, ws))) in got.iter().zip(&want).enumerate() {
        assert_eq!(gs, ws, "output {k}'s shape");
        let gap = biggest_gap(g, w);
        eprintln!("{name} output {k}: biggest difference {gap:e}");
        if let Some(&last) = gs.last().filter(|&&l| l > 1000) {
            // Rows of class chances: does each row pick the same class?
            let pick = |v: &[f32]| v.chunks(last).map(|r| r.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0).collect::<Vec<_>>();
            let (pg, pw) = (pick(g), pick(w));
            let same = pg.iter().zip(&pw).filter(|(a, b)| a == b).count();
            eprintln!("{name}: {same} of {} rows pick the same class", pg.len());
        }
        // Relative to the output's biggest number (box corners are in pixels).
        let scale = w.iter().fold(1f32, |a, v| a.max(v.abs()));
        assert!(gap / scale < tolerance, "{name} output {k} differs from ONNX Runtime by up to {gap}");
    }
    Some(want)
}

#[cfg(not(any(windows, target_os = "android")))]
#[test]
fn the_letter_marker_matches_onnx_runtime() {
    let x = noise(3 * 384 * 384, 3);
    translation_model_matches("tracer.onnx", &[(&x, &[1, 3, 384, 384])], 1e-4);
}

#[cfg(not(any(windows, target_os = "android")))]
#[test]
fn the_reader_matches_onnx_runtime() {
    let x: Vec<f32> = noise(2 * 3 * 48 * 200, 4).iter().map(|v| v * 2.0 - 1.0).collect();
    translation_model_matches("reader-ja.onnx", &[(&x, &[2, 3, 48, 200])], 1e-4);
}

/// HOLO_INFER_DEBUG=model.onnx HOLO_INFER_DEBUG_SHAPE=2,3,48,200: compares every output with
/// ONNX Runtime, in order, to find the first step that drifts.
#[cfg(not(any(windows, target_os = "android")))]
#[test]
#[ignore]
fn debug_compare_every_value() {
    let (Ok(path), Ok(shape)) = (std::env::var("HOLO_INFER_DEBUG"), std::env::var("HOLO_INFER_DEBUG_SHAPE")) else { return };
    let shape: Vec<usize> = shape.split(',').map(|s| s.parse().unwrap()).collect();
    let model = std::fs::read(path).unwrap();
    let Some(gpu) = gpu() else { return };
    let x: Vec<f32> = noise(shape.iter().product(), 4).iter().map(|v| v * 2.0 - 1.0).collect();
    let mut m = Model::load(&gpu, &model).unwrap();
    let got = m.run_many(&[(&x, &shape)]).unwrap();
    let want = reference_many(&model, &[(&x, &shape)]);
    for (k, ((g, gs), (w, ws))) in got.iter().zip(&want).enumerate() {
        let gap = biggest_gap(g, w);
        let scale = w.iter().fold(0f32, |a, v| a.max(v.abs())).max(1e-6);
        let flag = if gs != ws || gap / scale > 1e-4 { " <<<" } else { "" };
        eprintln!("{k:4} {:50} {gs:?} gap {gap:.2e} rel {:.2e}{flag}", m.names[m.outputs[k]], gap / scale);
    }
    // The last value's softmax worked out exactly, against both answers.
    if let (Some((logits, ls)), Some(row)) = (want.last(), ls_last(&want)) {
        let exact: Vec<f32> = logits.chunks(row).flat_map(|r| {
            let mx = r.iter().fold(f64::MIN, |a, &v| a.max(v as f64));
            let sum: f64 = r.iter().map(|&v| (v as f64 - mx).exp()).sum();
            r.iter().map(move |&v| ((v as f64 - mx).exp() / sum) as f32).collect::<Vec<_>>()
        }).collect();
        eprintln!("softmax of {ls:?}: card {:.2e}, runtime {:.2e} from exact", biggest_gap(&got[0].0, &exact), biggest_gap(&want[0].0, &exact));
    }
}

#[cfg(not(any(windows, target_os = "android")))]
fn ls_last(v: &[(Vec<f32>, Vec<usize>)]) -> Option<usize> {
    v.last().and_then(|(_, s)| s.last().copied())
}

#[cfg(not(any(windows, target_os = "android")))]
#[test]
fn the_korean_and_chinese_readers_match_onnx_runtime() {
    let x: Vec<f32> = noise(3 * 48 * 320, 5).iter().map(|v| v * 2.0 - 1.0).collect();
    translation_model_matches("reader-ko.onnx", &[(&x, &[1, 3, 48, 320])], 1e-4);
    translation_model_matches("reader-zh.onnx", &[(&x, &[1, 3, 48, 320])], 1e-4);
}

#[cfg(not(any(windows, target_os = "android")))]
#[test]
fn the_sorter_matches_onnx_runtime() {
    let x = noise(3 * 640 * 640, 6);
    translation_model_matches("sorter.onnx", &[(&x, &[1, 3, 640, 640]), (&[640.0, 640.0], &[1, 2])], 1e-4);
}
