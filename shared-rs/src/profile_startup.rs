// SPDX-License-Identifier: AGPL-3.0-or-later
//! Navigation text is data, never another browser command-line option.
pub const INVALID: &str = "pd.startUrlsInvalid";

/// Keep existing navigation spelling and order; no hidden normalization or
/// scheme/host rewriting. The launchers receive one argv item per entry.
pub fn validate(urls: &[String]) -> Result<(), &'static str> {
    if urls.iter().any(|value| {
        value.is_empty()
            || value.trim() != value
            || value.starts_with(['-', '/', '\\'])
            || value.chars().any(char::is_control)
    }) {
        Err(INVALID)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn start_urls_preserve_navigation_and_reject_process_options() {
        let allowed = [
            "https://example.test/path?q=--remote-debugging-port#-literal",
            "http://localhost:8080/",
            "about:blank",
            "example.test/path",
            "https://bücher.test/",
            "https://example.test/a b",
        ];
        assert!(validate(&[]).is_ok());
        let urls = allowed.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(validate(&urls).is_ok());
        for bad in [
            "",
            "--remote-debugging-port=9222",
            "-profile",
            "/prefetch:1",
            "\\\\host/share",
            " https://example.test",
            "https://example.test ",
            "https://example.test/\n--no-proxy-server",
            "https://example.test/\r",
            "https://example.test/\t",
            "https://example.test/\0",
        ] {
            assert_eq!(validate(&[urls[0].clone(), bad.into()]), Err(INVALID));
        }
    }
}
