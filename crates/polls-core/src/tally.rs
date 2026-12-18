//! Tally ordering, tie detection and share arithmetic.

use crate::domain::TallyRow;

/// Descending by count, then alphabetical by party code so equal counts render
/// in a stable order instead of flickering between refreshes.
pub fn sort_tally(rows: &[TallyRow]) -> Vec<TallyRow> {
    let mut sorted = rows.to_vec();
    sorted.sort_by(|a, b| b.total.cmp(&a.total).then_with(|| a.party.cmp(&b.party)));
    sorted
}

/// Every row sharing the top count, or none when the top count is zero.
pub fn leaders_of(sorted: &[TallyRow]) -> Vec<TallyRow> {
    let top = sorted.first().map(|r| r.total).unwrap_or(0);
    if top <= 0 {
        return Vec::new();
    }
    sorted.iter().filter(|r| r.total == top).cloned().collect()
}

/// Rounded whole-percent share of the counted total; 0 when nothing is counted.
pub fn share_percent(total: i64, counted: i64) -> i64 {
    if counted <= 0 {
        return 0;
    }
    ((total as f64 / counted as f64) * 100.0).round() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(party: &str, total: i64) -> TallyRow {
        TallyRow {
            party: party.into(),
            name: party.into(),
            running_mate: None,
            total,
        }
    }

    #[test]
    fn sorts_by_count_then_party() {
        let sorted = sort_tally(&[row("ZZ", 4), row("AA", 4), row("MM", 9), row("BB", 4)]);
        assert_eq!(
            sorted.iter().map(|r| r.party.as_str()).collect::<Vec<_>>(),
            vec!["MM", "AA", "BB", "ZZ"]
        );
    }

    #[test]
    fn leaders_are_only_declared_above_zero() {
        let sorted = sort_tally(&[row("AA", 5), row("BB", 5), row("CC", 1)]);
        assert_eq!(leaders_of(&sorted).len(), 2);
        let zero = sort_tally(&[row("AA", 0), row("BB", 0)]);
        assert!(leaders_of(&zero).is_empty());
    }

    #[test]
    fn shares_round_to_whole_percent() {
        assert_eq!(share_percent(1, 4), 25);
        assert_eq!(share_percent(1, 3), 33);
        assert_eq!(share_percent(2, 3), 67);
        assert_eq!(share_percent(5, 0), 0);
        assert_eq!(share_percent(1, 1), 100);
    }
}
