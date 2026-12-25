//! Complete ES2024 `Date` constructor, UTC/local getters & setters, ISO/UTC/local formatters,
//! `HostEnv`-deterministic clock & time zone offset, and zero-cost ES-262 locale fallbacks.
//!
//! @ref LLP 0005.005#2-deterministic-hostenv-complete-date-unicode-p-and-opt-in-icu4x-intl — complete Date.prototype & HostEnv determinism

use crate::builtins::BuiltinId;
use crate::host::HostEnv;
use crate::object::{alloc_object_with_proto, put_own_prop_unchecked, read_own_slot};
use crate::shape::{PROP_ACCESSOR, PROP_DEFAULT};
use crate::vm::Vm;
use ibex_heap::{BoxedDoubleCell, CellHeader, CellKind, ObjectCell, object_size};
use ibex_value::{HeapPtr32, SmallValue, Value};

const MS_PER_SECOND: i64 = 1_000;
const MS_PER_MINUTE: i64 = 60_000;
const MS_PER_HOUR: i64 = 3_600_000;
const MS_PER_DAY: i64 = 86_400_000;
const MAX_TIME_MS: f64 = 8.64e15;

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

#[inline]
pub(crate) fn time_clip(t: f64) -> f64 {
    if !t.is_finite() || t.abs() > MAX_TIME_MS {
        f64::NAN
    } else {
        let tr = t.trunc();
        if tr == 0.0 { 0.0 } else { tr }
    }
}

/// Howard Hinnant's exact civil-from-days algorithm (epoch 1970-01-01 = day 0).
#[inline]
pub(crate) fn civil_from_days(days: i64) -> (i32, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u8;
    let year = (y + if m <= 2 { 1 } else { 0 }) as i32;
    (year, m, d)
}

/// Howard Hinnant's exact days-from-civil algorithm (`month` is 1..=12, `day` is 1..=31).
#[inline]
pub(crate) fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u64;
    let mp = (if month > 2 { month - 3 } else { month + 9 }) as u64;
    let doy = (153 * mp + 2) / 5 + (day as u64) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + (doe as i64) - 719_468
}

/// ES262 MakeDay(year, month0, date) handling arbitrary overflow/underflow of month & date.
pub(crate) fn make_day(year: f64, month0: f64, date: f64) -> f64 {
    if !year.is_finite() || !month0.is_finite() || !date.is_finite() {
        return f64::NAN;
    }
    let y = year.trunc();
    let m = month0.trunc();
    let dt = date.trunc();
    let ym = y + (m / 12.0).floor();
    if !ym.is_finite() || ym.abs() > 1e8 {
        return f64::NAN;
    }
    let mn = m.rem_euclid(12.0) as i64; // 0..11
    let d0 = days_from_civil(ym as i64, mn + 1, 1);
    (d0 as f64) + (dt - 1.0)
}

/// ES262 MakeTime(hour, min, sec, ms).
pub(crate) fn make_time(hour: f64, min: f64, sec: f64, ms: f64) -> f64 {
    if !hour.is_finite() || !min.is_finite() || !sec.is_finite() || !ms.is_finite() {
        return f64::NAN;
    }
    hour.trunc() * (MS_PER_HOUR as f64)
        + min.trunc() * (MS_PER_MINUTE as f64)
        + sec.trunc() * (MS_PER_SECOND as f64)
        + ms.trunc()
}

/// ES262 MakeDate(day, time).
#[inline]
pub(crate) fn make_date(day: f64, time: f64) -> f64 {
    if !day.is_finite() || !time.is_finite() {
        return f64::NAN;
    }
    day * (MS_PER_DAY as f64) + time
}

#[derive(Copy, Clone, Debug)]
pub(crate) struct DateParts {
    pub year: i32,
    pub month0: u8,  // 0..=11
    pub day: u8,     // 1..=31
    pub weekday: u8, // 0=Sun..=6=Sat
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub ms: u16,
}

pub(crate) fn split_ms(ms_i64: i64) -> DateParts {
    let days = ms_i64.div_euclid(MS_PER_DAY);
    let rem = ms_i64.rem_euclid(MS_PER_DAY);
    let (year, month1, day) = civil_from_days(days);
    let weekday = (days + 4).rem_euclid(7) as u8; // 1970-01-01 was Thursday (4)
    let hour = (rem / MS_PER_HOUR) as u8;
    let minute = ((rem % MS_PER_HOUR) / MS_PER_MINUTE) as u8;
    let second = ((rem % MS_PER_MINUTE) / MS_PER_SECOND) as u8;
    let ms = (rem % MS_PER_SECOND) as u16;
    DateParts {
        year,
        month0: month1 - 1,
        day,
        weekday,
        hour,
        minute,
        second,
        ms,
    }
}

#[inline]
fn offset_ms(env: &HostEnv, _instant: f64) -> i64 {
    #[cfg(feature = "host-time-zone")]
    if let Some(zone) = &env.time_zone {
        return i64::from(zone.current().offset_seconds(_instant as i64)) * MS_PER_SECOND;
    }
    i64::from(env.tz_offset_minutes) * MS_PER_MINUTE
}

// @ref LLP 0019.003#3-built-in-identity-and-discovery — resolve local fields
// after normalization. A setter can cross an offset transition.
#[inline]
fn local_to_utc(env: &HostEnv, wall: f64) -> f64 {
    #[cfg(feature = "host-time-zone")]
    if let Some(zone) = &env.time_zone {
        let offset = zone.current().local_offset_seconds(wall as i64);
        return wall - f64::from(offset) * MS_PER_SECOND as f64;
    }
    wall - (i64::from(env.tz_offset_minutes) * MS_PER_MINUTE) as f64
}

/// Fast path for `Date.prototype.getTime()` and `Date.parse(asciiInlineStr)` called from
/// `Vm::try_call_value_fast` (which stays `#[inline(never)]` to keep `call_value_inner` small).
#[inline]
pub(crate) fn try_fast_date_call(
    vm: &mut Vm,
    builtin_id: u32,
    this_val: Value,
    args: &[Value],
) -> Option<Value> {
    if args.is_empty() && builtin_id == BuiltinId::DateGetTime as u32 {
        if vm.check_deadline() || vm.check_interrupt_abort() {
            return None;
        }
        return read_own_date_ms(vm, this_val).map(Value::from_f64);
    }
    if args.len() == 1 && builtin_id == BuiltinId::DateParse as u32 && args[0].is_string() {
        if vm.check_deadline() || vm.check_interrupt_abort() {
            return None;
        }
        return try_parse_inline_date_string(vm, args[0]).map(Value::from_f64);
    }
    None
}

