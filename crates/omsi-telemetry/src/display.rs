//! A device's display as the bus shows it, drawn again for the tablet.
//!
//! The display is what the model lays on the device's front: its text textures (the strings
//! the scripts write, in the model's `.oft` fonts) and script textures (what the scripts
//! draw), each on its mesh, over the device's own meshes with their textures (the LCD's
//! ground). They are drawn here straight onto the front, nearest last, the way they are
//! seen from in front of the device - without the cab's light, so the tablet reads as well
//! at night as by day.

use crate::device::{bounds_on, clear_of_keys, display_geometry, display_slots, front_of, geometry, Device, Front, Shows};
use glam::{Mat4, Vec2, Vec3};
use omsi_sim::VehicleInstance;
use std::path::PathBuf;
use std::sync::Arc;

/// An RGBA picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Picture {
    /// The picture as a PNG file.
    pub fn png(&self) -> Vec<u8> {
        use image::ImageEncoder;
        let mut out = Vec::new();
        let enc = image::codecs::png::PngEncoder::new_with_quality(&mut out, image::codecs::png::CompressionType::Fast, image::codecs::png::FilterType::Sub);
        if enc.write_image(&self.rgba, self.width, self.height, image::ExtendedColorType::Rgba8).is_err() {
            return Vec::new();
        }
        out
    }

    /// A short fingerprint of the pixels (FNV-1a), to tell a changed display.
    pub fn hash(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in self.width.to_le_bytes().iter().chain(&self.height.to_le_bytes()).chain(self.rgba.iter()) {
            h = (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3);
        }
        h
    }
}

/// Where a triangle's colour comes from.
#[derive(Clone)]
enum Source {
    Image(Arc<omsi_texture::Image>),
    Pixels(u32, u32, Arc<Vec<u8>>),
    Colour([u8; 4]),
}

struct Tri {
    p: [Vec2; 3],
    uv: [Vec2; 3],
    depth: f32,
    /// 0: the device's other meshes, 1: its display layers (drawn over the first at equal depth).
    layer: u8,
    src: Source,
}

/// Draws devices' displays; keeps the textures it read and the text pictures it made.
pub struct Compositor {
    textures: omsi_texture::TextureCache,
    dirs: Vec<PathBuf>,
    /// Per text texture: the string last drawn and its picture.
    texts: Vec<Option<(String, Arc<Vec<u8>>)>>,
    /// Per device (by its id): its LCD's colour as its face showed it.
    grounds: Vec<(u32, [u8; 4])>,
}

/// The widest picture of a display (px); a narrow one is drawn smaller.
pub const MAX_WIDTH: u32 = 512;
const MAX_HEIGHT: u32 = 512;
/// Parts of the device this far behind its display layers (m) are its back.
const BEHIND: f32 = 0.06;
/// Parts this far in front of the display layers (m) are a lid or a glass: left out.
const IN_FRONT: f32 = 0.004;
/// The longer side of a device's face picture (px).
pub const FACE_WIDTH: u32 = 1024;
/// How far the face's parts may stand before its keys and display (m): key caps, a rim.
const FACE_IN_FRONT: f32 = 0.02;
/// How far behind and before the keys the bus's other meshes count as the device's case (m).
const CASE_BEHIND: f32 = 0.03;
const CASE_IN_FRONT: f32 = 0.004;
/// A triangle of another mesh wider or taller than this many times the face is no part of it.
const CASE_SPAN: f32 = 1.5;
/// How far before its ground a display's text counts as lying (m).
const TEXT_LIFT: f32 = 0.004;

impl Compositor {
    /// `dirs`: the bus's texture folders, in the order the game looks in them.
    pub fn new(dirs: Vec<PathBuf>) -> Compositor {
        Compositor { textures: omsi_texture::TextureCache::new(), dirs, texts: Vec::new(), grounds: Vec::new() }
    }

    fn texture(&self, name: &str) -> Option<Arc<omsi_texture::Image>> {
        if name.trim().is_empty() {
            return None;
        }
        let dirs: Vec<&std::path::Path> = self.dirs.iter().map(|d| d.as_path()).collect();
        self.textures.get(name, &dirs)
    }

    fn text_picture(&mut self, v: &VehicleInstance, n: usize) -> Option<Source> {
        let state = v.text_textures.get(n)?;
        let text = state.last_text.clone().unwrap_or_default();
        if self.texts.len() <= n {
            self.texts.resize(n + 1, None);
        }
        let fresh = !matches!(&self.texts[n], Some((t, _)) if *t == text);
        if fresh {
            self.texts[n] = Some((text.clone(), Arc::new(state.image(&text))));
        }
        let (w, h) = (state.def.width.max(1) as u32, state.def.height.max(1) as u32);
        let px = self.texts[n].as_ref()?.1.clone();
        (px.len() == (w * h * 4) as usize).then_some(Source::Pixels(w, h, px))
    }

