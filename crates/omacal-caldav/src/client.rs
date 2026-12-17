//! The CalDAV wire protocol: discovery, listing, windowed queries, and
//! etag-guarded writes. Everything here is RFC 4791/6578-adjacent plumbing;
//! the ICS payloads are `ics.rs`'s business.
//!
//! Security rules (from the provider decision doc):
//! - **HTTPS only**, with an exception for addresses that can only be on the
//!   user's own wire — loopback, the private ranges, LAN-only names. See
//!   [`https_or_private`].
//! - **Redirects are followed same-host only.** Credentials never travel to
//!   a host the user did not name…
//! - …with one carve-out for hrefs (not redirects): a server may hand back
//!   absolute URLs on a sibling host — iCloud's principal lives on a
//!   `pNN-caldav.icloud.com` partition — and those are honoured only when
//!   the new host shares the registrable parent of the one the user gave.

use reqwest::{Method, StatusCode};
use url::{Host, Url};

#[derive(Debug, thiserror::Error)]
pub enum CalDavError {
    /// Wrong password, revoked app-specific password, locked account — the
    /// caller shows the reconnect banner, same as a dead Google token.
    #[error("the server rejected the credentials")]
    Unauthorized,
    /// A 403: the server knows who is asking and refuses this one request —
    /// a collection shared without that access, a REPORT it will not run, a
    /// UID already taken. Not a credential problem, so not a reconnect: one
    /// refusing collection must not take the whole account down with it.
    #[error("the server refused this request")]
    Forbidden,
    /// The etag guard fired: someone else changed the resource first.
    #[error("the event changed on the server since it was loaded")]
    PreconditionFailed,
    /// Capitalised to match `errors::SERVER_ANSWERED` in the app crate, which
    /// allow-lists it: the event write path carries this into `user_facing`
    /// (`caldav_write::friendly`'s catch-all arm), and the lowercase spelling it
    /// had matched nothing there, so a 507 reached the user as "Sync failed".
    #[error("The server answered {0}")]
    Http(StatusCode),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

impl CalDavError {
    pub fn needs_reauth(&self) -> bool {
        matches!(self, CalDavError::Unauthorized)
    }
}

/// One calendar (or task list) the server exposes.
#[derive(Debug, Clone, PartialEq)]
pub struct DiscoveredCalendar {
    /// Absolute URL of the collection.
    pub url: String,
    pub display_name: String,
    /// `#rrggbb` when the server publishes one (Apple ical namespace).
    pub color: Option<String>,
    pub ctag: Option<String>,
    pub supports_events: bool,
    pub supports_tasks: bool,
    /// True when the privilege set was published and lacks write.
    pub read_only: bool,
    /// The collection's own IANA zone, when it publishes one
    /// (`calendar-timezone`'s VTIMEZONE, read off its TZID) — what a bare
    /// all-day date resolves against.
    pub timezone: Option<String>,
}

/// One ICS resource inside a collection.
#[derive(Debug, Clone, PartialEq)]
pub struct Resource {
    /// Absolute URL.
    pub url: String,
    pub etag: Option<String>,
    pub ics: String,
}

/// An address book the account can read (#126).
#[derive(Debug, Clone, PartialEq)]
pub struct DiscoveredAddressBook {
    /// Absolute URL of the collection.
    pub url: String,
    pub display_name: Option<String>,
}

struct AddressBookEntry {
    href: String,
    display_name: Option<String>,
}

pub struct CalDavClient {
    http: reqwest::Client,
    base: Url,
    username: String,
    password: String,
    /// The server's Digest challenge, once a 401 has sent one (#235). Every
    /// request after that signs itself with it rather than sending Basic.
    digest: std::sync::Mutex<Option<crate::digest::Challenge>>,
}

/// The refusal a plain-http address on the public internet earns.
///
/// A fixed literal with nothing interpolated, so it can be shown verbatim:
/// the user typed the address and gets to read why it was turned down. Pinned
/// by `errors::user_facing`'s allow-list on the app side.
///
/// **Names no protocol**, because two forms show it: CalDAV's connect form
/// and a subscription's, whose user pasted an iCal link and never chose
/// "CalDAV" at all.
pub const NOT_PRIVATE_HTTP: &str = "The address needs to start with https:// — plain http:// is \
     accepted only for a server on this machine or your own network";

/// A request for an address on another site than the account's, refused
/// before it is sent. Fixed literal, and without the address: it is shown to
/// the user (`errors::user_facing`) and kept in the log.
pub const OTHER_SITE: &str = "this calendar is on a server its account no longer uses";

/// Whether an address can only be reached across a wire the user owns.
///
/// Basic auth rides on every request, so cleartext http is a real exposure —
/// but only where the packets can be seen by someone else. This is therefore
/// an address test, not a preference: loopback, the RFC 1918 and RFC 4193
/// private ranges, link-local, and the names that cannot resolve outside a
/// LAN (`localhost`, mDNS `.local`, `.home.arpa`, and single-label hosts like
/// `nas`, which have no public TLD to be reached through).
///
/// Self-hosted Radicale is the case this exists for (issue #28): it ships
/// plain http on 5232, every other client on the box connects to it, and
/// refusing until the user fronts it with TLS is a wall rather than a
/// security control — the credential never leaves their own network.
///
/// Shared with WebCal feeds (`omacal-sync::webcal_feed`): feeds carry no
/// credentials but the same cleartext rule applies, so both refuse the same
/// literal (`NOT_PRIVATE_HTTP`).
pub fn is_private_host(host: &Host<&str>) -> bool {
    match host {
        Host::Ipv4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        // `is_unique_local` and `is_unicast_link_local` are still unstable, so
        // fc00::/7 and fe80::/10 are spelled out against the first group.
        Host::Ipv6(ip) => {
            ip.is_loopback()
                || (ip.segments()[0] & 0xfe00) == 0xfc00
                || (ip.segments()[0] & 0xffc0) == 0xfe80
        }
        Host::Domain(name) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            name == "localhost"
                || name.ends_with(".localhost")
                || name.ends_with(".local")
                || name.ends_with(".home.arpa")
                || !name.contains('.')
        }
    }
}

pub fn https_or_private(url: &Url) -> anyhow::Result<()> {
    if url.scheme() == "https" {
        return Ok(());
    }
    if url.scheme() == "http" && url.host().as_ref().is_some_and(is_private_host) {
        return Ok(());
    }
    // Deliberately interpolates nothing. The rejected URL may carry userinfo
    // (`http://user:password@host/`), and this string is allow-listed for
    // display in `errors::user_facing` — see `NOT_PRIVATE_HTTP` there.
    anyhow::bail!(NOT_PRIVATE_HTTP);
}

/// An unauthenticated HTTP client for public feed fetches (WebCal).
///
/// Separate from [`CalDavClient`]'s credentialed client on purpose: feeds
/// carry no credentials, so redirects may cross hosts (feeds commonly
/// redirect through CDNs); the CalDAV client follows same-host only.
/// The cleartext rule is identical — see [`https_or_private`].
pub fn anonymous_feed_client() -> anyhow::Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        // **Every hop is held to the cleartext rule, not only the first.** The
        // doc above promised "the cleartext rule is identical", but
        // `Policy::limited` followed any redirect at all, and `https_or_private`
        // ran only on the address the user typed — so an `https://` feed could
        // send the next request to plain `http://`, or at a loopback or LAN
        // address. For a feed that matters more than it would for most URLs:
        // a private "secret address in iCal format" *is* the credential.
        //
        // Cross-host hops are still followed (feeds commonly bounce through a
        // CDN), and the cap stays at five, matching `limited(5)`.
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() > 5 {
                attempt.error("too many redirects")
            } else if https_or_private(attempt.url()).is_err() {
                attempt.error(RedirectRefused)
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(anyhow::Error::from)
}

/// A redirect hop the cleartext rule refused.
///
/// A type rather than a string so the fetch can tell *this* apart from a
/// request that simply failed, and answer with [`NOT_PRIVATE_HTTP`] — the same
/// sentence a typed `http://` address gets — instead of reqwest's "error
/// following redirect for url (…)", which would read as a fault and carry the
/// address it refused.
#[derive(Debug)]
pub struct RedirectRefused;

impl std::fmt::Display for RedirectRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(NOT_PRIVATE_HTTP)
    }
}

impl std::error::Error for RedirectRefused {}

/// Whether `candidate` may receive the credentials given to `original`:
/// same host, or a sibling under the same registrable parent (last two
/// labels) — `caldav.icloud.com` → `p118-caldav.icloud.com`.
fn same_site(original: &Url, candidate: &Url) -> bool {
    let (Some(a), Some(b)) = (original.host_str(), candidate.host_str()) else {
        return false;
    };
    if a == b {
        return true;
    }
    let parent = |h: &str| {
        let labels: Vec<&str> = h.rsplitn(3, '.').collect();
        if labels.len() >= 2 { format!("{}.{}", labels[1], labels[0]) } else { h.to_string() }
    };
    parent(a) == parent(b)
}