/// Read a receiver's OWN `[[DateValue]]` internal slot (`\0@date_ms`) without consulting its
/// prototype chain (ES2024 §21.4.4 `thisTimeValue`).
pub fn read_own_date_ms(vm: &Vm, val: Value) -> Option<f64> {
    if !val.is_object() {
        return None;
    }
    let ptr = val.as_ptr()?;
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if hdr.kind() != Some(CellKind::Object) {
        return None;
    }
    if vm.date_obj_shape != 0 && hdr.extra == vm.date_obj_shape {
        let v = read_own_slot(vm, ptr, 0);
        return if v.is_number() {
            Some(v.as_f64().unwrap_or(f64::NAN))
        } else {
            None
        };
    }
    let a_ms = vm.wk.date_ms;
    let desc = vm.shapes.lookup(hdr.extra, a_ms)?;
    if (desc.attrs & PROP_ACCESSOR) != 0 {
        return None;
    }
    let v = read_own_slot(vm, ptr, desc.slot);
    if !v.is_number() {
        return None;
    }
    Some(v.as_f64().unwrap_or(f64::NAN))
}

fn read_date_ms(vm: &mut Vm, this: Value) -> Result<f64, Value> {
    read_own_date_ms(vm, this).ok_or_else(|| vm.make_type_error("this is not a Date object"))
}

fn write_date_ms(vm: &mut Vm, this: Value, ms: f64) -> Result<Value, Value> {
    let clipped = time_clip(ms);
    let r = vm.push_root(this);
    let a_ms = vm.wk.date_ms;
    let ptr = vm.root_at(r).as_ptr().unwrap();
    put_own_prop_unchecked(vm, ptr, a_ms, Value::from_f64(clipped))
        .map_err(|_| vm.make_range_error("Out of memory"))?;
    vm.pop_roots(r);
    Ok(Value::from_f64(clipped))
}

fn format_year_iso(year: i32) -> String {
    if (0..=9999).contains(&year) {
        format!("{year:04}")
    } else if year < 0 {
        format!("-{:06}", -(year as i64))
    } else {
        format!("+{year:06}")
    }
}

pub(crate) fn format_iso_string(ms_f64: f64) -> Option<String> {
    if !ms_f64.is_finite() {
        return None;
    }
    let p = split_ms(ms_f64 as i64);
    Some(format!(
        "{}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        format_year_iso(p.year),
        p.month0 + 1,
        p.day,
        p.hour,
        p.minute,
        p.second,
        p.ms
    ))
}

fn format_utc_string(ms_f64: f64) -> String {
    if !ms_f64.is_finite() {
        return "Invalid Date".to_string();
    }
    let p = split_ms(ms_f64 as i64);
    let y = if p.year < 0 {
        format!("-{:04}", -(p.year as i64))
    } else {
        format!("{:04}", p.year)
    };
    format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} GMT",
        WEEKDAYS[p.weekday as usize],
        p.day,
        MONTHS[p.month0 as usize],
        y,
        p.hour,
        p.minute,
        p.second
    )
}

fn format_date_string(ms_f64: f64, offset: i64) -> String {
    if !ms_f64.is_finite() {
        return "Invalid Date".to_string();
    }
    let local = (ms_f64 as i64) + offset;
    let p = split_ms(local);
    let y = if p.year < 0 {
        format!("-{:04}", -(p.year as i64))
    } else {
        format!("{:04}", p.year)
    };
    format!(
        "{} {} {:02} {}",
        WEEKDAYS[p.weekday as usize], MONTHS[p.month0 as usize], p.day, y
    )
}

fn format_local_time(ms_f64: f64, env: &HostEnv, with_date: bool) -> String {
    if !ms_f64.is_finite() {
        return "Invalid Date".to_string();
    }
    // Read one zone for the date, numeric offset and label, even when
    // another thread updates a shared environment concurrently.
    let fixed = (
        i64::from(env.tz_offset_minutes) * MS_PER_MINUTE,
        None::<String>,
    );
    #[cfg(feature = "host-time-zone")]
    let (offset, name) = match &env.time_zone {
        Some(shared) => {
            let zone = shared.current();
            (
                i64::from(zone.offset_seconds(ms_f64 as i64)) * MS_PER_SECOND,
                Some(zone.display_name(ms_f64 as i64)),
            )
        }
        None => fixed,
    };
    #[cfg(not(feature = "host-time-zone"))]
    let (offset, name) = fixed;
    let local = (ms_f64 as i64) + offset;
    let p = split_ms(local);
    let tz_min = offset / MS_PER_MINUTE;
    let sign = if tz_min >= 0 { '+' } else { '-' };
    let abs_min = tz_min.unsigned_abs();
    let tz_h = abs_min / 60;
    let tz_m = abs_min % 60;
    let tz_label = if let Some(name) = name {
        name
    } else if tz_min == 0 {
        "Coordinated Universal Time".to_string()
    } else {
        format!("GMT{sign}{tz_h:02}:{tz_m:02}")
    };
    let time = format!(
        "{:02}:{:02}:{:02} GMT{sign}{tz_h:02}{tz_m:02} ({tz_label})",
        p.hour, p.minute, p.second
    );
    if with_date {
        format!("{} {time}", format_date_string(ms_f64, offset))
    } else {
        time
    }
}

/// Fast zero-allocation `Date.parse` for ASCII `StringInlineCell` arguments.
#[inline]
pub(crate) fn try_parse_inline_date_string(vm: &Vm, val: Value) -> Option<f64> {
    let ptr = val.as_ptr().filter(|_| val.is_string())?;
    let raw = vm.heap.ptr_to_raw(ptr);
    let hdr = unsafe { *(raw as *const CellHeader) };
    if hdr.kind() != Some(CellKind::StringInline)
        || (hdr.flags() & ibex_heap::FLAG_TWO_BYTE) != 0
    {
        return None;
    }
    let sc = unsafe { &*(raw as *const ibex_heap::StringInlineCell) };
    let bytes = unsafe {
        core::slice::from_raw_parts(
            raw.add(core::mem::size_of::<ibex_heap::StringInlineCell>()),
            sc.byte_len as usize,
        )
    };
    if !crate::string::is_all_ascii(bytes) {
        return None;
    }
    // SAFETY: `is_all_ascii` verified every byte is `< 0x80`, hence valid UTF-8.
    let s = unsafe { core::str::from_utf8_unchecked(bytes) };
    Some(parse_date_string(s, &vm.host_env))
}

