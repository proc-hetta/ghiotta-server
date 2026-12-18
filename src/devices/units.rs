// Conversions between Matter units and the API's, in both directions.

// Level → 1–100 %, scaled between the device's MinLevel and MaxLevel, so the
// lowest level the device accepts is 1 %.
pub(super) fn level_to_percent(level: u8, min: u8, max: u8) -> u8 {
    if max <= min {
        return 100;
    }
    let level = u32::from(level.clamp(min, max) - min);
    let range = u32::from(max - min);
    // 1 + round(level × 99 / range); at most 100, so it fits in a `u8`.
    u8::try_from(1 + (level * 99 + range / 2) / range).unwrap_or(100)
}

// 1–100 % → level, the inverse of `level_to_percent`.
pub(super) fn percent_to_level(percent: u8, min: u8, max: u8) -> u8 {
    if max <= min {
        return max;
    }
    let percent = u32::from(percent.clamp(1, 100) - 1);
    let range = u32::from(max - min);
    // min + round(percent × range / 99); at most `max`, so it fits in a `u8`.
    u8::try_from(u32::from(min) + (percent * range + 49) / 99).unwrap_or(max)
}

// Mireds ↔ kelvin are the same formula: 1 000 000 / value, rounded. `None` for
// zero or a result above `u16::MAX`.
pub(super) fn mireds_to_kelvin(mireds: u16) -> Option<u16> {
    let mireds = u32::from(mireds);
    if mireds == 0 {
        return None;
    }
    u16::try_from((1_000_000 + mireds / 2) / mireds).ok()
}

pub(super) fn kelvin_to_mireds(kelvin: u16) -> Option<u16> {
    mireds_to_kelvin(kelvin)
}

// 0–254 → 0–`to`, rounded (hue → degrees, saturation → %).
pub(super) fn from_254(value: u8, to: u16) -> u16 {
    let value = u32::from(value.min(254));
    u16::try_from((value * u32::from(to) + 127) / 254).unwrap_or(to)
}

// 0–`from` → 0–254, rounded; the inverse of `from_254`.
pub(super) fn to_254(value: u16, from: u16) -> u8 {
    let from = u32::from(from);
    let value = u32::from(value).min(from);
    u8::try_from((value * 254 + from / 2) / from).unwrap_or(254)
}

// Matter stores CIE coordinates × 65536; four decimals are plenty.
pub(super) fn cie_from_matter(value: u16) -> f64 {
    (f64::from(value) / 65536.0 * 10_000.0).round() / 10_000.0
}

// 0–1 → × 65536, capped at 0xFEFF, the largest value Matter allows.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 0..=0xFEFF first"
)]
pub(super) fn cie_to_matter(value: f64) -> u16 {
    (value * 65536.0).round().clamp(0.0, f64::from(0xFEFF_u16)) as u16
}
