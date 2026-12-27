//! Pure-Rust AVIF decoding (`rav1d`) and unified image format sniff/decode helpers.

use image::{DynamicImage, ImageFormat, RgbaImage};

/// Returns `true` when `bytes` starts with an ISOBMFF `ftyp` box carrying an `avif`/`avis` brand.
pub fn is_avif(bytes: &[u8]) -> bool {
    if bytes.len() < 16 || &bytes[4..8] != b"ftyp" {
        return false;
    }
    let size = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    let end = if size >= 16 { size.min(bytes.len()) } else { bytes.len().min(64) };
    let major = &bytes[8..12];
    if major == b"avif" || major == b"avis" {
        return true;
    }
    if major != b"mif1" && major != b"miaf" && major != b"msf1" {
        return false;
    }
    bytes[16..end].chunks_exact(4).any(|b| b == b"avif" || b == b"avis")
}

/// File extension for image formats supported by the reader and downloader.
pub fn image_ext(bytes: &[u8]) -> Result<&'static str, String> {
    if is_avif(bytes) {
        return Ok("avif");
    }
    match image::guess_format(bytes) {
        Ok(ImageFormat::Png) => Ok("png"),
        Ok(ImageFormat::WebP) => Ok("webp"),
        Ok(ImageFormat::Gif) => Ok("gif"),
        Ok(ImageFormat::Jpeg) => Ok("jpg"),
        Ok(ImageFormat::Bmp) => Ok("bmp"),
        _ => Err("isn't a picture this app reads".into()),
    }
}

/// Decodes AVIF, PNG, JPEG, WebP, GIF, or BMP into a `DynamicImage`.
pub fn decode_dynamic(bytes: &[u8]) -> Result<DynamicImage, String> {
    if is_avif(bytes) {
        let (w, h, rgba) = decode_avif(bytes)?;
        let img = RgbaImage::from_raw(w, h, rgba).ok_or_else(|| "AVIF buffer size mismatch".to_string())?;
        return Ok(DynamicImage::ImageRgba8(img));
    }
    image::load_from_memory(bytes).map_err(|e| e.to_string())
}

/// Decodes AVIF, PNG, JPEG, WebP, GIF, or BMP into `(width, height, rgba8)`.
pub fn decode_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    if is_avif(bytes) {
        return decode_avif(bytes);
    }
    let img = image::load_from_memory(bytes).map_err(|e| format!("Couldn't read the picture: {e}"))?.to_rgba8();
    Ok((img.width(), img.height(), img.into_raw()))
}

/// Maximum pixels and texture width allowed without CPU downscaling.
/// Normal phone/webtoon pages (<= 1440 wide on mobile, <= 2048 on desktop) decode at native
/// resolution with zero CPU resampling; monstrous oversized strips are shrunk once on decode so
/// mobile GPU VRAM, upload latency, and LPDDR5X read bandwidth stay bounded.
#[cfg(any(target_os = "android", target_os = "ios"))]
const PAGE_MAX_PIXELS: u64 = 8_000_000;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
const PAGE_MAX_PIXELS: u64 = 16_000_000;
const PAGE_MAX_NORMAL_DIM: u32 = 4096;
#[cfg(any(target_os = "android", target_os = "ios"))]
const PAGE_MAX_STRIP_WIDTH: u32 = 1440;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
const PAGE_MAX_STRIP_WIDTH: u32 = 2048;

/// Computes safe GPU target dimensions for a decoded reader page without shrinking ordinary
/// high-res manga scans or webtoon strips that already fit comfortably in GPU memory/tiles.
pub fn page_gpu_fit(w: u32, h: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (w, h);
    }
    let pixels = w as u64 * h as u64;
    let is_strip = h as u64 > 2 * w as u64;
    if is_strip {
        if w <= PAGE_MAX_STRIP_WIDTH && pixels <= PAGE_MAX_PIXELS {
            return (w, h);
        }
        let (wf, hf) = (w as f64, h as f64);
        let scale = (PAGE_MAX_STRIP_WIDTH as f64 / wf)
            .min((PAGE_MAX_PIXELS as f64 / (wf * hf)).sqrt())
            .min(1.0);
        return (((wf * scale) as u32).max(1), ((hf * scale) as u32).max(1));
    }
    if w <= PAGE_MAX_NORMAL_DIM && h <= PAGE_MAX_NORMAL_DIM && pixels <= PAGE_MAX_PIXELS {
        return (w, h);
    }
    let (wf, hf) = (w as f64, h as f64);
    let scale = (PAGE_MAX_NORMAL_DIM as f64 / wf.max(hf))
        .min((PAGE_MAX_PIXELS as f64 / (wf * hf)).sqrt())
        .min(1.0);
    (((wf * scale).round() as u32).max(1), ((hf * scale).round() as u32).max(1))
}

