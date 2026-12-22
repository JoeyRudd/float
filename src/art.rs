//! Album art: decoded to a small square, plus the accent colour picked from it.

use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IStream};
use windows::core::Result;

/// Enough for the 112 px cover at 200% display scale.
pub const SIDE: u32 = 224;

#[derive(Debug, PartialEq)]
pub struct Art {
    /// `SIDE` x `SIDE`, premultiplied BGRA.
    pub pixels: Vec<u8>,
    /// For the dark themes, then for the light one.
    pub accent: Option<[u32; 2]>,
}

/// Decode an image, cropping the longer side so it fills a square.
pub fn decode(from: &IStream) -> Result<Art> {
    unsafe {
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let frame = wic
            .CreateDecoderFromStream(from, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?
            .GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        let side = w.min(h);
        let crop = wic.CreateBitmapClipper()?;
        let middle = WICRect {
            X: ((w - side) / 2) as i32,
            Y: ((h - side) / 2) as i32,
            Width: side as i32,
            Height: side as i32,
        };
        crop.Initialize(&frame, &middle)?;
        let small = wic.CreateBitmapScaler()?;
        small.Initialize(&crop, SIDE, SIDE, WICBitmapInterpolationModeFant)?;
        let bgra = wic.CreateFormatConverter()?;
        bgra.Initialize(
            &small,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let mut pixels = vec![0; (SIDE * SIDE * 4) as usize];
        bgra.CopyPixels(std::ptr::null(), SIDE * 4, &mut pixels)?;
        let accent = accent(&pixels);
        Ok(Art { pixels, accent })
    }
}

/// The most prominent vivid colour, lightened until it reads clearly on black, and
/// darkened until it does on white. `None` when there is no colour to speak of.
pub fn accent(bgra: &[u8]) -> Option<[u32; 2]> {
    const HUES: usize = 24;
    let mut sums = [[0.0f32; 4]; HUES];
    let mut count = 0.0;
    for p in bgra.as_chunks::<4>().0.iter().step_by(3) {
        let [b, g, r] = [p[0], p[1], p[2]].map(|c| c as f32 / 255.0);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let range = max - min;
        count += 1.0;
        if range < 0.12 {
            continue;
        }
        let hue = if max == r {
            ((g - b) / range).rem_euclid(6.0)
        } else if max == g {
            (b - r) / range + 2.0
        } else {
            (r - g) / range + 4.0
        };
        let s = &mut sums[(hue / 6.0 * HUES as f32) as usize % HUES];
        for (sum, c) in s.iter_mut().zip([r, g, b, 1.0]) {
            *sum += c * range;
        }
    }
    let best = sums.iter().max_by(|a, b| a[3].total_cmp(&b[3])).unwrap();
    if best[3] < count * 0.004 {
        return None;
    }
    let c = [best[0], best[1], best[2]].map(|v| v / best[3]);
    let light = |c: &[f32; 3]| {
        let l = c.map(|v| v.powf(2.2));
        0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2]
    };
    let (mut on_dark, mut on_light) = (c, c);
    while light(&on_dark) < 0.25 {
        on_dark = on_dark.map(|v| v + (1.0 - v) * 0.06);
    }
    while light(&on_light) > 0.15 {
        on_light = on_light.map(|v| v * 0.95);
    }
    let pack = |c: [f32; 3]| c.iter().fold(0, |rgb, v| rgb << 8 | (v * 255.0).round() as u32);
    Some([pack(on_dark), pack(on_light)])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(rgb: u32, n: usize) -> Vec<u8> {
        [rgb as u8, (rgb >> 8) as u8, (rgb >> 16) as u8, 255].repeat(n)
    }

    #[test]
    fn picks_the_vivid_colour_over_a_bigger_grey_area() {
        let mut px = flat(0x222222, 900);
        px.extend(flat(0xd8c15a, 100));
        assert_eq!(accent(&px).unwrap()[0], 0xd8c15a);
    }

    #[test]
    fn grey_art_has_no_accent() {
        assert_eq!(accent(&flat(0x808080, 500)), None);
        assert_eq!(accent(&flat(0x000000, 500)), None);
    }

    #[test]
    fn dark_colours_are_lightened_but_keep_their_hue() {
        let c = accent(&flat(0x100060, 500)).unwrap()[0];
        let [r, g, b] = [c >> 16 & 255, c >> 8 & 255, c & 255];
        assert!(b > r && b > g && r + g + b > 300, "{c:06x}");
    }

    #[test]
    fn light_theme_gets_a_darker_accent() {
        let [_, c] = accent(&flat(0xd8c15a, 500)).unwrap();
        let [r, g, b] = [c >> 16 & 255, c >> 8 & 255, c & 255];
        assert!(r > g && g > b && r < 0xa0, "{c:06x}");
    }
}
