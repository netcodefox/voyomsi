//! The world a player drives in (`WorldInfo`) and where a vehicle stands (`Footprint`),
//! as the session messages carry them.

use super::{clean_text, field};

/// What the world of a player looks like: a joining client takes the host's.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorldInfo {
    /// Map file relative to the game root (`maps/Grundorf/global.cfg`).
    pub map: String,
    /// YYYY-MM-DD.
    pub date: String,
    /// Seconds since midnight.
    pub time: f64,
    /// Weather file, empty for the map's default.
    pub weather: String,
    /// The season the player chose (`spring`, `summer`, `autumn`, `winter`), with its
    /// phase when not the middle (`autumn-late`, `spring-early`: an older version reads
    /// no season in that and goes by the date, which is the host's phase date), empty
    /// when the date decides as in OMSI.
    pub season: String,
}

impl WorldInfo {
    pub(crate) fn from_fields(parts: &[&str], first: usize) -> WorldInfo {
        let time = field(parts, first + 2)
            .parse::<f64>()
            .ok()
            .filter(|t| t.is_finite())
            .map(|t| t.rem_euclid(86400.0))
            .unwrap_or(0.0);
        WorldInfo {
            map: clean_text(field(parts, first), 260),
            date: clean_date(field(parts, first + 1)),
            time,
            weather: clean_text(field(parts, first + 3), 260),
            season: clean_text(field(parts, first + 4), 16),
        }
    }

    pub(crate) fn fields(&self) -> String {
        format!(
            "{}|{}|{:.2}|{}|{}",
            clean_text(&self.map, 260),
            clean_date(&self.date),
            self.time,
            clean_text(&self.weather, 260),
            clean_text(&self.season, 16)
        )
    }
}

/// `YYYY-MM-DD`, or empty for anything else.
pub(crate) fn clean_date(s: &str) -> String {
    let v: Vec<&str> = s.trim().split('-').collect();
    let ok = v.len() == 3
        && v[0].len() == 4
        && v.iter()
            .all(|p| !p.is_empty() && p.len() <= 4 && p.bytes().all(|b| b.is_ascii_digit()));
    let month_day = ok
        && matches!(v[1].parse::<u32>(), Ok(1..=12))
        && matches!(v[2].parse::<u32>(), Ok(1..=31));
    if month_day {
        s.trim().to_string()
    } else {
        String::new()
    }
}

/// Where a vehicle stands and how big it is (for spawning next to it).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Footprint {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// Degrees, clockwise from north.
    pub heading: f32,
    pub length: f32,
    pub width: f32,
}

impl Footprint {
    pub(crate) fn encode(&self) -> String {
        format!(
            "{:.2},{:.2},{:.2},{:.1},{:.1},{:.1}",
            self.x, self.y, self.z, self.heading, self.length, self.width
        )
    }

    pub(crate) fn decode(s: &str) -> Option<Footprint> {
        let v: Vec<f64> = s
            .split(',')
            .map(|x| x.trim().parse::<f64>())
            .collect::<Result<_, _>>()
            .ok()?;
        Self::from_numbers(&v)
    }

    /// From x, y, z, heading, length, width - finite, and of a size a vehicle can have.
    pub(crate) fn from_numbers(v: &[f64]) -> Option<Footprint> {
        if v.len() != 6
            || v.iter().any(|x| !x.is_finite())
            || v[0].abs() > 1.0e8
            || v[1].abs() > 1.0e8
            || v[2].abs() > 1.0e5
        {
            return None;
        }
        Some(Footprint {
            x: v[0],
            y: v[1],
            z: v[2],
            heading: v[3].rem_euclid(360.0) as f32,
            length: v[4].clamp(0.0, 60.0) as f32,
            width: v[5].clamp(0.0, 8.0) as f32,
        })
    }

    pub(crate) fn distance2(&self, x: f64, y: f64) -> f64 {
        (self.x - x).powi(2) + (self.y - y).powi(2)
    }
}
