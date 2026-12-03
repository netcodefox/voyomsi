//! The ticket printers and IBIS units of a bus, found in its model.
//!
//! Nothing here knows a bus. A device is what the model groups under one name: the
//! `[mouseevent]` keys whose events start with a device's word (`atron_t_7`, `IBIS_3`,
//! `Drucker_Taste_C`) and the display meshes that show a `[texttexture]` or a
//! `[scripttexture]` of it, by their file's or their string's name (`atron_D_zeile2`) or,
//! failing that, by lying right beside its keys. Where the keys sit on the device's front
//! is measured from the meshes as they stand, so a tablet can lay them out as in the bus.

use glam::{Mat4, Vec2, Vec3};
use omsi_sim::VehicleInstance;

/// What a device is for: it decides the tab it is shown under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Printer,
    Ibis,
}

/// Words that name a ticket printer in event, mesh and string names.
const PRINTER_WORDS: &[&str] = &["atron", "drucker", "printer", "ticket", "fahrschein", "almex", "krauth", "afr", "frc"];
/// Words that name an IBIS or another on-board computer.
const IBIS_WORDS: &[&str] = &["ibis", "ibox", "bordrechner", "rbl"];
/// A part of the device wider or taller than this is no key of its front (a lid, a module
/// that slides out, the whole unit as one switch): it is offered beside the panel.
const KEY_SIDE_MAX: f32 = 0.08;
/// A key of the front lies this close to the depth most of its keys lie at (m).
const KEY_DEPTH: f32 = 0.02;
/// Display meshes named after no device join the device whose keys are this close (m).
const NEAR_KEYS: f32 = 0.12;
/// A device's display lies this close to one of its keys at most (m).
const DISPLAY_REACH: f32 = 0.2;
/// Parts this far from the middle of the device's keys belong to another place in the bus.
const STRAY: f32 = 0.6;

/// The device a name belongs to: its kind and the word that names it.
pub fn device_word(name: &str) -> Option<(Kind, String)> {
    let lower = name.trim().to_ascii_lowercase().replace('\\', "/");
    let stem = lower.rsplit('/').next().unwrap_or(&lower);
    let stem = stem.strip_suffix(".o3d").or_else(|| stem.strip_suffix(".x")).unwrap_or(stem);
    let tokens: Vec<&str> = stem.split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| !t.is_empty()).collect();
    for t in &tokens {
        let word: String = t.trim_end_matches(|c: char| c.is_ascii_digit()).to_string();
        if word.is_empty() {
            continue;
        }
        // (whole words first: `ticket` in `ticketprinter_key`, `ibis` in `ibis_1`)
        for (kind, words) in [(Kind::Ibis, IBIS_WORDS), (Kind::Printer, PRINTER_WORDS)] {
            if words.iter().any(|w| word == *w || (w.len() >= 4 && word.starts_with(w))) {
                return Some((kind, words.iter().find(|w| word.starts_with(**w)).map(|w| w.to_string()).unwrap_or(word)));
            }
        }
    }
    // a word inside a longer token (`ticketprinter`, `ibisdisplay`)
    for (kind, words) in [(Kind::Ibis, IBIS_WORDS), (Kind::Printer, PRINTER_WORDS)] {
        if let Some(w) = words.iter().filter(|w| w.len() >= 4).find(|w| stem.contains(**w)) {
            return Some((kind, w.to_string()));
        }
    }
    None
}