/// Parse ISO 8601 date-time strings (`YYYY`, `YYYY-MM`, `YYYY-MM-DD`, `YYYY-MM-DDTHH:mm:ss.sssZ`,
/// `±HH:mm`, extended `±YYYYYY`) and RFC 2822 / `toUTCString` strings into UTC epoch ms.
pub(crate) fn parse_date_string(raw: &str, env: &HostEnv) -> f64 {
    let s = raw.trim();
    if s.is_empty() {
        return f64::NAN;
    }
    if let Some(ms) = parse_iso8601(s, env) {
        return time_clip(ms);
    }
    if let Some(ms) = parse_rfc2822_or_to_string(s, env) {
        return time_clip(ms);
    }
    f64::NAN
}

#[inline]
fn is_valid_civil_date(year: i64, month: i64, day: i64) -> bool {
    if !(-1_000_000..=1_000_000).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
    {
        return false;
    }
    let d = days_from_civil(year, month, day);
    let (ry, rm, rd) = civil_from_days(d);
    (ry as i64) == year && (rm as i64) == month && (rd as i64) == day
}

fn parse_digits(bytes: &[u8], pos: &mut usize, count: usize) -> Option<i64> {
    if *pos + count > bytes.len() {
        return None;
    }
    let mut v = 0i64;
    for &b in &bytes[*pos..*pos + count] {
        if !b.is_ascii_digit() {
            return None;
        }
        v = v * 10 + (b - b'0') as i64;
    }
    *pos += count;
    Some(v)
}

fn parse_iso8601(s: &str, env: &HostEnv) -> Option<f64> {
    let b = s.as_bytes();
    let mut pos = 0usize;
    let year: i64 = if matches!(b.first(), Some(b'+' | b'-')) {
        let neg = b[0] == b'-';
        pos += 1;
        let y = parse_digits(b, &mut pos, 6)?;
        if neg && y == 0 {
            return None; // ES262 forbids -000000
        }
        if neg { -y } else { y }
    } else {
        parse_digits(b, &mut pos, 4)?
    };

    let mut month = 1i64;
    let mut day = 1i64;
    if pos < b.len() && b[pos] == b'-' {
        pos += 1;
        month = parse_digits(b, &mut pos, 2)?;
        if !(1..=12).contains(&month) {
            return None;
        }
        if pos < b.len() && b[pos] == b'-' {
            pos += 1;
            day = parse_digits(b, &mut pos, 2)?;
            if !(1..=31).contains(&day) {
                return None;
            }
        }
    }

    if !is_valid_civil_date(year, month, day) {
        return None;
    }

    if pos == b.len() {
        // Date-only ISO form is ALWAYS UTC per ES262!
        let d = days_from_civil(year, month, day);
        return Some((d as f64) * (MS_PER_DAY as f64));
    }

    if !matches!(b[pos], b'T' | b't' | b' ') {
        return None;
    }
    pos += 1;
    let hour = parse_digits(b, &mut pos, 2)?;
    if pos >= b.len() || b[pos] != b':' {
        return None;
    }
    pos += 1;
    let minute = parse_digits(b, &mut pos, 2)?;
    let mut second = 0i64;
    let mut ms = 0i64;
    if pos < b.len() && b[pos] == b':' {
        pos += 1;
        second = parse_digits(b, &mut pos, 2)?;
        if pos < b.len() && b[pos] == b'.' {
            pos += 1;
            let start = pos;
            while pos < b.len() && b[pos].is_ascii_digit() {
                pos += 1;
            }
            if pos == start {
                return None;
            }
            let frac = &b[start..pos];
            let mut m = 0i64;
            for i in 0..3 {
                let d = if i < frac.len() {
                    (frac[i] - b'0') as i64
                } else {
                    0
                };
                m = m * 10 + d;
            }
            ms = m;
        }
    }
    if !(0..=24).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=59).contains(&second)
        || (hour == 24 && (minute != 0 || second != 0 || ms != 0))
    {
        return None;
    }

    let wall = make_date(
        days_from_civil(year, month, day) as f64,
        make_time(hour as f64, minute as f64, second as f64, ms as f64),
    );
    let offset_ms: i64 = if pos == b.len() {
        return Some(local_to_utc(env, wall));
    } else if matches!(b[pos], b'Z' | b'z') {
        pos += 1;
        if pos != b.len() {
            return None;
        }
        0
    } else if matches!(b[pos], b'+' | b'-') {
        let sign = if b[pos] == b'+' { 1i64 } else { -1i64 };
        pos += 1;
        let oh = parse_digits(b, &mut pos, 2)?;
        if pos < b.len() && b[pos] == b':' {
            pos += 1;
        }
        let om = parse_digits(b, &mut pos, 2)?;
        if pos != b.len() || oh > 23 || om > 59 {
            return None;
        }
        sign * (oh * 60 + om) * MS_PER_MINUTE
    } else {
        return None;
    };

    Some(wall - offset_ms as f64)
}

fn month_name_to_num(s: &str) -> Option<i64> {
    let prefix = s.as_bytes().get(..3)?;
    for (idx, &m) in MONTHS.iter().enumerate() {
        if prefix.eq_ignore_ascii_case(m.as_bytes()) {
            return Some((idx + 1) as i64);
        }
    }
    None
}

