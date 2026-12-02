pub fn format(cents: i32) -> String {
    let negative = cents < 0;
    let abs = cents.unsigned_abs();
    let dollars = abs / 100;
    let remainder = abs % 100;

    let formatted_dollars = with_thousands_commas(dollars);
    let sign = if negative { "-" } else { "" };

    if remainder == 0 {
        format!("{sign}${formatted_dollars}")
    } else {
        format!("{sign}${formatted_dollars}.{remainder:02}")
    }
}

pub fn per_kg(cents: i32) -> String {
    format!("{}/kg", format(cents))
}

fn with_thousands_commas(value: u32) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);

    for (index, ch) in digits.chars().enumerate() {
        let remaining = digits.len() - index;
        if index > 0 && remaining.is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }

    out
}
