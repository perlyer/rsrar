//! Pure-Rust AWS Signature Version 4 (`AWS4-HMAC-SHA256`) signing for `s3://` URIs.

use std::fmt::Write as _;

use hmac::{Hmac, Mac};
use rsrar_core::CoreError;
use sha2::{Digest, Sha256};

/// AWS S3 / R2 / MinIO SigV4 credentials.
#[derive(Clone)]
pub struct S3Credentials {
    pub access_key_id: String,
    pub secret_access_key: String,
    pub session_token: Option<String>,
    pub region: String,
    pub endpoint: Option<String>,
}

impl std::fmt::Debug for S3Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("S3Credentials")
            .field("access_key_id", &self.access_key_id)
            .field("region", &self.region)
            .field("endpoint", &self.endpoint)
            .field("has_session_token", &self.session_token.is_some())
            .finish_non_exhaustive()
    }
}

impl S3Credentials {
    /// Reads standard AWS credentials (`AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`,
    /// `AWS_SESSION_TOKEN`, `AWS_REGION`, `AWS_ENDPOINT_URL`) from the environment.
    pub fn from_env() -> Option<Self> {
        let access_key_id = std::env::var("AWS_ACCESS_KEY_ID").ok()?;
        let secret_access_key = std::env::var("AWS_SECRET_ACCESS_KEY").ok()?;
        let region = std::env::var("AWS_REGION")
            .or_else(|_| std::env::var("AWS_DEFAULT_REGION"))
            .unwrap_or_else(|_| "us-east-1".to_owned());
        let session_token = std::env::var("AWS_SESSION_TOKEN").ok();
        let endpoint = std::env::var("AWS_ENDPOINT_URL").ok();
        Some(Self {
            access_key_id,
            secret_access_key,
            session_token,
            region,
            endpoint,
        })
    }
}

/// Parsed S3 target resolved into HTTPS/HTTP URL, `Host` header, and canonical URI path.
pub fn parse_s3_uri(
    uri: &str,
    endpoint_override: Option<&str>,
    region: &str,
) -> Result<(String, String, String), CoreError> {
    let rest = uri
        .strip_prefix("s3://")
        .ok_or_else(|| CoreError::InvalidArgument(format!("not an s3:// URI: {uri}")))?;
    let (bucket, key) = rest
        .split_once('/')
        .ok_or_else(|| CoreError::InvalidArgument(format!("missing object key in {uri}")))?;
    if bucket.is_empty() || key.is_empty() {
        return Err(CoreError::InvalidArgument(format!(
            "empty bucket or key in {uri}"
        )));
    }
    let encoded_key = encode_s3_path(key);
    if let Some(ep) = endpoint_override {
        let trimmed = ep.trim_end_matches('/');
        let url = format!("{trimmed}/{bucket}/{encoded_key}");
        let host = trimmed
            .strip_prefix("https://")
            .or_else(|| trimmed.strip_prefix("http://"))
            .unwrap_or(trimmed)
            .split('/')
            .next()
            .unwrap_or(trimmed)
            .to_owned();
        let canonical_uri = format!("/{bucket}/{encoded_key}");
        Ok((url, host, canonical_uri))
    } else {
        let host = format!("{bucket}.s3.{region}.amazonaws.com");
        let url = format!("https://{host}/{encoded_key}");
        let canonical_uri = format!("/{encoded_key}");
        Ok((url, host, canonical_uri))
    }
}

fn encode_s3_path(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    for b in key.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write as _;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// Computes pure-Rust AWS Signature Version 4 (`AWS4-HMAC-SHA256`) headers for an S3 request.
pub fn sign_s3_v4_request(
    method: &str,
    canonical_uri: &str,
    query: &str,
    headers: &[(String, String)],
    creds: &S3Credentials,
    timestamp_utc: time::OffsetDateTime,
) -> Vec<(String, String)> {
    let amz_date = format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
        timestamp_utc.year(),
        u8::from(timestamp_utc.month()),
        timestamp_utc.day(),
        timestamp_utc.hour(),
        timestamp_utc.minute(),
        timestamp_utc.second()
    );
    let date_stamp = amz_date.get(0..8).unwrap_or("19700101").to_owned();
    let payload_hash = "UNSIGNED-PAYLOAD";

    let mut all_headers: Vec<(String, String)> = headers
        .iter()
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    all_headers.push(("x-amz-content-sha256".to_owned(), payload_hash.to_owned()));
    all_headers.push(("x-amz-date".to_owned(), amz_date.clone()));
    if let Some(tok) = &creds.session_token {
        all_headers.push(("x-amz-security-token".to_owned(), tok.trim().to_owned()));
    }
    all_headers.sort_by(|a, b| a.0.cmp(&b.0));

    let canonical_headers = all_headers.iter().fold(String::new(), |mut acc, (k, v)| {
        let _ = writeln!(acc, "{k}:{v}");
        acc
    });
    let signed_headers = all_headers
        .iter()
        .map(|(k, _)| k.as_str())
        .collect::<Vec<_>>()
        .join(";");

    let canonical_request = format!(
        "{method}\n{canonical_uri}\n{query}\n{canonical_headers}\n{signed_headers}\n{payload_hash}"
    );
    let req_hash = hex_lower(&Sha256::digest(canonical_request.as_bytes()));
    let scope = format!("{date_stamp}/{}/s3/aws4_request", creds.region);
    let string_to_sign = format!("AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{req_hash}");

    let k_date = hmac_sha256(
        format!("AWS4{}", creds.secret_access_key).as_bytes(),
        date_stamp.as_bytes(),
    );
    let k_region = hmac_sha256(&k_date, creds.region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"s3");
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let signature = hex_lower(&hmac_sha256(&k_signing, string_to_sign.as_bytes()));

    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
        creds.access_key_id
    );

    let mut out = vec![
        ("x-amz-date".to_owned(), amz_date),
        ("x-amz-content-sha256".to_owned(), payload_hash.to_owned()),
        ("Authorization".to_owned(), authorization),
    ];
    if let Some(tok) = &creds.session_token {
        out.push(("x-amz-security-token".to_owned(), tok.clone()));
    }
    out
}

pub(super) fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    if let Ok(mut mac) = <Hmac<Sha256> as Mac>::new_from_slice(key) {
        mac.update(data);
        mac.finalize().into_bytes().to_vec()
    } else {
        vec![0u8; 32]
    }
}

pub(super) fn hex_lower(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
    }
    s
}