fn parse_rfc2822_or_to_string(s: &str, env: &HostEnv) -> Option<f64> {
    // Supports "Thu, 01 Jan 1970 00:00:00 GMT", "Thu Jan 01 1970 00:00:00 GMT+0000 (...)",
    // and 3-token forms like "Jan 1 2000" / "Dec 25, 1995".
    let cleaned = s.split('(').next()?.trim();
    let tokens: Vec<&str> = cleaned
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.len() < 3 {
        return None;
    }
    let mut i = 0;
    if let Some(prefix) = tokens[0].as_bytes().get(..3)
        && WEEKDAYS
            .iter()
            .any(|w| prefix.eq_ignore_ascii_case(w.as_bytes()))
    {
        i = 1;
    }
    if i + 3 > tokens.len() {
        return None;
    }
    let (day, month, year) = if let Some(m) = month_name_to_num(tokens[i]) {
        // "Jan 01 1970"
        let d: i64 = tokens[i + 1].parse().ok()?;
        let y: i64 = tokens[i + 2].parse().ok()?;
        (d, m, y)
    } else {
        // "01 Jan 1970"
        let m = month_name_to_num(tokens[i + 1])?;
        let d: i64 = tokens[i].parse().ok()?;
        let y: i64 = tokens[i + 2].parse().ok()?;
        (d, m, y)
    };
    if !is_valid_civil_date(year, month, day) {
        return None;
    }
    i += 3;
    let (mut hour, mut min, mut sec) = (0i64, 0i64, 0i64);
    if i < tokens.len() && tokens[i].contains(':') {
        let mut parts = tokens[i].split(':');
        hour = parts.next()?.parse().ok()?;
        min = parts.next()?.parse().ok()?;
        if let Some(sp) = parts.next() {
            sec = sp.parse().ok()?;
        }
        if parts.next().is_some()
            || !(0..=24).contains(&hour)
            || !(0..=59).contains(&min)
            || !(0..=59).contains(&sec)
            || (hour == 24 && (min != 0 || sec != 0))
        {
            return None;
        }
        i += 1;
    }
    let wall = make_date(
        days_from_civil(year, month, day) as f64,
        make_time(hour as f64, min as f64, sec as f64, 0.0),
    );
    let Some(&tz) = tokens.get(i) else {
        return Some(local_to_utc(env, wall));
    };
    let offset_ms;
    if tz.eq_ignore_ascii_case("GMT") || tz.eq_ignore_ascii_case("UTC") || tz == "Z" {
        offset_ms = 0;
    } else if let Some(rest) = tz
        .strip_prefix("GMT")
        .or_else(|| tz.strip_prefix("UTC"))
        .or(Some(tz))
        && (rest.starts_with('+') || rest.starts_with('-'))
    {
        let sign = if rest.starts_with('+') { 1i64 } else { -1i64 };
        let digits: String = rest[1..].chars().filter(|c| c.is_ascii_digit()).collect();
        if digits.len() == 4 {
            let oh: i64 = digits[0..2].parse().ok()?;
            let om: i64 = digits[2..4].parse().ok()?;
            if oh > 23 || om > 59 {
                return None;
            }
            offset_ms = sign * (oh * 60 + om) * MS_PER_MINUTE;
        } else {
            return None;
        }
    } else {
        return None;
    }
    Some(wall - offset_ms as f64)
}

fn adjust_2digit_year(y: f64) -> f64 {
    if y.is_finite() {
        let yi = y.trunc();
        if (0.0..=99.0).contains(&yi) {
            return 1900.0 + yi;
        }
    }
    y
}

fn eval_date_args(vm: &mut Vm, args: &[Value], utc: bool) -> Result<f64, Value> {
    let mut scope = vm.root_scope();
    let h_args = scope.root_slice(args);
    let len = scope.slice_len(h_args);
    let mut nums = [0.0f64; 7];
    nums[2] = 1.0; // default date = 1
    for (i, slot) in nums.iter_mut().enumerate().take(len.min(7)) {
        let a = scope.slice_get(h_args, i);
        *slot = crate::coerce::to_number(scope.vm(), a)?;
    }
    let y = adjust_2digit_year(nums[0]);
    let raw = make_date(
        make_day(y, nums[1], nums[2]),
        make_time(nums[3], nums[4], nums[5], nums[6]),
    );
    let adjusted = if utc {
        raw
    } else {
        local_to_utc(&scope.vm_ref().host_env, raw)
    };
    Ok(time_clip(adjusted))
}

/// Construct a genuine Date using the realm's intrinsic prototype.
pub fn construct_date_obj(vm: &mut Vm, args: &[Value]) -> Result<Value, Value> {
    let ms = if args.is_empty() {
        vm.host_env.clock.now_ms() as f64
    } else if args.len() == 1 {
        let a0 = args[0];
        if a0.is_number() {
            time_clip(a0.as_f64_unchecked())
        } else {
            let mut scope = vm.root_scope();
            let h_a0 = scope.root(a0);
            if a0.is_object() {
                if let Some(existing_ms) = read_own_date_ms(scope.vm_ref(), a0) {
                    time_clip(existing_ms)
                } else {
                    let v = scope.get(h_a0);
                    let prim = crate::coerce::to_primitive(
                        scope.vm(),
                        v,
                        crate::coerce::PrimHint::Default,
                    )?;
                    if prim.is_string() {
                        let s = crate::coerce::to_string_val(scope.vm(), prim)?;
                        parse_date_string(&s, &scope.vm_ref().host_env)
                    } else {
                        time_clip(crate::coerce::to_number(scope.vm(), prim)?)
                    }
                }
            } else if a0.is_string() {
                let s = crate::coerce::to_string_val(scope.vm(), a0)?;
                parse_date_string(&s, &scope.vm_ref().host_env)
            } else {
                time_clip(crate::coerce::to_number(scope.vm(), a0)?)
            }
        }
    } else {
        eval_date_args(vm, args, false)?
    };
    let a_ms = vm.wk.date_ms;
    if vm.roots.intrinsics.date_proto.is_null() {
        crate::subsystems_init::ensure_date_intrinsics_detached(vm)
            .map_err(|_| vm.make_range_error("Out of memory"))?;
    }
    let dp = vm.roots.intrinsics.date_proto;
    crate::object::mark_as_prototype_chain(vm, dp);
    let date_shape = if vm.date_obj_shape != 0 {
        vm.date_obj_shape
    } else {
        let root = crate::object::root_shape_for_proto(vm, dp);
        if let Some((sh, slot)) = vm.shapes.transition_add(root, a_ms, PROP_DEFAULT)
            && slot == 0
        {
            vm.date_obj_shape = sh;
            sh
        } else {
            0
        }
    };
    if date_shape != 0 && vm.can_nursery_bump() {
        let ms_val = Value::from_f64(ms);
        let obj_sz = object_size(2) as u32;
        match SmallValue::try_pack_inline(ms_val) {
            Ok(sv) => {
                let off = vm.state.nursery_ptr;
                if let Some(next) = off.checked_add(obj_sz)
                    && next <= vm.state.nursery_end
                {
                    vm.state.nursery_ptr = next;
                    vm.heap.nursery_ptr = next;
                    unsafe {
                        let obj_raw = vm.state.cage_base.add(off as usize);
                        let cell = obj_raw as *mut ObjectCell;
                        (*cell).header = CellHeader::new(CellKind::Object, 0, 2, date_shape);
                        (*cell).overflow = HeapPtr32::NULL;
                        (*cell).proto = dp;
                        let slots = obj_raw.add(core::mem::size_of::<ObjectCell>())
                            as *mut SmallValue;
                        *slots = sv;
                        *slots.add(1) = SmallValue::EMPTY;
                    }
                    return Ok(Value::from_object(HeapPtr32::new(off)));
                }
            }
            Err(n) => {
                let bd_sz = core::mem::size_of::<BoxedDoubleCell>() as u32;
                let off = vm.state.nursery_ptr;
                if let Some(obj_off) = off.checked_add(bd_sz)
                    && let Some(next) = obj_off.checked_add(obj_sz)
                    && next <= vm.state.nursery_end
                {
                    vm.state.nursery_ptr = next;
                    vm.heap.nursery_ptr = next;
                    let bd_ptr = HeapPtr32::new(off);
                    let sv = SmallValue::from_boxed_double(bd_ptr);
                    unsafe {
                        let base = vm.state.cage_base;
                        let bd = base.add(off as usize) as *mut BoxedDoubleCell;
                        (*bd).header = CellHeader::new(CellKind::BoxedDouble, 0, 0, 0);
                        (*bd).value = if n.is_nan() {
                            f64::from_bits(ibex_value::CANONICAL_NAN_BITS)
                        } else {
                            n
                        };
                        let obj_raw = base.add(obj_off as usize);
                        let cell = obj_raw as *mut ObjectCell;
                        (*cell).header = CellHeader::new(CellKind::Object, 0, 2, date_shape);
                        (*cell).overflow = HeapPtr32::NULL;
                        (*cell).proto = dp;
                        let slots = obj_raw.add(core::mem::size_of::<ObjectCell>())
                            as *mut SmallValue;
                        *slots = sv;
                        *slots.add(1) = SmallValue::EMPTY;
                    }
                    return Ok(Value::from_object(HeapPtr32::new(obj_off)));
                }
            }
        }
    }
    let obj =
        alloc_object_with_proto(vm, dp, 2).map_err(|_| vm.make_range_error("Out of memory"))?;
    let r = vm.push_root(Value::from_object(obj));
    put_own_prop_unchecked(
        vm,
        vm.root_at(r).as_ptr().unwrap(),
        a_ms,
        Value::from_f64(ms),
    )
    .map_err(|_| vm.make_range_error("Out of memory"))?;
    let out = vm.root_at(r);
    vm.pop_roots(r);
    Ok(out)
}

