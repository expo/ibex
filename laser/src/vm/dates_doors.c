/* JS doors and host time zone for s/dates.lsr. */
#include "vm.h"
#include "doors.h"
#include <time.h>

/* Only libc knows the host zone. Reuse exactly one Unix second, including before 1970. */
static struct tm zone;
i32 ask_zone(i64 second) {
  static i64 last = INT64_MIN;
  if (second != last) {
    time_t s = second;
    if (!localtime_r(&s, &zone)) { last = INT64_MIN; return 0; }
    last = second;
  }
  return (i32)zone.tm_gmtoff;
}

/* ICU's dynamically loaded calendar API provides the English standard and daylight names. */
u32 ask_zone_name(i64 second, u8 *out, u32 room) {
  static u16 names[2][80]; static u32 lengths[2];
  ask_zone(second);
  int dst = zone.tm_isdst > 0;
  if (!lengths[dst]) {
    void *(*open)(const u16 *, i32, const char *, int, int *) = icu("ucal_open");
    i32 (*name)(const void *, int, const char *, u16 *, i32, int *) = icu("ucal_getTimeZoneDisplayName");
    void (*close)(void *) = icu("ucal_close");
    int e = 0; void *cal = open(NULL, 0, "en_US", 0, &e);
    if (!cal) return 0;
    i32 k = name(cal, dst ? 2 : 0, "en_US", names[dst], 80, &e);
    close(cal);
    if (e > 0 || k < 0 || k >= 80) return 0;
    lengths[dst] = k;
  }
  u32 n = lengths[dst] < room ? lengths[dst] : room;
  for (u32 i = 0; i < n; i++) out[i] = (u8)names[dst][i];
  return n;
}

/* lib_console.c uses the original vm.h signatures, without a Cage. */
f64 date_time(u32 r) { return s_date_time(CAGE, r); }
u32 date_iso(f64 t) { return s_date_iso(CAGE, t); }

/* Variadic doors only need the arguments that can be observed. */
#define ARGS(max) u32 k = n < max ? n : max, at = args_in(k, a); FAIL
static JS(c_date) { ARGS(7); return s_c_date(CAGE, at, k); }
static JS(d_utc) { ARGS(7); return s_d_utc(CAGE, at, k); }
static JS(d_now) { return s_d_now(CAGE); }
static JS(d_parse) { return s_d_parse(CAGE, ARG(0)); }
static JS(d_json) { return s_d_json(CAGE, self); }

#define GET(name, id, local) static JS(d_##name) { return s_date_get(CAGE, self, id, local); }
#define SET(name, id, local) static JS(d_##name) { ARGS(4); return s_date_set(CAGE, self, at, k, id, local); }
#define PART(name, id) GET(get##name, id, true) GET(getutc##name, id, false) SET(set##name, id, true) SET(setutc##name, id, false)
PART(year, 0) PART(month, 1) PART(date, 2) PART(hours, 3) PART(minutes, 4) PART(seconds, 5) PART(ms, 6)
GET(getday, 7, true) GET(getutcday, 7, false) GET(zone, 8, true) GET(getyear2, 9, true) SET(setyear2, 9, true) GET(gettime, 10, false) SET(settime, 10, false)
/* Pass the immutable definition, never a heap reference that can go stale. */
static const struct Def date_value[] = { { "valueOf", d_gettime, 0 } };
static JS(d_prim) { return s_d_prim(CAGE, self, ARG(0), (u64)date_value); }
#define TEXT_DOOR(name, id) static JS(d_##name) { return s_date_string(CAGE, self, id > 4 ? ARG(1) : UNDEFV, id); }
TEXT_DOOR(iso, 0) TEXT_DOOR(datestring, 1) TEXT_DOOR(timestring, 2) TEXT_DOOR(string, 3) TEXT_DOOR(utcstring, 4)
TEXT_DOOR(localedate, 5) TEXT_DOOR(localetime, 6) TEXT_DOOR(locale, 7)

void init_date(void) {
  static const struct Def c = { "Date", c_date, 7, D_CTOR }, s[] = { { "now", d_now, 0 }, { "parse", d_parse, 1 }, { "UTC", d_utc, 7 } };
#define G2(Name, name) { "get" Name, d_get##name, 0 }, { "getUTC" Name, d_getutc##name, 0 }
#define S2(Name, name, len) { "set" Name, d_set##name, len }, { "setUTC" Name, d_setutc##name, len }
  static const struct Def p[] = { G2("FullYear", year), G2("Month", month), G2("Date", date), G2("Day", day), G2("Hours", hours), G2("Minutes", minutes), G2("Seconds", seconds), G2("Milliseconds", ms),
    S2("FullYear", year, 3), S2("Month", month, 2), S2("Date", date, 1), S2("Hours", hours, 4), S2("Minutes", minutes, 3), S2("Seconds", seconds, 2), S2("Milliseconds", ms, 1),
    { "getTime", d_gettime, 0 }, { "setTime", d_settime, 1 }, { "getTimezoneOffset", d_zone, 0 }, { "getYear", d_getyear2, 0 }, { "setYear", d_setyear2, 1 }, { "toString", d_string, 0 }, { "toDateString", d_datestring, 0 }, { "toTimeString", d_timestring, 0 }, { "toISOString", d_iso, 0 },
    { "toUTCString", d_utcstring, 0 }, { "toJSON", d_json, 1 }, { "toLocaleString", d_locale, 0 }, { "toLocaleDateString", d_localedate, 0 }, { "toLocaleTimeString", d_localetime, 0 }, { "@@toPrimitive", d_prim, 1 } };
  DEFS(ctor(&c, IP(I_DATE)), s); DEFS(IP(I_DATE), p); DEFS(IP(I_DATE), date_value);
  constant(IP(I_DATE), "toGMTString", get(REF(IP(I_DATE)), REF(word("toUTCString"))), F_HID);
  constant(IP(I_DATE), "@@toPrimitive", get(REF(IP(I_DATE)), SYM(SY_TOPRIMITIVE)), F_RO | F_HID);
}
