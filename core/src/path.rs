use alloc::string::String;

const SLUG_MAX_CHARS: usize = 64;

fn is_safe_segment(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= SLUG_MAX_CHARS
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// One server path segment for `name`: kept as is when already safe, else a readable slug
/// plus the first 8 hex chars of its SHA-256. Every device must agree on it (cross-device contract).
pub fn path_segment(name: &str) -> String {
    if is_safe_segment(name) {
        return String::from(name);
    }
    let mut slug = String::new();
    for c in name.chars() {
        let c = if c.is_ascii_alphanumeric() || matches!(c, '.' | '-') {
            c
        } else {
            '_'
        };
        if !(c == '_' && slug.ends_with('_')) {
            slug.push(c);
        }
    }
    let mut slug: String = slug
        .trim_matches(|c| c == '_' || c == '.')
        .chars()
        .take(SLUG_MAX_CHARS)
        .collect();
    if slug.is_empty() {
        slug.push('x');
    }
    let digest = crate::packaging::file_hash(name.as_bytes());
    format!("{slug}-{}", &digest[..8])
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    fn h8(name: &str) -> String {
        crate::packaging::file_hash(name.as_bytes())[..8].to_string()
    }

    #[test]
    fn path_segment_keeps_safe_names() {
        for n in [
            "switch",
            "0100ABC000123000",
            "AGB-BPEE-01",
            "battery",
            "a-b",
            "_titles",
        ] {
            assert_eq!(path_segment(n), n);
        }
    }

    #[test]
    fn path_segment_slugs_unsafe_names() {
        let n = "Pokemon Emerald (U)";
        assert_eq!(path_segment(n), format!("Pokemon_Emerald_U-{}", h8(n)));
        assert_eq!(path_segment(n), "Pokemon_Emerald_U-3531057c");
        assert_eq!(
            path_segment("Pokémon"),
            format!("Pok_mon-{}", h8("Pokémon"))
        );
        assert_eq!(path_segment(".."), format!("x-{}", h8("..")));
        assert_eq!(path_segment("."), format!("x-{}", h8(".")));
        assert_eq!(path_segment(""), format!("x-{}", h8("")));
        assert_eq!(path_segment("a b"), format!("a_b-{}", h8("a b")));
    }

    #[test]
    fn path_segment_truncates_slug_to_64_chars() {
        let n: String = "ab cd ".repeat(34)[..200].to_string();
        let seg = path_segment(&n);
        let (slug, hash) = seg.rsplit_once('-').unwrap();
        assert_eq!(slug.chars().count(), 64);
        assert_eq!(hash, h8(&n));
    }

    #[test]
    fn path_segment_slugs_overlong_safe_names() {
        let at_limit = "a".repeat(64);
        assert_eq!(path_segment(&at_limit), at_limit);
        let n = "a".repeat(300);
        assert_eq!(path_segment(&n), format!("{at_limit}-{}", h8(&n)));
    }
}