/// Fast fixed-point bilinear downscaler for oversized (>16 MP / >4096px) RGBA8 pages.
/// ~8-15x faster than `image::imageops::resize(..., FilterType::Triangle)` under `-Os`.
fn fast_bilinear_downscale_rgba(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let (sw_u, sh_u, dw_u, dh_u) = (sw as usize, sh as usize, dw as usize, dh as usize);
    let mut dst = vec![0u8; dw_u * dh_u * 4];
    let mut x_map = Vec::with_capacity(dw_u);
    let x_ratio = ((sw as u64) << 16) / (dw.max(1) as u64);
    let y_ratio = ((sh as u64) << 16) / (dh.max(1) as u64);
    for dx in 0..dw_u {
        let sx_fp = (dx as u64) * x_ratio;
        let x0 = ((sx_fp >> 16) as usize).min(sw_u - 1);
        let x1 = (x0 + 1).min(sw_u - 1);
        let fx = ((sx_fp >> 8) & 0xff) as u32;
        x_map.push((x0 * 4, x1 * 4, fx, 256 - fx));
    }
    let stride = sw_u * 4;
    for dy in 0..dh_u {
        let sy_fp = (dy as u64) * y_ratio;
        let y0 = ((sy_fp >> 16) as usize).min(sh_u - 1);
        let y1 = (y0 + 1).min(sh_u - 1);
        let fy = ((sy_fp >> 8) & 0xff) as u32;
        let iy = 256 - fy;
        let row0 = &src[y0 * stride..(y0 + 1) * stride];
        let row1 = &src[y1 * stride..(y1 + 1) * stride];
        let out_row = &mut dst[dy * dw_u * 4..(dy + 1) * dw_u * 4];
        for (dx, &(x0, x1, fx, ix)) in x_map.iter().enumerate() {
            let w00 = ix * iy;
            let w10 = fx * iy;
            let w01 = ix * fy;
            let w11 = fx * fy;
            let o = dx * 4;
            for c in 0..4 {
                let p = row0[x0 + c] as u32 * w00
                    + row0[x1 + c] as u32 * w10
                    + row1[x0 + c] as u32 * w01
                    + row1[x1 + c] as u32 * w11;
                out_row[o + c] = ((p + 32768) >> 16) as u8;
            }
        }
    }
    dst
}

/// Decodes a reader page and only downscales genuinely oversized images (>16 MP or >4096px)
/// so normal manga scans & webtoon strips skip expensive CPU resampling completely.
pub fn decode_page_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let (w, h, rgba) = decode_rgba(bytes)?;
    let (fw, fh) = page_gpu_fit(w, h);
    if (fw, fh) == (w, h) {
        return Ok((w, h, rgba));
    }
    let resized = fast_bilinear_downscale_rgba(&rgba, w, h, fw, fh);
    Ok((fw, fh, resized))
}

mod dec {
    use super::{is_avif, DynamicImage, RgbaImage};
    use rav1d::include::dav1d::data::Dav1dData;
    use rav1d::include::dav1d::dav1d::{Dav1dContext, Dav1dSettings};
    use rav1d::include::dav1d::headers::{
        DAV1D_COLOR_PRI_BT2020, DAV1D_MC_BT601, DAV1D_MC_BT709, DAV1D_MC_BT2020_NCL,
        DAV1D_MC_IDENTITY, DAV1D_MC_SMPTE240, DAV1D_PIXEL_LAYOUT_I400, DAV1D_PIXEL_LAYOUT_I420,
        DAV1D_PIXEL_LAYOUT_I422, DAV1D_PIXEL_LAYOUT_I444,
    };
    use rav1d::include::dav1d::picture::Dav1dPicture;
    use rav1d::src::lib::{
        dav1d_close, dav1d_data_create, dav1d_data_unref, dav1d_default_settings,
        dav1d_get_picture, dav1d_open, dav1d_picture_unref, dav1d_send_data,
    };
    use std::collections::HashMap;
    use std::mem::MaybeUninit;
    use std::ptr::NonNull;

    const EAGAIN_CODE: i32 = -(rav1d::Rav1dError::TryAgain as u8 as i32);

#[derive(Clone, Copy)]
struct BoxSlice<'a> {
    typ: [u8; 4],
    data: &'a [u8],
}

fn next_box<'a>(buf: &'a [u8], pos: &mut usize) -> Option<BoxSlice<'a>> {
    if *pos + 8 > buf.len() {
        return None;
    }
    let p = *pos;
    let size32 = u32::from_be_bytes([buf[p], buf[p + 1], buf[p + 2], buf[p + 3]]) as u64;
    let typ: [u8; 4] = buf[p + 4..p + 8].try_into().ok()?;
    let (hdr, total) = if size32 == 1 {
        if p + 16 > buf.len() {
            return None;
        }
        let size64 = u64::from_be_bytes(buf[p + 8..p + 16].try_into().ok()?) as usize;
        (16, size64)
    } else if size32 == 0 {
        (8, buf.len() - p)
    } else {
        (8, size32 as usize)
    };
    if total < hdr || p + total > buf.len() {
        return None;
    }
    *pos = p + total;
    Some(BoxSlice { typ, data: &buf[p + hdr..p + total] })
}