fn alloc_string_val(vm: &mut Vm, s: &str) -> Result<Value, Value> {
    let p = vm
        .alloc_str(s)
        .map_err(|_| vm.make_range_error("Out of memory"))?;
    Ok(Value::from_string(p))
}

/// Dispatch all `Date.*`, `Date.prototype.*`, and ES-262 locale fallback builtins.
pub(crate) fn dispatch_date_and_locale(
    vm: &mut Vm,
    id: BuiltinId,
    this: Value,
    args: &[Value],
) -> Result<Value, Value> {
    match id {
        BuiltinId::DateCtor => {
            // Calling Date(...) without `new` returns current time string per ES2024 §21.4.2.1.
            let now = vm.host_env.clock.now_ms() as f64;
            let s = format_local_time(now, &vm.host_env, true);
            alloc_string_val(vm, &s)
        }
        BuiltinId::DateUtc => {
            if args.is_empty() {
                return Ok(Value::NAN);
            }
            Ok(Value::from_f64(eval_date_args(vm, args, true)?))
        }
        BuiltinId::DateParse => {
            let arg = args.first().copied().unwrap_or(Value::UNDEFINED);
            if arg.is_string()
                && let Some(ms) = try_parse_inline_date_string(vm, arg)
            {
                return Ok(Value::from_f64(ms));
            }
            let s = crate::coerce::to_string_val(vm, arg)?;
            Ok(Value::from_f64(parse_date_string(&s, &vm.host_env)))
        }
        BuiltinId::DateGetTime => Ok(Value::from_f64(read_date_ms(vm, this)?)),
        BuiltinId::DateGetUtcFullYear
        | BuiltinId::DateGetUtcMonth
        | BuiltinId::DateGetUtcDate
        | BuiltinId::DateGetUtcDay
        | BuiltinId::DateGetUtcHours
        | BuiltinId::DateGetUtcMinutes
        | BuiltinId::DateGetUtcSeconds
        | BuiltinId::DateGetUtcMilliseconds => {
            let ms = read_date_ms(vm, this)?;
            if !ms.is_finite() {
                return Ok(Value::NAN);
            }
            let p = split_ms(ms as i64);
            let n = match id {
                BuiltinId::DateGetUtcFullYear => p.year as f64,
                BuiltinId::DateGetUtcMonth => p.month0 as f64,
                BuiltinId::DateGetUtcDate => p.day as f64,
                BuiltinId::DateGetUtcDay => p.weekday as f64,
                BuiltinId::DateGetUtcHours => p.hour as f64,
                BuiltinId::DateGetUtcMinutes => p.minute as f64,
                BuiltinId::DateGetUtcSeconds => p.second as f64,
                BuiltinId::DateGetUtcMilliseconds => p.ms as f64,
                _ => unreachable!(),
            };
            Ok(Value::from_f64(n))
        }
        BuiltinId::DateGetFullYear
        | BuiltinId::DateGetMonth
        | BuiltinId::DateGetDate
        | BuiltinId::DateGetDay
        | BuiltinId::DateGetHours
        | BuiltinId::DateGetMinutes
        | BuiltinId::DateGetSeconds
        | BuiltinId::DateGetMilliseconds => {
            let ms = read_date_ms(vm, this)?;
            if !ms.is_finite() {
                return Ok(Value::NAN);
            }
            let local = (ms as i64) + offset_ms(&vm.host_env, ms);
            let p = split_ms(local);
            let n = match id {
                BuiltinId::DateGetFullYear => p.year as f64,
                BuiltinId::DateGetMonth => p.month0 as f64,
                BuiltinId::DateGetDate => p.day as f64,
                BuiltinId::DateGetDay => p.weekday as f64,
                BuiltinId::DateGetHours => p.hour as f64,
                BuiltinId::DateGetMinutes => p.minute as f64,
                BuiltinId::DateGetSeconds => p.second as f64,
                BuiltinId::DateGetMilliseconds => p.ms as f64,
                _ => unreachable!(),
            };
            Ok(Value::from_f64(n))
        }
        BuiltinId::DateGetTimezoneOffset => {
            let ms = read_date_ms(vm, this)?;
            if !ms.is_finite() {
                return Ok(Value::NAN);
            }
            let off = -((offset_ms(&vm.host_env, ms) / MS_PER_MINUTE) as f64);
            Ok(Value::from_f64(if off == 0.0 { 0.0 } else { off }))
        }
        BuiltinId::DateSetTime => {
            let _ = read_date_ms(vm, this)?;
            let mut scope = vm.root_scope();
            let h_this = scope.root(this);
            let a0 = args.first().copied().unwrap_or(Value::UNDEFINED);
            let v = crate::coerce::to_number(scope.vm(), a0)?;
            let tv = scope.get(h_this);
            write_date_ms(scope.vm(), tv, v)
        }
        BuiltinId::DateSetUtcMilliseconds
        | BuiltinId::DateSetUtcSeconds
        | BuiltinId::DateSetUtcMinutes
        | BuiltinId::DateSetUtcHours
        | BuiltinId::DateSetUtcDate
        | BuiltinId::DateSetUtcMonth
        | BuiltinId::DateSetUtcFullYear
        | BuiltinId::DateSetMilliseconds
        | BuiltinId::DateSetSeconds
        | BuiltinId::DateSetMinutes
        | BuiltinId::DateSetHours
        | BuiltinId::DateSetDate
        | BuiltinId::DateSetMonth
        | BuiltinId::DateSetFullYear => {
            let is_utc = matches!(
                id,
                BuiltinId::DateSetUtcMilliseconds
                    | BuiltinId::DateSetUtcSeconds
                    | BuiltinId::DateSetUtcMinutes
                    | BuiltinId::DateSetUtcHours
                    | BuiltinId::DateSetUtcDate
                    | BuiltinId::DateSetUtcMonth
                    | BuiltinId::DateSetUtcFullYear
            );
            let is_set_year = matches!(
                id,
                BuiltinId::DateSetUtcFullYear | BuiltinId::DateSetFullYear
            );
            let cur = read_date_ms(vm, this)?;
            if args.is_empty() {
                return write_date_ms(vm, this, f64::NAN);
            }
            // Per ES2024 21.4.4.20–33, coerce arguments via ToNumber BEFORE testing whether `this` is NaN.
            let max_args = match id {
                BuiltinId::DateSetUtcMilliseconds
                | BuiltinId::DateSetMilliseconds
                | BuiltinId::DateSetUtcDate
                | BuiltinId::DateSetDate => 1,
                BuiltinId::DateSetUtcSeconds
                | BuiltinId::DateSetSeconds
                | BuiltinId::DateSetUtcMonth
                | BuiltinId::DateSetMonth => 2,
                BuiltinId::DateSetUtcMinutes
                | BuiltinId::DateSetMinutes
                | BuiltinId::DateSetUtcFullYear
                | BuiltinId::DateSetFullYear => 3,
                BuiltinId::DateSetUtcHours | BuiltinId::DateSetHours => 4,
                _ => 1,
            };
            let take_n = args.len().min(max_args);
            let saved = vm.push_root(this);
            let arg_base = vm.roots.handles.len();
            for &a in &args[..take_n] {
                vm.push_root(a);
            }
            let mut coerced = [f64::NAN; 4];
            for (i, slot) in coerced.iter_mut().enumerate().take(take_n) {
                let n = crate::coerce::to_number(vm, vm.root_at(arg_base + i))
                    .inspect_err(|_| vm.pop_roots(saved))?;
                *slot = n;
            }
            let this_live = vm.root_at(saved);
            vm.pop_roots(saved);
            let base = if cur.is_finite() {
                if is_utc {
                    cur
                } else {
                    cur + offset_ms(&vm.host_env, cur) as f64
                }
            } else if is_set_year {
                0.0
            } else {
                return Ok(Value::NAN);
            };
            let p = split_ms(base as i64);
            let (mut yr, mut mo, mut dt) = (p.year as f64, p.month0 as f64, p.day as f64);
            let (mut hr, mut mi, mut se, mut ms) =
                (p.hour as f64, p.minute as f64, p.second as f64, p.ms as f64);

            match id {
                BuiltinId::DateSetUtcMilliseconds | BuiltinId::DateSetMilliseconds => {
                    ms = coerced[0];
                }
                BuiltinId::DateSetUtcSeconds | BuiltinId::DateSetSeconds => {
                    se = coerced[0];
                    if take_n >= 2 {
                        ms = coerced[1];
                    }
                }
                BuiltinId::DateSetUtcMinutes | BuiltinId::DateSetMinutes => {
                    mi = coerced[0];
                    if take_n >= 2 {
                        se = coerced[1];
                    }
                    if take_n >= 3 {
                        ms = coerced[2];
                    }
                }
                BuiltinId::DateSetUtcHours | BuiltinId::DateSetHours => {
                    hr = coerced[0];
                    if take_n >= 2 {
                        mi = coerced[1];
                    }
                    if take_n >= 3 {
                        se = coerced[2];
                    }
                    if take_n >= 4 {
                        ms = coerced[3];
                    }
                }
                BuiltinId::DateSetUtcDate | BuiltinId::DateSetDate => {
                    dt = coerced[0];
                }
                BuiltinId::DateSetUtcMonth | BuiltinId::DateSetMonth => {
                    mo = coerced[0];
                    if take_n >= 2 {
                        dt = coerced[1];
                    }
                }
                BuiltinId::DateSetUtcFullYear | BuiltinId::DateSetFullYear => {
                    yr = coerced[0];
                    if take_n >= 2 {
                        mo = coerced[1];
                    }
                    if take_n >= 3 {
                        dt = coerced[2];
                    }
                }
                _ => unreachable!(),
            }
            let updated = make_date(make_day(yr, mo, dt), make_time(hr, mi, se, ms));
            let utc_ms = if is_utc {
                updated
            } else {
                local_to_utc(&vm.host_env, updated)
            };
            write_date_ms(vm, this_live, utc_ms)
        }
        BuiltinId::DateToISOString => {
            let ms = read_date_ms(vm, this)?;
            let Some(iso) = format_iso_string(ms) else {
                return Err(vm.make_range_error("Invalid time value"));
            };
            alloc_string_val(vm, &iso)
        }
        BuiltinId::DateToUtcString => {
            let ms = read_date_ms(vm, this)?;
            alloc_string_val(vm, &format_utc_string(ms))
        }
        BuiltinId::DateToDateString => {
            let ms = read_date_ms(vm, this)?;
            alloc_string_val(vm, &format_date_string(ms, offset_ms(&vm.host_env, ms)))
        }
        BuiltinId::DateToTimeString => {
            let ms = read_date_ms(vm, this)?;
            alloc_string_val(vm, &format_local_time(ms, &vm.host_env, false))
        }
        BuiltinId::DateToString => {
            let ms = read_date_ms(vm, this)?;
            alloc_string_val(vm, &format_local_time(ms, &vm.host_env, true))
        }
        BuiltinId::DateToJson => crate::es2024_wave2::builtin_date_to_json(vm, this),
        BuiltinId::DateToLocaleString
        | BuiltinId::DateToLocaleDateString
        | BuiltinId::DateToLocaleTimeString => {
            let ms = read_date_ms(vm, this)?;
            if !ms.is_finite() {
                return alloc_string_val(vm, "Invalid Date");
            }
            #[cfg(feature = "intl")]
            {
                let mode = match id {
                    BuiltinId::DateToLocaleDateString => {
                        crate::intl_bridge::LocaleDateMode::DateOnly
                    }
                    BuiltinId::DateToLocaleTimeString => {
                        crate::intl_bridge::LocaleDateMode::TimeOnly
                    }
                    _ => crate::intl_bridge::LocaleDateMode::DateTime,
                };
                crate::intl_bridge::format_date_locale(vm, ms, args, mode)
            }
            #[cfg(not(feature = "intl"))]
            {
                let s = match id {
                    BuiltinId::DateToLocaleDateString => {
                        format_date_string(ms, offset_ms(&vm.host_env, ms))
                    }
                    BuiltinId::DateToLocaleTimeString => format_local_time(ms, &vm.host_env, false),
                    _ => format_local_time(ms, &vm.host_env, true),
                };
                alloc_string_val(vm, &s)
            }
        }
        BuiltinId::StringLocaleCompare => {
            if this.is_null() || this.is_undefined() {
                return Err(vm.make_type_error(
                    "String.prototype.localeCompare called on null or undefined",
                ));
            }
            let a = vm.format_value(this);
            let b = vm.format_value(args.first().copied().unwrap_or(Value::UNDEFINED));
            let cmp = match a.encode_utf16().cmp(b.encode_utf16()) {
                core::cmp::Ordering::Less => -1.0,
                core::cmp::Ordering::Equal => 0.0,
                core::cmp::Ordering::Greater => 1.0,
            };
            Ok(Value::from_f64(cmp))
        }
        BuiltinId::NumberToLocaleString => {
            let n = if this.is_number() {
                this.as_f64().unwrap()
            } else {
                return Err(vm.make_type_error("Number.prototype.toLocaleString requires a Number"));
            };
            #[cfg(feature = "intl")]
            {
                crate::intl_bridge::format_number_locale(vm, n, args)
            }
            #[cfg(not(feature = "intl"))]
            {
                let _ = args;
                let s = vm.format_value(Value::from_f64(n));
                alloc_string_val(vm, &s)
            }
        }
        BuiltinId::ArrayToLocaleString => {
            crate::array_generic::builtin_array_to_locale_string(vm, this)
        }
        _ => Err(vm.make_type_error("unsupported date/locale builtin")),
    }
}

