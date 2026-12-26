//! Formatting helpers ported from StatusBar.vue, ConnectionsTable.vue and
//! ProcessDrawer.vue.

/// Exact rational rounding equivalent to JS `(bytes / unit).toFixed(digits)`
/// for non-negative integer `bytes` and power-of-two `unit`.
/// (Rust's `{:.0}` uses half-to-even, whereas JS `toFixed` rounds half away
/// from zero on exact decimal halves.)
pub fn to_fixed_ratio(bytes: u64, unit: u64, digits: u32) -> String {
    let scale = 10u128.pow(digits);
    let scaled = (bytes as u128) * scale;
    let unit = unit as u128;
    let mut q = scaled / unit;
    let r = scaled % unit;
    if r * 2 >= unit {
        q += 1;
    }
    if digits == 0 {
        return q.to_string();
    }
    let int_part = q / scale;
    let frac_part = q % scale;
    format!(
        "{}.{:0width$}",
        int_part,
        frac_part,
        width = digits as usize
    )
}

pub fn format_speed(bps: u64) -> String {
    if bps == 0 {
        return "0 B/s".to_string();
    }
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;
    let (unit, suffix) = if bps >= GB {
        (GB, "GB/s")
    } else if bps >= MB {
        (MB, "MB/s")
    } else if bps >= KB {
        (KB, "KB/s")
    } else {
        (1, "B/s")
    };
    if unit == 1 {
        return format!("{} {}", bps, suffix);
    }
    let digits = if bps >= unit * 100 { 0 } else { 1 };
    format!("{} {}", to_fixed_ratio(bps, unit, digits), suffix)
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".to_string();
    }
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;
    const TB: u64 = GB * 1024;
    let (unit, suffix) = if bytes >= TB {
        (TB, "TB")
    } else if bytes >= GB {
        (GB, "GB")
    } else if bytes >= MB {
        (MB, "MB")
    } else if bytes >= KB {
        (KB, "KB")
    } else {
        (1, "B")
    };
    if unit == 1 {
        return format!("{} {}", bytes, suffix);
    }
    let digits = if bytes >= unit * 100 { 0 } else { 1 };
    format!("{} {}", to_fixed_ratio(bytes, unit, digits), suffix)
}

/// ProcessDrawer.vue `formatMemoryUsage`: B / KB / MB / GB, fixed 2 decimals except B.
pub fn format_memory_usage(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;
    if bytes < KB {
        format!("{} B", bytes)
    } else if bytes < MB {
        format!("{} KB", to_fixed_ratio(bytes, KB, 2))
    } else if bytes < GB {
        format!("{} MB", to_fixed_ratio(bytes, MB, 2))
    } else {
        format!("{} GB", to_fixed_ratio(bytes, GB, 2))
    }
}

pub fn format_cpu_usage(cpu: f32) -> String {
    // Match JS Number#toFixed(1) half-away-from-zero behavior on exact halves.
    let scaled = (cpu as f64 * 10.0).round() / 10.0;
    format!("{:.1}%", scaled)
}

pub fn format_date(timestamp: Option<u64>) -> String {
    match timestamp {
        Some(0) | None => "-".to_string(),
        Some(secs) => chrono::DateTime::from_timestamp(secs as i64, 0)
            .map(|d| {
                d.with_timezone(&chrono::Local)
                    .format("%Y-%m-%d %H:%M:%S")
                    .to_string()
            })
            .unwrap_or_else(|| "-".to_string()),
    }
}

/// Approximate `new Date().toLocaleTimeString()` using the OS locale's time format.
pub fn format_locale_time() -> String {
    platform_time_string().unwrap_or_else(|| chrono::Local::now().format("%H:%M:%S").to_string())
}

#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
fn platform_time_string() -> Option<String> {
    use objc::runtime::{Class, Object};
    use std::ffi::CStr;
    use std::os::raw::c_char;

    unsafe {
        let pool_class = Class::get("NSAutoreleasePool")?;
        let pool: *mut Object = objc::msg_send![pool_class, new];
        let result = (|| {
            let cls = Class::get("NSDateFormatter")?;
            let formatter: *mut Object = objc::msg_send![cls, alloc];
            let formatter: *mut Object = objc::msg_send![formatter, init];
            // NSDateFormatterMediumStyle = 2 (includes seconds like toLocaleTimeString()).
            let _: () = objc::msg_send![formatter, setTimeStyle: 2isize];
            let date_cls = Class::get("NSDate")?;
            let now_date: *mut Object = objc::msg_send![date_cls, date];
            let str_obj: *mut Object = objc::msg_send![formatter, stringFromDate: now_date];
            if str_obj.is_null() {
                return None;
            }
            let cstr: *const c_char = objc::msg_send![str_obj, UTF8String];
            if cstr.is_null() {
                return None;
            }
            Some(CStr::from_ptr(cstr).to_string_lossy().into_owned())
        })();
        let _: () = objc::msg_send![pool, drain];
        result
    }
}

