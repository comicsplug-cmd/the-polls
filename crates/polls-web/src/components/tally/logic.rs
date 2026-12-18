pub fn heading(is_empty: bool, compact: bool) -> &'static str {
    if is_empty {
        if compact {
            "Candidate tickets"
        } else {
            "Not counted yet"
        }
    } else if compact {
        "Who's leading?"
    } else {
        "Live standings"
    }
}

pub fn eyebrow(is_empty: bool, compact: bool) -> &'static str {
    if is_empty {
        "ON THE BALLOT"
    } else if compact {
        "POLL STANDINGS"
    } else {
        "THE COUNT"
    }
}

pub fn empty_line(compact: bool, demo: bool) -> &'static str {
    if compact {
        if demo {
            "The test ballot is open."
        } else {
            "Voting has not opened yet."
        }
    } else {
        "Verified payments appear here as they settle."
    }
}

pub fn caption(is_empty: bool, live_refresh: bool, archived: bool) -> &'static str {
    if is_empty {
        "Waiting for the first verified ballot."
    } else if archived {
        "Final archived count."
    } else if live_refresh {
        "Refreshes every 30 seconds."
    } else {
        "Final count."
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headings_describe_the_state() {
        assert_eq!(heading(true, true), "Candidate tickets");
        assert_eq!(heading(true, false), "Not counted yet");
        assert_eq!(heading(false, true), "Who's leading?");
        assert_eq!(heading(false, false), "Live standings");
    }

    #[test]
    fn captions_cover_empty_archived_and_live() {
        assert_eq!(
            caption(true, true, false),
            "Waiting for the first verified ballot."
        );
        assert_eq!(caption(false, true, false), "Refreshes every 30 seconds.");
        assert_eq!(caption(false, false, true), "Final archived count.");
        assert_eq!(caption(false, false, false), "Final count.");
    }

    #[test]
    fn empty_line_differs_for_compact_and_demo() {
        assert_eq!(empty_line(true, false), "Voting has not opened yet.");
        assert_eq!(empty_line(true, true), "The test ballot is open.");
        assert_eq!(
            empty_line(false, false),
            "Verified payments appear here as they settle."
        );
    }
}