    /// The display of a device as it is now; None when the device has no display or it
    /// cannot be seen from in front.
    pub fn draw(&mut self, v: &mut VehicleInstance, d: &Device) -> Option<Picture> {
        if d.layers.is_empty() {
            return None;
        }
        let shown: Vec<usize> = d.layers.iter().copied().filter(|i| v.mesh_props.get(*i).is_none_or(|p| p.visible)).collect();
        let geo = display_geometry(v, if shown.is_empty() { &d.layers } else { &shown });
        let front = front_of(&geo)?;
        let keys: Vec<(Vec2, Vec2)> = d.keys.iter().filter(|k| k.panel).filter_map(|k| bounds_on(&front, &geometry(v, k.mesh, false))).collect();
        let (lo, hi) = clear_of_keys(bounds_on(&front, &geo)?, &keys);
        let size = hi - lo;
        if size.x <= 1e-4 || size.y <= 1e-4 {
            return None;
        }
        let scale = (MAX_WIDTH as f32 / size.x).min(MAX_HEIGHT as f32 / size.y);
        let (w, h) = (((size.x * scale).round() as u32).max(8), ((size.y * scale).round() as u32).max(8));
        // the layers' depth: what lies far behind is the device's back, what lies in front a lid
        let depths: Vec<f32> = geo.iter().map(|(p, _)| front.depth(*p)).collect();
        let (near, far) = depths.iter().fold((f32::MIN, f32::MAX), |(a, b), d| (a.max(*d), b.min(*d)));
        let mut tris: Vec<Tri> = Vec::new();
        let to_px = |q: Vec2| Vec2::new((q.x - lo.x) * scale, (hi.y - q.y) * scale);
        // a unit whose face is known is drawn on its LCD's own colour: its dark ink is lit from
        // behind in the bus, which a picture without the cab's light does not show
        let ground = lcd_ground(d).map(|g| self.grounds.iter().rev().find(|(id, _)| *id == d.id).map(|(_, c)| *c).unwrap_or(g));
        let body: &[usize] = if ground.is_some() { &[] } else { &d.body };
        for &i in body.iter().chain(&shown) {
            if v.mesh_props.get(i).is_some_and(|p| !p.visible) {
                continue;
            }
            let layer = u8::from(d.layers.contains(&i));
            let slots = display_slots(v, i);
            self.mesh_tris(v, i, &front, &slots, layer, (far - BEHIND, near + IN_FRONT), &to_px, &mut tris);
        }
        tris.sort_by(|a, b| a.depth.total_cmp(&b.depth).then(a.layer.cmp(&b.layer)));
        let mut pic = Picture { width: w, height: h, rgba: ground.unwrap_or([12, 14, 12, 255]).repeat((w * h) as usize) };
        for t in &tris {
            raster(&mut pic, t);
        }
        Some(pic)
    }