fn read_be_uint(buf: &[u8], size: u8) -> Option<u64> {
    match size {
        0 => Some(0),
        1 => buf.first().map(|&b| b as u64),
        2 => (buf.len() >= 2).then(|| u16::from_be_bytes([buf[0], buf[1]]) as u64),
        4 => (buf.len() >= 4).then(|| u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as u64),
        8 => (buf.len() >= 8).then(|| u64::from_be_bytes(buf[..8].try_into().unwrap())),
        _ => None,
    }
}

#[derive(Default, Clone, Copy)]
struct Colr {
    matrix: Option<u16>,
    full_range: Option<bool>,
}

#[derive(Default)]
struct ItemLoc {
    method: u8,
    base_offset: u64,
    extents: Vec<(u64, u64)>,
}

enum Prop {
    Colr(Colr),
    Irot(u8),
    Imir(u8),
    AuxAlpha,
    Other,
}

#[derive(Default)]
struct Meta {
    primary_id: u32,
    idat: Vec<u8>,
    types: HashMap<u32, [u8; 4]>,
    locs: HashMap<u32, ItemLoc>,
    dimg: HashMap<u32, Vec<u32>>,
    auxl: HashMap<u32, Vec<u32>>,
    props: Vec<Prop>,
    ipma: HashMap<u32, Vec<usize>>,
}

impl Meta {
    fn item_bytes(&self, file: &[u8], id: u32) -> Result<Vec<u8>, String> {
        let loc = self.locs.get(&id).ok_or_else(|| format!("missing AVIF item {id} location"))?;
        let mut out = Vec::new();
        let src = match loc.method {
            0 => file,
            1 => &self.idat,
            m => return Err(format!("unsupported AVIF iloc method {m}")),
        };
        for &(off, len) in &loc.extents {
            let start = usize::try_from(loc.base_offset.saturating_add(off))
                .map_err(|_| "AVIF offset overflow".to_string())?;
            let size = usize::try_from(len).map_err(|_| "AVIF length overflow".to_string())?;
            let end = start.checked_add(size).ok_or_else(|| "AVIF extent overflow".to_string())?;
            if end > src.len() {
                return Err("truncated AVIF item payload".into());
            }
            out.extend_from_slice(&src[start..end]);
        }
        Ok(out)
    }

    fn item_colr(&self, id: u32) -> Colr {
        for &idx in self.ipma.get(&id).into_iter().flatten() {
            if let Some(Prop::Colr(c)) = idx.checked_sub(1).and_then(|i| self.props.get(i)) {
                return *c;
            }
        }
        Colr::default()
    }

    fn item_irot(&self, id: u32) -> u8 {
        for &idx in self.ipma.get(&id).into_iter().flatten() {
            if let Some(Prop::Irot(a)) = idx.checked_sub(1).and_then(|i| self.props.get(i)) {
                return *a;
            }
        }
        0
    }

    fn item_imir(&self, id: u32) -> Option<u8> {
        for &idx in self.ipma.get(&id).into_iter().flatten() {
            if let Some(Prop::Imir(a)) = idx.checked_sub(1).and_then(|i| self.props.get(i)) {
                return Some(*a);
            }
        }
        None
    }

    fn alpha_item(&self, target_id: u32) -> Option<u32> {
        for (&aux_id, refs) in &self.auxl {
            if refs.contains(&target_id) {
                let is_alpha = self.ipma.get(&aux_id).into_iter().flatten().any(|&idx| {
                    matches!(idx.checked_sub(1).and_then(|i| self.props.get(i)), Some(Prop::AuxAlpha))
                });
                if is_alpha {
                    return Some(aux_id);
                }
            }
        }
        None
    }
}

fn parse_meta(file: &[u8]) -> Result<Meta, String> {
    let mut pos = 0;
    let mut meta_data = None;
    while let Some(b) = next_box(file, &mut pos) {
        if &b.typ == b"meta" {
            meta_data = Some(b.data);
            break;
        }
    }
    let raw = meta_data.ok_or_else(|| "missing AVIF meta box".to_string())?;
    if raw.len() < 4 {
        return Err("truncated AVIF meta box".into());
    }
    let mut meta = Meta::default();
    let mut p = 4;
    while let Some(b) = next_box(raw, &mut p) {
        let d = b.data;
        match &b.typ {
            b"pitm" => {
                if d.len() >= 6 {
                    meta.primary_id = if d[0] == 0 {
                        u16::from_be_bytes([d[4], d[5]]) as u32
                    } else if d.len() >= 8 {
                        u32::from_be_bytes([d[4], d[5], d[6], d[7]])
                    } else {
                        0
                    };
                }
            }
            b"idat" => meta.idat = d.to_vec(),
            b"iinf" => parse_iinf(d, &mut meta),
            b"iloc" => parse_iloc(d, &mut meta),
            b"iref" => parse_iref(d, &mut meta),
            b"iprp" => parse_iprp(d, &mut meta),
            _ => {}
        }
    }
    if meta.primary_id == 0 {
        return Err("missing AVIF primary item id".into());
    }
    Ok(meta)
}