#[cfg(test)]
mod fast_date_and_instanceof_tests {
    use super::*;
    use crate::VmConfig;
    use ibex_compile::{CompileOptions, compile_source};

    fn new_unlocked_vm(gc_stress: bool) -> Vm {
        let mut vm = Vm::new(VmConfig {
            lockdown: false,
            ..VmConfig::default()
        })
        .expect("vm");
        vm.heap.gc_stress = gc_stress;
        vm.state.gc_stress = u32::from(gc_stress);
        vm
    }

    fn run_unlocked(src: &str, gc_stress: bool) -> (Vm, Value) {
        let ibc = compile_source(src, &CompileOptions::default()).expect("compile");
        let mut vm = new_unlocked_vm(gc_stress);
        vm.run_module(ibc).expect("run");
        let a = vm.roots.atoms.intern("__out");
        let g = Value::from_object(vm.roots.intrinsics.global_obj);
        let res = crate::object::get_prop_by_atom(&mut vm, g, a);
        (vm, res)
    }

    #[test]
    fn date_shape_does_not_collide_with_object_proto_or_skip_proto_mark() {
        for gc_stress in [false, true] {
            let (_vm, v) = run_unlocked(
                r#"
                const get = (o) => o.getTime;
                const fake = Object.setPrototypeOf(new Date(0), Object.prototype);
                const r0 = get(fake);
                const r1 = get(fake);
                const r2 = get(new Date(1));

                const readFmt = (d) => d.fmt;
                const d = new Date(0);
                const f0 = readFmt(d);
                const f1 = readFmt(d);
                Date.prototype.fmt = 42;
                const f2 = readFmt(d);

                globalThis.__out = (r0 === undefined && r1 === undefined && typeof r2 === "function"
                    && f0 === undefined && f1 === undefined && f2 === 42) ? 1 : 0;
                "#,
                gc_stress,
            );
            assert_eq!(v.as_f64(), Some(1.0), "gc_stress={gc_stress}");
        }
    }

