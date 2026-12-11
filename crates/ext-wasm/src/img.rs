//! Host-side image buffers and codec (`holo.img` import) for extensions whose OkHttp interceptors
//! decode, crop, shuffle and re-encode page images. Keeping pixels in native host buffers avoids
//! exhausting the module's small WASM heap on high-resolution or long-strip pages.
//!
//! Packet format (big-endian integers):
//! - Request: `[op: u8, payload...]`
//! - Response: `[1, payload...]` on success, `[0, utf8_error...]` on failure.
//! - Handles are allocated per command (`> 0`) and cleared automatically between commands.

use image::{DynamicImage, ExtendedColorType, ImageEncoder, ImageFormat, Rgba, RgbaImage};
use std::collections::BTreeMap;
use std::io::Cursor;

const MAX_HANDLES: usize = 64;
const MAX_DIM: u32 = 16_384;
const MAX_POOL_BYTES: usize = 256 << 20;

const OP_DECODE: u8 = 1;
const OP_CREATE: u8 = 2;
const OP_CROP: u8 = 3;
const OP_BLIT_BATCH: u8 = 4;
const OP_ERASE: u8 = 5;
const OP_ENCODE: u8 = 6;
const OP_FREE: u8 = 7;
const OP_GET_PIXELS: u8 = 8;
const OP_SET_PIXELS: u8 = 9;

#[derive(Default)]
pub struct ImgPool {
    next_id: u32,
    images: BTreeMap<u32, RgbaImage>,
    total_bytes: usize,
    pub pending: Vec<u8>,
}

impl ImgPool {
    /// Drops every image handle kept by the command that just ended.
    pub fn clear(&mut self) {
        self.images.clear();
        self.total_bytes = 0;
        self.next_id = 0;
        self.pending.clear();
    }

    /// Executes one `holo.img` request, stores the response in `self.pending`, and returns its length (or -1 if empty).
    pub fn handle(&mut self, req: &[u8]) -> i32 {
        let Some((&op, payload)) = req.split_first() else {
            return -1;
        };
        self.pending = match self.dispatch(op, payload) {
            Ok(mut body) => {
                let mut out = Vec::with_capacity(1 + body.len());
                out.push(1);
                out.append(&mut body);
                out
            }
            Err(msg) => {
                let mut out = Vec::with_capacity(1 + msg.len());
                out.push(0);
                out.extend_from_slice(msg.as_bytes());
                out
            }
        };
        self.pending.len().try_into().unwrap_or(-1)
    }

    fn alloc(&mut self, img: RgbaImage) -> Result<u32, String> {
        if self.images.len() >= MAX_HANDLES {
            return Err("too many live Bitmap instances".into());
        }
        let bytes = pixel_bytes(img.width(), img.height())?;
        if self.total_bytes.saturating_add(bytes) > MAX_POOL_BYTES {
            return Err("image buffer memory limit exceeded".into());
        }
        self.next_id = self.next_id.checked_add(1).ok_or_else(|| "handle overflow".to_string())?;
        let id = self.next_id;
        self.images.insert(id, img);
        self.total_bytes += bytes;
        Ok(id)
    }

    fn remove(&mut self, id: u32) {
        if let Some(img) = self.images.remove(&id) {
            self.total_bytes = self.total_bytes.saturating_sub(img.as_raw().len());
        }
    }

    fn get(&self, id: u32) -> Result<&RgbaImage, String> {
        self.images.get(&id).ok_or_else(|| format!("recycled or unknown bitmap {id}"))
    }

    fn get_mut(&mut self, id: u32) -> Result<&mut RgbaImage, String> {
        self.images.get_mut(&id).ok_or_else(|| format!("recycled or unknown bitmap {id}"))
    }