fn parse_iinf(d: &[u8], meta: &mut Meta) {
    if d.len() < 6 {
        return;
    }
    let ver = d[0];
    let mut pos = if ver == 0 { 6 } else if d.len() >= 8 { 8 } else { return };
    while let Some(b) = next_box(d, &mut pos) {
        if &b.typ != b"infe" || b.data.len() < 8 {
            continue;
        }
        let iv = b.data[0];
        if iv == 2 && b.data.len() >= 12 {
            let id = u16::from_be_bytes([b.data[4], b.data[5]]) as u32;
            let typ: [u8; 4] = b.data[8..12].try_into().unwrap();
            meta.types.insert(id, typ);
        } else if iv == 3 && b.data.len() >= 14 {
            let id = u32::from_be_bytes([b.data[4], b.data[5], b.data[6], b.data[7]]);
            let typ: [u8; 4] = b.data[10..14].try_into().unwrap();
            meta.types.insert(id, typ);
        }
    }
}

fn parse_iloc(d: &[u8], meta: &mut Meta) {
    if d.len() < 8 {
        return;
    }
    let ver = d[0];
    let off_sz = d[4] >> 4;
    let len_sz = d[4] & 0x0f;
    let base_sz = d[5] >> 4;
    let idx_sz = if ver == 1 || ver == 2 { d[5] & 0x0f } else { 0 };
    let mut cur = 6usize;
    let count = if ver < 2 {
        let Some(c) = read_be_uint(&d[cur..], 2) else { return };
        cur += 2;
        c as usize
    } else {
        let Some(c) = read_be_uint(&d[cur..], 4) else { return };
        cur += 4;
        c as usize
    };
    for _ in 0..count {
        let id_sz = if ver < 2 { 2 } else { 4 };
        let Some(id) = read_be_uint(d.get(cur..).unwrap_or(&[]), id_sz) else { return };
        cur += id_sz as usize;
        let method = if ver == 1 || ver == 2 {
            let Some(m) = read_be_uint(d.get(cur..).unwrap_or(&[]), 2) else { return };
            cur += 2;
            (m & 0x0f) as u8
        } else {
            0
        };
        if cur + 2 > d.len() {
            return;
        }
        cur += 2; // data_reference_index
        let Some(base_offset) = read_be_uint(d.get(cur..).unwrap_or(&[]), base_sz) else { return };
        cur += base_sz as usize;
        let Some(ext_count) = read_be_uint(d.get(cur..).unwrap_or(&[]), 2) else { return };
        cur += 2;
        let mut extents = Vec::with_capacity(ext_count.min(256) as usize);
        for _ in 0..ext_count {
            if idx_sz > 0 {
                if cur + idx_sz as usize > d.len() {
                    return;
                }
                cur += idx_sz as usize;
            }
            let Some(off) = read_be_uint(d.get(cur..).unwrap_or(&[]), off_sz) else { return };
            cur += off_sz as usize;
            let Some(len) = read_be_uint(d.get(cur..).unwrap_or(&[]), len_sz) else { return };
            cur += len_sz as usize;
            extents.push((off, len));
        }
        meta.locs.insert(id as u32, ItemLoc { method, base_offset, extents });
    }
}

fn parse_iref(d: &[u8], meta: &mut Meta) {
    if d.len() < 4 {
        return;
    }
    let id_sz: usize = if d[0] == 0 { 2 } else { 4 };
    let mut pos = 4;
    while let Some(b) = next_box(d, &mut pos) {
        let s = b.data;
        if s.len() < id_sz + 2 {
            continue;
        }
        let Some(from_id) = read_be_uint(s, id_sz as u8) else { continue };
        let count = u16::from_be_bytes([s[id_sz], s[id_sz + 1]]) as usize;
        let mut cur = id_sz + 2;
        let mut refs = Vec::with_capacity(count.min(256));
        for _ in 0..count {
            let Some(to_id) = read_be_uint(s.get(cur..).unwrap_or(&[]), id_sz as u8) else { break };
            cur += id_sz;
            refs.push(to_id as u32);
        }
        if &b.typ == b"dimg" {
            meta.dimg.entry(from_id as u32).or_default().extend(refs);
        } else if &b.typ == b"auxl" {
            meta.auxl.entry(from_id as u32).or_default().extend(refs);
        }
    }
}

