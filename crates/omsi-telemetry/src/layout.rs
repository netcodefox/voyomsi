//! Fixed faces for devices that are known: the tablet draws them as the real unit looks,
//! with every key it has, and binds each key to the bus's key of the same role. A key the
//! bus's model does not have is drawn all the same, greyed out.
//!
//! Every other device is laid out from its model (`device::Key::rect`).

use crate::device::{Device, Kind};

/// The Atron "FR compact": five softkeys either side of the display, and beside them a pad
/// of C, up, down, enter, the digits, +, * and F.
pub const ATRON_FR_COMPACT: &str = "atron_fr_compact";
pub const GENERIC: &str = "generic";

/// The keys of the FR compact by role, as the tablet's page lays them out.
pub const FR_COMPACT_ROLES: [&str; 27] = [
    "l1", "l2", "l3", "l4", "l5", "r1", "r2", "r3", "r4", "r5", //
    "clear", "up", "down", "enter", "f", "plus", "star", //
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9",
];

/// The face a device is drawn with.
pub fn pick(d: &Device) -> &'static str {
    let has = |r: &str| d.keys.iter().any(|k| k.role.as_deref() == Some(r));
    let digits = (0..10).filter(|n| has(&n.to_string())).count();
    let softkeys = ["l1", "l2", "l3", "l4", "l5", "r1", "r2", "r3", "r4", "r5"].iter().filter(|r| has(r)).count();
    if d.kind == Kind::Printer && digits >= 8 && softkeys >= 6 && d.display.is_some() {
        ATRON_FR_COMPACT
    } else {
        GENERIC
    }
}

/// How many of a fixed face's keys the bus has.
pub fn bound(d: &Device) -> usize {
    match d.layout {
        ATRON_FR_COMPACT => FR_COMPACT_ROLES.iter().filter(|r| d.keys.iter().any(|k| k.role.as_deref() == Some(**r))).count(),
        _ => d.keys.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::{key_role, Key};

    fn device(kind: Kind, events: &[&str], display: bool) -> Device {
        Device {
            id: 0,
            kind,
            word: "atron".into(),
            layout: GENERIC,
            keys: events
                .iter()
                .enumerate()
                .map(|(i, e)| Key { id: i as u32, event: e.to_string(), label: String::new(), role: key_role(e, "atron"), rect: [0.0; 4], panel: true, mesh: i })
                .collect(),
            display: display.then_some([0.2, 0.1, 0.6, 0.6]),
            aspect: 2.0,
            layers: Vec::new(),
            body: Vec::new(),
            face: None,
        }
    }

    /// The keys of the HH109 VHH bus's FR compact.
    const VHH: [&str; 23] = [
        "atron_t_0", "atron_t_1", "atron_t_2", "atron_t_3", "atron_t_4", "atron_t_5", "atron_t_6", "atron_t_7", "atron_t_8", "atron_t_9",
        "atron_t_F", "atron_t_OK", "atron_t_C", "atron_t_R1", "atron_t_R3", "atron_t_R4", "atron_t_R5", "atron_t_L1", "atron_t_L2",
        "atron_t_L3", "atron_t_L4", "atron_t_L5", "atron_t_R2",
    ];

    #[test]
    fn the_hamburg_atron_is_an_fr_compact() {
        let mut d = device(Kind::Printer, &VHH, true);
        assert_eq!(pick(&d), ATRON_FR_COMPACT);
        d.layout = pick(&d);
        // (no up, down, + or * in that model: drawn, greyed out)
        assert_eq!(bound(&d), 23);
    }

    #[test]
    fn a_keypad_without_softkeys_or_display_stays_generic() {
        assert_eq!(pick(&device(Kind::Printer, &VHH[..13], true)), GENERIC);
        assert_eq!(pick(&device(Kind::Printer, &VHH, false)), GENERIC);
        assert_eq!(pick(&device(Kind::Ibis, &VHH, true)), GENERIC);
    }
}