    /// The whole front of a device as the bus's model shows it - its case, its keys with
    /// their prints and its display as it is now - on the rectangle its keys' places are
    /// parts of; what is not the device stays clear. None when it was measured on no front.
    pub fn face(&mut self, v: &mut VehicleInstance, d: &Device) -> Option<Picture> {
        let (front, lo, hi) = d.face?;
        let size = hi - lo;
        if size.x <= 1e-4 || size.y <= 1e-4 {
            return None;
        }
        let scale = (FACE_WIDTH as f32 / size.x).min(FACE_WIDTH as f32 / size.y);
        let (w, h) = (((size.x * scale).round() as u32).max(8), ((size.y * scale).round() as u32).max(8));
        let keys: Vec<usize> = d.keys.iter().filter(|k| k.panel).map(|k| k.mesh).collect();
        // how deep the front reaches: its keys and its display, a case a few cm behind them
        // (a display's part of its mesh only: the stock IBIS's lies on the whole dashboard's)
        let depths: Vec<f32> = keys.iter().flat_map(|m| geometry(v, *m, false)).chain(display_geometry(v, &d.layers)).map(|(p, _)| front.depth(p)).collect();
        let (near, far) = depths.iter().fold((f32::MIN, f32::MAX), |(a, b), x| (a.max(*x), b.min(*x)));
        if near < far {
            return None;
        }
        let to_px = |q: Vec2| Vec2::new((q.x - lo.x) * scale, (hi.y - q.y) * scale);
        let mut tris: Vec<Tri> = Vec::new();
        // the device's own meshes, and what of the bus's others lies on its rectangle: its
        // case is often part of the dashboard's mesh
        let own: Vec<usize> = d.body.iter().chain(&keys).chain(&d.layers).copied().collect();
        for i in 0..v.ty.meshes.len() {
            let def = &v.ty.model.meshes[v.ty.meshes[i].def_index];
            // (seen from the cab, as the game draws it there: not the lower levels of detail,
            // nor what only the outside view shows - `[viewpoint]` 1)
            let from_cab = def.viewpoint == 0 || def.viewpoint & 2 != 0;
            if def.is_shadow || def.lod > 0 || !from_cab || v.mesh_props.get(i).is_some_and(|p| !p.visible) {
                continue;
            }
            // (a key without its event, a lid: parts of the device met elsewhere in the model)
            if !own.contains(&i) && d.keys.iter().any(|k| !k.panel && k.mesh == i) {
                continue;
            }
            let layer = u8::from(d.layers.contains(&i));
            let slots = display_slots(v, i);
            let from = tris.len();
            let mine = own.contains(&i);
            // (another mesh's parts only right at the front: its case, not what stands before it)
            let window = if mine { (far - BEHIND, near + FACE_IN_FRONT) } else { (far - CASE_BEHIND, near + CASE_IN_FRONT) };
            self.mesh_tris(v, i, &front, &slots, layer, window, &to_px, &mut tris);
            if !mine {
                // only the triangles on the device's rectangle
                let mut k = from;
                while k < tris.len() {
                    let p = tris[k].p;
                    let (a, b) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
                    // (and no wide panel of the dashboard drawn across it)
                    let huge = (b - a).x > w as f32 * CASE_SPAN || (b - a).y > h as f32 * CASE_SPAN;
                    if huge || b.x <= 0.0 || b.y <= 0.0 || a.x >= w as f32 || a.y >= h as f32 {
                        tris.swap_remove(k);
                    } else {
                        k += 1;
                    }
                }
            }
        }
        if tris.is_empty() {
            return None;
        }
        tris.sort_by(|a, b| a.depth.total_cmp(&b.depth).then(a.layer.cmp(&b.layer)));
        let mut pic = Picture { width: w, height: h, rgba: vec![0; (w * h * 4) as usize] };
        for t in &tris {
            raster(&mut pic, t);
        }
        // the LCD's colour as the face shows it: a known unit's display is drawn on it, so
        // the live display laid over the face does not stand out from it
        if let Some(r) = d.display.filter(|_| lcd_ground(d).is_some()) {
            if let Some(c) = commonest(&pic, r) {
                self.grounds.push((d.id, c));
            }
        }
        Some(pic)
    }

    #[allow(clippy::too_many_arguments)]
    fn mesh_tris(
        &mut self,
        v: &mut VehicleInstance,
        i: usize,
        front: &Front,
        slots: &[(usize, Shows)],
        layer: u8,
        (back, lid): (f32, f32),
        to_px: &dyn Fn(Vec2) -> Vec2,
        out: &mut Vec<Tri>,
    ) {
        let ty = v.ty.clone();
        let vm = &ty.meshes[i];
        let xf: Mat4 = v.mesh_transforms.get(i).copied().unwrap_or(Mat4::IDENTITY);
        let data = &vm.data;
        for &(first, count, slot) in &data.ranges {
            let slot = slot as usize;
            let shows = slots.iter().any(|(s, _)| *s == slot);
            let src = match slots.iter().find(|(s, _)| *s == slot).map(|(_, t)| t.clone()) {
                Some(Shows::Text(n)) => self.text_picture(v, n),
                Some(Shows::Script(n)) => v.host.script_textures.get_mut(n).and_then(|t| t.released_image()).map(|(w, h, _, px)| Source::Pixels(w, h, px)),
                Some(Shows::Free { texture, var }) => {
                    let named = v.str_var(&var);
                    let name = if named.trim().is_empty() { texture } else { named.trim().to_string() };
                    self.texture(&name).map(Source::Image)
                }
                None => {
                    // (a display mesh's other slots, and the device's other meshes: their own textures)
                    let Some(m) = vm.materials.get(slot) else { continue };
                    let alpha = (m.diffuse[3].clamp(0.0, 1.0) * 255.0) as u8;
                    if alpha < 8 {
                        continue;
                    }
                    match self.texture(&m.texture) {
                        Some(img) => Some(Source::Image(img)),
                        None => Some(Source::Colour([
                            (m.diffuse[0].clamp(0.0, 1.0) * 255.0) as u8,
                            (m.diffuse[1].clamp(0.0, 1.0) * 255.0) as u8,
                            (m.diffuse[2].clamp(0.0, 1.0) * 255.0) as u8,
                            alpha,
                        ])),
                    }
                }
            };
            let Some(src) = src else { continue };
            let end = (first + count).min(data.indices.len() as u32) as usize;
            for tri in data.indices[first as usize..end].chunks_exact(3) {
                let idx = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
                if idx.iter().any(|k| *k >= data.positions.len()) {
                    continue;
                }
                let world: [Vec3; 3] = idx.map(|k| xf.transform_point3(data.positions[k]));
                // (the side facing away: the device's back, seen through)
                let facing: f32 = idx.iter().filter_map(|k| data.normals.get(*k)).map(|nm| xf.transform_vector3(*nm).normalize_or_zero().dot(front.n)).sum();
                if facing < -0.3 {
                    continue;
                }
                let depth = world.iter().map(|p| front.depth(*p)).sum::<f32>() / 3.0;
                if depth < back || depth > lid {
                    continue;
                }
                out.push(Tri {
                    p: world.map(|p| to_px(front.project(p))),
                    uv: idx.map(|k| data.uvs.get(k).copied().unwrap_or(Vec2::ZERO)),
                    // (a text lies on its LCD, a hair before or behind it as modelled: it is
                    // drawn over what lies within a few millimetres)
                    depth: if shows { depth + TEXT_LIFT } else { depth },
                    layer: if shows { 2 } else { layer },
                    src: src.clone(),
                });
            }
        }
    }
}

