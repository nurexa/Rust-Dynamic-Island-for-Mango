//! Colors picked from the wallpaper. The still that `on_change` gets is read once per
//! wallpaper, on a worker thread: decoded, boxed down to 128 px, binned, and clustered
//! into eight swatches in OKLab. Choosing among them is then free, so switching the
//! algorithm reads nothing. Off (`algorithm = "palette"`, no `colors` module) nothing runs.
use crate::settings::Algorithm;
use crate::theme::Rgb;
use std::{fs, path::Path, thread};

/// Pixels across and down at most, after the box filter.
const SIDE: usize = 128;
const K: usize = 8;
/// A swatch covering less of the wallpaper than this is a detail, not one of its colors.
const SIGNIFICANT: f64 = 0.03;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Swatch {
    pub rgb: Rgb,
    /// How much of the wallpaper it covers, 0 to 1.
    pub share: f64,
}

impl Swatch {
    /// OKLab lightness and chroma.
    fn lc(&self) -> (f64, f64) {
        let [l, a, b] = oklab(self.rgb);
        (l, a.hypot(b))
    }
}

/// The swatches of one still, most of it first. Empty if it couldn't be read.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub image: String,
    pub swatches: Vec<Swatch>,
}

impl Found {
    pub fn pick(&self, algorithm: Algorithm) -> Option<Rgb> {
        pick(&self.swatches, algorithm)
    }
}

fn lin(c: f64) -> f64 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn oklab((r, g, b): Rgb) -> [f64; 3] {
    let (r, g, b) = (lin(r), lin(g), lin(b));
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
     1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
     0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s]
}

fn dist(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

/// Box-filtered down to at most SIDE x SIDE: every pixel counts once, so a fine pattern
/// averages out instead of aliasing.
fn shrink(w: usize, h: usize, px: impl Fn(usize, usize) -> [u8; 3]) -> Vec<[u8; 3]> {
    let (gw, gh) = (w.min(SIDE), h.min(SIDE));
    let mut sums = vec![[0u32; 4]; gw * gh];
    for y in 0..h {
        let row = y * gh / h * gw;
        for x in 0..w {
            let c = px(x, y);
            let s = &mut sums[row + x * gw / w];
            s[0] += c[0] as u32;
            s[1] += c[1] as u32;
            s[2] += c[2] as u32;
            s[3] += 1;
        }
    }
    sums.iter().filter(|s| s[3] > 0).map(|s| [0, 1, 2].map(|i| (s[i] / s[3]) as u8)).collect()
}

/// A still, small. JPEG through zune-jpeg and PNG through cairo, both decoded whole
/// (neither scales while decoding) and freed before this returns.
pub fn decode(path: &Path) -> Option<Vec<[u8; 3]>> {
    let mut magic = [0u8; 2];
    std::io::Read::read_exact(&mut fs::File::open(path).ok()?, &mut magic).ok()?;
    if magic == [0xff, 0xd8] {
        use zune_jpeg::{JpegDecoder, zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions}};
        let opts = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB);
        let mut dec = JpegDecoder::new_with_options(ZCursor::new(fs::read(path).ok()?), opts);
        let rgb = dec.decode().ok()?;
        let (w, h) = dec.dimensions()?;
        (rgb.len() >= w * h * 3).then(|| shrink(w, h, |x, y| {
            let i = (y * w + x) * 3;
            [rgb[i], rgb[i + 1], rgb[i + 2]]
        }))
    } else {
        let mut surf = cairo::ImageSurface::create_from_png(&mut fs::File::open(path).ok()?).ok()?;
        let (w, h, stride) = (surf.width() as usize, surf.height() as usize, surf.stride() as usize);
        let data = surf.data().ok()?;
        // ARGB32 is a native-endian u32 per pixel. Premultiplied, which only matters
        // where it's see-through, and a wallpaper isn't.
        Some(shrink(w, h, |x, y| {
            let i = y * stride + x * 4;
            let p = u32::from_ne_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]);
            [(p >> 16) as u8, (p >> 8) as u8, p as u8]
        }))
    }
}