fn parse_iprp(d: &[u8], meta: &mut Meta) {
    let mut pos = 0;
    while let Some(b) = next_box(d, &mut pos) {
        if &b.typ == b"ipco" {
            let mut p2 = 0;
            while let Some(prop) = next_box(b.data, &mut p2) {
                let parsed = match &prop.typ {
                    b"colr" if prop.data.len() >= 11 && &prop.data[..4] == b"nclx" => {
                        let matrix = u16::from_be_bytes([prop.data[8], prop.data[9]]);
                        let full_range = (prop.data[10] & 0x80) != 0;
                        Prop::Colr(Colr { matrix: Some(matrix), full_range: Some(full_range) })
                    }
                    b"irot" if !prop.data.is_empty() => Prop::Irot(prop.data[0] & 0x03),
                    b"imir" if !prop.data.is_empty() => Prop::Imir(prop.data[0] & 0x01),
                    b"auxC" if prop.data.len() >= 5 => {
                        let urn = &prop.data[4..];
                        if urn.starts_with(b"urn:mpeg:mpegB:cicp:systems:auxiliary:alpha")
                            || urn.starts_with(b"urn:mpeg:hevc:2015:auxid:1")
                        {
                            Prop::AuxAlpha
                        } else {
                            Prop::Other
                        }
                    }
                    _ => Prop::Other,
                };
                meta.props.push(parsed);
            }
        } else if &b.typ == b"ipma" && b.data.len() >= 8 {
            let s = b.data;
            let ver = s[0];
            let flags = s[3];
            let count = u32::from_be_bytes([s[4], s[5], s[6], s[7]]) as usize;
            let mut cur = 8;
            let id_sz = if ver < 1 { 2 } else { 4 };
            let idx_sz = if flags & 1 != 0 { 2 } else { 1 };
            for _ in 0..count {
                let Some(id) = read_be_uint(s.get(cur..).unwrap_or(&[]), id_sz) else { break };
                cur += id_sz as usize;
                let Some(&assoc_count) = s.get(cur) else { break };
                cur += 1;
                let mut list = Vec::with_capacity(assoc_count as usize);
                for _ in 0..assoc_count {
                    let Some(raw_idx) = read_be_uint(s.get(cur..).unwrap_or(&[]), idx_sz) else { break };
                    cur += idx_sz as usize;
                    let idx = if idx_sz == 2 { raw_idx & 0x7fff } else { raw_idx & 0x7f };
                    list.push(idx as usize);
                }
                meta.ipma.insert(id as u32, list);
            }
        }
    }
}

struct PictureGuard(Dav1dPicture);

impl Drop for PictureGuard {
    fn drop(&mut self) {
        unsafe { dav1d_picture_unref(NonNull::new(&mut self.0)) };
    }
}

struct ContextGuard(Option<Dav1dContext>);

impl Drop for ContextGuard {
    fn drop(&mut self) {
        if let Some(ctx) = self.0.take() {
            unsafe { dav1d_close(NonNull::new(&mut Some(ctx))) };
        }
    }
}

fn decode_av1_obu(obu: &[u8]) -> Result<PictureGuard, String> {
    if obu.is_empty() {
        return Err("empty AV1 payload".into());
    }
    let mut settings = MaybeUninit::<Dav1dSettings>::uninit();
    let mut ctx_opt: Option<Dav1dContext> = None;
    unsafe {
        dav1d_default_settings(NonNull::new_unchecked(settings.as_mut_ptr()));
        let mut s = settings.assume_init();
        s.n_threads = 1;
        s.max_frame_delay = 1;
        s.apply_grain = 1;
        let rc = dav1d_open(NonNull::new(&mut ctx_opt), NonNull::new(&mut s));
        if rc.0 < 0 || ctx_opt.is_none() {
            return Err(format!("rav1d open failed ({})", rc.0));
        }
    }
    let ctx_guard = ContextGuard(ctx_opt);
    let ctx = ctx_guard.0.unwrap();

    let mut data = Dav1dData::default();
    unsafe {
        let dst = dav1d_data_create(NonNull::new(&mut data), obu.len());
        if dst.is_null() {
            return Err("rav1d out of memory".into());
        }
        std::ptr::copy_nonoverlapping(obu.as_ptr(), dst, obu.len());
    }
    let send_rc = unsafe { dav1d_send_data(Some(ctx), NonNull::new(&mut data)) };
    if send_rc.0 < 0 && send_rc.0 != EAGAIN_CODE {
        unsafe { dav1d_data_unref(NonNull::new(&mut data)) };
        return Err(format!("rav1d send failed ({})", send_rc.0));
    }

    let mut pic = Dav1dPicture::default();
    let mut got = unsafe { dav1d_get_picture(Some(ctx), NonNull::new(&mut pic)).0 };
    if got == EAGAIN_CODE {
        let mut empty = Dav1dData::default();
        let _ = unsafe { dav1d_send_data(Some(ctx), NonNull::new(&mut empty)) };
        got = unsafe { dav1d_get_picture(Some(ctx), NonNull::new(&mut pic)).0 };
    }
    if got != 0 {
        return Err(format!("rav1d decode failed ({got})"));
    }
    Ok(PictureGuard(pic))
}

