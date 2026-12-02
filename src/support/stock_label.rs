pub const SHOW_COUNT_FROM: i32 = 10;

pub fn text(available: i32) -> String {
    if available < 1 {
        "Sold out".to_owned()
    } else if available <= SHOW_COUNT_FROM {
        format!("{available} left")
    } else {
        "Available".to_owned()
    }
}