/// Up to K swatches, most of the picture first. Pixels go into 4096 bins (4 bits a
/// channel), and the bins are clustered by weighted k-means in OKLab, seeded by taking
/// the biggest bin and then whichever is farthest from those taken (weighted, so a few
/// stray pixels don't make a swatch of their own). Deterministic: no random start.
pub fn quantize(pixels: &[[u8; 3]]) -> Vec<Swatch> {
    // count, sum of sRGB
    let mut bins = vec![(0u32, [0u32; 3]); 4096];
    for p in pixels {
        let b = &mut bins[(p[0] as usize >> 4) << 8 | (p[1] as usize >> 4) << 4 | p[2] as usize >> 4];
        b.0 += 1;
        for (sum, &c) in b.1.iter_mut().zip(p) {
            *sum += c as u32;
        }
    }
    // (weight, mean sRGB, its OKLab)
    let points: Vec<(f64, Rgb, [f64; 3])> = bins.iter().filter(|b| b.0 > 0).map(|&(n, s)| {
        let rgb = (s[0] as f64 / n as f64 / 255.0, s[1] as f64 / n as f64 / 255.0, s[2] as f64 / n as f64 / 255.0);
        (n as f64, rgb, oklab(rgb))
    }).collect();
    drop(bins);
    if points.is_empty() {
        return Vec::new();
    }
    let mut centers: Vec<[f64; 3]> = Vec::with_capacity(K);
    let heaviest = points.iter().max_by(|a, b| a.0.total_cmp(&b.0)).map(|p| p.2);
    centers.extend(heaviest);
    while centers.len() < K.min(points.len()) {
        let far = |p: &(f64, Rgb, [f64; 3])| p.0.sqrt() * centers.iter().map(|c| dist(c, &p.2)).fold(f64::MAX, f64::min);
        let Some(next) = points.iter().max_by(|a, b| far(a).total_cmp(&far(b))) else { break };
        if far(next) <= 0.0 {
            break;
        }
        centers.push(next.2);
    }
    let nearest = |lab: &[f64; 3], centers: &[[f64; 3]]| {
        (0..centers.len()).min_by(|&a, &b| dist(&centers[a], lab).total_cmp(&dist(&centers[b], lab))).unwrap_or(0)
    };
    let mut owner = vec![usize::MAX; points.len()];
    for _ in 0..16 {
        let mut moved = false;
        for (i, p) in points.iter().enumerate() {
            let c = nearest(&p.2, &centers);
            moved |= owner[i] != c;
            owner[i] = c;
        }
        if !moved {
            break;
        }
        for (k, center) in centers.iter_mut().enumerate() {
            let (mut w, mut sum) = (0.0, [0.0; 3]);
            for (p, _) in points.iter().zip(&owner).filter(|(_, o)| **o == k) {
                w += p.0;
                (0..3).for_each(|i| sum[i] += p.2[i] * p.0);
            }
            if w > 0.0 {
                *center = sum.map(|s| s / w);
            }
        }
    }
    // Each swatch is the mean sRGB of what it holds, so it's always in gamut.
    let total: f64 = points.iter().map(|p| p.0).sum();
    let mut out: Vec<Swatch> = (0..centers.len()).filter_map(|k| {
        let (mut w, mut sum) = (0.0, (0.0, 0.0, 0.0));
        for (p, _) in points.iter().zip(&owner).filter(|(_, o)| **o == k) {
            w += p.0;
            sum = (sum.0 + p.1.0 * p.0, sum.1 + p.1.1 * p.0, sum.2 + p.1.2 * p.0);
        }
        (w > 0.0).then(|| Swatch { rgb: (sum.0 / w, sum.1 / w, sum.2 / w), share: w / total })
    }).collect();
    out.sort_by(|a, b| b.share.total_cmp(&a.share));
    out
}

/// The swatch an algorithm chooses, among those covering a meaningful part of it.
pub fn pick(swatches: &[Swatch], algorithm: Algorithm) -> Option<Rgb> {
    let mut seen: Vec<&Swatch> = swatches.iter().filter(|s| s.share >= SIGNIFICANT).collect();
    if seen.is_empty() {
        seen = swatches.iter().collect();
    }
    let most = |score: &dyn Fn(&Swatch) -> f64| seen.iter().copied().max_by(|a, b| score(a).total_cmp(&score(b))).map(|s| s.rgb);
    match algorithm {
        Algorithm::Palette => None,
        Algorithm::Dominant => most(&|s| s.share),
        // Ties, as chroma goes, go to the one there's more of.
        Algorithm::Vibrant => most(&|s| s.lc().1 + s.share * 1e-3),
        Algorithm::Brightest => most(&|s| {
            let (l, c) = s.lc();
            l * c + s.share * 1e-4
        }),
        // Some color, nothing loud, neither near black nor near white: the most of those.
        Algorithm::Muted => {
            let soft = |s: &Swatch| {
                let (l, c) = s.lc();
                (0.02..=0.1).contains(&c) && (0.3..=0.85).contains(&l)
            };
            most(&|s| if soft(s) { 1.0 + s.share } else { s.share })
        }
    }
}

/// Read a still on a thread of its own and hand back what's in it. Nothing is kept
/// past the send: the decoded picture is gone before the thread ends.
pub fn spawn(image: String, n: u64, tx: crate::Tx) {
    thread::spawn(move || {
        let swatches = decode(Path::new(&image)).map(|px| quantize(&px)).unwrap_or_default();
        if swatches.is_empty() {
            eprintln!("island: can't read colors from {image}");
        }
        let _ = tx.send(crate::Msg::Colors(n, Found { image, swatches }));
    });
}