const NS: &str = r#"xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:cs="http://calendarserver.org/ns/" xmlns:ic="http://apple.com/ns/ical/""#;
/// CardDAV's own namespace, alongside DAV's. Separate from [`NS`] because
/// only the address-book half speaks it, and a server that does not do
/// CardDAV at all should see no mention of it in a calendar request.
const CARD_NS: &str = r#"xmlns:d="DAV:" xmlns:card="urn:ietf:params:xml:ns:carddav""#;

/// How long one request may take, start to finish, before it is given up
/// on. Without one, a socket left half-open by a laptop's sleep or a proxy
/// that takes the request and never answers held the sync forever, and with
/// it every account after this one. Generous, because a REPORT over a large
/// calendar on a slow link is legitimately slow. Shortened under test, so a
/// test can watch it fire without waiting minutes.
const REQUEST_TIMEOUT: std::time::Duration =
    std::time::Duration::from_secs(if cfg!(test) { 2 } else { 120 });
/// Same-host redirects `request` follows before giving the answer back.
const MAX_REDIRECTS: u32 = 5;

/// The redirect statuses `request` follows, as reqwest did: never a 300 or
/// a 304 that happens to carry a `Location`.
fn is_redirect(status: StatusCode) -> bool {
    matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308)
}

/// Whether the credentials may follow a redirect from `from` to `to`: the
/// same host, held to the cleartext rule, and either the same scheme and
/// port, or an upgrade from http to https. reqwest, which followed these
/// before #235, dropped the credentials on any port change, so a downgrade to
/// plain http or a hop to another port on the same host is not followed.
fn may_follow(from: &Url, to: &Url) -> bool {
    let same_door = to.scheme() == from.scheme() && to.port_or_known_default() == from.port_or_known_default();
    let upgrade = from.scheme() == "http" && to.scheme() == "https";
    to.host_str() == from.host_str() && https_or_private(to).is_ok() && (same_door || upgrade)
}
/// How long the connection itself may take.
const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

