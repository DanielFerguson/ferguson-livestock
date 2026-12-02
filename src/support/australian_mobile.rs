pub fn to_e164(number: &str) -> Option<String> {
    let digits: String = number
        .chars()
        .filter(|c| !matches!(c, ' ' | '\t' | '\n' | '\r' | '-' | '(' | ')' | '.'))
        .collect();

    let local = if let Some(rest) = digits.strip_prefix("+61") {
        format!("0{rest}")
    } else if let Some(rest) = digits.strip_prefix("61") {
        format!("0{rest}")
    } else {
        digits
    };

    if local.len() == 10 && local.starts_with("04") && local.bytes().all(|b| b.is_ascii_digit()) {
        Some(format!("+61{}", &local[1..]))
    } else {
        None
    }
}

pub fn format(e164: &str) -> String {
    if e164.len() < 12 || !e164.starts_with("+61") {
        return e164.to_owned();
    }

    let local = format!("0{}", &e164[3..]);
    format!("{} {} {}", &local[0..4], &local[4..7], &local[7..])
}

pub fn readable(number: &str) -> String {
    to_e164(number)
        .map(|mobile| format(&mobile))
        .unwrap_or_else(|| number.to_owned())
}

pub fn search_digits(search: &str) -> Option<String> {
    let digits: String = search.chars().filter(char::is_ascii_digit).collect();

    if digits.is_empty() {
        return None;
    }

    let stripped = if let Some(rest) = digits.strip_prefix("61") {
        rest
    } else if let Some(rest) = digits.strip_prefix('0') {
        rest
    } else {
        digits.as_str()
    };

    if stripped.is_empty() {
        None
    } else {
        Some(stripped.to_owned())
    }
}
