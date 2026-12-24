# Unit conversions

[← Algorithms](README.md) · code: `src/devices/units.rs`, `src/matter/clusters/mod.rs`

Matter encodes values as integers: fixed-point hundredths, 0–254 scales, half percents, a log-scaled lux, inverted
cover percentages. The API speaks %, K, °C, degrees and lux. `matter/` keeps the Matter encodings; every conversion is
a small function in `devices/units.rs`. No crate covers these: they decode Matter's encodings rather than physical
units, so a units crate (`uom`) would only wrap the same arithmetic.

```mermaid
flowchart LR
    subgraph matter["Matter (wire)"]
        lvl["level 0–254<br/>(MinLevel…MaxLevel)"]
        mir["mireds"]
        h254["hue / saturation 0–254"]
        cie["CIE × 65536"]
        c100["°C × 100 (int16)"]
        rh["% × 100"]
        lx["10000·log10(lux) + 1"]
        bat["half-percent 0–200"]
        cl["% closed × 100"]
        t10["tenths of a second"]
    end
    subgraph api["API"]
        pct["brightness 1–100 %"]
        k["kelvin"]
        deg["hue 0–360°, saturation 0–100 %"]
        xy["x, y 0–1"]
        c["°C"]
        h["humidity %"]
        lux["lux"]
        b["battery %"]
        open["% open"]
        s["seconds"]
    end
    lvl <--> pct
    mir <--> k
    h254 <--> deg
    cie <--> xy
    c100 <--> c
    rh --> h
    lx --> lux
    bat --> b
    cl <--> open
    s --> t10
```

## Formulas

| Conversion | Formula (integer arithmetic, rounded) | Edge cases |
|---|---|---|
| level → % | `1 + round((clamp(level, min, max) − min) × 99 / (max − min))` | `max <= min` → 100 |
| % → level | `min + round((clamp(pct, 1, 100) − 1) × (max − min) / 99)` | `max <= min` → `max`; min/max default to 1/254 |
| mireds ↔ kelvin | `round(1 000 000 / value)` (same formula both ways) | 0 or result > 65535 → none (kelvin ≤ 15 is rejected) |
| 0–254 → 0–N | `round(min(v, 254) × N / 254)` | hue N = 360, saturation N = 100 |
| enhanced hue → degrees | `round(v × 360 / 65535)` | |
| 0–N → 0–254 | `round(min(v, N) × 254 / N)` | hue 360 is sent as 0 (`hue % 360`) |
| CIE → x/y | `round(v / 65536, 4 decimals)` | |
| x/y → CIE | `clamp(round(v × 65536), 0, 0xFEFF)` | 0xFEFF is Matter's maximum |
| hundredths → unit | `v / 100` | temperature, humidity, setpoints |
| °C → hundredths | `round(c × 100)` | outside `int16` → rejected (422) |
| lux | `10^((v − 1) / 10000)`, 1 decimal | 0 = below range → 0 |
| battery | `ceil(min(v, 200) / 2)` | 1 half-percent → 1 % |
| tenths of a second ↔ seconds | `v / 10`, `round(s × 10)` | outside 0–0xFFFE → rejected (422) |
| % closed ×100 → % open | `100 − round(min(v, 10000) / 100)` | |
| % open → % closed ×100 | `(100 − min(pct, 100)) × 100` | |
| pressure | unchanged: Matter's 0.1 kPa **is** hPa | |

### Brightness scale

The level range is scaled so the lowest level the device accepts is 1 % and the highest is 100 %; 0 % doesn't exist
(off is `off`).

```mermaid
flowchart LR
    p1["1 %"] --> l1["MinLevel (often 1)"]
    p50["50 %"] --> l50["≈ MinLevel + (Max − Min) / 2"]
    p100["100 %"] --> l100["MaxLevel (often 254)"]
```

Round trip on a 1–254 device: 40 % → level 101 → 40 %; level 152 → 60 % → level 152.

`set_brightness` sends at least `MinLevel + 1`, as the minimum itself would switch the device off; only
`set_brightness_only` sends 1 % as `MinLevel`. On the usual 1–254 range that step still reads as 1 %, but on a small
one it doesn't: with 1–100, `set_brightness` 1 % reads back as 2 %.

### Colour temperature limits

More mireds is **warmer** (fewer kelvin), so the limits swap:

| Attribute | Meaning | API |
|---|---|---|
| `ColorTempPhysicalMinMireds` (e.g. 153) | coldest white | `max_kelvin` (6536 K) |
| `ColorTempPhysicalMaxMireds` (e.g. 500) | warmest white | `min_kelvin` (2000 K) |

`set_color_temperature` clamps the mireds into `[min, max]` when the device reports them.

## Durations on the wire

Matter commands take tenths of a second (transitions, `onWithTimedOff`) or whole seconds (`identify`). In
`matter/clusters/` times are `std::time::Duration` with custom serializers:

| Serializer | Encoding | Cap |
|---|---|---|
| `tenths` | `round(ms / 100)` as `u16` | 0xFFFE: 0xFFFF is the null value of nullable 16-bit fields |
| `optional_tenths` | `null` or tenths | as above |
| `seconds` | `round(ms / 1000)` as `u16` | 0xFFFF |

`on_for` therefore accepts 1–6553 s (6553 s = 65530 tenths ≤ 0xFFFE).