impl CalDavClient {
    pub fn new(base_url: &str, username: &str, password: &str) -> anyhow::Result<Self> {
        let base = Url::parse(base_url.trim())?;
        https_or_private(&base)?;
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            // Redirects are followed by `request` itself, same host only, so
            // each hop can be signed for its own path (#235).
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            http,
            base,
            username: username.to_string(),
            password: password.to_string(),
            digest: std::sync::Mutex::new(None),
        })
    }

    /// The URL this client was built for.
    pub fn base_url(&self) -> &str {
        self.base.as_str()
    }

    /// Whether `url` is on this account's own site: the rule that decides
    /// which hosts may see its credentials ([`same_site`]), asked of an
    /// address that did not just come from the server.
    pub fn is_own_site(&self, url: &str) -> bool {
        Url::parse(url).is_ok_and(|u| same_site(&self.base, &u))
    }

    /// Resolves an href from a multistatus against `context`, refusing hosts
    /// outside the original site.
    fn resolve(&self, context: &Url, href: &str) -> anyhow::Result<Url> {
        let joined = context.join(href.trim())?;
        https_or_private(&joined)?;
        if !same_site(&self.base, &joined) {
            anyhow::bail!("server pointed outside its own site: {joined}");
        }
        Ok(joined)
    }

    async fn request(
        &self,
        method: &str,
        url: &Url,
        depth: Option<&str>,
        content_type: &str,
        body: String,
        extra: &[(&str, &str)],
    ) -> Result<(StatusCode, String, Option<String>), CalDavError> {
        let mut m = Method::from_bytes(method.as_bytes()).map_err(anyhow::Error::from)?;
        let mut target = url.clone();
        let mut body = body;
        let mut hops = 0;
        // Redirects are followed here, not by reqwest, so each hop is signed
        // for its own path (#235): a Digest signature names the path, and
        // one forwarded to another path is refused by a strict server. Same
        // host only, five hops, and every hop held to the cleartext rule.
        let resp = loop {
            let resp = self.send_signed(&m, &target, depth, content_type, &body, extra).await?;
            if is_redirect(resp.status()) && hops < MAX_REDIRECTS {
                // UTF-8, not `to_str`: a principal can be `/principals/jörg/`.
                let next = resp.headers().get(reqwest::header::LOCATION)
                    .and_then(|v| std::str::from_utf8(v.as_bytes()).ok())
                    .and_then(|loc| target.join(loc).ok());
                if let Some(next) = next.filter(|n| may_follow(&target, n)) {
                    // 303 asks for a GET of the new address, as reqwest did.
                    if resp.status() == StatusCode::SEE_OTHER {
                        m = Method::GET;
                        body = String::new();
                    }
                    target = next;
                    hops += 1;
                    continue;
                }
            }
            break resp;
        };
        let status = resp.status();
        if status == StatusCode::UNAUTHORIZED {
            return Err(CalDavError::Unauthorized);
        }
        if status == StatusCode::FORBIDDEN {
            return Err(CalDavError::Forbidden);
        }
        if status == StatusCode::PRECONDITION_FAILED {
            return Err(CalDavError::PreconditionFailed);
        }
        let etag = resp
            .headers()
            .get("ETag")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let text = resp.text().await.map_err(anyhow::Error::from)?;
        Ok((status, text, etag))
    }

    /// One request to one address: Basic, or signed with the Digest
    /// challenge kept from earlier, and a 401's Digest challenge answered
    /// once (#235). A signed request is answered again only when the server
    /// moved to a new nonce (stale, or simply a fresh one); the same nonce
    /// refused twice is the password.
    async fn send_signed(
        &self,
        m: &Method,
        url: &Url,
        depth: Option<&str>,
        content_type: &str,
        body: &str,
        extra: &[(&str, &str)],
    ) -> Result<reqwest::Response, CalDavError> {
        // The one place the password is sent from, so the one place that asks
        // whose server this is. An address the server just gave was checked
        // when it was resolved; a stored one was not. Accounts are keyed by
        // email, so the same email reconnected to another server left the old
        // server's calendars on the account, and the old server was sent the
        // new password on every sync.
        if !same_site(&self.base, url) {
            return Err(anyhow::anyhow!(OTHER_SITE).into());
        }
        // The request target a Digest signature covers: path and query, as sent.
        let uri = &url[url::Position::BeforePath..url::Position::AfterQuery];
        let build = |authorization: Option<String>| {
            let mut req = self.http.request(m.clone(), url.clone()).header("Content-Type", content_type);
            req = match authorization {
                Some(digest) => req.header(reqwest::header::AUTHORIZATION, digest),
                None => req.basic_auth(&self.username, Some(&self.password)),
            };
            if let Some(d) = depth {
                req = req.header("Depth", d);
            }
            for (k, v) in extra {
                req = req.header(*k, *v);
            }
            req.body(body.to_string())
        };
        let signed = self.sign_with_kept(m.as_str(), uri);
        let sent_nonce = signed.as_ref().map(|(_, nonce)| nonce.clone());
        let resp = build(signed.map(|(auth, _)| auth)).send().await.map_err(anyhow::Error::from)?;
        if resp.status() != StatusCode::UNAUTHORIZED {
            return Ok(resp);
        }
        // Bytes, not `to_str`: that refuses anything past ASCII, and a realm
        // can be "Baïkal".
        let offered: Vec<String> = resp.headers().get_all(reqwest::header::WWW_AUTHENTICATE).iter()
            .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
            .collect();
        let Some(mut challenge) = crate::digest::Challenge::from_headers(offered.iter().map(String::as_str)) else {
            return Ok(resp);
        };
        if sent_nonce.as_deref() == Some(challenge.nonce.as_str()) && !challenge.stale {
            return Ok(resp);
        }
        let auth = challenge.authorization(&self.username, &self.password, m.as_str(), uri, &crate::digest::cnonce());
        let retry = build(Some(auth)).send().await.map_err(anyhow::Error::from)?;
        // Kept only once it worked: a Digest challenge from one endpoint that
        // then refuses must not switch an account that works with Basic over
        // to Digest for every request after it.
        if retry.status() != StatusCode::UNAUTHORIZED {
            *self.digest.lock().unwrap_or_else(|e| e.into_inner()) = Some(challenge);
        }
        Ok(retry)
    }

    /// The Digest `Authorization` for one request, signed with the challenge
    /// kept from earlier, and the nonce it used. `None` while the server has
    /// asked for nothing but Basic.
    fn sign_with_kept(&self, method: &str, uri: &str) -> Option<(String, String)> {
        let mut kept = self.digest.lock().unwrap_or_else(|e| e.into_inner());
        let challenge = kept.as_mut()?;
        let auth = challenge.authorization(&self.username, &self.password, method, uri, &crate::digest::cnonce());
        Some((auth, challenge.nonce.clone()))
    }

    async fn propfind(&self, url: &Url, depth: &str, body: String) -> Result<String, CalDavError> {
        let (status, text, _) = self
            .request("PROPFIND", url, Some(depth), "application/xml; charset=utf-8", body, &[])
            .await?;
        if !status.is_success() {
            return Err(CalDavError::Http(status));
        }
        Ok(text)
    }

    /// Walks well-known → principal → calendar home → collections. Also the
    /// credential check: a wrong password fails here as `Unauthorized`.
    pub async fn discover(&self) -> Result<Vec<DiscoveredCalendar>, CalDavError> {
        // Principal. Try the given URL first; a server that answers the
        // well-known path with the principal directly also lands here.
        let body = format!(
            r#"<?xml version="1.0"?><d:propfind {NS}><d:prop><d:current-user-principal/></d:prop></d:propfind>"#
        );
        let text = match self.propfind(&self.base, "0", body.clone()).await {
            Ok(t) => t,
            Err(CalDavError::Http(_)) => {
                let wk = self.base.join("/.well-known/caldav").map_err(anyhow::Error::from)?;
                self.propfind(&wk, "0", body).await?
            }
            Err(e) => return Err(e),
        };
        let principal_href = first_href_prop(&text, "current-user-principal")
            .ok_or_else(|| anyhow::anyhow!("no current-user-principal in discovery answer"))?;
        let principal = self.resolve(&self.base, &principal_href)?;

        // Calendar home.
        let body = format!(
            r#"<?xml version="1.0"?><d:propfind {NS}><d:prop><c:calendar-home-set/></d:prop></d:propfind>"#
        );
        let text = self.propfind(&principal, "0", body).await?;
        let home_href = first_href_prop(&text, "calendar-home-set")
            .ok_or_else(|| anyhow::anyhow!("no calendar-home-set on the principal"))?;
        let home = self.resolve(&principal, &home_href)?;

        // The collections themselves.
        let body = format!(
            r#"<?xml version="1.0"?><d:propfind {NS}><d:prop>
                 <d:resourcetype/><d:displayname/><cs:getctag/>
                 <c:supported-calendar-component-set/><ic:calendar-color/><c:calendar-timezone/>
                 <d:current-user-privilege-set/>
               </d:prop></d:propfind>"#
        );
        let text = self.propfind(&home, "1", body).await?;
        let mut out = Vec::new();
        for entry in parse_collections(&text) {
            let url = match self.resolve(&home, &entry.href) {
                Ok(u) => u,
                Err(e) => {
                    tracing::warn!(%e, "skipping a collection with an unusable href");
                    continue;
                }
            };
            out.push(DiscoveredCalendar {
                url: url.to_string(),
                display_name: entry.display_name,
                color: entry.color,
                ctag: entry.ctag,
                supports_events: entry.supports_events,
                supports_tasks: entry.supports_tasks,
                read_only: entry.read_only,
                timezone: entry.timezone,
            });
        }
        Ok(out)
    }

    /// The address books this account can read (#126, RFC 6352).
    ///
    /// The same walk as [`Self::discover`] with one property changed:
    /// `addressbook-home-set` instead of the calendar's. A server with no
    /// CardDAV at all answers without the property, which is an empty list
    /// here rather than an error — plenty of CalDAV servers have no address
    /// books, and that is not a fault to report to anybody.
    pub async fn discover_address_books(&self) -> Result<Vec<DiscoveredAddressBook>, CalDavError> {
        let body = format!(
            r#"<?xml version="1.0"?><d:propfind {CARD_NS}><d:prop><d:current-user-principal/></d:prop></d:propfind>"#
        );
        let text = match self.propfind(&self.base, "0", body.clone()).await {
            Ok(t) => t,
            Err(CalDavError::Http(_)) => {
                let wk = self.base.join("/.well-known/carddav").map_err(anyhow::Error::from)?;
                self.propfind(&wk, "0", body).await?
            }
            Err(e) => return Err(e),
        };
        let Some(principal_href) = first_href_prop(&text, "current-user-principal") else {
            return Ok(Vec::new());
        };
        let principal = self.resolve(&self.base, &principal_href)?;

        let body = format!(
            r#"<?xml version="1.0"?><d:propfind {CARD_NS}><d:prop><card:addressbook-home-set/></d:prop></d:propfind>"#
        );
        let text = self.propfind(&principal, "0", body).await?;
        let Some(home_href) = first_href_prop(&text, "addressbook-home-set") else {
            return Ok(Vec::new());
        };
        let home = self.resolve(&principal, &home_href)?;

        let body = format!(
            r#"<?xml version="1.0"?><d:propfind {CARD_NS}><d:prop>
                 <d:resourcetype/><d:displayname/>
               </d:prop></d:propfind>"#
        );
        let text = self.propfind(&home, "1", body).await?;
        let mut out = Vec::new();
        for entry in parse_address_books(&text) {
            match self.resolve(&home, &entry.href) {
                Ok(url) => out.push(DiscoveredAddressBook {
                    url: url.to_string(),
                    display_name: entry.display_name,
                }),
                Err(e) => tracing::warn!(%e, "skipping an address book with an unusable href"),
            }
        }
        Ok(out)
    }

    /// Every card in an address book, as `(href, vCard)` pairs.
    ///
    /// `addressbook-query` with no filter is "all of them", which is what a
    /// suggestion list wants; the cards themselves come back in the same
    /// answer, so there is no second round trip per contact. A server that
    /// refuses the REPORT (some allow only PROPFIND) leaves an empty list
    /// rather than a failure: contacts are a convenience, and the calendar
    /// this account exists for must sync either way.
    pub async fn cards(&self, address_book_url: &str) -> Result<Vec<Resource>, CalDavError> {
        let url = Url::parse(address_book_url).map_err(anyhow::Error::from)?;
        let body = format!(
            r#"<?xml version="1.0"?><card:addressbook-query {CARD_NS}>
                 <d:prop><d:getetag/><card:address-data/></d:prop>
               </card:addressbook-query>"#
        );
        let (status, text, _) = self
            .request("REPORT", &url, Some("1"), "application/xml; charset=utf-8", body, &[])
            .await?;
        if !status.is_success() {
            return Err(CalDavError::Http(status));
        }
        let mut out = Vec::new();
        for r in parse_cards_multistatus(&text) {
            match self.resolve(&url, &r.href) {
                Ok(abs) => out.push(Resource { url: abs.to_string(), etag: r.etag, ics: r.ics }),
                Err(e) => tracing::warn!(%e, "skipping a card with an unusable href"),
            }
        }
        Ok(out)
    }

    /// The collection's current ctag — the cheap "anything changed?" probe.
    pub async fn ctag(&self, collection_url: &str) -> Result<Option<String>, CalDavError> {
        let url = Url::parse(collection_url).map_err(anyhow::Error::from)?;
        let body = format!(
            r#"<?xml version="1.0"?><d:propfind {NS}><d:prop><cs:getctag/></d:prop></d:propfind>"#
        );
        let text = self.propfind(&url, "0", body).await?;
        Ok(first_text_prop(&text, "getctag"))
    }

    async fn report(&self, url: &Url, body: String) -> Result<Vec<Resource>, CalDavError> {
        let (status, text, _) = self
            .request("REPORT", url, Some("1"), "application/xml; charset=utf-8", body, &[])
            .await?;
        if !status.is_success() {
            return Err(CalDavError::Http(status));
        }
        let mut out = Vec::new();
        for r in parse_resources(&text) {
            match self.resolve(url, &r.href) {
                Ok(abs) => out.push(Resource { url: abs.to_string(), etag: r.etag, ics: r.ics }),
                Err(e) => tracing::warn!(%e, "skipping a resource with an unusable href"),
            }
        }
        Ok(out)
    }

    /// Every VEVENT resource overlapping the window. The server expands
    /// nothing — a recurring series whose occurrences touch the window comes
    /// back as its master resource, which is exactly what the store wants.
    pub async fn events_in_window(
        &self,
        collection_url: &str,
        start_ms: i64,
        end_ms: i64,
    ) -> Result<Vec<Resource>, CalDavError> {
        let url = Url::parse(collection_url).map_err(anyhow::Error::from)?;
        let body = format!(
            r#"<?xml version="1.0"?><c:calendar-query {NS}><d:prop><d:getetag/><c:calendar-data/></d:prop>
               <c:filter><c:comp-filter name="VCALENDAR"><c:comp-filter name="VEVENT">
               <c:time-range start="{}" end="{}"/>
               </c:comp-filter></c:comp-filter></c:filter></c:calendar-query>"#,
            utc_stamp(start_ms),
            utc_stamp(end_ms),
        );
        self.report(&url, body).await
    }

    /// Every VTODO resource in the collection. No time filter: task lists
    /// are human-scale, and a due-date filter would hide undated tasks.
    pub async fn todos(&self, collection_url: &str) -> Result<Vec<Resource>, CalDavError> {
        let url = Url::parse(collection_url).map_err(anyhow::Error::from)?;
        let body = format!(
            r#"<?xml version="1.0"?><c:calendar-query {NS}><d:prop><d:getetag/><c:calendar-data/></d:prop>
               <c:filter><c:comp-filter name="VCALENDAR"><c:comp-filter name="VTODO"/>
               </c:comp-filter></c:filter></c:calendar-query>"#
        );
        self.report(&url, body).await
    }

    /// Writes a resource. `etag: None` means create (`If-None-Match: *`, so
    /// a UID collision fails loudly instead of overwriting); `Some` guards an
    /// update. Returns the new etag when the server sends one — iCloud often
    /// does not, and the next sync reconciles.
    pub async fn put(
        &self,
        resource_url: &str,
        ics: &str,
        etag: Option<&str>,
    ) -> Result<Option<String>, CalDavError> {
        let guard: (&str, &str) = match etag {
            Some(t) => ("If-Match", t),
            None => ("If-None-Match", "*"),
        };
        self.put_with(resource_url, ics, &[guard]).await
    }

    /// Overwrites a resource that exists but whose etag is not known — the
    /// row of a server that answered an earlier PUT without one. Neither
    /// guard fits: `If-None-Match: *` is a create and fails with 412 on
    /// every such write, and there is no etag to match.
    pub async fn put_unguarded(&self, resource_url: &str, ics: &str) -> Result<Option<String>, CalDavError> {
        self.put_with(resource_url, ics, &[]).await
    }

    async fn put_with(
        &self,
        resource_url: &str,
        ics: &str,
        guard: &[(&str, &str)],
    ) -> Result<Option<String>, CalDavError> {
        let url = Url::parse(resource_url).map_err(anyhow::Error::from)?;
        https_or_private(&url).map_err(CalDavError::Other)?;
        let (status, _, new_etag) = self
            .request("PUT", &url, None, "text/calendar; charset=utf-8", ics.to_string(), guard)
            .await?;
        if !status.is_success() {
            return Err(CalDavError::Http(status));
        }
        Ok(new_etag)
    }

    /// A resource's current etag, asked with a depth-0 PROPFIND: what a
    /// write reads back when the server answered its PUT without one, so the
    /// next write can be guarded again.
    pub async fn etag_of(&self, resource_url: &str) -> Result<Option<String>, CalDavError> {
        let url = Url::parse(resource_url).map_err(anyhow::Error::from)?;
        https_or_private(&url).map_err(CalDavError::Other)?;
        let body = format!(
            r#"<?xml version="1.0"?><d:propfind {NS}><d:prop><d:getetag/></d:prop></d:propfind>"#
        );
        let xml = self.propfind(&url, "0", body).await?;
        let Ok(doc) = roxmltree::Document::parse(&xml) else { return Ok(None) };
        Ok(doc
            .descendants()
            .find(|n| n.is_element() && local(n.tag_name()) == "getetag")
            .and_then(|n| n.text())
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string))
    }

    /// Deletes a resource, etag-guarded when one is known.
    pub async fn delete(&self, resource_url: &str, etag: Option<&str>) -> Result<(), CalDavError> {
        let url = Url::parse(resource_url).map_err(anyhow::Error::from)?;
        let extra: Vec<(&str, &str)> = etag.map(|t| ("If-Match", t)).into_iter().collect();
        let (status, _, _) = self
            .request("DELETE", &url, None, "text/plain", String::new(), &extra)
            .await?;
        // 404 on delete: already gone, which is what deleting wanted.
        if !status.is_success() && status != StatusCode::NOT_FOUND {
            return Err(CalDavError::Http(status));
        }
        Ok(())
    }
}