/// What a key does, as far as its name says: `0`..`9`, `enter`, `clear`, `up`, `down`,
/// `plus`, `star`, `f`, `l1`..`l5`, `r1`..`r5`; None for a key whose name says nothing a
/// layout could place.
pub fn key_role(event: &str, word: &str) -> Option<String> {
    let lower = event.trim().to_ascii_lowercase();
    // what follows the device's word: `atron_t_ok` -> `t_ok`
    let rest = match lower.find(word) {
        Some(i) => &lower[i + word.len()..],
        None => &lower[..],
    };
    let tokens: Vec<&str> = rest.split(|c: char| c == '_' || c == '-' || c == ' ' || c == '.').filter(|t| !t.is_empty()).collect();
    let last = *tokens.last()?;
    // a softkey numbered after its side's own word: `atron_links_2`, `ibis_r_4`
    if let (Some(prev), Ok(n)) = (tokens.len().checked_sub(2).map(|i| tokens[i]), last.parse::<u32>()) {
        let side = match prev {
            "l" | "links" | "left" => Some("l"),
            "r" | "rechts" | "right" => Some("r"),
            _ => None,
        };
        if let Some(side) = side.filter(|_| (1..=8).contains(&n)) {
            return Some(format!("{side}{n}"));
        }
    }
    let role = match last {
        d if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => d.to_string(),
        "ok" | "enter" | "eingabe" | "e" | "ent" | "quit" | "quittung" | "return" => "enter".into(),
        "c" | "clear" | "clr" | "korr" | "korrektur" | "loeschen" | "losch" | "del" | "storno" => "clear".into(),
        "up" | "hoch" | "auf" | "oben" | "pfeilhoch" | "pfeil1" => "up".into(),
        "down" | "runter" | "ab" | "unten" | "pfeilrunter" | "pfeil2" => "down".into(),
        "plus" | "add" => "plus".into(),
        "star" | "stern" | "mal" | "mult" | "asterisk" => "star".into(),
        "f" | "fn" | "func" | "funktion" | "menu" => "f".into(),
        s => {
            // softkeys: `l1`, `r5`, `links3`, `rechts2`, `sl1`, `sk_r4`
            let (side, n) = s.trim_start_matches("sk").split_at(s.trim_start_matches("sk").find(|c: char| c.is_ascii_digit())?);
            let n: u32 = n.parse().ok()?;
            let side = match side {
                "l" | "links" | "left" | "sl" => "l",
                "r" | "rechts" | "right" | "sr" => "r",
                "" if tokens.len() >= 2 => match tokens[tokens.len() - 2] {
                    "l" | "links" | "left" => "l",
                    "r" | "rechts" | "right" => "r",
                    _ => return None,
                },
                _ => return None,
            };
            if !(1..=8).contains(&n) {
                return None;
            }
            format!("{side}{n}")
        }
    };
    Some(role)
}

/// The text a key is shown with when no layout places it.
pub fn key_label(event: &str, word: &str, role: Option<&str>) -> String {
    match role {
        Some("enter") => "↵".into(),
        Some("clear") => "C".into(),
        Some("up") => "▲".into(),
        Some("down") => "▼".into(),
        Some("plus") => "+".into(),
        Some("star") => "*".into(),
        Some("f") => "F".into(),
        Some(r) if r.len() == 1 => r.into(),
        Some(r) => r.to_ascii_uppercase(),
        None => {
            let lower = event.to_ascii_lowercase();
            let rest = lower.find(word).map(|i| &event[i + word.len()..]).unwrap_or(event);
            let rest = rest.trim_matches(|c: char| c == '_' || c == '-' || c == ' ');
            let rest = rest.strip_prefix("t_").or_else(|| rest.strip_prefix("taste_")).unwrap_or(rest);
            // (the parts of a printer beside its keys, by the names the buses give them)
            match rest.to_ascii_lowercase().as_str() {
                "toggleticket" | "ticket" => return "Fahrschein".into(),
                "klappe" => return "Klappe".into(),
                "modul" => return "Modul".into(),
                _ => {}
            }
            let text = if rest.is_empty() { event.to_string() } else { rest.replace('_', " ") };
            let mut c = text.chars();
            c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or(text)
        }
    }
}

/// One key of a device.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Key {
    pub id: u32,
    /// The `[mouseevent]` it fires.
    pub event: String,
    pub label: String,
    pub role: Option<String>,
    /// Where it lies on the device's front: x, y, width, height as parts of the device's
    /// rectangle (y down). Zero for a key off the panel.
    pub rect: [f32; 4],
    /// A key of the front (not a lid or a module beside it).
    pub panel: bool,
    #[serde(skip)]
    pub mesh: usize,
}

