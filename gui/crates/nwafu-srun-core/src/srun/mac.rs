/// Lowercases and unifies separators (`-` -> `:`) so portal and self-service MACs compare equal.
pub fn normalize_mac(mac: &str) -> String {
    mac.trim().to_ascii_lowercase().replace('-', ":")
}

/// Compares two MAC addresses for equivalence.
pub fn mac_equal(a: &str, b: &str) -> bool {
    normalize_mac(a) == normalize_mac(b)
}
