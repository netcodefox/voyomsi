//! The ticket printer and IBIS of the player's bus on a paired tablet (`omsi_telemetry`):
//! the server runs while the setting `telemetry` is on; each frame it is shown the bus and
//! hands back what the tablets pressed, which is pressed here as a click on the switch is
//! (`Player::tablet_key`).

use crate::App;

/// A key let go of sooner than this after it was pressed is held this long: a quick tap on
/// a tablet came as press and release in one frame, and a unit whose script reads its key
/// in its own frame missed it.
const MIN_HOLD: f32 = 0.12;

pub(crate) struct TabletLink {
    pub(crate) tel: omsi_telemetry::Telemetry,
    /// Keys held: their mesh and how long they have been down.
    held: Vec<(usize, f32)>,
    /// Releases that wait for `MIN_HOLD`: mesh, event, seconds left.
    waiting: Vec<(usize, String, f32)>,
}

impl App {
    /// The tablet's frame: the server started or stopped with the setting, the bus shown,
    /// the keys pressed.
    pub(crate) fn frame_telemetry(&mut self, dt: f32) {
        let wanted = self.settings.telemetry && self.args.server.is_none();
        if !wanted {
            if self.integrations.telemetry.take().is_some() {
                log::info!("telemetry: stopped");
            }
            self.integrations.telemetry_error = None;
            return;
        }
        if self.integrations.telemetry.is_none() && self.integrations.telemetry_error.is_none() {
            match omsi_telemetry::Telemetry::start(omsi_lan::data_dir().as_deref()) {
                Ok(tel) => {
                    log::info!("telemetry: a tablet opens {}", tel.server.address());
                    self.integrations.telemetry = Some(TabletLink { tel, held: Vec::new(), waiting: Vec::new() });
                }
                Err(e) => {
                    log::warn!("telemetry: no server: {e}");
                    self.integrations.telemetry_error = Some(e.to_string());
                    self.service_msg = Some(("The tablet's connection could not be opened".into(), 4.0));
                }
            }
        }
        let Some(link) = self.integrations.telemetry.as_mut() else { return };
        let root = self.args.root.clone();
        let bus = self.player.as_mut().map(|p| {
            let def = &p.vehicle.ty.def;
            let short = omsi_launcher_lib::vehicle_type_label(&def.type_name, &def.path);
            let name = omsi_launcher_lib::display_bus_name(&format!("{} {short}", def.manufacturer));
            (&mut p.vehicle, name)
        });
        let keys = match bus {
            Some((v, name)) => link.tel.frame(Some((v, &name, &root)), dt),
            None => link.tel.frame(None, dt),
        };
        // (held keys age; releases that came too soon wait their turn)
        for h in &mut link.held {
            h.1 += dt;
        }
        let mut now: Vec<(usize, String, bool)> = Vec::new();
        link.waiting.retain_mut(|(mesh, ev, left)| {
            *left -= dt;
            if *left <= 0.0 {
                now.push((*mesh, std::mem::take(ev), false));
                false
            } else {
                true
            }
        });
        for k in keys {
            if k.down {
                link.held.retain(|(m, _)| *m != k.mesh);
                link.held.push((k.mesh, 0.0));
                link.waiting.retain(|(m, ..)| *m != k.mesh);
                now.push((k.mesh, k.event, true));
            } else {
                let age = link.held.iter().find(|(m, _)| *m == k.mesh).map(|h| h.1).unwrap_or(MIN_HOLD);
                if age < MIN_HOLD {
                    link.waiting.push((k.mesh, k.event, MIN_HOLD - age));
                } else {
                    now.push((k.mesh, k.event, false));
                }
            }
        }
        for (mesh, _, down) in &now {
            if !down {
                link.held.retain(|(m, _)| m != mesh);
            }
        }
        let Some(p) = self.player.as_mut() else { return };
        for (mesh, event, down) in now {
            p.tablet_key(mesh, &event, down);
        }
    }
}
