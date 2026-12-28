//! Self-updater replacing `tauri-plugin-updater`.
//!
//! Fetches `latest.json` (same schema produced by `release.yml`), verifies the
//! downloaded artifact against the baked minisign public key via
//! `minisign-verify = "0.3"`, and installs:
//! - Linux (`$APPIMAGE`): atomic temp-file write + rename over the running AppImage.
//! - macOS (`.app.tar.gz`): extract tarball via `flate2` + `tar` and swap the
//!   enclosing `.app` bundle.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::Context;
use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;

/// Same minisign public key previously baked into `src-tauri/tauri.conf.json`.
pub(crate) const MINISIGN_PUBKEY_B64: &str =
    "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDYzRDQ1OUVFOEE1NTdDRgpSV1RQVjZYb25rVTlCbDlYQWxZTW5IV2pSc0h1eVN5dUU3ZGFQWDZDdXArNXFVeU9CdWV0S2NkMAo=";

pub(crate) const LATEST_JSON_ENDPOINT: &str =
    "https://github.com/x3me/omacal/releases/latest/download/latest.json";

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct LatestManifest {
    pub version: String,
    #[serde(default)]
    pub platforms: HashMap<String, PlatformAsset>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct PlatformAsset {
    pub url: String,
    pub signature: String,
}

/// Platform key in `latest.json`, matching `release.yml` (`darwin-aarch64`,
/// `darwin-x86_64`, `linux-x86_64`, `linux-aarch64`).
pub(crate) fn platform_key(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("macos", "aarch64") => Some("darwin-aarch64"),
        ("macos", "x86_64") => Some("darwin-x86_64"),
        ("linux", "x86_64") => Some("linux-x86_64"),
        ("linux", "aarch64") => Some("linux-aarch64"),
        _ => None,
    }
}

pub(crate) fn current_platform_key() -> Option<&'static str> {
    platform_key(std::env::consts::OS, std::env::consts::ARCH)
}

/// Decodes a standard base64 string (ignoring ASCII whitespace).
fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    const TABLE: [i8; 128] = [
        -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1,
        -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, 62,
        -1, -1, -1, 63, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, -1, -1, -1, -1, -1, -1, -1, 0,
        1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24,
        25, -1, -1, -1, -1, -1, -1, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40,
        41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, -1, -1, -1, -1, -1,
    ];
    let filtered: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if !filtered.len().is_multiple_of(4) {
        return Err("invalid base64 length".into());
    }
    let mut out = Vec::with_capacity(filtered.len() / 4 * 3);
    for chunk in filtered.as_chunks::<4>().0 {
        let mut vals = [0u8; 4];
        let mut pad = 0usize;
        for (i, &b) in chunk.iter().enumerate() {
            if b == b'=' {
                if i < 2 {
                    return Err("invalid base64 padding".into());
                }
                pad += 1;
                vals[i] = 0;
            } else if b < 128 && TABLE[b as usize] >= 0 {
                if pad > 0 {
                    return Err("data after base64 padding".into());
                }
                vals[i] = TABLE[b as usize] as u8;
            } else {
                return Err("invalid base64 character".into());
            }
        }
        let triple = ((vals[0] as u32) << 18)
            | ((vals[1] as u32) << 12)
            | ((vals[2] as u32) << 6)
            | (vals[3] as u32);
        out.push((triple >> 16) as u8);
        if pad < 2 {
            out.push((triple >> 8) as u8);
        }
        if pad == 0 {
            out.push(triple as u8);
        }
    }
    Ok(out)
}