/// The LCD's colour of a known unit (its picture then shows its texts and pages only).
pub fn lcd_ground(d: &Device) -> Option<[u8; 4]> {
    match d.layout {
        // (the grey-green of the FR compact's LCD by day)
        crate::layout::ATRON_FR_COMPACT => Some([201, 210, 191, 255]),
        _ => None,
    }
}

/// The colour most of a part of a picture has (`r`: x, y, w, h as parts of it), its texts
/// and marks aside; None when it is mostly clear.
fn commonest(pic: &Picture, r: [f32; 4]) -> Option<[u8; 4]> {
    let (w, h) = (pic.width as f32, pic.height as f32);
    let (x0, y0) = ((r[0] * w).max(0.0) as u32, (r[1] * h).max(0.0) as u32);
    let (x1, y1) = (((r[0] + r[2]) * w).min(w) as u32, ((r[1] + r[3]) * h).min(h) as u32);
    // (in steps of 8 per channel: the ground's texels differ a little)
    let mut counts: std::collections::HashMap<[u8; 3], (u32, [u32; 3])> = std::collections::HashMap::new();
    let mut seen = 0u32;
    for y in y0..y1 {
        for x in x0..x1 {
            let k = ((y * pic.width + x) * 4) as usize;
            let c = &pic.rgba[k..k + 4];
            if c[3] == 0 {
                continue;
            }
            seen += 1;
            let e = counts.entry([c[0] >> 3, c[1] >> 3, c[2] >> 3]).or_insert((0, [0; 3]));
            e.0 += 1;
            for ch in 0..3 {
                e.1[ch] += c[ch] as u32;
            }
        }
    }
    let (n, sum) = counts.into_values().max_by_key(|(n, _)| *n)?;
    (seen > 0 && n * 4 >= seen).then(|| [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8, 255])
}

/// The colour of a source at a texture coordinate (repeating, nearest texel).
fn sample(src: &Source, uv: Vec2) -> [u8; 4] {
    let at = |w: u32, h: u32, px: &[u8]| -> [u8; 4] {
        let x = ((uv.x - uv.x.floor()) * w as f32) as u32;
        let y = ((uv.y - uv.y.floor()) * h as f32) as u32;
        let k = ((y.min(h - 1) * w + x.min(w - 1)) * 4) as usize;
        px.get(k..k + 4).map(|c| [c[0], c[1], c[2], c[3]]).unwrap_or([0; 4])
    };
    match src {
        Source::Image(img) if img.width > 0 && img.height > 0 => {
            let mut c = at(img.width, img.height, &img.rgba);
            if !img.has_alpha {
                c[3] = 255;
            }
            c
        }
        Source::Image(_) => [0; 4],
        Source::Pixels(w, h, px) if *w > 0 && *h > 0 => at(*w, *h, px),
        Source::Pixels(..) => [0; 4],
        Source::Colour(c) => *c,
    }
}