/// `on_change` as run when the setting changes: `{image}` is the still, quoted for the
/// shell, and `{colors}` the algorithm's name. `wall` fills in the same two.
pub fn hook(cmd: &str, image: &str, algorithm: &str) -> String {
    cmd.replace("{image}", &crate::tools::quote(image)).replace("{colors}", algorithm)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture made of flat patches: (sRGB, pixels).
    fn picture(parts: &[([u8; 3], usize)]) -> Vec<[u8; 3]> {
        parts.iter().flat_map(|&(c, n)| std::iter::repeat_n(c, n)).collect()
    }

    fn near(got: Option<Rgb>, want: [u8; 3]) -> bool {
        let Some(g) = got else { return false };
        let w = (want[0] as f64 / 255.0, want[1] as f64 / 255.0, want[2] as f64 / 255.0);
        (g.0 - w.0).abs() < 0.04 && (g.1 - w.1).abs() < 0.04 && (g.2 - w.2).abs() < 0.04
    }

    #[test]
    fn vibrant_takes_the_loudest_color_there_is_enough_of() {
        let grey = [128, 128, 128];
        let dull_blue = [90, 100, 130];
        let red = [220, 30, 40];
        let magenta = [255, 0, 255];
        // Magenta is louder still, but 0.5% of the picture is a detail.
        let px = picture(&[(grey, 6000), (dull_blue, 2450), (red, 1500), (magenta, 50)]);
        let s = quantize(&px);
        assert!(s.len() <= K && (s.iter().map(|s| s.share).sum::<f64>() - 1.0).abs() < 1e-9);
        assert!(near(pick(&s, Algorithm::Vibrant), red), "{:?}", pick(&s, Algorithm::Vibrant));
        assert!(near(pick(&s, Algorithm::Dominant), grey));
        assert_eq!(pick(&s, Algorithm::Palette), None);
    }

    #[test]
    fn brightest_takes_light_times_chroma_and_muted_the_soft_one() {
        let navy = [20, 30, 60];
        let dark_red = [150, 0, 0];
        let yellow = [240, 220, 40];
        let rose = [180, 140, 140];
        let px = picture(&[(navy, 4000), (dark_red, 2500), (yellow, 1500), (rose, 2000)]);
        let s = quantize(&px);
        assert!(near(pick(&s, Algorithm::Brightest), yellow), "{:?}", pick(&s, Algorithm::Brightest));
        assert!(near(pick(&s, Algorithm::Muted), rose), "{:?}", pick(&s, Algorithm::Muted));
        assert!(near(pick(&s, Algorithm::Dominant), navy));
        // Dark red is the more saturated of the two, as OKLab sees it.
        assert!(near(pick(&s, Algorithm::Vibrant), dark_red) || near(pick(&s, Algorithm::Vibrant), yellow));
    }

    #[test]
    fn a_flat_or_empty_picture_still_answers() {
        assert!(quantize(&[]).is_empty() && pick(&[], Algorithm::Vibrant).is_none());
        let s = quantize(&picture(&[([10, 200, 90], 500)]));
        assert_eq!(s.len(), 1);
        assert!(near(pick(&s, Algorithm::Muted), [10, 200, 90]), "no soft one: the most there is");
    }

    #[test]
    fn shrink_boxes_down_and_keeps_the_mean() {
        let px = shrink(1024, 512, |x, _| if x % 2 == 0 { [0, 0, 0] } else { [200, 200, 200] });
        assert_eq!(px.len(), SIDE * SIDE);
        assert!(px.iter().all(|p| (p[0] as i32 - 100).abs() <= 1), "a fine stripe averages out");
        assert_eq!(shrink(3, 2, |_, _| [1, 2, 3]).len(), 6, "small stays as it is");
    }

    #[test]
    fn reads_a_real_wallpaper_small() {
        let px = decode(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/wall/azure.jpg"))).unwrap();
        assert!(!px.is_empty() && px.len() <= SIDE * SIDE);
        let s = quantize(&px);
        assert!(!s.is_empty() && s.len() <= K);
        assert!(decode(Path::new("/nonexistent.png")).is_none());
    }

    #[test]
    fn reads_a_png_in_its_own_channel_order() {
        let surf = cairo::ImageSurface::create(cairo::Format::Rgb24, 300, 200).unwrap();
        let cr = cairo::Context::new(&surf).unwrap();
        cr.set_source_rgb(1.0, 0.5, 0.0);
        let _ = cr.paint();
        drop(cr);
        let path = std::env::temp_dir().join(format!("island-colors-{}.png", std::process::id()));
        surf.write_to_png(&mut fs::File::create(&path).unwrap()).unwrap();
        let px = decode(&path);
        let _ = fs::remove_file(&path);
        let px = px.unwrap();
        assert_eq!(px.len(), 128 * 128);
        assert!(px.iter().all(|p| p[0] == 255 && (p[1] as i32 - 128).abs() <= 1 && p[2] == 0), "{:?}", px[0]);
    }

    #[test]
    fn the_hook_gets_the_image_quoted_and_the_algorithm() {
        assert_eq!(hook("cp {image} ~/w.png && apply.sh {colors}", "/c/it's a.png", "vibrant"),
                   "cp '/c/it'\\''s a.png' ~/w.png && apply.sh vibrant");
        assert_eq!(hook("apply.sh", "/a.png", "palette"), "apply.sh", "no placeholders, nothing added");
    }
}
