use crate::support::catalogue::escape_markdown_text;

pub struct MarkdownText;

impl MarkdownText {
    pub fn escape(text: Option<&str>) -> String {
        escape_markdown_text(text)
    }
}
