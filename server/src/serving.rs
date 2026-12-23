//! Decides how to serve from the address that phones open.

use url::{Host, Url};

#[derive(Debug, PartialEq, Eq)]
pub enum Serving {
    /// With a certificate for this domain name.
    Https { domain: String },
    /// Without encryption, which is only safe within this machine.
    Http,
}

impl Serving {
    /// Returns why `origin` cannot be used, if so.
    pub fn from_origin(origin: &Url) -> Result<Self, String> {
        match (origin.scheme(), origin.host()) {
            ("https", Some(Host::Domain(domain))) if domain.contains('.') => match origin.port() {
                None => Ok(Self::Https {
                    domain: domain.to_owned(),
                }),
                Some(_) => Err(format!(
                    "{origin} must use the usual port, 443, because certificates need it"
                )),
            },
            ("https", _) => Err(format!(
                "{origin} needs a full domain name, because certificates are only for those"
            )),
            ("http", Some(host)) if is_this_machine(&host) => Ok(Self::Http),
            _ => Err(format!(
                "{origin} must start with https, because http is only safe on localhost"
            )),
        }
    }
}

pub fn is_this_machine(host: &Host<&str>) -> bool {
    match host {
        Host::Domain(name) => *name == "localhost",
        Host::Ipv4(ip) => ip.is_loopback(),
        Host::Ipv6(ip) => ip.is_loopback(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn serving(origin: &str) -> Result<Serving, String> {
        Serving::from_origin(&origin.parse().unwrap())
    }

    #[test]
    fn https_needs_a_certificate_for_the_domain() {
        let domain = "cam.example.com".to_owned();
        for origin in ["https://cam.example.com", "https://Cam.example.com:443/"] {
            let domain = domain.clone();
            assert_eq!(serving(origin), Ok(Serving::Https { domain }));
        }
    }

    #[test]
    fn http_stays_within_this_machine() {
        for origin in [
            "http://localhost:8080",
            "http://127.0.0.1",
            "http://127.1.2.3:80",
            "http://[::1]:8080",
        ] {
            assert_eq!(serving(origin), Ok(Serving::Http), "{origin}");
        }
    }

    #[test]
    fn anything_else_is_refused_with_the_reason() {
        for (origin, reason) in [
            ("http://cam.example.com", "https"),
            ("http://192.168.1.20", "https"),
            ("http://localhost.example.com", "https"),
            ("https://192.0.2.1", "domain name"),
            ("https://[2001:db8::1]", "domain name"),
            ("https://localhost", "domain name"),
            ("https://cam.example.com:8443", "443"),
            ("ftp://cam.example.com", "https"),
            ("file:///tmp", "https"),
        ] {
            let problem = serving(origin).unwrap_err();
            assert!(problem.contains(reason), "{origin}: {problem}");
            assert!(problem.contains(origin), "{origin}: {problem}");
        }
    }
}