fn utc_stamp(ms: i64) -> String {
    let z = jiff::Timestamp::from_millisecond(ms)
        .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
        .to_zoned(jiff::tz::TimeZone::UTC);
    format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
        z.year(), z.month(), z.day(), z.hour(), z.minute(), z.second()
    )
}

// --- multistatus parsing -----------------------------------------------------

fn local(name: roxmltree::ExpandedName) -> String {
    name.name().to_ascii_lowercase()
}

/// The first `<href>` nested under a prop with local name `prop_local`,
/// anywhere in the document — the shape both principal and home-set answers
/// share.
fn first_href_prop(xml: &str, prop_local: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    for node in doc.descendants() {
        if node.is_element() && local(node.tag_name()) == prop_local {
            for h in node.descendants() {
                if h.is_element() && local(h.tag_name()) == "href" {
                    let t = h.text().unwrap_or("").trim();
                    if !t.is_empty() {
                        return Some(t.to_string());
                    }
                }
            }
        }
    }
    None
}

fn first_text_prop(xml: &str, prop_local: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    for node in doc.descendants() {
        if node.is_element() && local(node.tag_name()) == prop_local {
            let t = node.text().unwrap_or("").trim();
            if !t.is_empty() {
                return Some(t.to_string());
            }
        }
    }
    None
}

struct CollectionEntry {
    href: String,
    display_name: String,
    color: Option<String>,
    ctag: Option<String>,
    supports_events: bool,
    supports_tasks: bool,
    read_only: bool,
    timezone: Option<String>,
}

/// Whether `node` sits in a `propstat` whose status is not a success.
///
/// RFC 4918 §9.1: a PROPFIND answers each property it was asked for, and the
/// ones it cannot return come back empty in a `propstat` of their own whose
/// status says why (404, 403). Only a 2xx block describes the collection. A
/// block with no status at all is read, since a server that omits it is not
/// saying the property failed.
fn in_failed_propstat(node: &roxmltree::Node) -> bool {
    let Some(propstat) = node.ancestors().find(|a| a.is_element() && local(a.tag_name()) == "propstat") else {
        return false;
    };
    propstat
        .children()
        .find(|c| c.is_element() && local(c.tag_name()) == "status")
        .and_then(|s| s.text())
        .and_then(|t| t.split_whitespace().nth(1))
        .is_some_and(|code| !code.starts_with('2'))
}

fn parse_collections(xml: &str) -> Vec<CollectionEntry> {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for resp in doc.descendants().filter(|n| n.is_element() && local(n.tag_name()) == "response") {
        let href = resp
            .children()
            .find(|n| n.is_element() && local(n.tag_name()) == "href")
            .and_then(|n| n.text())
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        if href.is_empty() {
            continue;
        }
        let mut is_calendar = false;
        let mut display_name = String::new();
        let mut color = None;
        let mut ctag = None;
        let mut comps: Vec<String> = Vec::new();
        let mut saw_comp_set = false;
        let mut saw_privileges = false;
        let mut can_write = false;
        let mut timezone = None;
        for node in resp.descendants().filter(|n| n.is_element() && !in_failed_propstat(n)) {
            match local(node.tag_name()).as_str() {
                "resourcetype" => {
                    is_calendar = node
                        .children()
                        .any(|c| c.is_element() && local(c.tag_name()) == "calendar");
                }
                "displayname" => display_name = node.text().unwrap_or("").trim().to_string(),
                "calendar-color" => {
                    // Apple sends #RRGGBBAA; the store draws #rrggbb.
                    let raw = node.text().unwrap_or("").trim().to_string();
                    if raw.len() >= 7 && raw.starts_with('#') {
                        color = Some(raw[..7].to_ascii_lowercase());
                    }
                }
                "getctag" => {
                    let t = node.text().unwrap_or("").trim();
                    if !t.is_empty() {
                        ctag = Some(t.to_string());
                    }
                }
                "supported-calendar-component-set" => {
                    saw_comp_set = true;
                    for c in node.children().filter(|c| c.is_element() && local(c.tag_name()) == "comp") {
                        if let Some(name) = c.attribute("name") {
                            comps.push(name.to_ascii_uppercase());
                        }
                    }
                }
                "calendar-timezone" => {
                    // The value is a whole VTIMEZONE; its TZID is the answer.
                    timezone = node
                        .text()
                        .unwrap_or("")
                        .lines()
                        .find_map(|l| l.trim().strip_prefix("TZID:"))
                        .map(|t| t.trim().to_string())
                        .filter(|t| !t.is_empty());
                }
                "current-user-privilege-set" => {
                    saw_privileges = true;
                    can_write |= node
                        .descendants()
                        .any(|p| p.is_element() && matches!(local(p.tag_name()).as_str(), "write" | "write-content" | "all"));
                }
                _ => {}
            }
        }
        if !is_calendar {
            continue;
        }
        // A server that does not publish the component set gets the RFC
        // default reading: a calendar collection may hold anything.
        let supports_events = !saw_comp_set || comps.iter().any(|c| c == "VEVENT");
        let supports_tasks = !saw_comp_set || comps.iter().any(|c| c == "VTODO");
        if display_name.is_empty() {
            display_name = href.trim_end_matches('/').rsplit('/').next().unwrap_or("Calendar").to_string();
        }
        out.push(CollectionEntry {
            href,
            display_name,
            color,
            ctag,
            supports_events,
            supports_tasks,
            read_only: saw_privileges && !can_write,
            timezone,
        });
    }
    out
}