    #[test]
    fn fast_date_survives_minor_gc_and_handles_subclasses_and_errors() {
        for gc_stress in [false, true] {
            let mut vm = new_unlocked_vm(gc_stress);
            let date_ctor = Value::from_object(vm.roots.intrinsics.date_obj);
            let get_time = {
                let dp = Value::from_object(vm.roots.intrinsics.date_proto);
                let a = vm.roots.atoms.intern("getTime");
                crate::object::get_prop_by_atom(&mut vm, dp, a)
            };

            let r_gt = vm.push_root(get_time);
            let d_smi =
                crate::es2024_wave2::construct_value(&mut vm, date_ctor, &[Value::from_f64(12345.0)])
                    .expect("smi date");
            let r_smi = vm.push_root(d_smi);
            let date_ctor = Value::from_object(vm.roots.intrinsics.date_obj);
            let d_box = crate::es2024_wave2::construct_value(
                &mut vm,
                date_ctor,
                &[Value::from_f64(1_700_000_000_000.0)],
            )
            .expect("boxed date");
            let r_box = vm.push_root(d_box);
            let date_ctor = Value::from_object(vm.roots.intrinsics.date_obj);
            let d_nan =
                crate::es2024_wave2::construct_value(&mut vm, date_ctor, &[Value::NAN])
                    .expect("nan date");
            let r_nan = vm.push_root(d_nan);

            // Force minor GC to evacuate young Date + BoxedDouble cells.
            vm.collect_minor().expect("minor gc");

            let gt = vm.root_at(r_gt);
            let smi = vm.root_at(r_smi);
            assert_eq!(
                vm.call_value(gt, smi, &[]).expect("getTime smi").as_f64(),
                Some(12345.0)
            );
            let gt = vm.root_at(r_gt);
            let boxed = vm.root_at(r_box);
            assert_eq!(
                vm.call_value(gt, boxed, &[]).expect("getTime box").as_f64(),
                Some(1_700_000_000_000.0)
            );
            let gt = vm.root_at(r_gt);
            let nan = vm.root_at(r_nan);
            assert!(
                vm.call_value(gt, nan, &[])
                    .expect("getTime nan")
                    .as_f64()
                    .is_some_and(f64::is_nan)
            );

            // Calling Date.prototype.getTime on a non-Date throws TypeError.
            let op = vm.roots.intrinsics.object_proto;
            let plain = alloc_object_with_proto(&mut vm, op, 0).expect("plain");
            let gt = vm.root_at(r_gt);
            assert!(vm.call_value(gt, Value::from_object(plain), &[]).is_err());
            vm.pop_roots(r_gt);

            // Subclass Date and JS getTime.
            let ibc = compile_source(
                r#"
                class MyDate extends Date {
                    extra() { return this.getTime() + 1; }
                }
                const sub = new MyDate(987654321000);
                let threw = false;
                try { Date.prototype.getTime.call({}); } catch (e) { threw = e instanceof TypeError; }
                globalThis.__out = (sub instanceof MyDate && sub instanceof Date
                    && sub.extra() === 987654321001 && threw) ? 1 : 0;
                "#,
                &CompileOptions::default(),
            )
            .expect("compile");
            vm.run_module(ibc).expect("run");
            let a = vm.roots.atoms.intern("__out");
            let g = Value::from_object(vm.roots.intrinsics.global_obj);
            assert_eq!(crate::object::get_prop_by_atom(&mut vm, g, a).as_f64(), Some(1.0));
        }
    }

