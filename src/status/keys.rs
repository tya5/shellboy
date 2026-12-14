//! Indexed saved-time keys use the same byte ordering as the v3 cursor.

pub(super) const INVALID: &str = "x'ffffffffffffffffffffffff'";

pub(super) fn time(column: &str) -> String {
    // Chrono also accepts a space separator and U+2212 for the offset sign.
    let normalized = format!(
        "(substr({column},1,10)||replace(substr({column},11,1),' ','T')||replace(substr({column},12),char(8722),'-'))"
    );
    let sec = crate::readback::seconds(&normalized);
    let nano = crate::readback::nanos(&normalized);
    let signed_bit = "-9223372036854775808";
    format!(
        "(CASE WHEN {column} IS NULL THEN x'' WHEN instr(substr({column},1,19),char(8722))<>0 OR ({sec})={signed_bit} THEN {INVALID} ELSE unhex(printf('%016llx%08x',(({sec})|{signed_bit})&~(({sec})&{signed_bit}),({nano}))) END)"
    )
}

pub(super) fn activity(source: &str, secondary: &str) -> String {
    format!("max({source},{secondary})")
}
