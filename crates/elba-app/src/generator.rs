//! Password and passphrase generator, shared by every front-end.
//!
//! Passwords come from a chosen set of character groups; every selected group appears at
//! least once. Passphrases are random words from the EFF large wordlist (7776 words, so each
//! word adds about 12.9 bits). All randomness is the operating system's, with rejection
//! sampling so no value is more likely than another.
use std::sync::OnceLock;
use zeroize::Zeroizing;

const LOWER: &[u8] = b"abcdefghijkmnopqrstuvwxyz"; // no 'l'
const UPPER: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ"; // no 'I','O'
const DIGITS: &[u8] = b"23456789"; // no 0,1
const SYMBOLS: &[u8] = b"!@#$%^&*()-_=+[]{};:,.?";

/// EFF large wordlist, https://www.eff.org/dice (CC BY 3.0 US). One word per line.
const WORDS_TEXT: &str = include_str!("data/eff_large_wordlist.txt");

pub const PASSWORD_MIN: usize = 4;
pub const PASSWORD_MAX: usize = 128;
pub const WORDS_MIN: usize = 3;
pub const WORDS_MAX: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Charset {
    pub lower: bool,
    pub upper: bool,
    pub digits: bool,
    pub symbols: bool,
}

impl Default for Charset {
    fn default() -> Self {
        Charset { lower: true, upper: true, digits: true, symbols: true }
    }
}

impl Charset {
    fn groups(&self) -> Vec<&'static [u8]> {
        let mut groups: Vec<&[u8]> = Vec::new();
        if self.lower {
            groups.push(LOWER)
        }
        if self.upper {
            groups.push(UPPER)
        }
        if self.digits {
            groups.push(DIGITS)
        }
        if self.symbols {
            groups.push(SYMBOLS)
        }
        if groups.is_empty() {
            groups.push(LOWER); // never an empty alphabet
        }
        groups
    }
}

fn rand_below(n: usize) -> usize {
    // rejection sampling: no modulo bias
    let limit = (u32::MAX as u64 + 1) / n as u64 * n as u64;
    loop {
        let mut b = [0u8; 4];
        getrandom::getrandom(&mut b).expect("system RNG unavailable");
        let v = u32::from_le_bytes(b) as u64;
        if v < limit {
            return (v % n as u64) as usize;
        }
    }
}

pub fn generate(len: usize, cs: Charset) -> Zeroizing<String> {
    let groups = cs.groups();
    let len = len.clamp(groups.len().max(PASSWORD_MIN), PASSWORD_MAX);
    let pool: Vec<u8> = groups.concat();
    loop {
        let mut out = Zeroizing::new(String::with_capacity(len));
        for _ in 0..len {
            out.push(pool[rand_below(pool.len())] as char);
        }
        // every selected group must appear
        if groups.iter().all(|g| out.bytes().any(|b| g.contains(&b))) {
            return out;
        }
    }
}

/// Entropy of a generated password, in bits (an estimate: the "every group appears" rule
/// removes a little, which is ignored).
pub fn password_bits(len: usize, cs: Charset) -> f64 {
    let groups = cs.groups();
    let len = len.clamp(groups.len().max(PASSWORD_MIN), PASSWORD_MAX);
    let pool: usize = groups.iter().map(|g| g.len()).sum();
    len as f64 * (pool as f64).log2()
}

pub fn wordlist() -> &'static [&'static str] {
    static LIST: OnceLock<Vec<&'static str>> = OnceLock::new();
    LIST.get_or_init(|| WORDS_TEXT.lines().map(str::trim).filter(|w| !w.is_empty()).collect())
}

/// `words` random words joined by `sep`, e.g. `Stapler-Dizzy-Gargle-Lunchbox-Tripod`.
pub fn passphrase(words: usize, sep: &str, capitalize: bool) -> Zeroizing<String> {
    let list = wordlist();
    let words = words.clamp(WORDS_MIN, WORDS_MAX);
    let mut out = Zeroizing::new(String::new());
    for i in 0..words {
        if i > 0 {
            out.push_str(sep);
        }
        let w = list[rand_below(list.len())];
        if capitalize {
            let mut cs = w.chars();
            if let Some(f) = cs.next() {
                out.extend(f.to_uppercase());
                out.push_str(cs.as_str());
            }
        } else {
            out.push_str(w);
        }
    }
    out
}

pub fn passphrase_bits(words: usize) -> f64 {
    words.clamp(WORDS_MIN, WORDS_MAX) as f64 * (wordlist().len() as f64).log2()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_and_groups() {
        for len in [4, 12, 20, 64, 200] {
            let p = generate(len, Charset::default());
            assert_eq!(p.len(), len.clamp(4, 128));
            assert!(p.bytes().any(|b| b.is_ascii_digit()));
            assert!(p.bytes().any(|b| b.is_ascii_uppercase()));
            assert!(p.bytes().any(|b| b.is_ascii_lowercase()));
            assert!(p.bytes().any(|b| SYMBOLS.contains(&b)));
        }
    }

    #[test]
    fn only_selected_sets() {
        let p = generate(40, Charset { lower: false, upper: false, digits: true, symbols: false });
        assert!(p.bytes().all(|b| b.is_ascii_digit()));
        let none = generate(10, Charset { lower: false, upper: false, digits: false, symbols: false });
        assert!(none.bytes().all(|b| b.is_ascii_lowercase()), "an empty choice falls back to lowercase");
    }

    #[test]
    fn roughly_uniform_and_unique() {
        let mut counts = [0usize; 256];
        for _ in 0..2000 {
            for b in generate(20, Charset { lower: false, upper: false, digits: true, symbols: false }).bytes() {
                counts[b as usize] += 1;
            }
        }
        let c: Vec<usize> = DIGITS.iter().map(|&d| counts[d as usize]).collect();
        let (min, max) = (*c.iter().min().unwrap(), *c.iter().max().unwrap());
        assert!((max - min) as f64 / (40000.0 / 8.0) < 0.1, "{c:?}");
        assert_ne!(*generate(20, Charset::default()), *generate(20, Charset::default()));
    }

    #[test]
    fn the_wordlist_is_the_eff_large_list() {
        let l = wordlist();
        assert_eq!(l.len(), 7776, "6^5 words, one per dice roll");
        let mut sorted = l.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 7776, "no repeated words");
        assert_eq!((l[0], l[7775]), ("abacus", "zoom"));
        assert!(l.iter().all(|w| w.len() >= 3 && w.chars().all(|c| c.is_ascii_lowercase() || c == '-')));
    }

    #[test]
    fn passphrases_have_the_asked_shape() {
        let p = passphrase(6, "-", false);
        let parts: Vec<&str> = p.split('-').collect();
        assert!(parts.len() >= 6, "{:?}", parts); // a few list words contain a hyphen themselves
        let cap = passphrase(5, " ", true);
        assert!(cap.split(' ').all(|w| w.chars().next().unwrap().is_uppercase()));
        assert_ne!(*passphrase(6, "-", false), *passphrase(6, "-", false));
    }

    #[test]
    fn entropy_estimates() {
        assert!((passphrase_bits(6) - 77.5).abs() < 0.1);
        assert!((password_bits(20, Charset::default()) - 20.0 * (25f64 + 24.0 + 8.0 + 23.0).log2()).abs() < 1e-9);
        assert_eq!(passphrase_bits(100), passphrase_bits(WORDS_MAX));
    }
}
