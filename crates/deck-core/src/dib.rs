//! Ein Bild aus der Windows-Zwischenablage (`CF_DIB`): Kopf und Pixel zu RGB.

#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Drei Bytes je Pixel, von oben links. Durchsichtigkeit gibt es in `CF_DIB` nicht
    /// verlässlich: viele Programme lassen das vierte Byte auf 0.
    pub rgb: Vec<u8>,
}

const HEADER: usize = 40;
const MAX_SIDE: u32 = 32_768;
const RGB: u32 = 0;
const BITFIELDS: u32 = 3;
/// Rot, Grün, Blau, wie Windows sie in 32-Bit-Bildern ablegt.
const USUAL: [u32; 3] = [0x00FF_0000, 0x0000_FF00, 0x0000_00FF];

/// `None`: abgeschnitten oder ein Format, das Bildschirmfotos nicht benutzen (Palette, 16 Bit).
pub fn picture(dib: &[u8]) -> Option<Picture> {
    let u32_at = |i: usize| Some(u32::from_le_bytes(dib.get(i..i + 4)?.try_into().ok()?));
    let head = u32_at(0)? as usize;
    if head < HEADER {
        return None;
    }
    let (width, raw_height) = (u32_at(4)?, u32_at(8)? as i32);
    let height = raw_height.unsigned_abs();
    let bits = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?);
    let (compression, colors) = (u32_at(16)?, u32_at(32)? as usize);
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE || colors > 256 {
        return None;
    }
    let masks = match (compression, bits) {
        (RGB, 24 | 32) => 0,
        (BITFIELDS, 32) if [u32_at(HEADER)?, u32_at(HEADER + 4)?, u32_at(HEADER + 8)?] == USUAL => {
            // Hinter dem kurzen Kopf stehen die Masken extra, in den längeren sind sie enthalten.
            if head == HEADER { 12 } else { 0 }
        }
        _ => return None,
    };
    let bytes = usize::from(bits / 8);
    let row = (width as usize * bytes).next_multiple_of(4);
    let pixels = dib.get(head + masks + colors * 4..)?;
    let mut rgb = Vec::with_capacity(width as usize * height as usize * 3);
    for y in 0..height as usize {
        // Positive Höhe heißt: die unterste Zeile zuerst.
        let line = if raw_height > 0 { height as usize - 1 - y } else { y };
        let start = line * row;
        for p in pixels.get(start..start + width as usize * bytes)?.chunks_exact(bytes) {
            rgb.extend([p[2], p[1], p[0]]);
        }
    }
    Some(Picture { width, height, rgb })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dib(head: u32, w: i32, h: i32, bits: u16, compression: u32, rest: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend(head.to_le_bytes());
        v.extend(w.to_le_bytes());
        v.extend(h.to_le_bytes());
        v.extend(1u16.to_le_bytes());
        v.extend(bits.to_le_bytes());
        v.extend(compression.to_le_bytes());
        v.resize(HEADER, 0);
        v.extend(rest);
        v
    }

    #[test]
    fn rows_start_at_the_bottom_and_are_padded() {
        // Zwei Zeilen zu einem Pixel: unten blau, oben rot, je ein Füllbyte.
        let p = picture(&dib(40, 1, 2, 24, RGB, &[255, 0, 0, 9, 0, 0, 255, 9])).unwrap();
        assert_eq!((p.width, p.height, p.rgb), (1, 2, vec![255, 0, 0, 0, 0, 255]));
    }

    #[test]
    fn a_negative_height_starts_at_the_top_and_masks_after_the_short_header_are_skipped() {
        let mut rest: Vec<u8> = USUAL.iter().flat_map(|m| m.to_le_bytes()).collect();
        rest.extend([1, 2, 3, 0, 4, 5, 6, 0]);
        let p = picture(&dib(40, 1, -2, 32, BITFIELDS, &rest)).unwrap();
        assert_eq!(p.rgb, [3, 2, 1, 6, 5, 4]);
    }

    #[test]
    fn a_truncated_or_absurd_picture_is_refused() {
        assert_eq!(picture(&dib(40, 2, 2, 32, RGB, &[0; 8])), None);
        assert_eq!(picture(&dib(40, i32::MAX, i32::MIN, 32, RGB, &[0; 8])), None);
        assert_eq!(picture(&dib(40, 1, 1, 8, RGB, &[0; 8])), None);
        assert_eq!(picture(&[40, 0, 0]), None);
    }
}