struct RawResource {
    href: String,
    etag: Option<String>,
    ics: String,
}

/// An address book from the home set: a collection whose `resourcetype`
/// carries CardDAV's `addressbook`.
fn parse_address_books(xml: &str) -> Vec<AddressBookEntry> {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for resp in doc.descendants().filter(|n| n.is_element() && local(n.tag_name()) == "response") {
        let href = resp
            .children()
            .find(|n| n.is_element() && local(n.tag_name()) == "href")
            .and_then(|n| n.text())
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let mut is_book = false;
        let mut display_name = None;
        for node in resp.descendants().filter(|n| n.is_element()) {
            match local(node.tag_name()).as_str() {
                "addressbook" => is_book = true,
                "displayname" => {
                    display_name = node.text().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
                }
                _ => {}
            }
        }
        if is_book && !href.is_empty() {
            out.push(AddressBookEntry { href, display_name });
        }
    }
    out
}

/// [`parse_resources`] for cards: the payload element is `address-data`
/// rather than `calendar-data`, and everything else is the same multistatus.
fn parse_cards_multistatus(xml: &str) -> Vec<RawResource> {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for resp in doc.descendants().filter(|n| n.is_element() && local(n.tag_name()) == "response") {
        let href = resp
            .children()
            .find(|n| n.is_element() && local(n.tag_name()) == "href")
            .and_then(|n| n.text())
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let mut etag = None;
        let mut card = String::new();
        for node in resp.descendants().filter(|n| n.is_element()) {
            match local(node.tag_name()).as_str() {
                "getetag" => etag = node.text().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string),
                "address-data" => card = node.text().unwrap_or("").to_string(),
                _ => {}
            }
        }
        if !href.is_empty() && !card.trim().is_empty() {
            out.push(RawResource { href, etag, ics: card });
        }
    }
    out
}

