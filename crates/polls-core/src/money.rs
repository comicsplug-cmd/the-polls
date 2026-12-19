pub const BASE_AMOUNT_KOBO: i64 = 10_000;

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
    fn formats_naira_with_grouping() {
        assert_eq!(format_naira(10_000), "₦100.00");
        assert_eq!(format_naira(10_050), "₦100.50");
        assert_eq!(format_naira(1_234_567), "₦12,345.67");
        assert_eq!(format_naira(0), "₦0.00");
        assert_eq!(format_naira(-500), "-₦5.00");
    }
}
