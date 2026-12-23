//! The cookie that keeps a phone logged in.

use axum::http::{HeaderMap, header};

use crate::access::SESSION_LIFETIME;

/// With this prefix, browsers only accept the cookie from this exact site over HTTPS.
const NAME: &str = "__Host-session";

/// The value of a `Set-Cookie` header that hands over a session token.
pub fn containing(token: &str) -> String {
    let lifetime = SESSION_LIFETIME.as_secs();
    format!("{NAME}={token}; Path=/; Max-Age={lifetime}; HttpOnly; Secure; SameSite=Strict")
}

/// The session token in a request, if there is one.
pub fn token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|cookies| cookies.to_str().ok())
        .flat_map(|cookies| cookies.split(';'))
        .filter_map(|cookie| cookie.trim().split_once('='))
        .find_map(|(name, value)| (name == NAME).then_some(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token_in(cookies: &'static str) -> Option<String> {
        let headers = [(header::COOKIE, cookies.parse().unwrap())];
        token(&HeaderMap::from_iter(headers)).map(str::to_owned)
    }

    #[test]
    fn finds_the_token_among_other_cookies() {
        let cookies = "a=1; __Host-session=abc; __Host-session-2=no";
        assert_eq!(token_in(cookies).as_deref(), Some("abc"));
    }

    #[test]
    fn similar_names_do_not_count() {
        for cookies in ["", "session=abc", "x__Host-session=abc", "__Host-session"] {
            assert_eq!(token_in(cookies), None, "{cookies}");
        }
    }
}