    fn dispatch(&mut self, op: u8, payload: &[u8]) -> Result<Vec<u8>, String> {
        let mut r = Reader(payload);
        match op {
            OP_DECODE => {
                let img = image::load_from_memory(payload).map_err(|e| format!("decode failed: {e}"))?.to_rgba8();
                let (w, h) = (img.width(), img.height());
                let id = self.alloc(img)?;
                Ok(encode_dims(id, w, h))
            }
            OP_CREATE => {
                let w = u32::try_from(r.i32()?).map_err(|_| "width must be > 0".to_string())?;
                let h = u32::try_from(r.i32()?).map_err(|_| "height must be > 0".to_string())?;
                let argb = r.i32()?;
                let _ = pixel_bytes(w, h)?;
                let mut img = RgbaImage::from_pixel(w, h, argb_to_rgba(argb));
                if argb == 0 {
                    img.as_mut().fill(0);
                }
                let id = self.alloc(img)?;
                Ok(encode_dims(id, w, h))
            }
            OP_CROP => {
                let src_id = r.u32()?;
                let x = r.i32()?;
                let y = r.i32()?;
                let w = u32::try_from(r.i32()?).map_err(|_| "width must be > 0".to_string())?;
                let h = u32::try_from(r.i32()?).map_err(|_| "height must be > 0".to_string())?;
                let _ = pixel_bytes(w, h)?;
                let src = self.get(src_id)?.clone();
                let mut out = RgbaImage::new(w, h);
                blit_rect(&src, x, y, w as i32, h as i32, &mut out, 0, 0, w as i32, h as i32);
                let id = self.alloc(out)?;
                Ok(encode_dims(id, w, h))
            }
            OP_BLIT_BATCH => {
                let dst_id = r.u32()?;
                let count = r.u16()? as usize;
                let mut ops = Vec::with_capacity(count.min(4096));
                for _ in 0..count {
                    ops.push((r.u32()?, r.i32()?, r.i32()?, r.i32()?, r.i32()?, r.i32()?, r.i32()?, r.i32()?, r.i32()?));
                }
                // Snapshot unique sources first to avoid borrowing `self.images` mutably twice if dst == src.
                let mut dst = self.images.remove(&dst_id).ok_or_else(|| format!("recycled or unknown bitmap {dst_id}"))?;
                let res = (|| -> Result<(), String> {
                    for &(src_id, sx0, sy0, sw, sh, dx0, dy0, dw, dh) in &ops {
                        let src = if src_id == dst_id { &dst.clone() } else { self.images.get(&src_id).ok_or_else(|| format!("recycled or unknown bitmap {src_id}"))? };
                        blit_rect(src, sx0, sy0, sw, sh, &mut dst, dx0, dy0, dw, dh);
                    }
                    Ok(())
                })();
                self.images.insert(dst_id, dst);
                res?;
                Ok(Vec::new())
            }
            OP_ERASE => {
                let id = r.u32()?;
                let rgba = argb_to_rgba(r.i32()?);
                let img = self.get_mut(id)?;
                for px in img.pixels_mut() {
                    *px = rgba;
                }
                Ok(Vec::new())
            }
            OP_ENCODE => {
                let id = r.u32()?;
                let fmt = r.u8()?;
                let quality = r.u8()?.clamp(1, 100);
                let img = self.get(id)?;
                let (w, h) = (img.width(), img.height());
                let mut buf = Vec::new();
                match fmt {
                    0 => {
                        let rgb = DynamicImage::ImageRgba8(img.clone()).into_rgb8();
                        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, quality)
                            .write_image(rgb.as_raw(), w, h, ExtendedColorType::Rgb8)
                            .map_err(|e| format!("jpeg encode failed: {e}"))?;
                    }
                    1 => {
                        image::codecs::png::PngEncoder::new(&mut buf)
                            .write_image(img.as_raw(), w, h, ExtendedColorType::Rgba8)
                            .map_err(|e| format!("png encode failed: {e}"))?;
                    }
                    2 => {
                        DynamicImage::ImageRgba8(img.clone())
                            .write_to(&mut Cursor::new(&mut buf), ImageFormat::WebP)
                            .map_err(|e| format!("webp encode failed: {e}"))?;
                    }
                    _ => return Err("unknown compression format".into()),
                }
                Ok(buf)
            }
            OP_FREE => {
                let id = r.u32()?;
                self.remove(id);
                Ok(Vec::new())
            }
            OP_GET_PIXELS => {
                let id = r.u32()?;
                let x = r.i32()?;
                let y = r.i32()?;
                let w = u32::try_from(r.i32()?).map_err(|_| "width must be >= 0".to_string())?;
                let h = u32::try_from(r.i32()?).map_err(|_| "height must be >= 0".to_string())?;
                let img = self.get(id)?;
                let mut out = vec![0u8; pixel_bytes(w, h)?];
                let (iw, ih) = (img.width() as i32, img.height() as i32);
                for row in 0..(h as i32) {
                    let sy = y + row;
                    if sy < 0 || sy >= ih {
                        continue;
                    }
                    for col in 0..(w as i32) {
                        let sx = x + col;
                        if sx < 0 || sx >= iw {
                            continue;
                        }
                        let off = ((row as usize) * (w as usize) + (col as usize)) * 4;
                        let p = img.get_pixel(sx as u32, sy as u32).0;
                        out[off..off + 4].copy_from_slice(&rgba_to_argb_bytes(p));
                    }
                }
                Ok(out)
            }
            OP_SET_PIXELS => {
                let id = r.u32()?;
                let x = r.i32()?;
                let y = r.i32()?;
                let w = u32::try_from(r.i32()?).map_err(|_| "width must be >= 0".to_string())?;
                let h = u32::try_from(r.i32()?).map_err(|_| "height must be >= 0".to_string())?;
                let want = pixel_bytes(w, h)?;
                let px_bytes = r.rest();
                if px_bytes.len() < want {
                    return Err("truncated pixel array".into());
                }
                let img = self.get_mut(id)?;
                let (iw, ih) = (img.width() as i32, img.height() as i32);
                for row in 0..(h as i32) {
                    let dy = y + row;
                    if dy < 0 || dy >= ih {
                        continue;
                    }
                    for col in 0..(w as i32) {
                        let dx = x + col;
                        if dx < 0 || dx >= iw {
                            continue;
                        }
                        let off = ((row as usize) * (w as usize) + (col as usize)) * 4;
                        let argb = i32::from_be_bytes([px_bytes[off], px_bytes[off + 1], px_bytes[off + 2], px_bytes[off + 3]]);
                        img.put_pixel(dx as u32, dy as u32, argb_to_rgba(argb));
                    }
                }
                Ok(Vec::new())
            }
            _ => Err(format!("unknown image op {op}")),
        }
    }
}

