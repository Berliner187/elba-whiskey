use zeroize::Zeroizing;

const LOWER: &[u8] = b"abcdefghijkmnopqrstuvwxyz"; // no 'l'
const UPPER: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ"; // no 'I','O'
const DIGITS: &[u8] = b"23456789"; // no 0,1
const SYMBOLS: &[u8] = b"!@#$%^&*()-_=+[]{};:,.?";

#[derive(Clone, Copy)]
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
    let mut groups: Vec<&[u8]> = Vec::new();
    if cs.lower { groups.push(LOWER) }
    if cs.upper { groups.push(UPPER) }
    if cs.digits { groups.push(DIGITS) }
    if cs.symbols { groups.push(SYMBOLS) }
    if groups.is_empty() {
        groups.push(LOWER);
    }
    let len = len.clamp(groups.len(), 128);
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
        assert!(max as f64 / min as f64 > 0.0 && (max - min) as f64 / (40000.0 / 8.0) < 0.1, "{c:?}");
        assert_ne!(*generate(20, Charset::default()), *generate(20, Charset::default()));
    }
}
