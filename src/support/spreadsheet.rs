pub struct SpreadsheetCell;

impl SpreadsheetCell {
    pub fn safe(value: Option<&str>) -> Option<String> {
        let value = value?;
        if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
            Some(format!("'{value}"))
        } else {
            Some(value.to_owned())
        }
    }
}