fn sample_at(plane: *const u8, stride: isize, bpc: i32, x: usize, y: usize) -> f32 {
    if bpc <= 8 {
        let row = unsafe { plane.offset(y as isize * stride) };
        unsafe { *row.add(x) as f32 / 255.0 }
    } else {
        let row = unsafe { plane.offset(y as isize * stride) as *const u16 };
        let max_val = ((1u32 << bpc.clamp(8, 12)) - 1) as f32;
        unsafe { (*row.add(x) as f32 / max_val).min(1.0) }
    }
}

fn pic_to_rgba(pic: &Dav1dPicture, colr: Colr) -> Result<(u32, u32, Vec<u8>), String> {
    let w = usize::try_from(pic.p.w).map_err(|_| "invalid AVIF width".to_string())?;
    let h = usize::try_from(pic.p.h).map_err(|_| "invalid AVIF height".to_string())?;
    if w == 0 || h == 0 || w > 16384 || h > 16384 {
        return Err(format!("invalid AVIF dimensions {w}x{h}"));
    }
    let y_ptr = pic.data[0].ok_or_else(|| "missing AVIF Y plane".to_string())?.as_ptr() as *const u8;
    let y_stride = pic.stride[0];
    let uv_stride = pic.stride[1];
    let bpc = pic.p.bpc;
    let layout = pic.p.layout;

    let seq = pic.seq_hdr.map(|p| unsafe { p.as_ref() });
    let matrix = colr.matrix.unwrap_or_else(|| seq.map_or(DAV1D_MC_BT601 as u16, |s| s.mtrx as u16));
    let full_range = colr.full_range.unwrap_or_else(|| seq.is_some_and(|s| s.color_range != 0));

    let (kr, kb) = if matrix == DAV1D_MC_BT709 as u16 {
        (0.2126_f32, 0.0722_f32)
    } else if matrix == DAV1D_MC_BT2020_NCL as u16 || seq.is_some_and(|s| s.pri == DAV1D_COLOR_PRI_BT2020) {
        (0.2627_f32, 0.0593_f32)
    } else if matrix == DAV1D_MC_SMPTE240 as u16 {
        (0.212_f32, 0.087_f32)
    } else {
        (0.299_f32, 0.114_f32)
    };
    let kg = 1.0 - kr - kb;

    let (y_min, y_scale, uv_scale) = if full_range {
        (0.0_f32, 1.0_f32, 1.0_f32)
    } else {
        let denom = ((1u32 << bpc.clamp(8, 12)) - 1) as f32;
        let shift = (1u32 << (bpc.clamp(8, 12) - 8)) as f32;
        (16.0 * shift / denom, denom / (219.0 * shift), denom / (224.0 * shift))
    };

    let (u_ptr, v_ptr, sub_x, sub_y) = match layout {
        DAV1D_PIXEL_LAYOUT_I400 => (std::ptr::null(), std::ptr::null(), 1usize, 1usize),
        DAV1D_PIXEL_LAYOUT_I420 => (
            pic.data[1].ok_or_else(|| "missing AVIF U plane".to_string())?.as_ptr() as *const u8,
            pic.data[2].ok_or_else(|| "missing AVIF V plane".to_string())?.as_ptr() as *const u8,
            1,
            1,
        ),
        DAV1D_PIXEL_LAYOUT_I422 => (
            pic.data[1].ok_or_else(|| "missing AVIF U plane".to_string())?.as_ptr() as *const u8,
            pic.data[2].ok_or_else(|| "missing AVIF V plane".to_string())?.as_ptr() as *const u8,
            1,
            0,
        ),
        DAV1D_PIXEL_LAYOUT_I444 => (
            pic.data[1].ok_or_else(|| "missing AVIF U plane".to_string())?.as_ptr() as *const u8,
            pic.data[2].ok_or_else(|| "missing AVIF V plane".to_string())?.as_ptr() as *const u8,
            0,
            0,
        ),
        _ => return Err("unsupported AVIF pixel layout".into()),
    };

    // Unspecified BT matrix with BT.709 primaries also falls back cleanly; identity uses GBR order.
    let is_identity = matrix == DAV1D_MC_IDENTITY as u16 && layout == DAV1D_PIXEL_LAYOUT_I444;
    let mut out = vec![255u8; w * h * 4];
    let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;

    for y in 0..h {
        for x in 0..w {
            let yn = sample_at(y_ptr, y_stride, bpc, x, y);
            let (r, g, b) = if u_ptr.is_null() {
                let l = (yn - y_min) * y_scale;
                (l, l, l)
            } else if is_identity {
                let g_v = (yn - y_min) * y_scale;
                let b_v = (sample_at(u_ptr, uv_stride, bpc, x, y) - y_min) * y_scale;
                let r_v = (sample_at(v_ptr, uv_stride, bpc, x, y) - y_min) * y_scale;
                (r_v, g_v, b_v)
            } else {
                let ux = x >> sub_x;
                let uy = y >> sub_y;
                let l = (yn - y_min) * y_scale;
                let cb = (sample_at(u_ptr, uv_stride, bpc, ux, uy) - 0.5) * uv_scale;
                let cr = (sample_at(v_ptr, uv_stride, bpc, ux, uy) - 0.5) * uv_scale;
                let r = l + 2.0 * (1.0 - kr) * cr;
                let b = l + 2.0 * (1.0 - kb) * cb;
                let g = l - (2.0 * kb * (1.0 - kb) / kg) * cb - (2.0 * kr * (1.0 - kr) / kg) * cr;
                (r, g, b)
            };
            let idx = (y * w + x) * 4;
            out[idx] = to_u8(r);
            out[idx + 1] = to_u8(g);
            out[idx + 2] = to_u8(b);
            out[idx + 3] = 255;
        }
    }
    Ok((w as u32, h as u32, out))
}