#[cfg(target_os = "windows")]
fn platform_time_string() -> Option<String> {
    use std::os::raw::c_void;
    use winapi::um::datetimeapi::GetTimeFormatW;
    use winapi::um::winnt::LOCALE_USER_DEFAULT;
    unsafe {
        let mut buf = [0u16; 64];
        let len = GetTimeFormatW(
            LOCALE_USER_DEFAULT,
            0,
            std::ptr::null::<c_void>() as *const _,
            std::ptr::null(),
            buf.as_mut_ptr(),
            buf.len() as i32,
        );
        if len == 0 {
            return None;
        }
        let s = String::from_utf16_lossy(&buf[..(len as usize - 1)]);
        if s.trim().is_empty() { None } else { Some(s) }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn platform_time_string() -> Option<String> {
    None
}

/// Native counterpart of JS `localeCompare` for connection sorting.
///
/// WebKit's default `localeCompare` compares primary case-insensitively before
/// applying case as a tertiary weight (lowercase sorts before uppercase in the
/// default root/en collation). Punctuation (`-`, `.`, spaces) precedes letters
/// and digits, which also holds for lowercase ASCII codepoints.
pub fn locale_compare(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let la = a.to_lowercase();
    let lb = b.to_lowercase();
    match la.cmp(&lb) {
        Ordering::Equal => {
            let key = |s: &str| {
                s.chars()
                    .map(|c| (c.to_lowercase().collect::<String>(), !c.is_lowercase(), c))
                    .collect::<Vec<_>>()
            };
            key(a).cmp(&key(b))
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_matches_status_bar_rules() {
        assert_eq!(format_speed(0), "0 B/s");
        assert_eq!(format_speed(512), "512 B/s");
        assert_eq!(format_speed(1024), "1.0 KB/s");
        assert_eq!(format_speed(1536), "1.5 KB/s");
        assert_eq!(format_speed(99 * 1024), "99.0 KB/s");
        assert_eq!(format_speed(100 * 1024), "100 KB/s");
        assert_eq!(format_speed(1024 * 1024), "1.0 MB/s");
        assert_eq!(format_speed(1024 * 1024 * 1024), "1.0 GB/s");
        assert_eq!(format_speed(10 * 1024 * 1024 * 1024), "10.0 GB/s"); // <100 keeps 1 decimal
        assert_eq!(format_speed(100 * 1024 * 1024 * 1024), "100 GB/s");
    }

    #[test]
    fn bytes_and_memory_rules() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1024), "1.0 KB");
        assert_eq!(format_bytes(100 * 1024), "100 KB");
        assert_eq!(format_bytes(1024u64.pow(4)), "1.0 TB");
        assert_eq!(format_bytes(5 * 1024u64.pow(4)), "5.0 TB"); // <100 keeps 1 decimal
        assert_eq!(format_bytes(120 * 1024u64.pow(4)), "120 TB");
        assert_eq!(format_memory_usage(1023), "1023 B");
        assert_eq!(format_memory_usage(1024), "1.00 KB");
        assert_eq!(format_memory_usage(1024 * 1024 + 512 * 1024), "1.50 MB");
        assert_eq!(format_memory_usage(5 * 1024u64.pow(4)), "5120.00 GB");
        assert_eq!(format_cpu_usage(2.25), "2.3%");
        assert_eq!(format_cpu_usage(0.0), "0.0%");
    }

    #[test]
    fn dates_and_locale_compare() {
        assert_eq!(format_date(None), "-");
        assert_eq!(format_date(Some(0)), "-");
        assert!(format_date(Some(1_700_000_000)).contains('-'));
        assert_eq!(format_cpu_usage(3.4), "3.4%");
        use std::cmp::Ordering;
        assert_eq!(locale_compare("apple", "Banana"), Ordering::Less);
        assert_eq!(locale_compare("a", "A"), Ordering::Less);
        assert_eq!(locale_compare("same", "same"), Ordering::Equal);
    }
}
