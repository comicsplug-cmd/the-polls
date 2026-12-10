use crate::error::ApiError;
use crate::prelude::*;

pub(crate) fn hash_password_command() -> Result<(), Box<dyn std::error::Error>> {
    use std::io::Read;

    let mut password = String::new();
    std::io::stdin().read_to_string(&mut password)?;
    let password = password.trim_end_matches(['\r', '\n']);
    if password.chars().count() < 16 {
        eprintln!("Refusing to hash a password shorter than 16 characters.");
        std::process::exit(2);
    }
    let hash = hash_password(password).map_err(|error| format!("Could not hash the password: {error}"))?;
    println!("{hash}");
    Ok(())
}

/// Argon2 PHC hash for a validated admin password. Shared by the
/// `--hash-password` bootstrap command and console account creation so both
/// paths produce hashes login can verify the same way.
pub(crate) fn hash_password(password: &str) -> Result<String, String> {
    use argon2::{Argon2, PasswordHasher, password_hash::SaltString};
    // ThreadRng is a CSPRNG; 16 random bytes are a valid Argon2 salt.
    let salt =
        SaltString::encode_b64(&random::<[u8; 16]>()).map_err(|error| format!("Salt: {error}"))?;
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|error| format!("Hash: {error}"))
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
/// Paystack-derived public ballot code (`TP<YY>-XXXXXXXX-XXXXXXXX`). Returns the
/// canonical value to query, or `None` for malformed input.
pub(crate) fn normalize_public_ref(value: &str) -> Option<String> {
    let value = value.trim();
    if let Some(rest) = value.strip_prefix("pr_") {
        return (rest.len() == 32 && rest.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| format!("pr_{}", rest.to_ascii_lowercase()));
    }
    let upper = value.to_ascii_uppercase();
    let parts: Vec<&str> = upper.split('-').collect();
    // The year prefix is accepted for any two digits, not just 26: a code minted
    // for the 2027 cycle must still resolve, and codes already handed out under
    // an earlier prefix must keep working.
    let prefix_ok = parts
        .first()
        .and_then(|part| part.strip_prefix("TP"))
        .is_some_and(|year| year.len() == 2 && year.bytes().all(|b| b.is_ascii_digit()));
    if parts.len() == 3
        && prefix_ok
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

/// `TP26` for a poll closing in 2026. Derived from the poll's own close date
/// rather than hardcoded, so the next cycle does not mint codes that read as the
/// previous one.
pub(crate) fn vote_code_prefix(close_at: &str) -> String {
    let year = parse_date(close_at)
        .map(|date| date.format("%y").to_string())
        .unwrap_or_else(|| "26".into());
    format!("TP{year}")
}

pub(crate) fn vote_code_for(
    key: &str,
    election_id: i64,
    close_at: &str,
    provider_transaction_id: &str,
) -> String {
    let digest = hmac256(
        key,
        &format!("vote-code:{}:{}", election_id, provider_transaction_id),
    )
    .to_uppercase();
    format!(
        "{}-{}-{}",
        vote_code_prefix(close_at),
        &digest[0..8],
        &digest[8..16]
    )
}

/// The rate-limit bucket key for a request.
///
/// `X-Forwarded-For` is a list that every hop appends to, so only the entries
/// added by proxies we operate can be trusted. With `trusted_hops = 1` (Caddy,
/// an ALB, or the Next rewrite in front of the API) the address we want is the
/// **rightmost** entry — the last proxy's view of its peer. Everything to its
/// left arrived from the client and can be forged.
///
/// This used to read the leftmost entry, which meant any caller could mint a
/// fresh bucket per request by sending its own `X-Forwarded-For`. That silently
/// disabled every limiter at once, including the only brute-force defence on
/// the admin console. When the header carries fewer entries than we expect, or
/// is absent, fall back to the socket peer rather than trusting the list.
///
/// This assumes the API is not reachable except through those proxies — true for
/// every documented deployment (compose `expose`, a loopback bind, or an ALB).
/// If the port is ever published directly, the header becomes forgeable again.
pub(crate) fn client_key(
    headers: &HeaderMap,
    peer: Option<SocketAddr>,
    trusted_hops: usize,
) -> String {
    let hops = trusted_hops.max(1);
    if let Some(list) = headers
        .get("x-forwarded-for")
        .and_then(|value| value.to_str().ok())
    {
        let parts: Vec<&str> = list
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect();
        if let Some(value) = parts
            .len()
            .checked_sub(hops)
            .and_then(|index| parts.get(index))
            .filter(|value| !value.is_empty())
        {
            return (*value).to_owned();
        }
    }
    peer.map(|address| address.ip().to_string())
        .unwrap_or_else(|| "unknown".into())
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