    #[test]
    fn fast_date_and_get_time_respect_expired_deadline_and_template_reset() {
        let mut tmpl_vm = new_unlocked_vm(false);
        let date_ctor = Value::from_object(tmpl_vm.roots.intrinsics.date_obj);
        let d0 = crate::es2024_wave2::construct_value(&mut tmpl_vm, date_ctor, &[Value::from_f64(500.0)])
            .expect("pre-template date");
        assert_eq!(read_own_date_ms(&tmpl_vm, d0), Some(500.0));

        let tmpl = tmpl_vm.capture_realm_template().expect("capture template");
        let mut vm = new_unlocked_vm(false);
        vm.reset_from_template(&tmpl).expect("reset template");
        assert_eq!(vm.date_obj_shape, 0);

        let date_ctor = Value::from_object(vm.roots.intrinsics.date_obj);
        let d1 = crate::es2024_wave2::construct_value(&mut vm, date_ctor, &[Value::from_f64(777.0)])
            .expect("post-template date");
        let r_d1 = vm.push_root(d1);
        assert_eq!(read_own_date_ms(&vm, d1), Some(777.0));
        assert_ne!(vm.date_obj_shape, 0);

        // Expired deadline must stop both Date construction and Date.prototype.getTime.
        vm.set_deadline(Some(std::time::Instant::now() - std::time::Duration::from_secs(1)));
        let date_ctor = Value::from_object(vm.roots.intrinsics.date_obj);
        assert!(crate::es2024_wave2::construct_value(&mut vm, date_ctor, &[Value::from_f64(1.0)]).is_err());
        assert_eq!(vm.state.status, crate::abi::DISPATCH_BUDGET);

        let dp = Value::from_object(vm.roots.intrinsics.date_proto);
        let a_gt = vm.roots.atoms.intern("getTime");
        let gt = crate::object::get_prop_by_atom(&mut vm, dp, a_gt);
        let d1_live = vm.root_at(r_d1);
        assert!(vm.call_value(gt, d1_live, &[]).is_err());
        vm.pop_roots(r_d1);
    }

    #[test]
    fn cached_es2024_instanceof_handles_async_proxy_and_mutations() {
        let (mut vm, _) = run_unlocked(
            r#"
            globalThis.AF = async function() {};
            globalThis.AsyncFunction = Object.getPrototypeOf(AF).constructor;
            globalThis.GF = function*() {};
            globalThis.GenFunction = Object.getPrototypeOf(GF).constructor;
            globalThis.C = function() {};
            globalThis.inst = new C();
            globalThis.proxied = Object.create(new Proxy({}, {
                getPrototypeOf() { return C.prototype; }
            }));
            "#,
            false,
        );
        let get_g = |vm: &mut Vm, name: &str| {
            let a = vm.roots.atoms.intern(name);
            let g = Value::from_object(vm.roots.intrinsics.global_obj);
            crate::object::get_prop_by_atom(vm, g, a)
        };

        // Call repeatedly so the second and third calls hit the instanceof cache.
        for _ in 0..3 {
            let af = get_g(&mut vm, "AF");
            let async_fn_ctor = get_g(&mut vm, "AsyncFunction");
            assert!(crate::object_es2024::es2024_instanceof(&mut vm, af, async_fn_ctor).unwrap());
            let gf = get_g(&mut vm, "GF");
            let gen_fn_ctor = get_g(&mut vm, "GenFunction");
            assert!(crate::object_es2024::es2024_instanceof(&mut vm, gf, gen_fn_ctor).unwrap());
            let inst = get_g(&mut vm, "inst");
            let c = get_g(&mut vm, "C");
            assert!(crate::object_es2024::es2024_instanceof(&mut vm, inst, c).unwrap());
            let proxied = get_g(&mut vm, "proxied");
            let c = get_g(&mut vm, "C");
            assert!(crate::object_es2024::es2024_instanceof(&mut vm, proxied, c).unwrap());
        }

        // Mutating C.prototype and installing Symbol.hasInstance must invalidate the cache.
        let ibc = compile_source(
            "C.prototype = {};",
            &CompileOptions::default(),
        )
        .expect("compile");
        vm.run_module(ibc).expect("mutate C.prototype");
        let c = get_g(&mut vm, "C");
        let inst = get_g(&mut vm, "inst");
        assert!(!crate::object_es2024::es2024_instanceof(&mut vm, inst, c).unwrap());

        let ibc2 = compile_source(
            "Object.defineProperty(C, Symbol.hasInstance, { value() { return true; } });",
            &CompileOptions::default(),
        )
        .expect("compile");
        vm.run_module(ibc2).expect("define hasInstance");
        let c = get_g(&mut vm, "C");
        let inst = get_g(&mut vm, "inst");
        assert!(crate::object_es2024::es2024_instanceof(&mut vm, inst, c).unwrap());
    }
}