fn pixel_bytes(w: u32, h: u32) -> Result<usize, String> {
    if w == 0 || h == 0 || w > MAX_DIM || h > MAX_DIM {
        return Err(format!("invalid bitmap size {w}x{h}"));
    }
    (w as usize)
        .checked_mul(h as usize)
        .and_then(|n| n.checked_mul(4))
        .filter(|&b| b <= MAX_POOL_BYTES)
        .ok_or_else(|| format!("bitmap too large {w}x{h}"))
}

fn argb_to_rgba(argb: i32) -> Rgba<u8> {
    let u = argb as u32;
    Rgba([((u >> 16) & 0xff) as u8, ((u >> 8) & 0xff) as u8, (u & 0xff) as u8, ((u >> 24) & 0xff) as u8])
}

fn rgba_to_argb_bytes(rgba: [u8; 4]) -> [u8; 4] {
    [rgba[3], rgba[0], rgba[1], rgba[2]]
}

fn encode_dims(id: u32, w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(12);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&(w as i32).to_be_bytes());
    out.extend_from_slice(&(h as i32).to_be_bytes());
    out
}

#[allow(clippy::too_many_arguments)]
fn blit_rect(src: &RgbaImage, sx0: i32, sy0: i32, sw: i32, sh: i32, dst: &mut RgbaImage, dx0: i32, dy0: i32, dw: i32, dh: i32) {
    if sw <= 0 || sh <= 0 || dw <= 0 || dh <= 0 {
        return;
    }
    let (sw_u, sh_u) = (src.width() as i32, src.height() as i32);
    let (dw_u, dh_u) = (dst.width() as i32, dst.height() as i32);
    let (src_stride, dst_stride) = (src.width() as usize * 4, dst.width() as usize * 4);
    let src_raw = src.as_raw();
    let dst_raw = dst.as_mut();

    if sw == dw && sh == dh {
        for row in 0..dh {
            let dy = dy0 + row;
            let sy = sy0 + row;
            if dy < 0 || dy >= dh_u || sy < 0 || sy >= sh_u {
                continue;
            }
            let x_start = 0.max(-dx0).max(-sx0);
            let x_end = dw.min(dw_u - dx0).min(sw_u - sx0);
            if x_start >= x_end {
                continue;
            }
            let s_off = (sy as usize) * src_stride + ((sx0 + x_start) as usize) * 4;
            let d_off = (dy as usize) * dst_stride + ((dx0 + x_start) as usize) * 4;
            let len = ((x_end - x_start) as usize) * 4;
            dst_raw[d_off..d_off + len].copy_from_slice(&src_raw[s_off..s_off + len]);
        }
        return;
    }

    for row in 0..dh {
        let dy = dy0 + row;
        if dy < 0 || dy >= dh_u {
            continue;
        }
        let sy = sy0 + (((row as i64) * (sh as i64)) / (dh as i64)) as i32;
        if sy < 0 || sy >= sh_u {
            continue;
        }
        for col in 0..dw {
            let dx = dx0 + col;
            if dx < 0 || dx >= dw_u {
                continue;
            }
            let sx = sx0 + (((col as i64) * (sw as i64)) / (dw as i64)) as i32;
            if sx < 0 || sx >= sw_u {
                continue;
            }
            let s_off = (sy as usize) * src_stride + (sx as usize) * 4;
            let d_off = (dy as usize) * dst_stride + (dx as usize) * 4;
            dst_raw[d_off..d_off + 4].copy_from_slice(&src_raw[s_off..s_off + 4]);
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn u8(&mut self) -> Result<u8, String> {
        let (&b, rest) = self.0.split_first().ok_or_else(|| "truncated image packet".to_string())?;
        self.0 = rest;
        Ok(b)
    }

    fn u16(&mut self) -> Result<u16, String> {
        if self.0.len() < 2 {
            return Err("truncated image packet".into());
        }
        let v = u16::from_be_bytes([self.0[0], self.0[1]]);
        self.0 = &self.0[2..];
        Ok(v)
    }

    fn i32(&mut self) -> Result<i32, String> {
        if self.0.len() < 4 {
            return Err("truncated image packet".into());
        }
        let v = i32::from_be_bytes([self.0[0], self.0[1], self.0[2], self.0[3]]);
        self.0 = &self.0[4..];
        Ok(v)
    }

    fn u32(&mut self) -> Result<u32, String> {
        u32::try_from(self.i32()?).map_err(|_| "invalid bitmap handle".to_string())
    }

    fn rest(&self) -> &'a [u8] {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(op: u8, words: &[i32]) -> Vec<u8> {
        let mut v = vec![op];
        for w in words {
            v.extend_from_slice(&w.to_be_bytes());
        }
        v
    }

    fn ok_dims(resp: &[u8]) -> (u32, i32, i32) {
        assert_eq!(resp[0], 1, "expected ok, got {:?}", String::from_utf8_lossy(&resp[1..]));
        let id = u32::from_be_bytes(resp[1..5].try_into().unwrap());
        let w = i32::from_be_bytes(resp[5..9].try_into().unwrap());
        let h = i32::from_be_bytes(resp[9..13].try_into().unwrap());
        (id, w, h)
    }

    #[test]
    fn decode_blit_crop_and_encode_roundtrip() {
        let mut pool = ImgPool::default();
        // 4x2 source bitmap: left half red (0xFFFF0000), right half blue (0xFF0000FF)
        assert_eq!(pool.handle(&req(OP_CREATE, &[4, 2, 0])), 13);
        let (src, w, h) = ok_dims(&pool.pending);
        assert_eq!((w, h), (4, 2));

        let mut set_pkt = req(OP_SET_PIXELS, &[src as i32, 0, 0, 2, 2]);
        for _ in 0..4 {
            set_pkt.extend_from_slice(&0xFFFF0000u32.to_be_bytes());
        }
        assert_eq!(pool.handle(&set_pkt), 1);
        assert_eq!(pool.pending, vec![1]);

        let mut set_pkt2 = req(OP_SET_PIXELS, &[src as i32, 2, 0, 2, 2]);
        for _ in 0..4 {
            set_pkt2.extend_from_slice(&0xFF0000FFu32.to_be_bytes());
        }
        assert_eq!(pool.handle(&set_pkt2), 1);

        // Encode as PNG, decode back, then swap left & right halves into dst.
        let mut enc_req = req(OP_ENCODE, &[src as i32]);
        enc_req.extend_from_slice(&[1, 100]);
        assert!(pool.handle(&enc_req) > 10);
        assert_eq!(pool.pending[0], 1);
        let png_bytes = pool.pending[1..].to_vec();

        let mut dec_req = vec![OP_DECODE];
        dec_req.extend_from_slice(&png_bytes);
        assert_eq!(pool.handle(&dec_req), 13);
        let (dec_id, dw, dh) = ok_dims(&pool.pending);
        assert_eq!((dw, dh), (4, 2));

        assert_eq!(pool.handle(&req(OP_CREATE, &[4, 2, 0])), 13);
        let (dst, _, _) = ok_dims(&pool.pending);
        let mut batch = req(OP_BLIT_BATCH, &[dst as i32]);
        batch.extend_from_slice(&2u16.to_be_bytes());
        // src right -> dst left; src left -> dst right
        for nums in [
            [dec_id as i32, 2, 0, 2, 2, 0, 0, 2, 2],
            [dec_id as i32, 0, 0, 2, 2, 2, 0, 2, 2],
        ] {
            for n in nums {
                batch.extend_from_slice(&n.to_be_bytes());
            }
        }
        assert_eq!(pool.handle(&batch), 1);

        // Also test JPEG and WebP encoding succeed.
        for fmt in [0u8, 1u8, 2u8] {
            let mut er = req(OP_ENCODE, &[dst as i32]);
            er.extend_from_slice(&[fmt, 90]);
            assert!(pool.handle(&er) > 8, "fmt {fmt} failed");
            assert_eq!(pool.pending[0], 1);
        }

        // Verify swapped pixel (0,0) is blue and (2,0) is red.
        assert_eq!(pool.handle(&req(OP_GET_PIXELS, &[dst as i32, 0, 0, 4, 1])), 1 + 16);
        assert_eq!(&pool.pending[1..5], &0xFF0000FFu32.to_be_bytes());
        assert_eq!(&pool.pending[9..13], &0xFFFF0000u32.to_be_bytes());

        // Crop and free
        assert_eq!(pool.handle(&req(OP_CROP, &[dst as i32, 2, 0, 2, 2])), 13);
        let (crop_id, cw, ch) = ok_dims(&pool.pending);
        assert_eq!((cw, ch), (2, 2));
        pool.handle(&req(OP_FREE, &[src as i32]));
        pool.handle(&req(OP_FREE, &[dec_id as i32]));
        pool.handle(&req(OP_FREE, &[dst as i32]));
        pool.handle(&req(OP_FREE, &[crop_id as i32]));
        assert_eq!(pool.total_bytes, 0);
    }

    #[test]
    fn clear_releases_leaked_handles_between_commands() {
        let mut pool = ImgPool::default();
        assert_eq!(pool.handle(&req(OP_CREATE, &[10, 10, -1])), 13);
        assert!(pool.total_bytes > 0);
        pool.clear();
        assert_eq!(pool.total_bytes, 0);
        assert_eq!(pool.handle(&req(OP_FREE, &[1])), 1);
    }
}
