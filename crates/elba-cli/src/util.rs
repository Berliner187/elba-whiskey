pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Width of the mask shown instead of a secret.
pub const MASK_LEN: usize = 8;

/// Unix seconds -> "YYYY-MM-DD HH:MM" (UTC).
pub fn fmt_ts(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", sod / 3600, (sod % 3600) / 60)
}

/// Crude entropy estimate (character pool x length, minus a penalty for repeats).
/// It is a guide, not a guarantee.
pub fn entropy_bits(pw: &str) -> f32 {
    let (mut lo, mut up, mut di, mut sy) = (false, false, false, false);
    for c in pw.chars() {
        if c.is_ascii_lowercase() {
            lo = true
        } else if c.is_ascii_uppercase() {
            up = true
        } else if c.is_ascii_digit() {
            di = true
        } else {
            sy = true
        }
    }
    let pool = (lo as u32 * 26 + up as u32 * 26 + di as u32 * 10 + sy as u32 * 33).max(1) as f32;
    let mut uniq: Vec<char> = pw.chars().collect();
    uniq.sort_unstable();
    uniq.dedup();
    let n = pw.chars().count() as f32;
    let eff = (uniq.len() as f32).min(n) * 0.5 + n * 0.5; // repeats count half
    eff * pool.log2()
}

pub fn strength_label(bits: f32) -> &'static str {
    match bits {
        b if b < 40.0 => "weak",
        b if b < 60.0 => "fair",
        b if b < 80.0 => "good",
        _ => "strong",
    }
}

pub fn human(n: u64) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.1} KiB", n as f64 / 1024.0)
    } else if n < 1024 * 1024 * 1024 {
        format!("{:.1} MiB", n as f64 / 1048576.0)
    } else {
        format!("{:.2} GiB", n as f64 / 1073741824.0)
    }
}

pub fn mmss(secs: f32) -> String {
    let s = secs.max(0.0) as u64;
    format!("{:02}:{:02}", s / 60, s % 60)
}