fn apply_alpha(meta: &Meta, file: &[u8], target_id: u32, w: u32, h: u32, rgba: &mut [u8]) -> Result<(), String> {
    let Some(aux_id) = meta.alpha_item(target_id) else {
        return Ok(());
    };
    let obu = meta.item_bytes(file, aux_id)?;
    let guard = decode_av1_obu(&obu)?;
    let pic = &guard.0;
    let aw = pic.p.w.max(0) as usize;
    let ah = pic.p.h.max(0) as usize;
    let Some(y_ptr) = pic.data[0].map(|p| p.as_ptr() as *const u8) else {
        return Ok(());
    };
    let stride = pic.stride[0];
    let bpc = pic.p.bpc;
    let full = pic.seq_hdr.is_some_and(|s| unsafe { s.as_ref().color_range != 0 })
        || meta.item_colr(aux_id).full_range.unwrap_or(true);
    let (min_v, scale) = if full { (0.0_f32, 1.0_f32) } else { (16.0 / 255.0, 255.0 / 219.0) };
    let dw = w as usize;
    let dh = h as usize;
    for y in 0..dh {
        let ay = if ah == dh { y } else { y * ah / dh.max(1) };
        for x in 0..dw {
            let ax = if aw == dw { x } else { x * aw / dw.max(1) };
            let a = ((sample_at(y_ptr, stride, bpc, ax, ay) - min_v) * scale).clamp(0.0, 1.0);
            rgba[(y * dw + x) * 4 + 3] = (a * 255.0 + 0.5) as u8;
        }
    }
    Ok(())
}

fn decode_single(meta: &Meta, file: &[u8], id: u32) -> Result<(u32, u32, Vec<u8>), String> {
    let typ = meta.types.get(&id).copied().unwrap_or(*b"av01");
    if &typ == b"grid" {
        let g = meta.item_bytes(file, id)?;
        if g.len() < 8 {
            return Err("truncated AVIF grid box".into());
        }
        let flags = g[1];
        let rows = g[2] as usize + 1;
        let cols = g[3] as usize + 1;
        let (out_w, out_h) = if (flags & 1) != 0 && g.len() >= 12 {
            (
                u32::from_be_bytes([g[4], g[5], g[6], g[7]]),
                u32::from_be_bytes([g[8], g[9], g[10], g[11]]),
            )
        } else {
            (u16::from_be_bytes([g[4], g[5]]) as u32, u16::from_be_bytes([g[6], g[7]]) as u32)
        };
        if out_w == 0 || out_h == 0 || out_w > 16384 || out_h > 16384 {
            return Err(format!("invalid AVIF grid dimensions {out_w}x{out_h}"));
        }
        let tiles = meta.dimg.get(&id).ok_or_else(|| "missing AVIF grid tile references".to_string())?;
        if tiles.len() != rows * cols {
            return Err(format!("AVIF grid expected {} tiles, found {}", rows * cols, tiles.len()));
        }
        let mut canvas = vec![0u8; out_w as usize * out_h as usize * 4];
        let (mut tile_w, mut tile_h) = (0usize, 0usize);
        for r in 0..rows {
            for c in 0..cols {
                let tid = tiles[r * cols + c];
                let (tw, th, t_rgba) = decode_single(meta, file, tid)?;
                if tile_w == 0 {
                    tile_w = tw as usize;
                    tile_h = th as usize;
                }
                let x0 = c * tile_w;
                let y0 = r * tile_h;
                let copy_w = (tw as usize).min((out_w as usize).saturating_sub(x0));
                let copy_h = (th as usize).min((out_h as usize).saturating_sub(y0));
                for y in 0..copy_h {
                    let src_off = y * tw as usize * 4;
                    let dst_off = ((y0 + y) * out_w as usize + x0) * 4;
                    canvas[dst_off..dst_off + copy_w * 4].copy_from_slice(&t_rgba[src_off..src_off + copy_w * 4]);
                }
            }
        }
        apply_alpha(meta, file, id, out_w, out_h, &mut canvas)?;
        return Ok((out_w, out_h, canvas));
    }
    if &typ != b"av01" {
        return Err(format!("unsupported AVIF primary item type {:?}", std::str::from_utf8(&typ)));
    }
    let obu = meta.item_bytes(file, id)?;
    let guard = decode_av1_obu(&obu)?;
    let (w, h, mut rgba) = pic_to_rgba(&guard.0, meta.item_colr(id))?;
    apply_alpha(meta, file, id, w, h, &mut rgba)?;
    Ok((w, h, rgba))
}

