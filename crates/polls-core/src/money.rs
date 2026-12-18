//! Money is always integer kobo (1 NGN = 100 kobo). No floating point.

pub const BASE_AMOUNT_KOBO: i64 = 10_000;

/// Gross-up for Pay with Transfer: the payer covers the 1.5% local fee and
/// one extra kobo for Paystack's rounding rule. The flat NGN 100 charge is
/// waived below NGN 2,500, so it does not apply to the NGN 100 ballot.
pub fn transfer_gross_up(base_kobo: i64) -> i64 {
    if base_kobo <= 0 {
        return 0;
    }
    let numerator = base_kobo.saturating_mul(10_000);
    let denominator = 10_000 - 150;
    (numerator + denominator - 1) / denominator + 1
}

/// Format kobo as naira with two decimals and thousands separators.
pub fn format_naira(kobo: i64) -> String {
    let negative = kobo < 0;
    let abs = kobo.unsigned_abs();
    let whole = abs / 100;
    let frac = abs % 100;
    let digits = whole.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    format!("{}₦{grouped}.{frac:02}", if negative { "-" } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gross_up_covers_fee_and_rounding() {
        assert_eq!(transfer_gross_up(BASE_AMOUNT_KOBO), 10_154);
        assert_eq!(transfer_gross_up(0), 0);
        // 1.5% of 10,154 is 152.31; 10,000 + 152.31 rounds up to 10,153, plus the one-kobo rounding margin gives 10,154.
        assert!(transfer_gross_up(BASE_AMOUNT_KOBO) > BASE_AMOUNT_KOBO);
    }

    #[test]
    fn formats_naira_with_grouping() {
        assert_eq!(format_naira(10_000), "₦100.00");
        assert_eq!(format_naira(10_153), "₦101.53");
        assert_eq!(format_naira(1_234_567), "₦12,345.67");
        assert_eq!(format_naira(0), "₦0.00");
        assert_eq!(format_naira(-500), "-₦5.00");
    }
}
