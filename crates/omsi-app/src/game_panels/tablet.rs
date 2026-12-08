//! Pairing a tablet with the game (`omsi_telemetry`): the address to open, the code to type
//! and a QR code carrying both, how many tablets watch, and the paired ones to send away.
//! Opened from Options → Gameplay → "Pair a tablet".

use super::{button, card, divider, el, note, row, text, title};
use omsi_plugin::ui::{Anchor, Element, Kind, Panel, Rgba, RowAlign, Weight};
use omsi_ui::theme::Palette;
use omsi_ui::tr;
use std::path::PathBuf;

const ACCENT: Rgba = Rgba([232, 160, 48, 255]);

#[derive(Default)]
pub(crate) struct TabletPanel;

/// The QR code of `url` as a PNG in the cache, named by the code it carries (a picture is
/// read once per path, so a new code needs a new file); the older ones are removed.
fn qr_file(url: &str, code: &str) -> Option<PathBuf> {
    let dir = omsi_lan::data_dir()?.join("cache");
    let path = dir.join(format!("telemetry-qr-{code}.png"));
    if path.exists() {
        return Some(path);
    }
    let modules = omsi_telemetry::server::qr_modules(url);
    if modules.is_empty() {
        return None;
    }
    // 8 pixels a module, 4 modules of white round it
    let (n, px, quiet) = (modules.len() as u32, 8u32, 4u32);
    let side = (n + 2 * quiet) * px;
    let img = image::RgbaImage::from_fn(side, side, |x, y| {
        let (mx, my) = ((x / px) as i64 - quiet as i64, (y / px) as i64 - quiet as i64);
        let dark = mx >= 0 && my >= 0 && modules.get(my as usize).and_then(|r| r.get(mx as usize)).copied().unwrap_or(false);
        if dark { image::Rgba([0, 0, 0, 255]) } else { image::Rgba([255, 255, 255, 255]) }
    });
    std::fs::create_dir_all(&dir).ok()?;
    if let Ok(old) = std::fs::read_dir(&dir) {
        for e in old.flatten() {
            if e.file_name().to_string_lossy().starts_with("telemetry-qr-") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    img.save(&path).ok()?;
    Some(path)
}

impl TabletPanel {
    pub(crate) fn panel(&self, app: &crate::App, pal: Palette) -> Panel {
        let mut children = vec![row(
            vec![
                Element { color: Some(ACCENT), ..el(None, Kind::Icon { name: "smartphone".into(), size: 22.0 }) },
                Element { grow: true, ..title(&tr("Ticket printer and IBIS on a tablet")) },
                button("close", "", Some("close")),
            ],
            RowAlign::Start,
        )];
        let Some(tel) = app.integrations.telemetry.as_ref().map(|l| &l.tel) else {
            children.push(text(&tr("Switch on \"Ticket printer and IBIS on a tablet\" in the options first."), 13.0, Weight::Regular));
            if app.integrations.telemetry_error.is_some() {
                children.push(note(&tr("The game could not open its port for the tablet. Another program may be using it."), pal));
            }
            return card(Anchor::Center, 0.0, 0.0, 460.0, 236, pal, children);
        };
        let server = &tel.server;
        let (code, left) = server.code();
        let url = server.pair_url();
        children.push(text(&tr("Connect the tablet to the same Wi-Fi as this computer. Then scan the QR code, or open the address and type the code."), 13.0, Weight::Regular));
        let qr = qr_file(&url, &code).map(|p| el(None, Kind::Image { path: Some(p), width: 168.0, height: 168.0 }));
        let mut facts = vec![
            Element { color: Some(Rgba([170, 170, 170, 255])), ..text(&tr("Address"), 12.0, Weight::Medium) },
            text(&server.address(), 15.0, Weight::Bold),
            Element { color: Some(Rgba([170, 170, 170, 255])), ..text(&tr("Code"), 12.0, Weight::Medium) },
            Element { color: Some(ACCENT), ..text(&format!("{} {}", &code[..3], &code[3..]), 30.0, Weight::Bold) },
            note(&tr("Good for {} more minutes, and for one tablet").replacen("{}", &left.div_ceil(60).to_string(), 1), pal),
        ];
        let devices = tel.devices();
        if app.player.is_some() {
            let kinds: Vec<String> = devices.iter().map(|d| format!("{} ({})", d.word, tr(if d.kind == omsi_telemetry::Kind::Printer { "ticket printer" } else { "IBIS" }))).collect();
            facts.push(note(&if kinds.is_empty() { tr("This bus has no ticket printer or IBIS the tablet can show").into_owned() } else { format!("{}: {}", tr("In this bus"), kinds.join(", ")) }, pal));
        }
        let column = Element { grow: true, ..el(None, Kind::Box { children: facts, gap: 4.0 }) };
        children.push(row(qr.into_iter().chain(std::iter::once(column)).collect(), RowAlign::Start));
        children.push(divider());
        let paired = server.paired();
        let connected = server.connected();
        children.push(text(&format!("{}: {connected}   {}: {}", tr("Connected now"), tr("Paired"), paired.len()), 13.0, Weight::Medium));
        for (i, p) in paired.iter().enumerate().take(6) {
            children.push(row(vec![Element { grow: true, ..text(&p.name, 12.5, Weight::Regular) }, button(&format!("forget:{i}"), &tr("Remove"), Some("close"))], RowAlign::Start));
        }
        if !paired.is_empty() {
            children.push(button("forget_all", &tr("Remove all tablets"), None));
        }
        children.push(note(&tr("Only devices in your home network can connect, and only once paired. A removed tablet is cut off at once."), pal));
        card(Anchor::Center, 0.0, 0.0, 520.0, 236, pal, children)
    }
}

/// A button of the panel.
pub(crate) fn click(app: &mut crate::App, id: &str) {
    match id {
        "close" => app.menus.game_panels.tablet = None,
        "forget_all" => {
            if let Some(l) = app.integrations.telemetry.as_ref() {
                l.tel.server.forget(None);
            }
        }
        other => {
            if let (Some(i), Some(l)) = (other.strip_prefix("forget:").and_then(|i| i.parse::<usize>().ok()), app.integrations.telemetry.as_ref()) {
                if let Some(p) = l.tel.server.paired().get(i) {
                    l.tel.server.forget(Some(&p.hash));
                }
            }
        }
    }
}