fn transform_rgba(w: u32, h: u32, rgba: Vec<u8>, irot: u8, imir: Option<u8>) -> (u32, u32, Vec<u8>) {
    let mut img = DynamicImage::ImageRgba8(RgbaImage::from_raw(w, h, rgba).expect("size checked"));
    // MIAF irot specifies counter-clockwise rotation by angle * 90 deg; apply before imir.
    img = match irot & 3 {
        1 => img.rotate270(),
        2 => img.rotate180(),
        3 => img.rotate90(),
        _ => img,
    };
    if let Some(axis) = imir {
        img = if axis == 0 { img.flipv() } else { img.fliph() };
    }
    let out = img.into_rgba8();
    (out.width(), out.height(), out.into_raw())
}

pub(super) fn decode_avif_impl(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    if !is_avif(bytes) {
        return Err("not an AVIF file".into());
    }
    let meta = parse_meta(bytes)?;
    let id = meta.primary_id;
    let (w, h, rgba) = decode_single(&meta, bytes, id)?;
    Ok(transform_rgba(w, h, rgba, meta.item_irot(id), meta.item_imir(id)))
}
}

/// Decodes a single-frame or grid AVIF image into `(width, height, rgba8)`.
pub fn decode_avif(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    dec::decode_avif_impl(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniff_recognizes_avif_and_skips_non_avif() {
        let mut ftyp = Vec::from(&[0, 0, 0, 24][..]);
        ftyp.extend_from_slice(b"ftypavif\x00\x00\x00\x00avifmif1");
        assert!(is_avif(&ftyp));
        assert_eq!(image_ext(&ftyp).unwrap(), "avif");

        let mut heic = Vec::from(&[0, 0, 0, 24][..]);
        heic.extend_from_slice(b"ftypmif1\x00\x00\x00\x00heicmiaf");
        assert!(!is_avif(&heic));
    }

    #[test]
    fn rejects_truncated_avif_payload_cleanly() {
        let mut bad = Vec::from(&[0, 0, 0, 16][..]);
        bad.extend_from_slice(b"ftypavif\x00\x00\x00\x00");
        assert!(decode_avif(&bad).is_err());
    }

    #[test]
    fn page_gpu_fit_skips_cpu_resize_for_normal_high_res_pages_and_caps_monsters() {
        // High-res manga scans & webtoon strips within 16 MP / GPU width stay native (0% CPU resize).
        assert_eq!(page_gpu_fit(1600, 4800), (1600, 4800));
        assert_eq!(page_gpu_fit(2500, 3600), (2500, 3600));
        assert_eq!(page_gpu_fit(3840, 2160), (3840, 2160));
        // Monster stitched strips (> 16 MP) or > 4096px scans still cap safely under 16 MP.
        let (w, h) = page_gpu_fit(2000, 20000);
        assert!(w <= 2048 && (w as u64) * (h as u64) <= 16_000_000, "got {w}x{h}");
        let (w2, h2) = page_gpu_fit(6000, 6000);
        assert!(w2 <= 4096 && h2 <= 4096 && (w2 as u64) * (h2 as u64) <= 16_000_000, "got {w2}x{h2}");
    }

    #[test]
    fn fast_bilinear_downscale_preserves_solid_color() {
        let src = vec![42u8, 128, 210, 255].repeat(40 * 80);
        let dst = fast_bilinear_downscale_rgba(&src, 40, 80, 20, 40);
        assert_eq!(dst.len(), 20 * 40 * 4);
        assert_eq!(&dst[0..4], &[42, 128, 210, 255]);
        assert_eq!(&dst[dst.len() - 4..], &[42, 128, 210, 255]);
    }
}