/// One triangle onto the picture, blended by its alpha.
fn raster(pic: &mut Picture, t: &Tri) {
    let [a, b, c] = t.p;
    let area = (b - a).perp_dot(c - a);
    if area.abs() < 1e-6 {
        return;
    }
    let x0 = a.x.min(b.x).min(c.x).floor().max(0.0) as i64;
    let x1 = a.x.max(b.x).max(c.x).ceil().min(pic.width as f32) as i64;
    let y0 = a.y.min(b.y).min(c.y).floor().max(0.0) as i64;
    let y1 = a.y.max(b.y).max(c.y).ceil().min(pic.height as f32) as i64;
    for y in y0..y1 {
        for x in x0..x1 {
            let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            let w0 = (c - b).perp_dot(p - b) / area;
            let w1 = (a - c).perp_dot(p - c) / area;
            let w2 = 1.0 - w0 - w1;
            if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                continue;
            }
            let uv = t.uv[0] * w0 + t.uv[1] * w1 + t.uv[2] * w2;
            let s = sample(&t.src, uv);
            if s[3] == 0 {
                continue;
            }
            let k = ((y as u32 * pic.width + x as u32) * 4) as usize;
            let dst = &mut pic.rgba[k..k + 4];
            let al = s[3] as u32;
            for ch in 0..3 {
                dst[ch] = ((s[ch] as u32 * al + dst[ch] as u32 * (255 - al)) / 255) as u8;
            }
            dst[3] = 255;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_triangle_covers_its_half_of_the_square() {
        let mut pic = Picture { width: 4, height: 4, rgba: vec![0; 64] };
        let t = Tri {
            p: [Vec2::new(0.0, 0.0), Vec2::new(4.0, 0.0), Vec2::new(0.0, 4.0)],
            uv: [Vec2::ZERO; 3],
            depth: 0.0,
            layer: 0,
            src: Source::Colour([255, 0, 0, 255]),
        };
        raster(&mut pic, &t);
        let red = pic.rgba.chunks(4).filter(|c| c[0] == 255).count();
        // the pixels whose centres lie in the triangle: 4 + 3 + 2 + 1
        assert_eq!(red, 10);
        // either winding draws
        let mut back = Picture { width: 4, height: 4, rgba: vec![0; 64] };
        raster(&mut back, &Tri { p: [t.p[0], t.p[2], t.p[1]], ..t });
        assert_eq!(back, pic);
    }

    #[test]
    fn text_over_the_ground_blends_by_its_alpha() {
        let mut pic = Picture { width: 2, height: 1, rgba: vec![200, 200, 200, 255, 200, 200, 200, 255] };
        // half-covered pixel on the left, an empty one on the right
        let px = Arc::new(vec![0, 0, 0, 128, 0, 0, 0, 0]);
        let t = Tri {
            p: [Vec2::new(0.0, -1.0), Vec2::new(4.0, -1.0), Vec2::new(0.0, 3.0)],
            uv: [Vec2::new(0.0, 0.0), Vec2::new(2.0, 0.0), Vec2::new(0.0, 4.0)],
            depth: 0.0,
            layer: 1,
            src: Source::Pixels(2, 1, px),
        };
        raster(&mut pic, &t);
        assert_eq!(&pic.rgba[0..4], &[99, 99, 99, 255]);
        assert_eq!(&pic.rgba[4..8], &[200, 200, 200, 255]);
    }

    #[test]
    fn the_lcd_colour_is_the_one_most_of_its_part_has() {
        // a 10x10 picture: green ground, a dark text line, the left half clear
        let mut rgba = Vec::new();
        for y in 0..10 {
            for x in 0..10 {
                rgba.extend_from_slice(&match (x, y) {
                    (0..=4, _) => [0, 0, 0, 0],
                    (_, 3) => [20, 20, 20, 255],
                    _ => [200, 210, 190, 255],
                });
            }
        }
        let pic = Picture { width: 10, height: 10, rgba };
        assert_eq!(commonest(&pic, [0.5, 0.0, 0.5, 1.0]), Some([200, 210, 190, 255]));
        // nothing there
        assert_eq!(commonest(&pic, [0.0, 0.0, 0.5, 1.0]), None);
    }

    #[test]
    fn a_changed_pixel_changes_the_hash_and_the_png_reads_back() {
        let a = Picture { width: 2, height: 2, rgba: vec![9; 16] };
        let mut b = a.clone();
        b.rgba[5] = 10;
        assert_ne!(a.hash(), b.hash());
        let png = a.png();
        let back = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(back.as_raw(), &a.rgba);
    }
}