fn parse_resources(xml: &str) -> Vec<RawResource> {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for resp in doc.descendants().filter(|n| n.is_element() && local(n.tag_name()) == "response") {
        let href = resp
            .children()
            .find(|n| n.is_element() && local(n.tag_name()) == "href")
            .and_then(|n| n.text())
            .map(str::trim)
            .unwrap_or("")
            .to_string();
        let mut etag = None;
        let mut ics = String::new();
        for node in resp.descendants().filter(|n| n.is_element()) {
            match local(node.tag_name()).as_str() {
                "getetag" => etag = node.text().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string),
                "calendar-data" => ics = node.text().unwrap_or("").to_string(),
                _ => {}
            }
        }
        if !href.is_empty() && !ics.trim().is_empty() {
            out.push(RawResource { href, etag, ics });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    /// A server that takes the request and never answers (a half-open socket
    /// after sleep, a proxy that hangs) is given up on, so one stalled
    /// account cannot stall every sync after it. The timeout is shortened
    /// under test; the server here is slower than it.
    #[tokio::test]
    async fn a_server_that_never_answers_is_given_up_on() {
        let server = MockServer::start().await;
        Mock::given(method("PROPFIND"))
            .respond_with(ResponseTemplate::new(207).set_delay(std::time::Duration::from_secs(5)))
            .mount(&server).await;
        let client = CalDavClient::new(&server.uri(), "u", "p").unwrap();
        let started = std::time::Instant::now();
        assert!(client.ctag(&format!("{}/cal/", server.uri())).await.is_err());
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "gave up before the server answered");
    }

    #[test]
    fn only_same_site_hosts_may_see_credentials() {
        let base = Url::parse("https://caldav.icloud.com/").unwrap();
        let ok = Url::parse("https://p118-caldav.icloud.com/123/principal/").unwrap();
        let bad = Url::parse("https://caldav.evil.com/").unwrap();
        assert!(same_site(&base, &ok));
        assert!(!same_site(&base, &bad));
    }

    /// The same email connected to another server: the old server's addresses
    /// are still stored, and none of the requests made from a stored address
    /// may reach it. `localhost` and `127.0.0.1` are two sites by the rule and
    /// one machine in fact, so a request let through would arrive and be seen.
    #[tokio::test]
    async fn a_stored_address_on_another_site_is_not_sent_the_password() {
        use wiremock::matchers::any;
        let old = MockServer::start().await;
        Mock::given(any()).respond_with(ResponseTemplate::new(207)).mount(&old).await;
        let client = CalDavClient::new("http://localhost:1/", "u", "new-password").unwrap();
        let cal = format!("{}/cal/", old.uri());
        let item = format!("{cal}a.ics");

        let refused = |what: &str, r: Result<(), CalDavError>| match r {
            Err(CalDavError::Other(e)) => assert_eq!(e.to_string(), OTHER_SITE, "{what}"),
            other => panic!("{what}: {other:?}"),
        };
        refused("ctag", client.ctag(&cal).await.map(drop));
        refused("events", client.events_in_window(&cal, 0, 1).await.map(drop));
        refused("todos", client.todos(&cal).await.map(drop));
        refused("cards", client.cards(&cal).await.map(drop));
        refused("etag", client.etag_of(&item).await.map(drop));
        refused("create", client.put(&item, "x", None).await.map(drop));
        refused("update", client.put(&item, "x", Some("e")).await.map(drop));
        refused("unguarded", client.put_unguarded(&item, "x").await.map(drop));
        refused("delete", client.delete(&item, None).await);

        assert_eq!(old.received_requests().await.unwrap().len(), 0, "nothing reached the old server");
    }

    /// The other half: iCloud serves an account's calendars from a partition
    /// host, not the address it was connected at, and those are its own.
    #[test]
    fn an_accounts_partition_host_is_its_own_site() {
        let client = CalDavClient::new(crate::ICLOUD_BASE, "u", "p").unwrap();
        assert!(client.is_own_site("https://p118-caldav.icloud.com/17/calendars/work/"));
        assert!(!client.is_own_site("https://caldav.old.example/17/calendars/work/"));
        assert!(!client.is_own_site("not an address"));
    }

    #[test]
    fn plain_http_is_refused_on_the_open_internet() {
        assert!(CalDavClient::new("http://cal.example.com/", "u", "p").is_err());
        assert!(CalDavClient::new("https://cal.example.com/", "u", "p").is_ok());
    }

    /// Issue #28. A self-hosted server is named by LAN address or LAN name,
    /// and Radicale's own default is plain http on 5232 — every one of these
    /// keeps the credential on a wire the user already owns.
    #[test]
    fn plain_http_is_accepted_on_the_users_own_network() {
        for url in [
            "http://localhost:5232/",
            "http://127.0.0.1:5232/",
            "http://[::1]:5232/",
            "http://192.168.1.20:5232/",
            "http://10.0.0.4:5232/",
            "http://172.16.3.9:5232/",
            "http://169.254.7.7:5232/",
            "http://[fd00::1]:5232/",
            "http://[fe80::1]:5232/",
            "http://nas:5232/",
            "http://radicale.local:5232/",
            "http://dav.home.arpa:5232/",
        ] {
            assert!(CalDavClient::new(url, "u", "p").is_ok(), "refused {url}");
        }
    }

    /// The test is the address, not the spelling: a public host that merely
    /// reads as private is still public, and `192.168.1.20.example.com`
    /// resolves to whatever its owner wants.
    #[test]
    fn a_public_host_that_reads_as_private_is_still_refused() {
        for url in [
            "http://192.168.1.20.example.com/",
            "http://localhost.example.com/",
            "http://cal.notlocal/",
            "http://8.8.8.8/",
        ] {
            assert!(CalDavClient::new(url, "u", "p").is_err(), "accepted {url}");
        }
    }

    /// The refusal is shown to the user verbatim (it is allow-listed in
    /// `errors::user_facing`), so it must never quote the address back — a
    /// pasted URL can carry the password in its userinfo.
    #[test]
    fn the_scheme_refusal_does_not_repeat_the_address_back() {
        // `.err().expect(..)` rather than `expect_err`: `CalDavClient` holds a
        // password and deliberately has no `Debug`.
        let err = CalDavClient::new("http://someone:hunter2@cal.example.com/", "u", "p")
            .err()
            .expect("a public http address must be refused");
        let shown = err.to_string();
        assert_eq!(shown, NOT_PRIVATE_HTTP);
        assert!(!shown.contains("hunter2"), "userinfo leaked: {shown}");
    }

    const PRINCIPAL: &str = r#"<?xml version="1.0"?>
      <d:multistatus xmlns:d="DAV:"><d:response><d:href>/</d:href><d:propstat><d:prop>
      <d:current-user-principal><d:href>/principals/p/</d:href></d:current-user-principal>
      </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;

    const HOME: &str = r#"<?xml version="1.0"?>
      <d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response>
      <d:href>/principals/p/</d:href><d:propstat><d:prop>
      <c:calendar-home-set><d:href>/cals/p/</d:href></c:calendar-home-set>
      </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;

    const COLLECTIONS: &str = r#"<?xml version="1.0"?>
      <d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"
                     xmlns:cs="http://calendarserver.org/ns/" xmlns:ic="http://apple.com/ns/ical/">
      <d:response><d:href>/cals/p/</d:href><d:propstat><d:prop>
        <d:resourcetype><d:collection/></d:resourcetype></d:prop>
        <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
      <d:response><d:href>/cals/p/work/</d:href><d:propstat><d:prop>
        <d:resourcetype><d:collection/><c:calendar/></d:resourcetype>
        <d:displayname>Work</d:displayname>
        <ic:calendar-color>#FF2968FF</ic:calendar-color>
        <cs:getctag>ctag-1</cs:getctag>
        <c:supported-calendar-component-set><c:comp name="VEVENT"/></c:supported-calendar-component-set>
        <d:current-user-privilege-set><d:privilege><d:write/></d:privilege></d:current-user-privilege-set>
        </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
      <d:response><d:href>/cals/p/chores/</d:href><d:propstat><d:prop>
        <d:resourcetype><d:collection/><c:calendar/></d:resourcetype>
        <d:displayname>Chores</d:displayname>
        <c:supported-calendar-component-set><c:comp name="VTODO"/></c:supported-calendar-component-set>
        <d:current-user-privilege-set><d:privilege><d:read/></d:privilege></d:current-user-privilege-set>
        </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
      </d:multistatus>"#;

    #[tokio::test]
    async fn discovery_walks_principal_home_and_collections() {
        let server = MockServer::start().await;
        Mock::given(method("PROPFIND")).and(path("/"))
            .respond_with(ResponseTemplate::new(207).set_body_raw(PRINCIPAL, "application/xml"))
            .mount(&server).await;
        Mock::given(method("PROPFIND")).and(path("/principals/p/"))
            .respond_with(ResponseTemplate::new(207).set_body_raw(HOME, "application/xml"))
            .mount(&server).await;
        Mock::given(method("PROPFIND")).and(path("/cals/p/"))
            .respond_with(ResponseTemplate::new(207).set_body_raw(COLLECTIONS, "application/xml"))
            .mount(&server).await;

        let client = CalDavClient::new(&server.uri(), "user", "pass").unwrap();
        let cals = client.discover().await.unwrap();
        assert_eq!(cals.len(), 2, "the home collection itself is not a calendar");

        let work = &cals[0];
        assert_eq!(work.display_name, "Work");
        assert_eq!(work.color.as_deref(), Some("#ff2968"), "#RRGGBBAA trimmed and lowered");
        assert_eq!(work.ctag.as_deref(), Some("ctag-1"));
        assert!(work.supports_events && !work.supports_tasks);
        assert!(!work.read_only);

        let chores = &cals[1];
        assert!(chores.supports_tasks && !chores.supports_events);
        assert!(chores.read_only, "a read privilege alone means read-only");
    }

    /// The CardDAV walk (#126), which is the calendar's with one property
    /// changed. The home holds the collection itself and one address book;
    /// only the book comes back.
    #[tokio::test]
    async fn address_book_discovery_walks_principal_home_and_books() {
        const CARD_HOME: &str = r#"<?xml version="1.0"?>
          <d:multistatus xmlns:d="DAV:" xmlns:card="urn:ietf:params:xml:ns:carddav">
          <d:response><d:href>/principals/p/</d:href><d:propstat><d:prop>
            <card:addressbook-home-set><d:href>/cards/p/</d:href></card:addressbook-home-set>
          </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;
        const BOOKS: &str = r#"<?xml version="1.0"?>
          <d:multistatus xmlns:d="DAV:" xmlns:card="urn:ietf:params:xml:ns:carddav">
          <d:response><d:href>/cards/p/</d:href><d:propstat><d:prop>
            <d:resourcetype><d:collection/></d:resourcetype><d:displayname>home</d:displayname>
          </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
          <d:response><d:href>/cards/p/contacts/</d:href><d:propstat><d:prop>
            <d:resourcetype><d:collection/><card:addressbook/></d:resourcetype>
            <d:displayname>Contacts</d:displayname>
          </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
          </d:multistatus>"#;
        let server = MockServer::start().await;
        Mock::given(method("PROPFIND")).and(path("/"))
            .respond_with(ResponseTemplate::new(207).set_body_raw(PRINCIPAL, "application/xml"))
            .mount(&server).await;
        Mock::given(method("PROPFIND")).and(path("/principals/p/"))
            .respond_with(ResponseTemplate::new(207).set_body_raw(CARD_HOME, "application/xml"))
            .mount(&server).await;
        Mock::given(method("PROPFIND")).and(path("/cards/p/"))
            .respond_with(ResponseTemplate::new(207).set_body_raw(BOOKS, "application/xml"))
            .mount(&server).await;

        let client = CalDavClient::new(&server.uri(), "user", "pass").unwrap();
        let books = client.discover_address_books().await.unwrap();
        assert_eq!(books.len(), 1, "the home collection itself is not an address book");
        assert_eq!(books[0].display_name.as_deref(), Some("Contacts"));
        assert!(books[0].url.ends_with("/cards/p/contacts/"));
    }

    /// **A server with no CardDAV is not a failure.** Plenty of CalDAV
    /// servers have no address books, and the calendar this account exists
    /// for must sync regardless.
    #[tokio::test]
    async fn a_server_without_address_books_answers_with_none() {
        const NO_HOME: &str = r#"<?xml version="1.0"?>
          <d:multistatus xmlns:d="DAV:"><d:response><d:href>/principals/p/</d:href>
          <d:propstat><d:prop/><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat>
          </d:response></d:multistatus>"#;
        let server = MockServer::start().await;
        Mock::given(method("PROPFIND")).and(path("/"))
            .respond_with(ResponseTemplate::new(207).set_body_raw(PRINCIPAL, "application/xml"))
            .mount(&server).await;
        Mock::given(method("PROPFIND")).and(path("/principals/p/"))
            .respond_with(ResponseTemplate::new(207).set_body_raw(NO_HOME, "application/xml"))
            .mount(&server).await;
        let client = CalDavClient::new(&server.uri(), "user", "pass").unwrap();
        assert_eq!(client.discover_address_books().await.unwrap(), Vec::new());
    }

    /// The cards themselves ride the same answer as their etags, so a book
    /// of 300 contacts is one round trip and not 301.
    #[tokio::test]
    async fn an_address_book_query_returns_the_cards_themselves() {
        let body = r#"<?xml version="1.0"?>
          <d:multistatus xmlns:d="DAV:" xmlns:card="urn:ietf:params:xml:ns:carddav">
          <d:response><d:href>/cards/p/contacts/ana.vcf</d:href><d:propstat><d:prop>
            <d:getetag>"v1"</d:getetag>
            <card:address-data>BEGIN:VCARD
VERSION:3.0
FN:Ana Petrova
EMAIL:ana@x.com
END:VCARD
</card:address-data>
          </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
          <d:response><d:href>/cards/p/contacts/empty.vcf</d:href><d:propstat><d:prop>
            <d:getetag>"v2"</d:getetag>
          </d:prop><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat></d:response>
          </d:multistatus>"#;
        let server = MockServer::start().await;
        Mock::given(method("REPORT")).and(path("/cards/p/contacts/"))
            .respond_with(ResponseTemplate::new(207).set_body_raw(body, "application/xml"))
            .mount(&server).await;
        let client = CalDavClient::new(&server.uri(), "user", "pass").unwrap();
        let cards = client.cards(&format!("{}/cards/p/contacts/", server.uri())).await.unwrap();
        assert_eq!(cards.len(), 1, "a response carrying no card is not one");
        assert_eq!(cards[0].etag.as_deref(), Some("\"v1\""));
        assert!(cards[0].ics.contains("FN:Ana Petrova"));
        assert_eq!(crate::vcard::parse_cards(&cards[0].ics)[0].emails, vec!["ana@x.com".to_string()]);
    }

    /// RFC 4918 §9.1: a server lists the properties it could not return in
    /// a second `propstat` whose status is 404 (or 403), the property empty.
    /// Only the 200 block says anything about the collection. Read whole, an
    /// empty privilege set there made a writable calendar read-only, and an
    /// empty component set made it hold neither events nor tasks.
    #[test]
    fn a_property_the_server_could_not_return_says_nothing() {
        let xml = r#"<?xml version="1.0"?>
          <d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
            <d:response><d:href>/cal/work/</d:href>
              <d:propstat><d:prop>
                <d:resourcetype><d:collection/><c:calendar/></d:resourcetype>
                <d:displayname>Work</d:displayname>
              </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
              <d:propstat><d:prop>
                <d:current-user-privilege-set/>
                <c:supported-calendar-component-set/>
              </d:prop><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat>
            </d:response>
          </d:multistatus>"#;
        let got = parse_collections(xml);
        assert_eq!(got.len(), 1);
        assert!(!got[0].read_only, "no privilege set was returned, so none was refused");
        assert!(got[0].supports_events && got[0].supports_tasks, "no component set was returned: the RFC default");

        // The same properties in the 200 block are the server's answer.
        let answered = xml
            .replace("HTTP/1.1 404 Not Found", "HTTP/1.1 200 OK");
        let got = parse_collections(&answered);
        assert!(got[0].read_only, "an empty privilege set, returned, is no write privilege");
        assert!(!got[0].supports_events, "an empty component set, returned, holds nothing");
    }

    /// A 403 is a refusal of one request (a collection shared without
    /// access, an unsupported REPORT, a UID conflict), not a dead password:
    /// it must not send the user to reconnect. A 401 still does.
    #[tokio::test]
    async fn a_refusal_is_not_a_dead_password() {
        let server = MockServer::start().await;
        Mock::given(method("PROPFIND"))
            .respond_with(ResponseTemplate::new(403))
            .mount(&server).await;
        let client = CalDavClient::new(&server.uri(), "user", "right").unwrap();
        let err = client.ctag(&format!("{}/cal/shared/", server.uri())).await.unwrap_err();
        assert!(matches!(err, CalDavError::Forbidden), "{err:?}");
        assert!(!err.needs_reauth());
    }

    /// A Digest-only server, as Baïkal can be set (#235). It checks each
    /// signature with its own MD5, apart from `digest.rs`, and answers a
    /// wrong one with a fresh nonce, as SabreDAV does. `retire` makes it drop
    /// its first nonce after one use and say so with `stale=true`.
    struct DigestServer {
        password: &'static str,
        realm: &'static str,
        nonce: std::sync::Mutex<u32>,
        retire: bool,
        used: std::sync::atomic::AtomicUsize,
        /// The highest nonce count seen: one that does not go up is a replay.
        last_nc: std::sync::atomic::AtomicU32,
    }

    impl wiremock::Respond for DigestServer {
        fn respond(&self, req: &wiremock::Request) -> ResponseTemplate {
            use md5::{Digest as _, Md5};
            let hex = |s: String| Md5::digest(s.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>();
            let mut nonce = self.nonce.lock().unwrap();
            let challenge = |nonce: u32, stale: bool| ResponseTemplate::new(401).insert_header(
                "WWW-Authenticate",
                format!(r#"Digest realm="{}", qop="auth", algorithm=MD5, nonce="n{nonce}"{}"#, self.realm, if stale { ", stale=true" } else { "" }),
            );
            // Bytes, as a server reads them: the realm may be "Baïkal".
            let auth = req.headers.get("authorization").map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned());
            let Some(auth) = auth.as_deref().filter(|a| a.starts_with("Digest ")) else {
                return challenge(*nonce, false);
            };
            let field = |k: &str| {
                let at = auth.find(&format!("{k}="))? + k.len() + 1;
                let rest = &auth[at..];
                Some(match rest.strip_prefix('"') {
                    Some(q) => q[..q.find('"')?].to_string(),
                    None => rest.split(',').next()?.trim().to_string(),
                })
            };
            let (Some(sent), Some(nc), Some(cnonce), Some(uri), Some(response)) =
                (field("nonce"), field("nc"), field("cnonce"), field("uri"), field("response")) else {
                return challenge(*nonce, false);
            };
            if sent != format!("n{nonce}") {
                return challenge(*nonce, true);
            }
            let ha1 = hex(format!("user:{}:{}", self.realm, self.password));
            let ha2 = hex(format!("{}:{uri}", req.method));
            let count = u32::from_str_radix(&nc, 16).unwrap_or(0);
            let replayed = count <= self.last_nc.fetch_max(count, std::sync::atomic::Ordering::SeqCst);
            if uri != req.url.path() || replayed || response != hex(format!("{ha1}:{sent}:{nc}:{cnonce}:auth:{ha2}")) {
                *nonce += 1;
                self.last_nc.store(0, std::sync::atomic::Ordering::SeqCst);
                return challenge(*nonce, false);
            }
            if self.retire && self.used.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                *nonce += 1;
                self.last_nc.store(0, std::sync::atomic::Ordering::SeqCst);
            }
            ResponseTemplate::new(207).set_body_string(
                r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:cs="http://calendarserver.org/ns/"><d:response><d:href>/dav.php/calendars/user/home/</d:href><d:propstat><d:prop><cs:getctag>ctag-1</cs:getctag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#,
            )
        }
    }

    fn digest_responder(password: &'static str, realm: &'static str, retire: bool) -> DigestServer {
        DigestServer { password, realm, nonce: std::sync::Mutex::new(1), retire, used: 0.into(), last_nc: 0.into() }
    }

    async fn digest_server(password: &'static str, retire: bool) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(method("PROPFIND"))
            .respond_with(digest_responder(password, "BaikalDAV", retire))
            .mount(&server).await;
        server
    }

    fn authorizations(requests: &[wiremock::Request]) -> Vec<String> {
        requests.iter()
            .map(|r| r.headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("").split(' ').next().unwrap_or("").to_string())
            .collect()
    }

    /// #235: Basic is answered with a Digest challenge, the request is signed
    /// and sent again, and from then on every request signs itself up front.
    #[tokio::test]
    async fn a_digest_server_is_answered_and_then_signed_for_up_front() {
        let server = digest_server("right", false).await;
        let client = CalDavClient::new(&server.uri(), "user", "right").unwrap();
        let url = format!("{}/dav.php/calendars/user/home/", server.uri());
        assert_eq!(client.ctag(&url).await.unwrap().as_deref(), Some("ctag-1"));
        assert_eq!(client.ctag(&url).await.unwrap().as_deref(), Some("ctag-1"));
        let requests = server.received_requests().await.unwrap();
        assert_eq!(authorizations(&requests), ["Basic", "Digest", "Digest"], "one challenge, then signed up front");
        let third = requests[2].headers.get("authorization").unwrap().to_str().unwrap();
        assert!(third.contains("nc=00000002"), "{third}");
    }

    /// A wrong password costs one retry, not a loop, and still reads as the
    /// credentials problem it is.
    #[tokio::test]
    async fn a_wrong_password_on_a_digest_server_is_unauthorized_after_one_retry() {
        let server = digest_server("right", false).await;
        let client = CalDavClient::new(&server.uri(), "user", "wrong").unwrap();
        let err = client.ctag(&format!("{}/dav.php/", server.uri())).await.unwrap_err();
        assert!(matches!(err, CalDavError::Unauthorized), "{err:?}");
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }

    /// A server that retires a nonce says `stale=true`; the request is signed
    /// again with the new one, once.
    #[tokio::test]
    async fn a_retired_nonce_is_renewed_and_the_request_goes_through() {
        let server = digest_server("right", true).await;
        let client = CalDavClient::new(&server.uri(), "user", "right").unwrap();
        let url = format!("{}/dav.php/calendars/user/home/", server.uri());
        assert!(client.ctag(&url).await.is_ok());
        assert_eq!(client.ctag(&url).await.unwrap().as_deref(), Some("ctag-1"));
        assert_eq!(authorizations(&server.received_requests().await.unwrap()), ["Basic", "Digest", "Digest", "Digest"]);
    }

    /// The usual Baïkal address: `/.well-known/caldav` redirects to
    /// `/dav.php/`, which wants Digest. The signature names the path it is
    /// sent to, not the one first asked for, and the realm keeps its accent.
    #[tokio::test]
    async fn a_redirect_into_a_digest_server_is_signed_for_where_it_lands() {
        let server = MockServer::start().await;
        Mock::given(method("PROPFIND")).and(path("/.well-known/caldav"))
            .respond_with(ResponseTemplate::new(301).insert_header("Location", "/dav.php/"))
            .mount(&server).await;
        Mock::given(method("PROPFIND")).and(path("/dav.php/"))
            .respond_with(digest_responder("right", "Baïkal", false))
            .mount(&server).await;
        let client = CalDavClient::new(&server.uri(), "user", "right").unwrap();
        let url = format!("{}/.well-known/caldav", server.uri());
        assert_eq!(client.ctag(&url).await.unwrap().as_deref(), Some("ctag-1"));
        assert_eq!(client.ctag(&url).await.unwrap().as_deref(), Some("ctag-1"));
        let paths: Vec<String> = server.received_requests().await.unwrap().iter().map(|r| r.url.path().to_string()).collect();
        assert_eq!(paths, ["/.well-known/caldav", "/dav.php/", "/dav.php/", "/.well-known/caldav", "/dav.php/"]);
    }

    /// A redirect to another host is not followed: the credentials stay with
    /// the host the user named.
    #[tokio::test]
    async fn a_redirect_to_another_host_is_not_followed() {
        let server = MockServer::start().await;
        Mock::given(method("PROPFIND"))
            .respond_with(ResponseTemplate::new(301).insert_header("Location", "https://elsewhere.example/dav/"))
            .mount(&server).await;
        let client = CalDavClient::new(&server.uri(), "user", "right").unwrap();
        let err = client.ctag(&format!("{}/dav/", server.uri())).await.unwrap_err();
        assert!(matches!(err, CalDavError::Http(StatusCode::MOVED_PERMANENTLY)), "{err:?}");
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    /// Credentials follow a redirect to the same host on the same scheme and
    /// port, or an upgrade to https; never a downgrade to plain http, another
    /// port, or another host.
    #[test]
    fn a_redirect_is_followed_only_where_the_credentials_were_going() {
        let u = |s: &str| Url::parse(s).unwrap();
        assert!(may_follow(&u("https://dav.example.org/.well-known/caldav"), &u("https://dav.example.org/dav.php/")));
        assert!(may_follow(&u("http://nas.local/dav"), &u("https://nas.local/dav/")), "an upgrade");
        assert!(!may_follow(&u("https://nas.local/dav"), &u("http://nas.local/dav/")), "a downgrade");
        assert!(!may_follow(&u("http://localhost:5232/"), &u("http://localhost:9000/")), "another port");
        assert!(!may_follow(&u("https://dav.example.org/"), &u("https://evil.example/")), "another host");
        assert!(is_redirect(StatusCode::PERMANENT_REDIRECT) && !is_redirect(StatusCode::MULTIPLE_CHOICES) && !is_redirect(StatusCode::NOT_MODIFIED));
    }

    /// A redirect whose `Location` carries raw UTF-8 is followed, as reqwest
    /// followed it: `/principals/jörg` to `/principals/jörg/`.
    #[tokio::test]
    async fn a_redirect_to_a_non_ascii_path_is_followed() {
        let server = MockServer::start().await;
        Mock::given(method("PROPFIND")).and(path("/principals/j%C3%B6rg"))
            .respond_with(ResponseTemplate::new(301).insert_header("Location", "/principals/jörg/"))
            .mount(&server).await;
        Mock::given(method("PROPFIND")).and(path("/principals/j%C3%B6rg/"))
            .respond_with(ResponseTemplate::new(207).set_body_string(r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:cs="http://calendarserver.org/ns/"><d:response><d:href>/principals/j%C3%B6rg/</d:href><d:propstat><d:prop><cs:getctag>ctag-1</cs:getctag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#))
            .mount(&server).await;
        let client = CalDavClient::new(&server.uri(), "user", "right").unwrap();
        assert_eq!(client.ctag(&format!("{}/principals/j%C3%B6rg", server.uri())).await.unwrap().as_deref(), Some("ctag-1"));
    }

    /// One endpoint offering a Digest challenge that then fails must not
    /// switch an account that works with Basic over to Digest.
    #[tokio::test]
    async fn a_digest_endpoint_that_refuses_leaves_basic_in_place() {
        let server = MockServer::start().await;
        Mock::given(method("PROPFIND")).and(path("/card/"))
            .respond_with(digest_responder("other", "Contacts", false))
            .mount(&server).await;
        Mock::given(method("PROPFIND")).and(path("/cal/"))
            .respond_with(|req: &wiremock::Request| {
                let basic = req.headers.get("authorization").and_then(|v| v.to_str().ok()).is_some_and(|a| a.starts_with("Basic "));
                if basic {
                    ResponseTemplate::new(207).set_body_string(r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:cs="http://calendarserver.org/ns/"><d:response><d:href>/cal/</d:href><d:propstat><d:prop><cs:getctag>ctag-1</cs:getctag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#)
                } else {
                    ResponseTemplate::new(401).insert_header("WWW-Authenticate", r#"Basic realm="cal""#)
                }
            })
            .mount(&server).await;
        let client = CalDavClient::new(&server.uri(), "user", "right").unwrap();
        assert!(client.ctag(&format!("{}/cal/", server.uri())).await.is_ok());
        assert!(matches!(client.ctag(&format!("{}/card/", server.uri())).await, Err(CalDavError::Unauthorized)));
        assert!(client.ctag(&format!("{}/cal/", server.uri())).await.is_ok(), "still Basic");
    }

    /// A Basic server that refuses the password is asked once: no Digest
    /// challenge, nothing to answer.
    #[tokio::test]
    async fn a_basic_refusal_is_not_retried() {
        let server = MockServer::start().await;
        Mock::given(method("PROPFIND"))
            .respond_with(ResponseTemplate::new(401).insert_header("WWW-Authenticate", r#"Basic realm="x""#))
            .mount(&server).await;
        let client = CalDavClient::new(&server.uri(), "user", "wrong").unwrap();
        assert!(matches!(client.ctag(&format!("{}/cal/", server.uri())).await, Err(CalDavError::Unauthorized)));
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_wrong_password_reads_as_unauthorized() {
        let server = MockServer::start().await;
        Mock::given(method("PROPFIND"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server).await;
        let client = CalDavClient::new(&server.uri(), "user", "wrong").unwrap();
        assert!(matches!(client.discover().await, Err(CalDavError::Unauthorized)));
    }

    #[tokio::test]
    async fn a_calendar_query_returns_resources_with_etags() {
        let body = r#"<?xml version="1.0"?>
          <d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">
          <d:response><d:href>/cals/p/work/e1.ics</d:href><d:propstat><d:prop>
            <d:getetag>"abc"</d:getetag>
            <c:calendar-data>BEGIN:VCALENDAR
BEGIN:VEVENT
UID:e1
DTSTART:20260817T090000Z
END:VEVENT
END:VCALENDAR</c:calendar-data>
          </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;
        let server = MockServer::start().await;
        Mock::given(method("REPORT")).and(path("/cals/p/work/")).and(header("Depth", "1"))
            .respond_with(ResponseTemplate::new(207).set_body_raw(body, "application/xml"))
            .mount(&server).await;

        let client = CalDavClient::new(&server.uri(), "u", "p").unwrap();
        let url = format!("{}/cals/p/work/", server.uri());
        let got = client.events_in_window(&url, 0, 1_000_000).await.unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].etag.as_deref(), Some("\"abc\""));
        assert!(got[0].ics.contains("UID:e1"));
        assert!(got[0].url.ends_with("/cals/p/work/e1.ics"));
    }

    #[tokio::test]
    async fn puts_carry_the_right_guard_and_preconditions_surface() {
        let server = MockServer::start().await;
        Mock::given(method("PUT")).and(path("/cals/p/work/new.ics")).and(header("If-None-Match", "*"))
            .respond_with(ResponseTemplate::new(201).insert_header("ETag", "\"fresh\""))
            .mount(&server).await;
        Mock::given(method("PUT")).and(path("/cals/p/work/old.ics")).and(header("If-Match", "\"v1\""))
            .respond_with(ResponseTemplate::new(412))
            .mount(&server).await;

        let client = CalDavClient::new(&server.uri(), "u", "p").unwrap();
        let created = client
            .put(&format!("{}/cals/p/work/new.ics", server.uri()), "BEGIN:VCALENDAR\r\nEND:VCALENDAR", None)
            .await
            .unwrap();
        assert_eq!(created.as_deref(), Some("\"fresh\""));

        let conflict = client
            .put(&format!("{}/cals/p/work/old.ics", server.uri()), "x", Some("\"v1\""))
            .await;
        assert!(matches!(conflict, Err(CalDavError::PreconditionFailed)));
    }

    /// iCloud answers a PUT without an ETag. The etag is asked for, and a
    /// write whose etag is unknown goes out with no guard at all, never as a
    /// create.
    #[tokio::test]
    async fn an_etag_the_put_did_not_give_is_asked_for_and_unguarded_puts_carry_no_guard() {
        let server = MockServer::start().await;
        Mock::given(method("PROPFIND")).and(path("/cals/p/work/t.ics")).and(header("Depth", "0"))
            .respond_with(ResponseTemplate::new(207).set_body_string(
                r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:"><d:response><d:href>/cals/p/work/t.ics</d:href><d:propstat><d:prop><d:getetag>"v7"</d:getetag></d:prop></d:propstat></d:response></d:multistatus>"#,
            ))
            .mount(&server).await;
        Mock::given(method("PUT")).and(path("/cals/p/work/t.ics"))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server).await;

        let client = CalDavClient::new(&server.uri(), "u", "p").unwrap();
        let href = format!("{}/cals/p/work/t.ics", server.uri());
        assert_eq!(client.etag_of(&href).await.unwrap().as_deref(), Some("\"v7\""));
        assert_eq!(client.put_unguarded(&href, "x").await.unwrap(), None);
        let puts = server.received_requests().await.unwrap();
        let put = puts.iter().find(|r| r.method.as_str() == "PUT").unwrap();
        assert!(put.headers.get("If-Match").is_none() && put.headers.get("If-None-Match").is_none());
    }

    #[tokio::test]
    async fn deleting_something_already_gone_is_success() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server).await;
        let client = CalDavClient::new(&server.uri(), "u", "p").unwrap();
        client.delete(&format!("{}/x.ics", server.uri()), None).await.unwrap();
    }
}
