//! Reads the parts of an ONNX model file the engine runs: the steps in order, their
//! settings, and the stored weights. ONNX files are protocol buffers; only the fields
//! below are read and the rest are skipped.

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
pub struct Tensor {
    pub dims: Vec<i64>,
    /// Floats, or whole numbers stored as floats (shapes, scales and indices are small).
    pub data: Vec<f32>,
    /// Stored as whole numbers (or yes/no) in the file.
    pub int: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Attr {
    Float(f32),
    Int(i64),
    Bytes(Vec<u8>),
    Tensor(Tensor),
    Floats(Vec<f32>),
    Ints(Vec<i64>),
}

#[derive(Debug, Clone)]
pub struct Node {
    pub op: String,
    pub name: String,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub attrs: HashMap<String, Attr>,
}

impl Node {
    pub fn int(&self, name: &str, default: i64) -> i64 {
        match self.attrs.get(name) {
            Some(Attr::Int(v)) => *v,
            _ => default,
        }
    }
    pub fn ints(&self, name: &str) -> Option<&[i64]> {
        match self.attrs.get(name) {
            Some(Attr::Ints(v)) => Some(v),
            _ => None,
        }
    }
    pub fn float(&self, name: &str) -> Option<f32> {
        match self.attrs.get(name) {
            Some(Attr::Float(v)) => Some(*v),
            _ => None,
        }
    }
    pub fn text(&self, name: &str) -> Option<String> {
        match self.attrs.get(name) {
            Some(Attr::Bytes(v)) => Some(String::from_utf8_lossy(v).into_owned()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub weights: HashMap<String, Tensor>,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
}

/// Reads a model file.
pub fn parse(bytes: &[u8]) -> Result<Graph, String> {
    let mut graph = None;
    each(bytes, |f, v| {
        if let (7, Val::Bytes(b)) = (f, v) {
            graph = Some(parse_graph(b)?);
        }
        Ok(())
    })?;
    let mut g = graph.ok_or("the file holds no model")?;
    // Older files also list their weights among the inputs.
    g.inputs.retain(|i| !g.weights.contains_key(i));
    Ok(g)
}

fn parse_graph(bytes: &[u8]) -> Result<Graph, String> {
    let mut g = Graph::default();
    each(bytes, |f, v| {
        match (f, v) {
            (1, Val::Bytes(b)) => g.nodes.push(parse_node(b)?),
            (5, Val::Bytes(b)) => {
                let (name, t) = parse_tensor(b)?;
                g.weights.insert(name, t);
            }
            (11, Val::Bytes(b)) => g.inputs.push(value_name(b)?),
            (12, Val::Bytes(b)) => g.outputs.push(value_name(b)?),
            _ => {}
        }
        Ok(())
    })?;
    Ok(g)
}

fn value_name(bytes: &[u8]) -> Result<String, String> {
    let mut name = String::new();
    each(bytes, |f, v| {
        if let (1, Val::Bytes(b)) = (f, v) {
            name = text(b);
        }
        Ok(())
    })?;
    Ok(name)
}

fn parse_node(bytes: &[u8]) -> Result<Node, String> {
    let mut n = Node { op: String::new(), name: String::new(), inputs: vec![], outputs: vec![], attrs: HashMap::new() };
    each(bytes, |f, v| {
        match (f, v) {
            (1, Val::Bytes(b)) => n.inputs.push(text(b)),
            (2, Val::Bytes(b)) => n.outputs.push(text(b)),
            (3, Val::Bytes(b)) => n.name = text(b),
            (4, Val::Bytes(b)) => n.op = text(b),
            (5, Val::Bytes(b)) => {
                let (name, a) = parse_attr(b)?;
                if let Some(a) = a {
                    n.attrs.insert(name, a);
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    Ok(n)
}

fn parse_attr(bytes: &[u8]) -> Result<(String, Option<Attr>), String> {
    let (mut name, mut kind) = (String::new(), 0u64);
    let (mut f, mut i, mut s, mut t) = (None, None, None, None);
    let (mut floats, mut ints) = (Vec::new(), Vec::new());
    each(bytes, |field, v| {
        match (field, v) {
            (1, Val::Bytes(b)) => name = text(b),
            (2, Val::Fixed32(x)) => f = Some(f32::from_bits(x)),
            (3, Val::Varint(x)) => i = Some(x as i64),
            (4, Val::Bytes(b)) => s = Some(b.to_vec()),
            (5, Val::Bytes(b)) => t = Some(parse_tensor(b)?.1),
            (7, Val::Fixed32(x)) => floats.push(f32::from_bits(x)),
            (7, Val::Bytes(b)) => floats.extend(b.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap()))),
            (8, Val::Varint(x)) => ints.push(x as i64),
            (8, Val::Bytes(b)) => ints.extend(varints(b)?.into_iter().map(|x| x as i64)),
            (20, Val::Varint(x)) => kind = x,
            _ => {}
        }
        Ok(())
    })?;
    // The kind says which field holds the value: 1 float, 2 int, 3 bytes, 4 tensor, 6 floats, 7 ints.
    let a = match kind {
        1 => f.map(Attr::Float),
        2 => i.map(Attr::Int),
        3 => s.map(Attr::Bytes),
        4 => t.map(Attr::Tensor),
        6 => Some(Attr::Floats(floats)),
        7 => Some(Attr::Ints(ints)),
        _ => None,
    };
    Ok((name, a))
}

fn parse_tensor(bytes: &[u8]) -> Result<(String, Tensor), String> {
    let (mut name, mut kind) = (String::new(), 1u64);
    let mut dims = Vec::new();
    let (mut raw, mut floats, mut ints) = (None, Vec::new(), Vec::new());
    each(bytes, |f, v| {
        match (f, v) {
            (1, Val::Varint(x)) => dims.push(x as i64),
            (1, Val::Bytes(b)) => dims.extend(varints(b)?.into_iter().map(|x| x as i64)),
            (2, Val::Varint(x)) => kind = x,
            (4, Val::Fixed32(x)) => floats.push(f32::from_bits(x)),
            (4, Val::Bytes(b)) => floats.extend(b.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap()))),
            (7, Val::Varint(x)) => ints.push(x as i64),
            (7, Val::Bytes(b)) => ints.extend(varints(b)?.into_iter().map(|x| x as i64)),
            (8, Val::Bytes(b)) => name = text(b),
            (9, Val::Bytes(b)) => raw = Some(b.to_vec()),
            (13, _) => return Err(format!("{name}: weights kept in a separate file aren't supported")),
            _ => {}
        }
        Ok(())
    })?;
    // Types: 1 float, 6 int32, 7 int64, 9 bool.
    let data: Vec<f32> = match (kind, raw) {
        (1, Some(r)) => r.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect(),
        (1, None) => floats,
        (7, Some(r)) => r.chunks_exact(8).map(|c| i64::from_le_bytes(c.try_into().unwrap()) as f32).collect(),
        (7, None) => ints.iter().map(|&x| x as f32).collect(),
        (6, Some(r)) => r.chunks_exact(4).map(|c| i32::from_le_bytes(c.try_into().unwrap()) as f32).collect(),
        (9, Some(r)) => r.iter().map(|&b| b as f32).collect(),
        (k, _) => return Err(format!("{name}: number type {k} isn't supported")),
    };
    let want: i64 = dims.iter().product();
    if want as usize != data.len() {
        return Err(format!("{name}: holds {} numbers for shape {dims:?}", data.len()));
    }
    Ok((name, Tensor { dims, data, int: kind != 1 }))
}

enum Val<'a> {
    Varint(u64),
    Fixed64,
    Bytes(&'a [u8]),
    Fixed32(u32),
}

fn varint(b: &[u8], at: &mut usize) -> Result<u64, String> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *b.get(*at).ok_or("the model file ends early")?;
        *at += 1;
        v |= ((byte & 0x7f) as u64) << shift;
        if byte < 0x80 {
            return Ok(v);
        }
    }
    Err("a number in the model file is too long".into())
}

fn varints(b: &[u8]) -> Result<Vec<u64>, String> {
    let (mut at, mut out) = (0, Vec::new());
    while at < b.len() {
        out.push(varint(b, &mut at)?);
    }
    Ok(out)
}

fn each<'a>(b: &'a [u8], mut f: impl FnMut(u64, Val<'a>) -> Result<(), String>) -> Result<(), String> {
    let mut at = 0;
    while at < b.len() {
        let key = varint(b, &mut at)?;
        let v = match key & 7 {
            0 => Val::Varint(varint(b, &mut at)?),
            1 => {
                let s = b.get(at..at + 8).ok_or("the model file ends early")?;
                at += 8;
                let _ = s;
                Val::Fixed64
            }
            2 => {
                let len = varint(b, &mut at)? as usize;
                let s = b.get(at..at + len).ok_or("the model file ends early")?;
                at += len;
                Val::Bytes(s)
            }
            5 => {
                let s = b.get(at..at + 4).ok_or("the model file ends early")?;
                at += 4;
                Val::Fixed32(u32::from_le_bytes(s.try_into().unwrap()))
            }
            w => return Err(format!("unknown field kind {w} in the model file")),
        };
        if let Val::Fixed64 = v {
            continue;
        }
        f(key >> 3, v)?;
    }
    Ok(())
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const XLSR: &[u8] = include_bytes!("../../desktop/assets/xlsr.onnx");
    const ESRGAN: &[u8] = include_bytes!("../../desktop/assets/real_esrgan_general_x4v3.onnx");

    #[test]
    fn the_small_sharpener_reads_as_onnx_lists_it() {
        let g = parse(XLSR).unwrap();
        assert_eq!(g.inputs, ["x"]);
        assert_eq!(g.outputs, ["y"]);
        assert_eq!(g.nodes.first().unwrap().op, "Conv");
        assert_eq!(g.nodes.last().unwrap().op, "Clip");
        let grouped = g.nodes.iter().find(|n| n.int("group", 1) == 4).expect("a grouped step");
        assert_eq!(grouped.ints("pads"), Some(&[1, 1, 1, 1][..]));
        let d2s = g.nodes.iter().find(|n| n.op == "DepthToSpace").unwrap();
        assert_eq!((d2s.int("blocksize", 0), d2s.text("mode").as_deref()), (4, Some("CRD")));
        let first = &g.weights[&g.nodes[0].inputs[1]];
        assert_eq!(first.dims, [16, 3, 3, 3]);
        assert_eq!(first.data.len(), 16 * 27);
    }

    #[test]
    fn the_big_sharpener_has_its_34_steps_and_weights() {
        let g = parse(ESRGAN).unwrap();
        assert_eq!(g.nodes.iter().filter(|n| n.op == "Conv").count(), 34);
        assert_eq!(g.nodes.iter().filter(|n| n.op == "PRelu").count(), 33);
        let total: usize = g.weights.values().map(|t| t.data.len()).sum();
        assert!((1_100_000..1_300_000).contains(&total), "{total} weights");
        let resize = g.nodes.iter().find(|n| n.op == "Resize").unwrap();
        assert_eq!(resize.text("mode").as_deref(), Some("nearest"));
        let scales = g.nodes.iter().find(|n| n.op == "Constant").unwrap();
        let Some(Attr::Tensor(t)) = scales.attrs.get("value") else { panic!("no value") };
        assert_eq!(t.data, [1.0, 1.0, 4.0, 4.0]);
    }
}
