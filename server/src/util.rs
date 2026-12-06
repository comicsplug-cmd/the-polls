use crate::error::ApiError;
use crate::prelude::*;

pub(crate) fn hash_password_command() -> Result<(), Box<dyn std::error::Error>> {
    use argon2::{Argon2, PasswordHasher, password_hash::SaltString};
    use std::io::Read;

    let mut password = String::new();
    std::io::stdin().read_to_string(&mut password)?;
    let password = password.trim_end_matches(['\r', '\n']);
    if password.chars().count() < 16 {
        eprintln!("Refusing to hash a password shorter than 16 characters.");
        std::process::exit(2);
    }
    // ThreadRng is a CSPRNG; 16 random bytes are a valid Argon2 salt.
    let salt =
        SaltString::encode_b64(&random::<[u8; 16]>()).map_err(|error| format!("Salt: {error}"))?;
    let hash = Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map_err(|error| format!("Could not hash the password: {error}"))?;
    println!("{hash}");
    Ok(())
}
pub(crate) fn transfer_gross_up(base_kobo: i64) -> i64 {
    // NG local rate is 1.5%; the Paystack flat NGN 100 charge is waived below NGN 2,500.
    // One extra kobo follows Paystack's pass-fee formula to cover rounding.
    let numerator = base_kobo.saturating_mul(10_000);
    let denominator = 10_000 - 150;
    (numerator + denominator - 1) / denominator + 1
}

pub(crate) fn validate_location(
    country: Option<&str>,
    state: Option<&str>,
) -> Result<(), &'static str> {
    const STATES: &[&str] = &[
        "AB", "AD", "AK", "AN", "BA", "BY", "BE", "BO", "CR", "DE", "EB", "ED", "EK", "EN", "FC",
        "GO", "IM", "JI", "KD", "KN", "KT", "KE", "KO", "KW", "LA", "NA", "NI", "OG", "ON", "OS",
        "OY", "PL", "RI", "SO", "TA", "YO", "ZA",
    ];
    if let Some(c) = country
        && (c.len() != 2 || !c.bytes().all(|b| b.is_ascii_uppercase()))
    {
        return Err("Choose a valid country code");
    }
    if let Some(s) = state
        && (country.unwrap_or("NG") != "NG" || !STATES.contains(&s))
    {
        return Err("Choose a valid Nigerian state");
    }
    Ok(())
}

pub(crate) fn is_terminal_status(status: &str) -> bool {
    matches!(
        status,
        "counted" | "refund_pending" | "refunding" | "refunded" | "refund_failed"
    )
}

pub(crate) fn public_status(status: &str) -> &'static str {
    match status {
        "pending" | "verifying" => "payment_pending",
        "counted" => "counted",
        "refund_pending" | "refunding" => "refund_in_progress",
        "refunded" => "refunded",
        "refund_failed" => "refund_needs_attention",
        _ => "not_counted",
    }
}

/// Accepts either the private-path receipt id (`pr_` + 128 random bits) or the
/// Paystack-derived public ballot code (`TP26-XXXXXXXX-XXXXXXXX`). Returns the
/// canonical value to query, or `None` for malformed input.
pub(crate) fn normalize_public_ref(value: &str) -> Option<String> {
    let value = value.trim();
    if let Some(rest) = value.strip_prefix("pr_") {
        return (rest.len() == 32 && rest.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| format!("pr_{}", rest.to_ascii_lowercase()));
    }
    let upper = value.to_ascii_uppercase();
    let parts: Vec<&str> = upper.split('-').collect();
    if parts.len() == 3
        && parts[0] == "TP26"
        && parts[1].len() == 8
        && parts[2].len() == 8
        && parts[1..]
            .iter()
            .all(|part| part.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Some(upper);
    }
    None
}

pub(crate) fn vote_code_for(key: &str, election_id: i64, provider_transaction_id: &str) -> String {
    let digest = hmac256(
        key,
        &format!("vote-code:{}:{}", election_id, provider_transaction_id),
    )
    .to_uppercase();
    format!("TP26-{}-{}", &digest[0..8], &digest[8..16])
}

/// Client address for rate limiting. Behind Caddy the right-most
/// `X-Forwarded-For` entry is the peer Caddy saw; taking the right-most value
/// avoids trusting a header the client prepended.
/// The rate-limit bucket key for a request.
///
/// Takes the **leftmost** `X-Forwarded-For` entry: that is the original client,
/// and every hop appends to the right of it. This used to read the rightmost
/// entry, which is correct only when Caddy is the sole proxy — add a CDN or a
/// load balancer and the rightmost value becomes the edge, collapsing every
/// visitor into one bucket (so one attacker can exhaust `vote-init` for
/// everyone and lock the operator out of `admin-login`).
pub(crate) fn client_key(headers: &HeaderMap) -> String {
    headers
        .get("x-forwarded-for")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or_else(|| {
            headers
                .get("x-real-ip")
                .and_then(|value| value.to_str().ok())
        })
        .unwrap_or("unknown")
        .to_owned()
}

pub(crate) fn rate_limited(message: &'static str) -> Response {
    let mut response = ApiError::response(StatusCode::TOO_MANY_REQUESTS, message);
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
    response
}

pub(crate) fn parse_date(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

/// Idempotency key for a webhook delivery: type + reference + provider event id.
/// Both the `charge.success` and `bank.transfer.rejected` branches built this by
/// hand; one helper keeps them from drifting apart.
pub(crate) fn webhook_event_key(event_type: &str, reference: &str, value: &Value) -> String {
    let event_id = value
        .pointer("/data/id")
        .map(Value::to_string)
        .unwrap_or_default();
    hex::encode(Sha256::digest(
        format!("{}:{}:{}", event_type, reference, event_id).as_bytes(),
    ))
}

pub(crate) fn hmac256(key: &str, value: &str) -> String {
    let mut mac =
        HmacSha256::new_from_slice(key.as_bytes()).expect("HMAC accepts keys of any length");
    mac.update(value.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

pub(crate) fn verify_hmac512(key: &str, body: &[u8], signature: &str) -> bool {
    let mut mac = match HmacSha512::new_from_slice(key.as_bytes()) {
        Ok(m) => m,
        Err(_) => return false,
    };
    mac.update(body);
    let expected = hex::encode(mac.finalize().into_bytes());
    ct_eq(
        expected.to_lowercase().as_bytes(),
        signature.to_lowercase().as_bytes(),
    )
}

pub(crate) fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && bool::from(a.ct_eq(b))
}