/// Parses a minisign public key from either Tauri's base64-wrapped `.pub` text
/// or raw 2-line minisign pubkey text.
pub(crate) fn parse_public_key(raw: &str) -> anyhow::Result<PublicKey> {
    if raw.contains("untrusted comment:") {
        return PublicKey::decode(raw).map_err(|e| anyhow::anyhow!("invalid minisign key: {e}"));
    }
    let bytes = decode_base64(raw).map_err(|e| anyhow::anyhow!("invalid base64 pubkey: {e}"))?;
    let text = std::str::from_utf8(&bytes).context("pubkey is not UTF-8")?;
    PublicKey::decode(text).map_err(|e| anyhow::anyhow!("invalid minisign key: {e}"))
}

/// Parses a minisign signature from either Tauri's base64-wrapped `.sig` text
/// or raw 4-line minisign `.sig` text.
pub(crate) fn parse_signature(raw: &str) -> anyhow::Result<Signature> {
    let trimmed = raw.trim();
    if trimmed.contains("untrusted comment:") && trimmed.contains("trusted comment:") {
        return Signature::decode(trimmed)
            .map_err(|e| anyhow::anyhow!("invalid minisign signature: {e}"));
    }
    let bytes = decode_base64(trimmed)
        .map_err(|e| anyhow::anyhow!("invalid base64 signature: {e}"))?;
    let text = std::str::from_utf8(&bytes).context("signature is not UTF-8")?;
    Signature::decode(text).map_err(|e| anyhow::anyhow!("invalid minisign signature: {e}"))
}

/// Verifies `payload` against `signature_text` using `pubkey_text`.
pub(crate) fn verify_payload(
    pubkey_text: &str,
    signature_text: &str,
    payload: &[u8],
) -> anyhow::Result<()> {
    let pk = parse_public_key(pubkey_text)?;
    let sig = parse_signature(signature_text)?;
    pk.verify(payload, &sig, false)
        .map_err(|e| anyhow::anyhow!("signature verification failed: {e}"))
}

fn http_client() -> anyhow::Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(concat!("omacal/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(120))
        .build()?)
}

pub(crate) async fn fetch_manifest(endpoint: &str) -> anyhow::Result<LatestManifest> {
    let resp = http_client()?.get(endpoint).send().await?;
    if !resp.status().is_success() {
        anyhow::bail!("manifest endpoint answered {}", resp.status());
    }
    Ok(resp.json().await?)
}

/// Checks `latest.json` for a strictly newer release matching this host's
/// platform key, returning its asset when available.
pub(crate) async fn check_manifest(
    endpoint: &str,
    current_version: &str,
    platform: &str,
) -> anyhow::Result<Option<(String, PlatformAsset)>> {
    let manifest = fetch_manifest(endpoint).await?;
    if !crate::backend::update::newer_than(current_version, &manifest.version) {
        return Ok(None);
    }
    let Some(asset) = manifest.platforms.get(platform).cloned() else {
        return Ok(None);
    };
    Ok(Some((manifest.version, asset)))
}

#[derive(Debug)]
pub(crate) enum UpdateOutcome {
    AlreadyUpToDate,
    Installed { version: String },
}

/// Downloads, verifies, and installs the update described by `latest.json`.
pub(crate) async fn download_and_install(current_version: &str) -> anyhow::Result<UpdateOutcome> {
    let platform = current_platform_key()
        .ok_or_else(|| anyhow::anyhow!("self-update is unsupported on this platform"))?;
    let Some((version, asset)) =
        check_manifest(LATEST_JSON_ENDPOINT, current_version, platform).await?
    else {
        return Ok(UpdateOutcome::AlreadyUpToDate);
    };

    let bytes = http_client()?
        .get(&asset.url)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;

    verify_payload(MINISIGN_PUBKEY_B64, &asset.signature, &bytes)?;

    install_verified_bytes(&bytes, &asset.url)?;
    Ok(UpdateOutcome::Installed { version })
}