/// A device of the bus.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Device {
    pub id: u32,
    pub kind: Kind,
    /// The word its names start with (`atron`, `ibis`).
    pub word: String,
    /// `atron_fr_compact` or `generic`.
    pub layout: &'static str,
    pub keys: Vec<Key>,
    /// Where the display lies on the device's front (as `Key::rect`); None: no display.
    pub display: Option<[f32; 4]>,
    /// Width over height of the device's front.
    pub aspect: f32,
    /// The display meshes (text and script textures) and the device's other meshes, which
    /// may lie behind its texts (the LCD's ground).
    #[serde(skip)]
    pub layers: Vec<usize>,
    #[serde(skip)]
    pub body: Vec<usize>,
    /// The front it was measured on and the rectangle on it the `rect`s are parts of (the
    /// picture of the device's face is drawn on it).
    #[serde(skip)]
    pub face: Option<(Front, Vec2, Vec2)>,
}

/// A device's front as it stands now: where it is, which way it faces.
#[derive(Debug, Clone, Copy)]
pub struct Front {
    pub origin: Vec3,
    /// Right, up and out of the front (towards whoever looks at it).
    pub u: Vec3,
    pub v: Vec3,
    pub n: Vec3,
}

impl Front {
    pub fn project(&self, p: Vec3) -> Vec2 {
        let d = p - self.origin;
        Vec2::new(d.dot(self.u), d.dot(self.v))
    }

    pub fn depth(&self, p: Vec3) -> f32 {
        (p - self.origin).dot(self.n)
    }
}

/// A mesh's vertices where they stand now, in the bus's frame.
fn mesh_points(v: &VehicleInstance, i: usize) -> impl Iterator<Item = Vec3> + '_ {
    let xf: Mat4 = v.mesh_transforms.get(i).copied().unwrap_or(Mat4::IDENTITY);
    v.ty.meshes[i].data.positions.iter().map(move |p| xf.transform_point3(*p))
}

fn mesh_centre(v: &VehicleInstance, i: usize) -> Option<Vec3> {
    let (sum, n) = mesh_points(v, i).fold((Vec3::ZERO, 0u32), |(s, n), p| (s + p, n + 1));
    (n > 0).then(|| sum / n as f32)
}

/// The middle of a mesh's display triangles.
fn display_centre(v: &VehicleInstance, i: usize) -> Option<Vec3> {
    let g = geometry(v, i, true);
    (!g.is_empty()).then(|| g.iter().map(|(p, _)| *p).sum::<Vec3>() / g.len() as f32)
}

/// What a display's material shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shows {
    /// `[useScriptTexture] n`: what the scripts draw.
    Script(usize),
    /// `[useTextTexture] n`: a string in a font.
    Text(usize),
    /// `[matl_freetex]`: the texture a string variable names (the Atron's pages), or the
    /// material's own while it is empty.
    Free { texture: String, var: String },
}

/// The material slots of a mesh that show something the scripts decide.
pub fn display_slots(v: &VehicleInstance, i: usize) -> Vec<(usize, Shows)> {
    let vm = &v.ty.meshes[i];
    let def = &v.ty.model.meshes[vm.def_index];
    let mut out = Vec::new();
    for o in &def.materials {
        let Some(slot) = omsi_sim::vehicle::override_slot(&vm.materials, o) else { continue };
        if let Some(n) = o.use_script_texture.filter(|n| *n >= 0) {
            out.push((slot, Shows::Script(n as usize)));
        } else if let Some(n) = o.use_text_texture.filter(|n| *n >= 0) {
            out.push((slot, Shows::Text(n as usize)));
        } else if let Some((texture, var)) = o.freetex.clone() {
            out.push((slot, Shows::Free { texture, var }));
        }
    }
    out
}

/// The name a display mesh goes by: its file, and the string of its text texture.
fn display_names(v: &VehicleInstance, i: usize) -> Vec<String> {
    let def = &v.ty.model.meshes[v.ty.meshes[i].def_index];
    let mut names = vec![def.file.clone()];
    for (_, tex) in display_slots(v, i) {
        match tex {
            Shows::Text(n) => names.extend(v.ty.model.text_textures.get(n).map(|t| t.variable.clone())),
            Shows::Free { var, .. } => names.push(var),
            Shows::Script(_) => {}
        }
    }
    names
}

