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

// 0–65535 → 0–360, rounded.
pub(super) fn enhanced_hue_to_degrees(hue: u16) -> u16 {
    u16::try_from((u32::from(hue) * 360 + 32_767) / 65_535).unwrap_or(360)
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

// Hundredths (of a degree, of a percent) → the unit.
pub(super) fn from_hundredths(value: impl Into<f64>) -> f64 {
    value.into() / 100.0
}

// °C → hundredths, rounded; `None` if it doesn't fit Matter's `int16`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "checked to be within i16 first"
)]
pub(super) fn celsius_to_matter(celsius: f64) -> Option<i16> {
    let hundredths = (celsius * 100.0).round();
    (f64::from(i16::MIN)..=f64::from(i16::MAX))
        .contains(&hundredths)
        .then_some(hundredths as i16)
}

// Matter stores 10000 × log10(lux) + 1; 0 is below the sensor's range. One
// decimal is plenty.
pub(super) fn lux_from_matter(value: u16) -> f64 {
    if value == 0 {
        return 0.0;
    }
    let lux = 10_f64.powf(f64::from(value - 1) / 10_000.0);
    (lux * 10.0).round() / 10.0
}

// Tenths of a second ↔ seconds. `None` for a time Matter can't express: tenths
// stop at 0xFFFE, as 0xFFFF is the null value of nullable fields.
pub(super) fn tenths_to_seconds(tenths: u16) -> f64 {
    f64::from(tenths) / 10.0
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "checked to be within 0..=0xFFFE first"
)]
pub(super) fn seconds_to_tenths(seconds: f64) -> Option<u16> {
    let tenths = (seconds * 10.0).round();
    (0.0..=f64::from(0xFFFE_u16))
        .contains(&tenths)
        .then_some(tenths as u16)
}

// Half-percent steps (0–200) → %, rounded up.
pub(super) fn battery_percent(half_percent: u8) -> u8 {
    half_percent.min(200).div_ceil(2)
}

// Matter's covers count hundredths of a percent closed; the API counts
// percent open.
pub(super) fn open_percent(closed_100ths: u16) -> u8 {
    let closed = (u32::from(closed_100ths.min(10_000)) + 50) / 100;
    u8::try_from(100 - closed).unwrap_or(0)
}

// The inverse of `open_percent`.
pub(super) fn closed_100ths(open_percent: u8) -> u16 {
    (100 - u16::from(open_percent.min(100))) * 100
}
