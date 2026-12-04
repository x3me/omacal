//! HTTP Digest login (RFC 7616), for CalDAV servers set to it (#235).
//! Baïkal and other SabreDAV servers offer Digest, and some are set to
//! nothing else, which OmaCal reported as "credentials rejected".
//!
//! The client sends Basic first. A 401 carrying a Digest challenge is
//! answered once, and the challenge is kept, so every later request signs
//! itself with the next nonce count instead of paying for a 401 each time.
//! MD5, SHA-256 and their `-sess` forms, with `qop=auth` or no qop. A
//! challenge that needs anything else is not answered, and its 401 stands.

use md5::Md5;
use sha2::{Digest as _, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Algorithm {
    Md5,
    Md5Sess,
    Sha256,
    Sha256Sess,
}

impl Algorithm {
    fn named(name: &str) -> Option<Self> {
        match name.to_ascii_uppercase().as_str() {
            "MD5" => Some(Algorithm::Md5),
            "MD5-SESS" => Some(Algorithm::Md5Sess),
            "SHA-256" => Some(Algorithm::Sha256),
            "SHA-256-SESS" => Some(Algorithm::Sha256Sess),
            _ => None,
        }
    }

    fn wire(self) -> &'static str {
        match self {
            Algorithm::Md5 => "MD5",
            Algorithm::Md5Sess => "MD5-sess",
            Algorithm::Sha256 => "SHA-256",
            Algorithm::Sha256Sess => "SHA-256-sess",
        }
    }

    fn hash(self, data: &str) -> String {
        let bytes: Vec<u8> = match self {
            Algorithm::Md5 | Algorithm::Md5Sess => Md5::digest(data.as_bytes()).to_vec(),
            Algorithm::Sha256 | Algorithm::Sha256Sess => Sha256::digest(data.as_bytes()).to_vec(),
        };
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn per_session(self) -> bool {
        matches!(self, Algorithm::Md5Sess | Algorithm::Sha256Sess)
    }
}

/// One Digest challenge, as a 401 sent it, and how many times its nonce has
/// been used since.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Challenge {
    realm: String,
    pub(crate) nonce: String,
    opaque: Option<String>,
    algorithm: Algorithm,
    /// Whether the challenge named its algorithm. It is echoed back only
    /// then: an RFC 2617 server that named none expects none.
    named_algorithm: bool,
    /// `qop=auth` offered. Without it, the RFC 2069 response is used.
    qop_auth: bool,
    /// The server retired the nonce we sent, rather than the password.
    pub(crate) stale: bool,
    nc: u32,
    /// The client nonce, chosen on the first request after the challenge and
    /// kept: a `-sess` algorithm hashes that first one into its session key
    /// (RFC 7616 §3.4.2), and a constant cnonce with a rising nc is fine for
    /// every other form.
    cnonce: Option<String>,
}