/// A mesh's vertices with their normals where they stand now, in the bus's frame: all of
/// them, or (`display_only`) those of the triangles that show a text or script texture - a
/// display is often one material of a bigger mesh (the stock IBIS's text lies on the
/// dashboard's mesh).
pub fn geometry(v: &VehicleInstance, i: usize, display_only: bool) -> Vec<(Vec3, Vec3)> {
    let xf: Mat4 = v.mesh_transforms.get(i).copied().unwrap_or(Mat4::IDENTITY);
    let data = &v.ty.meshes[i].data;
    let at = |k: usize| (xf.transform_point3(data.positions[k]), data.normals.get(k).map(|n| xf.transform_vector3(*n).normalize_or_zero()).unwrap_or(Vec3::ZERO));
    if !display_only {
        return (0..data.positions.len()).map(at).collect();
    }
    let slots: Vec<usize> = display_slots(v, i).into_iter().map(|(s, _)| s).collect();
    let mut out = Vec::new();
    for &(first, count, slot) in &data.ranges {
        if !slots.contains(&(slot as usize)) {
            continue;
        }
        let end = (first + count).min(data.indices.len() as u32) as usize;
        for &k in &data.indices[(first as usize).min(end)..end] {
            if (k as usize) < data.positions.len() {
                out.push(at(k as usize));
            }
        }
    }
    out
}

/// The display parts of meshes (see [`geometry`]).
pub fn display_geometry(v: &VehicleInstance, meshes: &[usize]) -> Vec<(Vec3, Vec3)> {
    meshes.iter().flat_map(|i| geometry(v, *i, true)).collect()
}

/// The front of the given points: facing the way their normals point on the whole.
pub fn front_of(points: &[(Vec3, Vec3)]) -> Option<Front> {
    if points.is_empty() {
        return None;
    }
    let (centre, normal) = points.iter().fold((Vec3::ZERO, Vec3::ZERO), |(c, n), (p, nm)| (c + *p, n + *nm));
    let n = normal.try_normalize()?;
    let up = Vec3::Z - n * n.dot(Vec3::Z);
    let v_axis = up.try_normalize().unwrap_or_else(|| (Vec3::Y - n * n.dot(Vec3::Y)).normalize());
    let u = v_axis.cross(n).normalize();
    Some(Front { origin: centre / points.len() as f32, u, v: v_axis, n })
}

/// The rectangle (least, greatest corner) points take on a front.
pub fn bounds_on(front: &Front, points: &[(Vec3, Vec3)]) -> Option<(Vec2, Vec2)> {
    let mut lo = Vec2::splat(f32::MAX);
    let mut hi = Vec2::splat(f32::MIN);
    for (p, _) in points {
        let q = front.project(*p);
        lo = lo.min(q);
        hi = hi.max(q);
    }
    (lo.x <= hi.x && lo.y <= hi.y).then_some((lo, hi))
}

/// The display's rectangle, given what its texts take (`lo`, `hi`) and the device's keys: a
/// text's quad is often wider than the LCD it is seen on (the text fills it only in part),
/// and reached over the softkeys beside it. A key does not lie on the display, so the
/// rectangle is cut back from each key inside it, on the side that loses the least.
pub fn clear_of_keys((mut lo, mut hi): (Vec2, Vec2), keys: &[(Vec2, Vec2)]) -> (Vec2, Vec2) {
    for (klo, khi) in keys {
        let c = (*klo + *khi) * 0.5;
        if c.x <= lo.x || c.x >= hi.x || c.y <= lo.y || c.y >= hi.y {
            continue;
        }
        // how much of the display each cut leaves
        let cuts = [
            ((hi.x - khi.x) * (hi.y - lo.y), 0), // keep right of the key
            ((klo.x - lo.x) * (hi.y - lo.y), 1), // keep left of it
            ((hi.y - khi.y) * (hi.x - lo.x), 2), // keep above it
            ((klo.y - lo.y) * (hi.x - lo.x), 3), // keep below it
        ];
        let best = cuts.iter().copied().max_by(|a, b| a.0.total_cmp(&b.0)).map(|c| c.1).unwrap_or(0);
        match best {
            0 => lo.x = khi.x,
            1 => hi.x = klo.x,
            2 => lo.y = khi.y,
            _ => hi.y = klo.y,
        }
    }
    (lo, hi)
}