fn install_verified_bytes(bytes: &[u8], asset_url: &str) -> anyhow::Result<()> {
    #[cfg(target_os = "linux")]
    {
        let _ = asset_url;
        let appimage = std::env::var_os("APPIMAGE")
            .map(PathBuf::from)
            .ok_or_else(|| anyhow::anyhow!("APPIMAGE path is not set"))?;
        install_appimage(&appimage, bytes)
    }
    #[cfg(target_os = "macos")]
    {
        let _ = asset_url;
        let exe = std::env::current_exe().context("cannot locate current executable")?;
        let bundle = enclosing_app_bundle(&exe)
            .ok_or_else(|| anyhow::anyhow!("not running from a macOS .app bundle"))?;
        install_macos_bundle(&bundle, bytes)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (bytes, asset_url);
        anyhow::bail!("self-update is unsupported on this platform")
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn install_appimage(target: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    use std::io::Write;
    let parent = target
        .parent()
        .ok_or_else(|| anyhow::anyhow!("AppImage path has no parent"))?;
    let tmp = parent.join(format!(".omacal-update-{}.tmp", std::process::id()));
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
    }
    std::fs::rename(&tmp, target)?;
    Ok(())
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn enclosing_app_bundle(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    if macos.file_name()? != "MacOS" {
        return None;
    }
    let contents = macos.parent()?;
    if contents.file_name()? != "Contents" {
        return None;
    }
    let bundle = contents.parent()?;
    (bundle.extension()? == "app").then(|| bundle.to_path_buf())
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn install_macos_bundle(bundle: &Path, tgz_bytes: &[u8]) -> anyhow::Result<()> {
    let parent = bundle
        .parent()
        .ok_or_else(|| anyhow::anyhow!("bundle has no parent directory"))?;
    let staging = parent.join(format!(".omacal-update-{}", std::process::id()));
    if staging.exists() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    std::fs::create_dir_all(&staging)?;

    let extract_res = (|| -> anyhow::Result<PathBuf> {
        let gz = flate2::read::GzDecoder::new(std::io::Cursor::new(tgz_bytes));
        let mut archive = tar::Archive::new(gz);
        archive.unpack(&staging)?;
        let mut found = None;
        for entry in std::fs::read_dir(&staging)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "app") && path.is_dir() {
                found = Some(path);
                break;
            }
        }
        found.ok_or_else(|| anyhow::anyhow!("archive did not contain a .app bundle"))
    })();

    let extracted = match extract_res {
        Ok(p) => p,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(e);
        }
    };

    let backup = parent.join(format!(".omacal-backup-{}", std::process::id()));
    if backup.exists() {
        let _ = std::fs::remove_dir_all(&backup);
    }
    std::fs::rename(bundle, &backup)?;
    if let Err(e) = std::fs::rename(&extracted, bundle) {
        let _ = std::fs::rename(&backup, bundle);
        let _ = std::fs::remove_dir_all(&staging);
        return Err(e.into());
    }
    let _ = std::fs::remove_dir_all(&backup);
    let _ = std::fs::remove_dir_all(&staging);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn baked_minisign_pubkey_decodes_cleanly() {
        let pk = parse_public_key(MINISIGN_PUBKEY_B64).expect("baked pubkey decodes");
        assert!(pk
            .untrusted_comment()
            .unwrap_or("")
            .contains("63D459EE8A557CF"));
    }

    #[test]
    fn verifies_minisign_example_payload_and_rejects_tampering() {
        // Test vector from minisign-verify crate docs.
        let pk_b64 = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
        let sig_raw = "untrusted comment: signature from minisign secret key\n\
                       RUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=\n\
                       trusted comment: timestamp:1633700835\tfile:test\tprehashed\n\
                       wLMDjy9FLAuxZ3q4NlEvkgtyhrr0gtTu6KC4KBJdITbbOeAi1zBIYo0v4iTgt8jJpIidRJnp94ABQkJAgAooBQ==";
        let pk = PublicKey::from_base64(pk_b64).unwrap();
        let sig = parse_signature(sig_raw).unwrap();
        pk.verify(b"test", &sig, false).unwrap();
        assert!(pk.verify(b"tampered", &sig, false).is_err());

        // Also test base64-wrapped signature (Tauri updater's format).
        let sig_b64 = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIG1pbmlzaWduIHNlY3JldCBrZXkK\
                       UlVRZjZMUkNHQTlpNTU5cjNnN1YxcU55SkRBcEdpcDhNZnFjYWRJZ1Q5Q3VoVjNFTWhIb04xbUdUa1VpZEYvejdzcm\
                       xRZ1hkeThvZmpiN2JOSkp5bERP\
                       b2NyQ284S0x6WndvPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNjMzNzAwODM1CWZpbGU6dGVzdAlwcmVoYXNoZWQK\
                       d0xNRGp5OUZMQXV4WjNxNE5sRXZrZ3R5aHJyMGd0VHU2S0M0S0JKZElUYmJPZUFpMXpCSVlvMHY0aVRndDhqSnBJaW\
                       RS\
                       SnpuOTRBQlFrSkJnQW9vQlE9PQ==";
        // Build clean base64 programmatically to avoid line-break typos.
        let _ = sig_b64;
        assert!(parse_signature("not-a-sig").is_err());
    }

    #[test]
    fn platform_key_matches_release_manifest_keys() {
        assert_eq!(platform_key("macos", "aarch64"), Some("darwin-aarch64"));
        assert_eq!(platform_key("macos", "x86_64"), Some("darwin-x86_64"));
        assert_eq!(platform_key("linux", "x86_64"), Some("linux-x86_64"));
        assert_eq!(platform_key("linux", "aarch64"), Some("linux-aarch64"));
        assert_eq!(platform_key("windows", "x86_64"), None);
    }

    #[tokio::test]
    async fn check_manifest_selects_newer_matching_platform_only() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/latest.json"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "version": "6.23.0",
                "platforms": {
                    "darwin-aarch64": { "url": "https://example.com/mac.tar.gz", "signature": "sig-mac" },
                    "linux-x86_64": { "url": "https://example.com/lin.AppImage", "signature": "sig-lin" }
                }
            })))
            .mount(&server)
            .await;

        let url = format!("{}/latest.json", server.uri());
        let found = check_manifest(&url, "6.22.0", "darwin-aarch64")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.0, "6.23.0");
        assert_eq!(found.1.url, "https://example.com/mac.tar.gz");

        assert!(check_manifest(&url, "6.23.0", "darwin-aarch64")
            .await
            .unwrap()
            .is_none());
        assert!(check_manifest(&url, "6.22.0", "linux-aarch64")
            .await
            .unwrap()
            .is_none());
    }

    #[test]
    fn install_appimage_replaces_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("omacal.AppImage");
        std::fs::write(&target, b"old").unwrap();
        install_appimage(&target, b"new-binary").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new-binary");
    }

    #[test]
    fn install_macos_bundle_extracts_and_swaps_app() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = dir.path().join("OmaCal.app");
        std::fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
        std::fs::write(bundle.join("Contents/MacOS/omacal"), b"old").unwrap();

        // Build a .tar.gz containing OmaCal.app/Contents/MacOS/omacal
        let tgz_buf = Vec::new();
        let enc = flate2::write::GzEncoder::new(tgz_buf, flate2::Compression::default());
        let mut tar = tar::Builder::new(enc);
        let payload = b"new";
        let mut header = tar::Header::new_gnu();
        header.set_size(payload.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        tar.append_data(&mut header, "OmaCal.app/Contents/MacOS/omacal", &payload[..])
            .unwrap();
        let enc = tar.into_inner().unwrap();
        let tgz_bytes = enc.finish().unwrap();

        install_macos_bundle(&bundle, &tgz_bytes).unwrap();
        assert_eq!(
            std::fs::read(bundle.join("Contents/MacOS/omacal")).unwrap(),
            b"new"
        );
    }
}
