//! Who may see the bus's devices and press their keys: tablets paired with a code.
//!
//! The game shows a six-digit code (and a QR code carrying it). A tablet that sends it gets
//! a token of its own, 256 random bits, which it keeps and shows with every connection.
//! The code is good for one tablet and five minutes; a wrong code counts against the
//! address that sent it (five in a minute and that address waits) and against the code
//! (twenty and there is a new one). Only a hash of each token is kept, in a file of the
//! game's folder, so that a tablet stays paired over a restart of the game and can be
//! sent away from the game's menu.

use ring::rand::{SecureRandom, SystemRandom};
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How long a code is good for.
pub const CODE_LIFE: Duration = Duration::from_secs(300);
/// Wrong codes from one address before it has to wait, and for how long.
const TRIES_PER_ADDRESS: u32 = 5;
const ADDRESS_WAIT: Duration = Duration::from_secs(60);
/// Wrong codes in all before the code is replaced.
const TRIES_PER_CODE: u32 = 20;
/// Tablets paired at most; the oldest gives way.
const MAX_DEVICES: usize = 16;

/// A paired tablet, as the file keeps it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Paired {
    /// The SHA-256 of its token, hex.
    pub hash: String,
    /// The name it gave (its browser), for the list in the game.
    pub name: String,
    /// Seconds since 1970 when it was paired.
    pub since: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairError {
    /// The code is wrong or has run out.
    Wrong,
    /// Too many wrong codes from this address: try again later.
    Wait,
}