impl Challenge {
    /// The first answerable Digest challenge among a 401's
    /// `WWW-Authenticate` values, in the server's order of preference. A
    /// value may hold several challenges (a proxy folds them with commas), and
    /// one Digest variant OmaCal cannot answer is skipped for the next.
    pub(crate) fn from_headers<'a>(values: impl Iterator<Item = &'a str>) -> Option<Challenge> {
        values
            .flat_map(challenges)
            .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("digest"))
            .find_map(|(_, params)| from_params(&params))
    }

    /// The `Authorization` value for one request, using the next nonce count.
    /// `uri` is the request target, the path and query as sent. `cnonce` is
    /// used only on the first request: the challenge keeps it after that.
    pub(crate) fn authorization(
        &mut self,
        username: &str,
        password: &str,
        method: &str,
        uri: &str,
        cnonce: &str,
    ) -> String {
        self.nc = self.nc.saturating_add(1);
        let nc = format!("{:08x}", self.nc);
        let cnonce = self.cnonce.get_or_insert_with(|| cnonce.to_string()).clone();
        let cnonce = cnonce.as_str();
        let response = self.response(username, password, method, uri, cnonce, &nc);
        let mut out = format!(
            r#"Digest username="{}", realm="{}", nonce="{}", uri="{}", response="{}""#,
            quote(username), quote(&self.realm), quote(&self.nonce), quote(uri), response,
        );
        if self.named_algorithm {
            out.push_str(&format!(", algorithm={}", self.algorithm.wire()));
        }
        if let Some(opaque) = &self.opaque {
            out.push_str(&format!(r#", opaque="{}""#, quote(opaque)));
        }
        if self.qop_auth {
            out.push_str(&format!(r#", qop=auth, nc={nc}, cnonce="{}""#, quote(cnonce)));
        }
        out
    }

    fn response(&self, username: &str, password: &str, method: &str, uri: &str, cnonce: &str, nc: &str) -> String {
        let h = |s: &str| self.algorithm.hash(s);
        let mut ha1 = h(&format!("{username}:{}:{password}", self.realm));
        if self.algorithm.per_session() {
            ha1 = h(&format!("{ha1}:{}:{cnonce}", self.nonce));
        }
        let ha2 = h(&format!("{method}:{uri}"));
        if self.qop_auth {
            h(&format!("{ha1}:{}:{nc}:{cnonce}:auth:{ha2}", self.nonce))
        } else {
            h(&format!("{ha1}:{}:{ha2}", self.nonce))
        }
    }
}

/// A fresh client nonce: 16 random bytes, as hex.
pub(crate) fn cnonce() -> String {
    let mut bytes = [0u8; 16];
    // A failure here leaves zeros: the login still works, the cnonce is
    // just predictable, which is the weaker RFC 2069 scheme's own state.
    let _ = getrandom::getrandom(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn quote(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// A Digest challenge OmaCal can answer, from its parameters.
fn from_params(params: &[(String, String)]) -> Option<Challenge> {
    let get = |k: &str| params.iter().find(|(key, _)| key.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone());
    let algorithm = match get("algorithm") {
        Some(name) => Algorithm::named(&name)?,
        None => Algorithm::Md5,
    };
    let qop_auth = match get("qop") {
        // A list such as "auth,auth-int": `auth` is the one answered.
        Some(list) => {
            if !list.split(',').any(|q| q.trim().eq_ignore_ascii_case("auth")) {
                return None;
            }
            true
        }
        None => false,
    };
    Some(Challenge {
        realm: get("realm")?,
        nonce: get("nonce")?,
        opaque: get("opaque"),
        algorithm,
        named_algorithm: get("algorithm").is_some(),
        qop_auth,
        stale: get("stale").is_some_and(|v| v.eq_ignore_ascii_case("true")),
        nc: 0,
        cnonce: None,
    })
}

/// The challenges in one `WWW-Authenticate` value, each scheme with its
/// parameters (RFC 9110 §11.6.1). Quote-aware: a word inside a quoted value
/// is never read as a scheme. A bare word starts the next challenge; a word
/// followed by `=` is a parameter of the current one.
fn challenges(header: &str) -> Vec<(String, Vec<(String, String)>)> {
    let mut out: Vec<(String, Vec<(String, String)>)> = Vec::new();
    let mut chars = header.chars().peekable();
    let skip_space = |chars: &mut std::iter::Peekable<std::str::Chars<'_>>| {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
    };
    loop {
        while chars.peek().is_some_and(|c| *c == ',' || c.is_whitespace()) {
            chars.next();
        }
        let word: String = std::iter::from_fn(|| chars.next_if(|c| *c != '=' && *c != ',' && !c.is_whitespace())).collect();
        if word.is_empty() {
            break;
        }
        skip_space(&mut chars);
        if chars.next_if_eq(&'=').is_none() {
            out.push((word, Vec::new()));
            continue;
        }
        skip_space(&mut chars);
        let value = if chars.next_if_eq(&'"').is_some() {
            let mut v = String::new();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => v.extend(chars.next()),
                    '"' => break,
                    _ => v.push(c),
                }
            }
            v
        } else {
            std::iter::from_fn(|| chars.next_if(|c| *c != ',' && !c.is_whitespace())).collect()
        };
        if let Some((_, params)) = out.last_mut() {
            params.push((word, value));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 7616 §3.9.1, the same request signed with MD5 and with SHA-256.
    #[test]
    fn the_rfc_7616_examples_sign_as_published() {
        let header = |alg: &str| format!(
            r#"Digest realm="http-auth@example.org", qop="auth, auth-int", algorithm={alg}, nonce="7ypf/xlj9XXwfDPEoM4URrv/xwf94BcCAzFZH4GiTo0v", opaque="FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS""#
        );
        let cnonce = "f2/wE4q74E6zIJEtWaHKaf5wv/H5QzzpXusqGemxURZJ";
        for (alg, expected) in [
            ("MD5", "8ca523f5e9506fed4657c9700eebdbec"),
            ("SHA-256", "753927fa0e85d155564e2e272a28d1802ca10daf4496794697cf8db5856cb6c1"),
        ] {
            let mut c = Challenge::from_headers([header(alg).as_str()].into_iter()).unwrap();
            let auth = c.authorization("Mufasa", "Circle of Life", "GET", "/dir/index.html", cnonce);
            assert!(auth.contains(&format!(r#"response="{expected}""#)), "{alg}: {auth}");
            assert!(auth.contains("qop=auth, nc=00000001,"), "{auth}");
            assert!(auth.contains(&format!("algorithm={alg}")));
            assert!(auth.contains(r#"opaque="FQhe/qaU925kfnzjCev0ciny7QMkPqMAFRtzCUYo5tdS""#));
        }
    }

    /// RFC 2617 §3.5: MD5, no algorithm named (so none echoed), qop=auth.
    #[test]
    fn the_rfc_2617_example_signs_as_published() {
        let mut c = Challenge::from_headers(
            [r#"Digest realm="testrealm@host.com", qop="auth,auth-int", nonce="dcd98b7102dd2f0e8b11d0f600bfb0c093", opaque="5ccc069c403ebaf9f0171e9517f40e41""#].into_iter(),
        ).unwrap();
        let auth = c.authorization("Mufasa", "Circle Of Life", "GET", "/dir/index.html", "0a4f113b");
        assert!(auth.contains(r#"response="6629fae49393a05397450978507c4ef1""#), "{auth}");
        assert!(!auth.contains("algorithm="), "none named, none echoed");
    }

    /// Each use of a nonce counts up, and the response changes with it.
    #[test]
    fn the_nonce_count_goes_up_with_each_request() {
        let mut c = Challenge::from_headers([r#"Digest realm="r", nonce="n", qop="auth""#].into_iter()).unwrap();
        let first = c.authorization("u", "p", "PROPFIND", "/dav.php/", "c");
        let second = c.authorization("u", "p", "PROPFIND", "/dav.php/", "c");
        assert!(first.contains("nc=00000001") && second.contains("nc=00000002"));
        assert_ne!(first, second);
    }

    /// Without qop, the RFC 2069 response: H(HA1:nonce:HA2), no nc or cnonce.
    #[test]
    fn a_challenge_without_qop_gets_the_old_response() {
        let mut c = Challenge::from_headers([r#"Digest realm="r", nonce="n""#].into_iter()).unwrap();
        let auth = c.authorization("u", "p", "GET", "/x", "c");
        let h = |s: &str| Algorithm::Md5.hash(s);
        let expected = h(&format!("{}:n:{}", h("u:r:p"), h("GET:/x")));
        assert!(auth.contains(&format!(r#"response="{expected}""#)), "{auth}");
        assert!(!auth.contains("nc=") && !auth.contains("cnonce="));
    }

    /// `-sess` hashes the nonce and cnonce into HA1.
    #[test]
    fn a_session_algorithm_folds_the_nonces_into_ha1() {
        let mut c = Challenge::from_headers([r#"Digest realm="r", nonce="n", qop="auth", algorithm=SHA-256-sess"#].into_iter()).unwrap();
        let auth = c.authorization("u", "p", "GET", "/x", "c");
        let h = |s: &str| Algorithm::Sha256.hash(s);
        let ha1 = h(&format!("{}:n:c", h("u:r:p")));
        let expected = h(&format!("{ha1}:n:00000001:c:auth:{}", h("GET:/x")));
        assert!(auth.contains(&format!(r#"response="{expected}""#)), "{auth}");
    }

    #[test]
    fn challenges_are_read_in_their_real_shapes() {
        // After a Basic challenge in the same header, with a comma inside a
        // quoted value, an escaped quote, and the scheme in another case.
        let c = Challenge::from_headers(
            [r#"Basic realm="x", DIGEST realm="Baïkal, home", nonce="a\"b", qop=auth, stale=TRUE"#].into_iter(),
        ).unwrap();
        assert_eq!(c.realm, "Baïkal, home");
        assert_eq!(c.nonce, r#"a"b"#);
        assert!(c.qop_auth && c.stale);
        // The Basic value alone is not a Digest challenge.
        assert!(Challenge::from_headers([r#"Basic realm="x""#].into_iter()).is_none());
        // Separate header values: the Digest one is found.
        assert!(Challenge::from_headers([r#"Basic realm="x""#, r#"Digest realm="r", nonce="n""#].into_iter()).is_some());
    }

    /// The word "Digest" inside another challenge's quoted text is not a
    /// challenge, and of two folded Digest challenges the first one OmaCal can
    /// answer wins, in the server's order.
    #[test]
    fn challenges_are_told_apart_by_their_quotes_and_their_order() {
        let c = Challenge::from_headers(
            [r#"Basic realm="Try Basic, Digest disabled", Digest realm="r", nonce="n""#].into_iter(),
        ).unwrap();
        assert_eq!((c.realm.as_str(), c.nonce.as_str()), ("r", "n"));
        let c = Challenge::from_headers(
            [r#"Digest realm="r", nonce="a", algorithm=SHA-512-256, qop="auth", Digest realm="r", nonce="b", algorithm=SHA-256, qop="auth""#].into_iter(),
        ).unwrap();
        assert_eq!((c.nonce.as_str(), c.algorithm), ("b", Algorithm::Sha256));
    }

    /// `-sess` keeps the first request's cnonce in its session key, so the
    /// second request is signed with the same one, whatever it is offered.
    #[test]
    fn a_session_challenge_keeps_its_first_cnonce() {
        let mut c = Challenge::from_headers([r#"Digest realm="r", nonce="n", qop="auth", algorithm=MD5-sess"#].into_iter()).unwrap();
        c.authorization("u", "p", "GET", "/x", "first");
        let second = c.authorization("u", "p", "GET", "/x", "second");
        let h = |s: &str| Algorithm::Md5.hash(s);
        let ha1 = h(&format!("{}:n:first", h("u:r:p")));
        let expected = h(&format!("{ha1}:n:00000002:first:auth:{}", h("GET:/x")));
        assert!(second.contains(&format!(r#"response="{expected}""#)), "{second}");
        assert!(second.contains(r#"cnonce="first""#));
    }

    #[test]
    fn a_challenge_omacal_cannot_answer_is_left_alone() {
        for header in [
            r#"Digest realm="r", nonce="n", algorithm=SHA-512-256"#,
            r#"Digest realm="r", nonce="n", qop="auth-int""#,
            r#"Digest realm="r""#,
            r#"Digest nonce="n""#,
        ] {
            assert!(Challenge::from_headers([header].into_iter()).is_none(), "{header}");
        }
    }

    #[test]
    fn quotes_and_backslashes_in_a_username_are_escaped() {
        let mut c = Challenge::from_headers([r#"Digest realm="r", nonce="n""#].into_iter()).unwrap();
        assert!(c.authorization(r#"a"b\c"#, "p", "GET", "/", "c").contains(r#"username="a\"b\\c""#));
    }

    #[test]
    fn each_cnonce_is_new() {
        let (a, b) = (cnonce(), cnonce());
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
    }
}
