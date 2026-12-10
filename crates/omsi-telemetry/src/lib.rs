//! The ticket printer and the IBIS of the player's bus on a tablet in the same network.
//!
//! - `device`: the bus's printers and IBIS units, found in its model by their names, with
//!   their keys and where those lie on the device's front.
//! - `layout`: devices drawn as the real unit looks (the Atron FR compact).
//! - `display`: a device's display drawn again from the bus's own text and script textures.
//! - `pair`: who may watch and press: tablets paired with a code from the game.
//! - `server`: the web page and its WebSocket, in the home network only.
//!
//! [`Telemetry`] ties them to the game: each frame it is shown the player's bus, keeps the
//! tablets' picture of it up to date, and hands back the keys they pressed, which the game
//! presses the way the mouse does (`[mouseevent]`, its `_off` when let go).

pub mod device;
pub mod display;
pub mod layout;
pub mod pair;
pub mod server;

pub use device::{Device, Key, Kind};
pub use pair::Paired;
pub use server::{Press, Server, PORT};

use omsi_sim::VehicleInstance;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A key of the bus for the game to press (`down`) or let go of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyEvent {
    /// The `[mouseevent]`.
    pub event: String,
    /// The mesh that carries it.
    pub mesh: usize,
    pub down: bool,
}

/// How often the displays are drawn again while a tablet watches (s).
const DRAW_EVERY: f32 = 0.125;

/// The bus as the tablets see it.
struct Watched {
    /// The bus's type (by its address: a new bus is a new type).
    ty: usize,
    version: u32,
    devices: Vec<Device>,
    compositor: display::Compositor,
    hashes: Vec<u64>,
    /// The devices' faces were drawn and handed to the server.
    faced: bool,
}

pub struct Telemetry {
    pub server: Server,
    watched: Option<Watched>,
    /// No bus was told to the tablets yet, or the last was none.
    none_sent: bool,
    t: f32,
}

/// The JSON of a bus for the tablets.
pub fn bus_json(name: &str, version: u32, devices: &[Device]) -> String {
    serde_json::json!({ "t": "bus", "version": version, "name": name, "devices": devices }).to_string()
}

impl Telemetry {
    /// Start the server. `dir`: the game's folder, where the paired tablets are kept.
    pub fn start(dir: Option<&Path>) -> std::io::Result<Telemetry> {
        let file = dir.map(|d| d.join("telemetry-tablets.json"));
        Ok(Telemetry { server: Server::start(PORT, file)?, watched: None, none_sent: false, t: 0.0 })
    }

    /// The devices of the bus the tablets see.
    pub fn devices(&self) -> &[Device] {
        self.watched.as_ref().map(|w| w.devices.as_slice()).unwrap_or(&[])
    }

    /// One frame of the game. `bus`: the player's bus, its name, and the game's content
    /// folder (for the bus's textures). Returns the keys the tablets pressed or let go of.
    pub fn frame(&mut self, bus: Option<(&mut VehicleInstance, &str, &Path)>, dt: f32) -> Vec<KeyEvent> {
        let presses = self.server.take_presses();
        let Some((v, name, root)) = bus else {
            if self.watched.take().is_some() || !self.none_sent {
                self.server.set_bus(0, |n| bus_json("", n, &[]));
                self.none_sent = true;
            }
            return Vec::new();
        };
        let ty = Arc::as_ptr(&v.ty) as usize;
        if self.watched.as_ref().is_none_or(|w| w.ty != ty) {
            let devices = device::find_devices(v);
            for d in &devices {
                log::info!(
                    "telemetry: {} {:?}: {} keys ({} on its front), display {}, drawn as {}",
                    d.word,
                    d.kind,
                    d.keys.len(),
                    d.keys.iter().filter(|k| k.panel).count(),
                    if d.layers.is_empty() { "none".to_string() } else { format!("of {} meshes", d.layers.len()) },
                    d.layout
                );
            }
            let dirs: Vec<PathBuf> = v.ty.texture_dirs(root);
            let version = self.server.set_bus(devices.len(), |n| bus_json(name, n, &devices));
            self.watched = Some(Watched { ty, version, hashes: vec![0; devices.len()], faced: false, devices, compositor: display::Compositor::new(dirs) });
            self.none_sent = false;
            self.t = 0.0;
        }
        let Some(w) = self.watched.as_mut() else { return Vec::new() };
        let mut out = Vec::new();
        for p in presses {
            if p.bus != w.version {
                continue;
            }
            let Some(k) = w.devices.get(p.device as usize).and_then(|d| d.keys.get(p.key as usize)) else { continue };
            out.push(KeyEvent { event: k.event.clone(), mesh: k.mesh, down: p.down });
        }
        self.t -= dt;
        if self.t <= 0.0 && self.server.connected() > 0 {
            self.t = DRAW_EVERY;
            if !w.faced {
                w.faced = true;
                for (i, d) in w.devices.iter().enumerate() {
                    if let Some(pic) = w.compositor.face(v, d) {
                        self.server.set_face(i, pic.png());
                    }
                }
            }
            for (i, d) in w.devices.iter().enumerate() {
                let Some(pic) = w.compositor.draw(v, d) else { continue };
                let h = pic.hash();
                if w.hashes[i] != h {
                    w.hashes[i] = h;
                    self.server.set_display(i, pic.png());
                }
            }
        }
        out
    }
}