pub struct Pairing {
    rng: SystemRandom,
    code: String,
    made: Instant,
    misses: u32,
    by_address: HashMap<IpAddr, (u32, Instant)>,
    devices: Vec<Paired>,
    file: Option<PathBuf>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Two byte strings of the same length are equal, looked at in full whatever they hold
/// (how far the first differing byte lies must not show in the time taken).
fn same_bytes(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

pub fn token_hash(token: &str) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, token.trim().as_bytes()).as_ref())
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Pairing {
    /// `file`: where the paired tablets are kept (None: only while the game runs).
    pub fn new(file: Option<PathBuf>) -> Pairing {
        let devices = file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|s| serde_json::from_str::<Vec<Paired>>(&s).ok())
            .unwrap_or_default();
        let mut p = Pairing { rng: SystemRandom::new(), code: String::new(), made: Instant::now(), misses: 0, by_address: HashMap::new(), devices, file };
        p.new_code();
        p
    }

    fn random(&self, n: usize) -> Vec<u8> {
        let mut b = vec![0u8; n];
        // (the system's generator does not fail on the systems the game runs on)
        let _ = self.rng.fill(&mut b);
        b
    }

    /// A fresh code; the old one is good no more.
    pub fn new_code(&mut self) {
        let b = self.random(4);
        let n = u32::from_le_bytes([b[0], b[1], b[2], b[3]]) % 1_000_000;
        self.code = format!("{n:06}");
        self.made = Instant::now();
        self.misses = 0;
    }

    /// The code to show (a new one once the old has run out).
    pub fn code(&mut self) -> &str {
        if self.made.elapsed() >= CODE_LIFE {
            self.new_code();
        }
        &self.code
    }

    /// Seconds the shown code is still good for.
    pub fn code_left(&self) -> u64 {
        CODE_LIFE.saturating_sub(self.made.elapsed()).as_secs()
    }

    /// A tablet sends a code: its new token, which only it is told.
    pub fn pair(&mut self, from: IpAddr, code: &str, name: &str) -> Result<String, PairError> {
        let now = Instant::now();
        self.by_address.retain(|_, (_, since)| now.duration_since(*since) < ADDRESS_WAIT);
        if self.by_address.get(&from).is_some_and(|(n, _)| *n >= TRIES_PER_ADDRESS) {
            return Err(PairError::Wait);
        }
        let fresh = self.made.elapsed() < CODE_LIFE;
        let given = code.trim();
        // (compared in full: the code is short, its digits must not leak by timing)
        let same = same_bytes(given.as_bytes(), self.code.as_bytes());
        if !(fresh && same) {
            let e = self.by_address.entry(from).or_insert((0, now));
            e.0 += 1;
            self.misses += 1;
            if self.misses >= TRIES_PER_CODE || !fresh {
                self.new_code();
            }
            return Err(PairError::Wrong);
        }
        // one tablet per code
        self.new_code();
        let token = hex(&self.random(32));
        let name: String = name.chars().filter(|c| !c.is_control()).take(60).collect();
        self.devices.push(Paired { hash: token_hash(&token), name: if name.trim().is_empty() { "Tablet".into() } else { name }, since: unix_now() });
        while self.devices.len() > MAX_DEVICES {
            self.devices.remove(0);
        }
        self.save();
        Ok(token)
    }

    /// Whether a token is one of a paired tablet.
    pub fn knows(&self, token: &str) -> bool {
        if token.len() != 64 {
            return false;
        }
        let h = token_hash(token);
        self.devices.iter().any(|d| same_bytes(d.hash.as_bytes(), h.as_bytes()))
    }

    pub fn devices(&self) -> &[Paired] {
        &self.devices
    }

    /// Send a tablet away (by its hash), or all of them (None).
    pub fn forget(&mut self, hash: Option<&str>) {
        match hash {
            Some(h) => self.devices.retain(|d| d.hash != h),
            None => self.devices.clear(),
        }
        self.save();
    }

    fn save(&self) {
        let Some(f) = &self.file else { return };
        if let Some(dir) = f.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(s) = serde_json::to_string_pretty(&self.devices) {
            if let Err(e) = std::fs::write(f, s) {
                log::warn!("telemetry: could not keep the paired tablets in {}: {e}", f.display());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(n: u8) -> IpAddr {
        IpAddr::from([192, 168, 1, n])
    }

    #[test]
    fn the_right_code_pairs_once() {
        let mut p = Pairing::new(None);
        let code = p.code().to_string();
        assert_eq!(code.len(), 6);
        let token = p.pair(at(2), &code, "iPad").unwrap();
        assert_eq!(token.len(), 64);
        assert!(p.knows(&token));
        assert!(!p.knows(&"0".repeat(64)));
        // the code is spent
        assert_ne!(p.code(), code);
        assert_eq!(p.pair(at(3), &code, "other"), Err(PairError::Wrong));
        assert_eq!(p.devices().len(), 1);
        assert_eq!(p.devices()[0].name, "iPad");
    }

    #[test]
    fn wrong_codes_make_an_address_wait() {
        let mut p = Pairing::new(None);
        let code = p.code().to_string();
        let wrong = if code == "000000" { "000001" } else { "000000" };
        for _ in 0..TRIES_PER_ADDRESS {
            assert_eq!(p.pair(at(5), wrong, ""), Err(PairError::Wrong));
        }
        let code = p.code().to_string();
        assert_eq!(p.pair(at(5), &code, ""), Err(PairError::Wait));
        // another address still can
        assert!(p.pair(at(6), &code, "").is_ok());
    }

    #[test]
    fn too_many_wrong_codes_replace_the_code() {
        let mut p = Pairing::new(None);
        let code = p.code().to_string();
        let wrong = if code == "000000" { "000001" } else { "000000" };
        for i in 0..TRIES_PER_CODE {
            let _ = p.pair(at(10 + i as u8), wrong, "");
        }
        assert_eq!(p.pair(at(100), &code, ""), Err(PairError::Wrong));
    }

    #[test]
    fn forgotten_tablets_are_not_known_and_the_file_keeps_hashes_only() {
        let dir = std::env::temp_dir().join(format!("voyomsi-telemetry-pair-{}", std::process::id()));
        let file = dir.join("tablets.json");
        let mut p = Pairing::new(Some(file.clone()));
        let code = p.code().to_string();
        let token = p.pair(at(2), &code, "Tab").unwrap();
        let kept = std::fs::read_to_string(&file).unwrap();
        assert!(!kept.contains(&token));
        // a new game knows it
        let q = Pairing::new(Some(file.clone()));
        assert!(q.knows(&token));
        p.forget(None);
        assert!(!p.knows(&token));
        assert!(!Pairing::new(Some(file)).knows(&token));
        let _ = std::fs::remove_dir_all(dir);
    }
}
