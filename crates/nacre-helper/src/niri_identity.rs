/// Returns whether the first line identifies Lamella.
///
/// Its versions end in either `(lamella)` or `(lamella REVISION)`, with a hexadecimal source
/// revision of up to 40 characters. Until January 2027 it was called nacre-niri, and a session
/// started before an upgrade still says so.
pub fn is_lamella_version(version: &str) -> bool {
    let Some(identity) = version
        .lines()
        .next()
        .and_then(|line| line.trim_end().strip_suffix(')'))
    else {
        return false;
    };
    ["lamella", "nacre-niri"].into_iter().any(|name| {
        let Some((prefix, revision)) = identity.rsplit_once(&format!(" ({name}")) else {
            return false;
        };
        !prefix.is_empty()
            && (revision.is_empty()
                || revision.strip_prefix(' ').is_some_and(|revision| {
                    (1..=40).contains(&revision.len())
                        && revision.bytes().all(|byte| byte.is_ascii_hexdigit())
                }))
    })
}

#[cfg(test)]
mod tests {
    use super::is_lamella_version;

    #[test]
    fn recognizes_supported_fork_identity_forms() {
        assert!(is_lamella_version("niri 26.04 (lamella)"));
        assert!(is_lamella_version(
            "niri 26.04 (lamella c2b6349ed7d996d523c3a8fc74be64a2262c0f67)"
        ));
        assert!(is_lamella_version("niri 26.04 (lamella c2b6349)\n"));
    }

    #[test]
    fn rejects_stock_and_malformed_identities() {
        assert!(is_lamella_version("nacre-niri 26.04 (nacre-niri c2b6349)"));
        assert!(!is_lamella_version("niri 26.04 (8ed0da4)"));
        assert!(!is_lamella_version("niri 26.04 (lamellar)"));
        assert!(!is_lamella_version("niri 26.04 (lamella abcxyz)"));
        assert!(!is_lamella_version(&format!(
            "niri 26.04 (lamella {})",
            "a".repeat(41)
        )));
        assert!(is_lamella_version(
            "niri 26.04 (lamella)\nadditional output"
        ));
    }
}