/// A rectangle as parts of another (x, y, w, h; y down).
fn relative(r: (Vec2, Vec2), of: (Vec2, Vec2)) -> [f32; 4] {
    let size = (of.1 - of.0).max(Vec2::splat(1e-6));
    [(r.0.x - of.0.x) / size.x, (of.1.y - r.1.y) / size.y, (r.1.x - r.0.x) / size.x, (r.1.y - r.0.y) / size.y]
}

/// Every printer and IBIS of the bus, as its meshes stand now.
pub fn find_devices(v: &VehicleInstance) -> Vec<Device> {
    // (kind, word) -> keys (mesh, event), display meshes, other meshes
    struct Group {
        kind: Kind,
        word: String,
        keys: Vec<(usize, String)>,
        layers: Vec<usize>,
        body: Vec<usize>,
    }
    let mut groups: Vec<Group> = Vec::new();
    let mut unnamed_displays: Vec<usize> = Vec::new();
    let group_of = |groups: &mut Vec<Group>, kind: Kind, word: String| -> usize {
        match groups.iter().position(|g| g.word == word) {
            Some(g) => g,
            None => {
                groups.push(Group { kind, word, keys: Vec::new(), layers: Vec::new(), body: Vec::new() });
                groups.len() - 1
            }
        }
    };
    for (i, vm) in v.ty.meshes.iter().enumerate() {
        if vm.data.positions.is_empty() {
            continue;
        }
        let def = &v.ty.model.meshes[vm.def_index];
        if def.is_shadow {
            continue;
        }
        let is_display = !display_slots(v, i).is_empty();
        if let Some(ev) = def.mouse_event.as_ref().map(|e| e.trim()).filter(|e| !e.is_empty()) {
            if let Some((kind, word)) = device_word(ev) {
                let g = group_of(&mut groups, kind, word);
                if !groups[g].keys.iter().any(|(_, e)| e.eq_ignore_ascii_case(ev)) {
                    groups[g].keys.push((i, ev.to_string()));
                }
                continue;
            }
        }
        if is_display {
            match display_names(v, i).iter().find_map(|n| device_word(n)) {
                Some((kind, word)) => {
                    let g = group_of(&mut groups, kind, word);
                    groups[g].layers.push(i);
                }
                None => unnamed_displays.push(i),
            }
        } else if let Some((kind, word)) = device_word(&def.file) {
            let g = group_of(&mut groups, kind, word);
            groups[g].body.push(i);
        }
    }
    // display meshes named after nothing: the device whose keys are right beside them
    for i in unnamed_displays {
        let Some(c) = display_centre(v, i) else { continue };
        let near = groups
            .iter()
            .enumerate()
            .filter_map(|(g, gr)| {
                // (its keys proper: a lid or a module that slides out reaches further)
                let small = |m: &usize| v.ty.mesh_boxes.get(*m).is_some_and(|(lo, hi)| (*hi - *lo).max_element() <= KEY_SIDE_MAX);
                let ks: Vec<Vec3> = gr.keys.iter().filter(|(m, _)| small(m)).filter_map(|(m, _)| mesh_centre(v, *m)).collect();
                let d = ks.iter().map(|k| k.distance(c)).fold(f32::MAX, f32::min);
                (d < NEAR_KEYS).then_some((g, d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((g, _)) = near {
            groups[g].layers.push(i);
        }
    }
    let mut out = Vec::new();
    for g in groups {
        if g.keys.len() < 3 && g.layers.is_empty() {
            continue;
        }
        if g.keys.is_empty() {
            continue;
        }
        // the middle of the keys; parts far from it are elsewhere in the bus
        let centres: Vec<Vec3> = g.keys.iter().filter_map(|(m, _)| mesh_centre(v, *m)).collect();
        let mid = median(&centres);
        let near = |m: &usize| mesh_centre(v, *m).is_some_and(|c| c.distance(mid) < STRAY);
        let keys: Vec<(usize, String)> = g.keys.into_iter().filter(|(m, _)| near(m)).collect();
        // a display of the device lies by its keys (the Hamburg buses' duty card shows one of
        // the Atron's strings too, 30 cm away on the dashboard)
        let by_keys = |c: Vec3| centres.iter().any(|k| k.distance(c) < DISPLAY_REACH);
        let layers: Vec<usize> = g.layers.into_iter().filter(|m| display_centre(v, *m).is_some_and(by_keys)).collect();
        let body: Vec<usize> = g.body.into_iter().filter(near).collect();
        if keys.is_empty() {
            continue;
        }
        let shown = display_geometry(v, &layers);
        let face: Vec<(Vec3, Vec3)> = if shown.is_empty() { keys.iter().flat_map(|(m, _)| geometry(v, *m, false)).collect() } else { shown.clone() };
        let Some(front) = front_of(&face) else { continue };
        // the keys of the front: small parts; the device's rectangle is theirs and the display's
        let mut key_rects: Vec<(usize, String, (Vec2, Vec2), bool)> = Vec::new();
        // (the keys' depth on the front: most lie on it; a part well behind is no key of it -
        // the Hamburg Atron's ticket, in its slot on top)
        let depth_of = |m: usize| {
            let g = geometry(v, m, false);
            g.iter().map(|(p, _)| front.depth(*p)).sum::<f32>() / g.len().max(1) as f32
        };
        let mut depths: Vec<f32> = keys.iter().map(|(m, _)| depth_of(*m)).collect();
        depths.sort_by(f32::total_cmp);
        let usual = depths.get(depths.len() / 2).copied().unwrap_or(0.0);
        for (m, ev) in keys {
            let Some(r) = bounds_on(&front, &geometry(v, m, false)) else { continue };
            let size = r.1 - r.0;
            let panel = size.x <= KEY_SIDE_MAX && size.y <= KEY_SIDE_MAX && size.x > 0.004 && size.y > 0.004 && (depth_of(m) - usual).abs() < KEY_DEPTH;
            key_rects.push((m, ev, r, panel));
        }
        let panel_keys: Vec<(Vec2, Vec2)> = key_rects.iter().filter(|k| k.3).map(|k| k.2).collect();
        let display = bounds_on(&front, &shown).map(|r| clear_of_keys(r, &panel_keys));
        let mut lo = Vec2::splat(f32::MAX);
        let mut hi = Vec2::splat(f32::MIN);
        for r in key_rects.iter().filter(|k| k.3).map(|k| k.2).chain(display) {
            lo = lo.min(r.0);
            hi = hi.max(r.1);
        }
        if lo.x > hi.x {
            continue;
        }
        // a margin round the keys, as on the device
        let pad = (hi - lo).max_element() * 0.07;
        let area = (lo - Vec2::splat(pad), hi + Vec2::splat(pad));
        let id = out.len() as u32;
        let keys: Vec<Key> = key_rects
            .into_iter()
            .enumerate()
            .map(|(k, (mesh, event, r, panel))| {
                let role = key_role(&event, &g.word);
                Key {
                    id: k as u32,
                    label: key_label(&event, &g.word, role.as_deref()),
                    role,
                    rect: if panel { relative(r, area) } else { [0.0; 4] },
                    panel,
                    event,
                    mesh,
                }
            })
            .collect();
        let size = area.1 - area.0;
        let mut dev = Device {
            id,
            kind: g.kind,
            word: g.word,
            layout: "generic",
            keys,
            display: display.map(|d| relative(d, area)),
            aspect: size.x / size.y.max(1e-6),
            layers,
            body,
            face: Some((front, area.0, area.1)),
        };
        dev.layout = crate::layout::pick(&dev);
        out.push(dev);
    }
    // printers first, then the IBIS units: the order of the tabs
    out.sort_by_key(|d| (d.kind != Kind::Printer, d.word.clone()));
    for (i, d) in out.iter_mut().enumerate() {
        d.id = i as u32;
    }
    out
}

/// The point in the middle of others, coordinate by coordinate.
fn median(ps: &[Vec3]) -> Vec3 {
    if ps.is_empty() {
        return Vec3::ZERO;
    }
    let mid = |f: fn(&Vec3) -> f32| {
        let mut xs: Vec<f32> = ps.iter().map(f).collect();
        xs.sort_by(|a, b| a.total_cmp(b));
        xs[xs.len() / 2]
    };
    Vec3::new(mid(|p| p.x), mid(|p| p.y), mid(|p| p.z))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_find_their_device() {
        assert_eq!(device_word("atron_t_7"), Some((Kind::Printer, "atron".into())));
        assert_eq!(device_word("VHH\\atron_D_zeile2.o3d"), Some((Kind::Printer, "atron".into())));
        assert_eq!(device_word("IBIS_3"), Some((Kind::Ibis, "ibis".into())));
        assert_eq!(device_word("ibis2_taste_enter"), Some((Kind::Ibis, "ibis".into())));
        assert_eq!(device_word("ticketprinter_key_1"), Some((Kind::Printer, "ticket".into())));
        assert_eq!(device_word("cashdesk_changer_2_00"), None);
        assert_eq!(device_word("cp_Fahrertuer"), None);
        assert_eq!(device_word("timetable_switch"), None);
    }

    #[test]
    fn key_names_say_what_the_key_does() {
        let r = |e: &str| key_role(e, "atron");
        assert_eq!(r("atron_t_7").as_deref(), Some("7"));
        assert_eq!(r("atron_t_OK").as_deref(), Some("enter"));
        assert_eq!(r("atron_t_C").as_deref(), Some("clear"));
        assert_eq!(r("atron_t_F").as_deref(), Some("f"));
        assert_eq!(r("atron_t_L3").as_deref(), Some("l3"));
        assert_eq!(r("atron_t_R5").as_deref(), Some("r5"));
        assert_eq!(r("atron_taste_hoch").as_deref(), Some("up"));
        assert_eq!(r("atron_taste_runter").as_deref(), Some("down"));
        assert_eq!(r("atron_stern").as_deref(), Some("star"));
        assert_eq!(r("atron_links_2").as_deref(), Some("l2"));
        assert_eq!(r("atron_klappe"), None);
        assert_eq!(key_role("IBIS_0", "ibis").as_deref(), Some("0"));
        assert_eq!(key_role("IBIS_enter", "ibis").as_deref(), Some("enter"));
    }

    #[test]
    fn the_display_gives_way_to_the_keys_inside_it() {
        let r = |a: f32, b: f32, c: f32, d: f32| (Vec2::new(a, b), Vec2::new(c, d));
        // texts 18 cm wide over softkeys 3 cm in from either side
        let keys = [r(0.02, 0.0, 0.04, 0.02), r(0.14, 0.0, 0.16, 0.02), r(0.25, 0.0, 0.27, 0.02)];
        let (lo, hi) = clear_of_keys(r(0.0, -0.03, 0.18, 0.05), &keys);
        assert_eq!((lo.x, hi.x), (0.04, 0.14));
        assert_eq!((lo.y, hi.y), (-0.03, 0.05));
        // a key below the display, inside its quad: the display ends above it
        let (lo, hi) = clear_of_keys(r(0.0, 0.0, 0.2, 0.1), &[r(0.08, 0.005, 0.12, 0.02)]);
        assert_eq!((lo.y, hi.y, lo.x, hi.x), (0.02, 0.1, 0.0, 0.2));
    }

    #[test]
    fn labels_of_unplaced_keys_drop_the_device_word() {
        assert_eq!(key_label("atron_klappe", "atron", None), "Klappe");
        assert_eq!(key_label("atron_toggleticket", "atron", None), "Fahrschein");
        assert_eq!(key_label("ticketprinter_button_dummy_3", "ticketprinter", None), "Button dummy 3");
        assert_eq!(key_label("atron_t_OK", "atron", Some("enter")), "↵");
    }
}
